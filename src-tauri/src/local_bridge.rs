//! Puente local «Este equipo»: un servidor SSH + SFTP interno de Noctis, solo en `127.0.0.1`,
//! para administrar el propio computador sin instalar OpenSSH Server.
//!
//! - Escucha únicamente en la interfaz de bucle local: ningún otro equipo de la red puede entrar.
//! - Usuario, contraseña y clave del servidor son aleatorios y existen solo en memoria mientras la
//!   aplicación está abierta (la contraseña se borra con `Zeroizing`).
//! - Las órdenes se ejecutan con la cuenta que abrió Noctis (Windows: `cmd /C`, como OpenSSH para
//!   Windows; Linux: `sh -c`) y el SFTP opera sobre el disco real. Así el resto de Noctis funciona
//!   igual que con un equipo remoto, sin rutas de código especiales.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{HashAlg, PrivateKey};
use russh::server::{self, Auth, Msg, Session};
use russh::{Channel, ChannelId, MethodKind, MethodSet};
use russh_sftp::protocol::{Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status, StatusCode, Version};
use tokio::io::AsyncWriteExt;
use zeroize::Zeroizing;

use crate::store::Platform;

/// Límite de duración de una orden local (las plantillas de Noctis terminan mucho antes).
const MAX_COMMAND: Duration = Duration::from_secs(600);

#[derive(Clone)]
pub struct BridgeInfo {
    pub port: u16,
    pub user: String,
    pub password: Zeroizing<String>,
    pub fingerprint: String,
}

/// Estado del puente: se inicia la primera vez que se conecta «Este equipo» y vive con la app.
#[derive(Default)]
pub struct LocalBridge {
    inner: tokio::sync::Mutex<Option<BridgeInfo>>,
}

pub fn current_platform() -> Platform {
    if cfg!(windows) {
        Platform::Windows
    } else {
        Platform::Linux
    }
}

fn random_bytes() -> [u8; 32] {
    let mut out = [0u8; 32];
    out[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    out[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
    out
}

/// Nombre de la cuenta local, si es válido como usuario SSH; si no, un nombre neutro.
fn local_user() -> String {
    let raw = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_default();
    crate::validators::validate_username(&raw).unwrap_or_else(|_| "noctis-local".into())
}

impl LocalBridge {
    /// Devuelve el puente en marcha o lo inicia (puerto efímero en 127.0.0.1).
    pub async fn ensure(&self) -> Result<BridgeInfo, String> {
        let mut guard = self.inner.lock().await;
        if let Some(info) = guard.as_ref() {
            return Ok(info.clone());
        }
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&random_bytes()));
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let password = Zeroizing::new(random_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>());
        let user = local_user();
        let config = Arc::new(server::Config {
            keys: vec![key],
            methods: MethodSet::from(&[MethodKind::Password][..]),
            auth_rejection_time: Duration::from_millis(300),
            inactivity_timeout: None,
            ..Default::default()
        });
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| format!("No se pudo iniciar el puente local en 127.0.0.1: {e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let credentials = Arc::new((user.clone(), password.clone()));
        tokio::spawn(async move {
            loop {
                let Ok((sock, peer)) = listener.accept().await else { continue };
                if !peer.ip().is_loopback() {
                    continue; // defensa adicional: solo conexiones del propio equipo
                }
                let handler = Srv { credentials: credentials.clone(), channels: Arc::default(), pending: Arc::default() };
                let config = config.clone();
                tokio::spawn(async move {
                    if let Ok(running) = server::run_stream(config, sock, handler).await {
                        let _ = running.await;
                    }
                });
            }
        });
        let info = BridgeInfo { port, user, password, fingerprint };
        *guard = Some(info.clone());
        Ok(info)
    }
}

// ---------------------------------------------------------------- Servidor SSH

#[derive(Default)]
struct Pending {
    command: String,
    stdin: Vec<u8>,
}

#[derive(Clone)]
struct Srv {
    credentials: Arc<(String, Zeroizing<String>)>,
    channels: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
    pending: Arc<Mutex<HashMap<ChannelId, Pending>>>,
}

/// Comparación sin salida temprana (no revela cuántos caracteres coinciden).
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

impl server::Handler for Srv {
    type Error = russh::Error;

    async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
        let (u, p) = &*self.credentials;
        if same(user.as_bytes(), u.as_bytes()) & same(password.as_bytes(), p.as_bytes()) {
            Ok(Auth::Accept)
        } else {
            Ok(Auth::reject())
        }
    }

    async fn channel_open_session(&mut self, channel: Channel<Msg>, reply: server::ChannelOpenHandle, _s: &mut Session) -> Result<(), Self::Error> {
        if let Ok(mut c) = self.channels.lock() {
            c.insert(channel.id(), channel);
        }
        reply.accept().await;
        Ok(())
    }

    async fn subsystem_request(&mut self, channel_id: ChannelId, name: &str, session: &mut Session) -> Result<(), Self::Error> {
        let channel = self.channels.lock().ok().and_then(|mut c| c.remove(&channel_id));
        match (name, channel) {
            ("sftp", Some(channel)) => {
                session.channel_success(channel_id)?;
                tokio::spawn(russh_sftp::server::run(channel.into_stream(), Fs::default()));
            }
            _ => session.channel_failure(channel_id)?,
        }
        Ok(())
    }

    async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
        if let Ok(mut c) = self.channels.lock() {
            c.remove(&channel);
        }
        if let Ok(mut p) = self.pending.lock() {
            p.insert(channel, Pending { command: String::from_utf8_lossy(data).into_owned(), stdin: Vec::new() });
        }
        session.channel_success(channel)?;
        Ok(())
    }

    async fn data(&mut self, channel: ChannelId, data: &[u8], _s: &mut Session) -> Result<(), Self::Error> {
        if let Some(p) = self.pending.lock().ok().as_mut().and_then(|p| p.get_mut(&channel)) {
            p.stdin.extend_from_slice(data);
        }
        Ok(())
    }

    /// El cliente de Noctis siempre envía EOF tras la entrada estándar: entonces se ejecuta la orden
    /// en una tarea aparte para no bloquear la sesión.
    async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
        let Some(job) = self.pending.lock().ok().and_then(|mut p| p.remove(&channel)) else { return Ok(()) };
        let handle = session.handle();
        tokio::spawn(async move {
            let (stdout, stderr, code) = run_local(&job.command, job.stdin).await;
            if !stdout.is_empty() {
                let _ = handle.data(channel, stdout).await;
            }
            if !stderr.is_empty() {
                let _ = handle.extended_data(channel, 1, stderr).await;
            }
            let _ = handle.exit_status_request(channel, code).await;
            let _ = handle.eof(channel).await;
            let _ = handle.close(channel).await;
        });
        Ok(())
    }
}

/// Ejecuta la orden como lo haría el servidor SSH del sistema.
async fn run_local(command: &str, stdin: Vec<u8>) -> (Vec<u8>, Vec<u8>, u32) {
    let mut cmd = shell(command);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => return (Vec::new(), format!("No se pudo ejecutar la orden local: {e}\n").into_bytes(), 127),
    };
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(&stdin).await;
        drop(input);
    }
    match tokio::time::timeout(MAX_COMMAND, child.wait_with_output()).await {
        Ok(Ok(out)) => (out.stdout, out.stderr, out.status.code().map_or(1, |c| c as u32)),
        Ok(Err(e)) => (Vec::new(), format!("{e}\n").into_bytes(), 1),
        Err(_) => (Vec::new(), b"La orden local supero el tiempo maximo.\n".to_vec(), 124),
    }
}

#[cfg(windows)]
fn shell(command: &str) -> tokio::process::Command {
    // Igual que OpenSSH para Windows: `cmd.exe /c <orden>` sin volver a entrecomillar.
    let mut cmd = tokio::process::Command::new("cmd.exe");
    cmd.arg("/D").arg("/C").raw_arg(command);
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW: sin ventanas de consola emergentes
    cmd
}

#[cfg(not(windows))]
fn shell(command: &str) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new("sh");
    cmd.arg("-c").arg(command);
    cmd
}

// ---------------------------------------------------------------- SFTP sobre el disco real

enum H {
    File(std::fs::File),
    Dir(Option<Vec<File>>),
}

#[derive(Default)]
struct Fs {
    handles: HashMap<String, H>,
    next: u32,
}

fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."))
}

/// Ruta SFTP → ruta del sistema. Windows acepta `C:/x` y `/C:/x` (formato de OpenSSH para Windows).
fn map(path: &str) -> PathBuf {
    if path.is_empty() || path == "." {
        return home();
    }
    if cfg!(windows) {
        let b = path.as_bytes();
        let p = if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' { &path[1..] } else { path };
        PathBuf::from(p.replace('/', "\\"))
    } else {
        PathBuf::from(path)
    }
}

/// Ruta del sistema → ruta SFTP (Windows: `C:/x`, sin el prefijo `\\?\` de canonicalize).
fn unmap(real: &Path) -> String {
    let s = real.to_string_lossy();
    if cfg!(windows) {
        s.trim_start_matches(r"\\?\").replace('\\', "/")
    } else {
        s.into_owned()
    }
}

fn ok(id: u32) -> Status {
    Status { id, status_code: StatusCode::Ok, error_message: "Ok".into(), language_tag: "en-US".into() }
}

fn io(e: std::io::Error) -> StatusCode {
    match e.kind() {
        std::io::ErrorKind::NotFound => StatusCode::NoSuchFile,
        std::io::ErrorKind::PermissionDenied => StatusCode::PermissionDenied,
        _ => StatusCode::Failure,
    }
}

fn key(h: &SftpHandle) -> String {
    String::from_utf8_lossy(h.as_bytes()).into_owned()
}

impl Fs {
    fn handle(&mut self, h: H) -> SftpHandle {
        self.next += 1;
        let key = self.next.to_string();
        self.handles.insert(key.clone(), h);
        SftpHandle::from(key)
    }
}

impl russh_sftp::server::Handler for Fs {
    type Error = StatusCode;

    fn unimplemented(&self) -> Self::Error {
        StatusCode::OpUnsupported
    }
    async fn init(&mut self, _v: u32, _e: HashMap<String, String>) -> Result<Version, Self::Error> {
        Ok(Version::new())
    }
    async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
        let real = std::fs::canonicalize(map(&path.to_string())).map_err(io)?;
        Ok(Name { id, files: vec![File::dummy(unmap(&real))] })
    }
    async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let m = std::fs::metadata(map(&path.to_string())).map_err(io)?;
        Ok(Attrs { id, attrs: FileAttributes::from(&m) })
    }
    async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
        let m = std::fs::symlink_metadata(map(&path.to_string())).map_err(io)?;
        Ok(Attrs { id, attrs: FileAttributes::from(&m) })
    }
    async fn fstat(&mut self, id: u32, handle: SftpHandle) -> Result<Attrs, Self::Error> {
        match self.handles.get(&key(&handle)) {
            Some(H::File(f)) => Ok(Attrs { id, attrs: FileAttributes::from(&f.metadata().map_err(io)?) }),
            _ => Err(StatusCode::Failure),
        }
    }
    async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
        let mut files = Vec::new();
        for e in std::fs::read_dir(map(&path.to_string())).map_err(io)? {
            let e = e.map_err(io)?;
            // Sin seguir enlaces: el tipo informado es el del propio elemento.
            if let Ok(m) = std::fs::symlink_metadata(e.path()) {
                files.push(File::new(e.file_name().to_string_lossy().into_owned(), FileAttributes::from(&m)));
            }
        }
        Ok(Handle { id, handle: self.handle(H::Dir(Some(files))) })
    }
    async fn readdir(&mut self, id: u32, handle: SftpHandle) -> Result<Name, Self::Error> {
        match self.handles.get_mut(&key(&handle)) {
            Some(H::Dir(files)) => files.take().map(|files| Name { id, files }).ok_or(StatusCode::Eof),
            _ => Err(StatusCode::Failure),
        }
    }
    async fn open(&mut self, id: u32, filename: SftpString, flags: OpenFlags, _a: FileAttributes) -> Result<Handle, Self::Error> {
        let file = std::fs::OpenOptions::new()
            .read(flags.contains(OpenFlags::READ))
            .write(flags.contains(OpenFlags::WRITE) || flags.contains(OpenFlags::APPEND))
            .append(flags.contains(OpenFlags::APPEND))
            .create(flags.contains(OpenFlags::CREATE))
            .create_new(flags.contains(OpenFlags::CREATE) && flags.contains(OpenFlags::EXCLUDE))
            .truncate(flags.contains(OpenFlags::TRUNCATE))
            .open(map(&filename.to_string()))
            .map_err(io)?;
        Ok(Handle { id, handle: self.handle(H::File(file)) })
    }
    async fn read(&mut self, id: u32, handle: SftpHandle, offset: u64, len: u32) -> Result<Data, Self::Error> {
        let Some(H::File(f)) = self.handles.get_mut(&key(&handle)) else { return Err(StatusCode::Failure) };
        f.seek(SeekFrom::Start(offset)).map_err(io)?;
        let mut buf = vec![0u8; len.min(256 * 1024) as usize];
        let n = f.read(&mut buf).map_err(io)?;
        if n == 0 {
            return Err(StatusCode::Eof);
        }
        buf.truncate(n);
        Ok(Data { id, data: buf })
    }
    async fn write(&mut self, id: u32, handle: SftpHandle, offset: u64, data: Vec<u8>) -> Result<Status, Self::Error> {
        let Some(H::File(f)) = self.handles.get_mut(&key(&handle)) else { return Err(StatusCode::Failure) };
        f.seek(SeekFrom::Start(offset)).map_err(io)?;
        f.write_all(&data).map_err(io)?;
        Ok(ok(id))
    }
    async fn close(&mut self, id: u32, handle: SftpHandle) -> Result<Status, Self::Error> {
        if let Some(H::File(f)) = self.handles.remove(&key(&handle)) {
            f.sync_all().map_err(io)?;
        }
        Ok(ok(id))
    }
    async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
        let path = map(&filename.to_string());
        let meta = std::fs::symlink_metadata(&path).map_err(io)?;
        if meta.file_type().is_symlink() {
            // Se borra el enlace, nunca su destino (en Windows una junction se borra con remove_dir).
            std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path)).map_err(io)?;
        } else {
            std::fs::remove_file(&path).map_err(io)?;
        }
        Ok(ok(id))
    }
    async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
        std::fs::remove_dir(map(&path.to_string())).map_err(io)?;
        Ok(ok(id))
    }
    async fn mkdir(&mut self, id: u32, path: SftpString, _a: FileAttributes) -> Result<Status, Self::Error> {
        std::fs::create_dir(map(&path.to_string())).map_err(io)?;
        Ok(ok(id))
    }
    async fn rename(&mut self, id: u32, old: SftpString, new: SftpString) -> Result<Status, Self::Error> {
        std::fs::rename(map(&old.to_string()), map(&new.to_string())).map_err(io)?;
        Ok(ok(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ssh::{self, ConnectParams, HostKeyPolicy};
    use tokio_util::sync::CancellationToken;

    async fn connect(info: &BridgeInfo, password: &str) -> Result<ssh::Connected, ssh::ConnectError> {
        ssh::connect(ConnectParams {
            host: "127.0.0.1".into(),
            port: info.port,
            user: info.user.clone(),
            password: Zeroizing::new(password.into()),
            timeout: Duration::from_secs(5),
            policy: HostKeyPolicy { expected: Some(info.fingerprint.clone()), accept: None },
        })
        .await
    }

    #[test]
    fn maps_windows_style_paths() {
        if cfg!(windows) {
            assert_eq!(map("/C:/Laboratorio/JChen"), PathBuf::from(r"C:\Laboratorio\JChen"));
            assert_eq!(map("C:/Laboratorio"), PathBuf::from(r"C:\Laboratorio"));
            assert_eq!(unmap(Path::new(r"\\?\C:\Laboratorio\JChen")), "C:/Laboratorio/JChen");
        } else {
            assert_eq!(map("/srv/laboratorio"), PathBuf::from("/srv/laboratorio"));
        }
        assert_eq!(map("."), home());
    }

    #[tokio::test]
    async fn bridge_runs_real_commands_with_stdin_and_rejects_bad_password() {
        let bridge = LocalBridge::default();
        let info = bridge.ensure().await.expect("puente");
        assert_eq!(bridge.ensure().await.unwrap().port, info.port, "un solo puente por aplicación");
        assert!(matches!(connect(&info, "incorrecta").await, Err(ssh::ConnectError::AuthRejected)));

        let c = connect(&info, &info.password).await.expect("conexión al puente");
        let cancel = CancellationToken::new();
        let out = ssh::exec(&c.handle, "echo noctis-acceso-ok", None, Duration::from_secs(20), &cancel).await.unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert!(out.stdout.contains("noctis-acceso-ok"));

        // Entrada estándar real (como sudo -S) y código de salida distinto de cero.
        let cmd = if cfg!(windows) { "findstr x & exit /b 3" } else { "cat; exit 3" };
        let out = ssh::exec(&c.handle, cmd, Some(b"xyz\n"), Duration::from_secs(20), &cancel).await.unwrap();
        assert_eq!(out.exit_code, Some(3));
        assert!(out.stdout.contains("xyz"), "{out:?}");
        ssh::disconnect(&c.handle).await;
    }
    #[tokio::test]
    async fn real_templates_and_sftp_on_this_computer() {
        use crate::adapters;
        use russh_sftp::client::SftpSession;
        let bridge = LocalBridge::default();
        let info = bridge.ensure().await.unwrap();
        let c = connect(&info, &info.password).await.unwrap();
        let cancel = CancellationToken::new();
        let adapter = adapters::for_platform(current_platform());

        // Plantilla real de identidad (PowerShell codificado en Windows, sh en Linux).
        let id = adapter.identity();
        let out = ssh::exec(&c.handle, &id.command, id.stdin.as_deref(), Duration::from_secs(60), &cancel).await.unwrap();
        assert_eq!(out.exit_code, Some(0), "{out:?}");
        let mut lines = out.stdout.lines().map(str::trim).filter(|l| !l.is_empty());
        assert!(!lines.next().unwrap_or_default().is_empty(), "hostname");
        assert!(adapter.os_matches(lines.next().unwrap_or_default()), "sistema operativo: {out:?}");

        // SFTP sobre el disco real + suma SHA-256 calculada por la plantilla del sistema.
        let dir = std::env::temp_dir().join(format!("noctis-puente-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dir_sftp = unmap(&dir);
        let ch = c.handle.channel_open_session().await.unwrap();
        ch.request_subsystem(true, "sftp").await.unwrap();
        let sftp = SftpSession::new(ch.into_stream()).await.unwrap();
        sftp.create_dir(dir_sftp.clone()).await.unwrap();
        let real = sftp.canonicalize(dir_sftp.clone()).await.unwrap();
        let file = format!("{}/prueba.txt", real.trim_end_matches('/'));
        sftp.write(file.clone(), b"Noctis puente local").await.unwrap();
        assert_eq!(std::fs::read(dir.join("prueba.txt")).unwrap(), b"Noctis puente local");
        let names: Vec<String> = sftp.read_dir(real.clone()).await.unwrap().map(|e| e.file_name()).collect();
        assert!(names.contains(&"prueba.txt".to_string()));

        let h = adapter.hash_file(&crate::paths::native(current_platform(), &file));
        let out = ssh::exec(&c.handle, &h.command, None, Duration::from_secs(60), &cancel).await.unwrap();
        let expected = crate::transfer::hex(&{ use sha2::Digest; sha2::Sha256::digest(b"Noctis puente local") });
        assert_eq!(crate::files::parse_hash(&out.stdout), Some(expected), "{out:?}");

        let _ = sftp.close().await;
        ssh::disconnect(&c.handle).await;
        let _ = std::fs::remove_dir_all(&dir);
    }
    /// Monitoreo de procesos real de este computador, con el tiempo que usa la aplicación.
    #[tokio::test]
    async fn process_template_is_fast_and_parses() {
        let bridge = LocalBridge::default();
        let info = bridge.ensure().await.unwrap();
        let c = connect(&info, &info.password).await.unwrap();
        let platform = current_platform();
        let cmd = crate::adapters::for_platform(platform).processes(1000);
        let t = std::time::Instant::now();
        let out = ssh::exec(&c.handle, &cmd.command, None, Duration::from_secs(30), &CancellationToken::new()).await.expect("dentro de 30 s");
        let secs = t.elapsed().as_secs_f64();
        assert_eq!(out.exit_code, Some(0), "{}", out.stderr);
        let list = crate::monitoring::parse_processes(platform, &out.stdout).unwrap();
        eprintln!("procesos={} en {secs:.1} s", list.procesos.len());
        // Un sistema mínimo (WSL, contenedor) puede tener pocos procesos: basta con que haya varios.
        assert!(list.procesos.len() >= 3);
        assert!(list.procesos.iter().any(|p| p.cpu.is_some()), "debe haber CPU medida");
        assert!(secs < 30.0, "demasiado lento: {secs:.1} s");
        ssh::disconnect(&c.handle).await;
    }
}
