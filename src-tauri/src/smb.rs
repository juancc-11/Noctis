//! Cliente SMB (TCP 445) para los archivos de equipos Windows administrados por WinRM.
//!
//! - Cliente Windows: la pila SMB del sistema. `WNetAddConnection2W` autentica cada recurso con la
//!   cuenta de la sesión (la contraseña solo existe en memoria) y luego se usan rutas UNC.
//! - Cliente Linux: Python 3 con `smbprotocol` (`smbclient`), en un proceso trabajador que recibe
//!   la contraseña por su entrada estándar.
//!
//! Las rutas internas de Noctis (`C:/Laboratorio/ID/...`) se traducen a `\\IP\Recurso\...` con la
//! tabla de recursos compartidos del equipo (p. ej. `Laboratorio` → `C:\Laboratorio`). Las rutas de
//! red (`//IP/Recurso/...`) también se aceptan, para la ruta revelada de la acción 31.
//!
//! Seguridad de rutas: los segmentos `.` y `..` se rechazan, y `canonicalize` comprueba cada
//! componente sin seguir enlaces: un enlace simbólico o una unión (junction) en el camino se
//! rechaza, porque el servidor SMB la seguiría y podría salir del espacio asignado.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

use crate::remote_fs::{DirEntry, FsError, Kind, Meta, Reader, Writer};

/// Bloque de lectura/escritura del trabajador Python (en base64 dentro de JSON).
#[cfg_attr(windows, allow(dead_code))]
const PY_CHUNK: usize = 512 * 1024;

/// Recurso compartido del equipo y la carpeta local a la que corresponde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareMap {
    pub name: String,
    /// Carpeta local en el servidor, con «/» y sin barra final (p. ej. `C:/Laboratorio`).
    pub local: String,
}

impl ShareMap {
    pub fn new(name: &str, local: &str) -> Self {
        Self { name: name.trim().to_string(), local: local.trim().replace('\\', "/").trim_end_matches('/').to_string() }
    }
}

/// Interpreta la salida `SHARE|Nombre|Ruta` de la consulta de recursos del equipo.
pub fn parse_shares(out: &str) -> Vec<ShareMap> {
    out.lines()
        .filter_map(|l| {
            let mut p = l.trim().splitn(3, '|');
            (p.next()? == "SHARE").then_some(())?;
            let name = p.next()?.trim();
            let path = p.next()?.trim();
            let b = path.as_bytes();
            let drive = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/');
            (!name.is_empty() && !name.ends_with('$') && drive).then(|| ShareMap::new(name, path))
        })
        .collect()
}

/// Consulta PowerShell (por PSRP) de los recursos compartidos no administrativos del equipo.
pub const SHARES_QUERY: &str = "try { Get-SmbShare -ErrorAction Stop | Where-Object { -not $_.Special -and $_.Path } | ForEach-Object { \"SHARE|$($_.Name)|$($_.Path)\" } } catch { 'SIN_CONSULTA|' + $_.Exception.Message }";

/// Ubicación de una ruta interna en un recurso SMB.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Located {
    share: String,
    rest: Vec<String>,
    /// Ruta interna normalizada (formato de unidad si el recurso tiene carpeta local conocida).
    internal: String,
}

/// Sistema de archivos SMB de una operación (comparte la sesión de la conexión).
pub struct SmbFs {
    session: Arc<SmbSession>,
}

impl SmbFs {
    pub fn new(session: Arc<SmbSession>) -> Self {
        Self { session }
    }

    fn locate(&self, path: &str) -> Result<Located, FsError> {
        locate(&self.session.host, &self.session.maps, path)
    }

    fn target(&self, share: &str, rest: &[String]) -> String {
        self.session.target(share, rest)
    }

    /// Comprueba cada componente sin seguir enlaces y devuelve la ruta interna normalizada.
    pub async fn canonicalize(&self, path: &str) -> Result<String, FsError> {
        let loc = self.locate(path)?;
        for i in 0..=loc.rest.len() {
            let meta = self.session.stat(&self.target(&loc.share, &loc.rest[..i])).await?;
            if i > 0 && meta.kind == Kind::Symlink {
                return Err(FsError::Other(format!(
                    "«{}» es un enlace o una unión de carpetas; por seguridad no se sigue.",
                    loc.rest[..i].join("\\")
                )));
            }
        }
        Ok(loc.internal)
    }

    pub async fn stat(&self, path: &str) -> Result<Meta, FsError> {
        let loc = self.locate(path)?;
        self.session.stat(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn read_dir(&self, path: &str) -> Result<Vec<DirEntry>, FsError> {
        let loc = self.locate(path)?;
        self.session.list(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn create_dir(&self, path: &str) -> Result<(), FsError> {
        let loc = self.locate(path)?;
        self.session.mkdir(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn remove_file(&self, path: &str) -> Result<(), FsError> {
        let loc = self.locate(path)?;
        self.session.remove_file(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn remove_dir(&self, path: &str) -> Result<(), FsError> {
        let loc = self.locate(path)?;
        self.session.remove_dir(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<(), FsError> {
        let a = self.locate(from)?;
        let b = self.locate(to)?;
        if !a.share.eq_ignore_ascii_case(&b.share) {
            return Err(FsError::Other("No se puede mover entre recursos compartidos distintos.".into()));
        }
        self.session.rename(&self.target(&a.share, &a.rest), &self.target(&b.share, &b.rest)).await
    }

    pub async fn open_read(&self, path: &str) -> Result<Reader, FsError> {
        let loc = self.locate(path)?;
        self.session.open_read(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn open_write(&self, path: &str) -> Result<Writer, FsError> {
        let loc = self.locate(path)?;
        self.session.open_write(&self.target(&loc.share, &loc.rest)).await
    }

    pub async fn free_space(&self, path: &str) -> Option<u64> {
        let loc = self.locate(path).ok()?;
        self.session.free_space(&self.target(&loc.share, &loc.rest)).await
    }
}

/// Normaliza una ruta interna a segmentos; `Ok((true, segs))` para rutas de red `//host/recurso/...`.
fn split_path(path: &str) -> Result<(bool, Vec<String>), FsError> {
    let p = path.trim().replace('\\', "/");
    let unc = p.starts_with("//");
    let b = p.as_bytes();
    let p = if !unc && b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' { p[1..].to_string() } else { p };
    let segs: Vec<String> = p.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect();
    if segs.iter().any(|s| s == "." || s == "..") {
        return Err(FsError::Other("La ruta no puede contener «.» ni «..».".into()));
    }
    Ok((unc, segs))
}

fn locate(host: &str, maps: &[ShareMap], path: &str) -> Result<Located, FsError> {
    let (unc, segs) = split_path(path)?;
    if unc {
        if segs.len() < 2 {
            return Err(FsError::Other("Una ruta de red necesita equipo y recurso: \\\\IP\\Recurso\\carpeta.".into()));
        }
        if !segs[0].eq_ignore_ascii_case(host) {
            return Err(FsError::Other(format!("La ruta de red apunta a «{}», no al equipo conectado ({host}).", segs[0])));
        }
        let share = segs[1].clone();
        let rest = segs[2..].to_vec();
        // Con carpeta local conocida, se usa el formato de unidad (sirve también para las órdenes PSRP).
        let internal = match maps.iter().find(|m| m.name.eq_ignore_ascii_case(&share)) {
            Some(m) => join_internal(&m.local, &rest),
            None => format!("//{}/{}", segs[0], segs[1..].join("/")),
        };
        return Ok(Located { share, rest, internal });
    }
    let lower: Vec<String> = segs.iter().map(|s| s.to_lowercase()).collect();
    let best = maps
        .iter()
        .filter_map(|m| {
            let local: Vec<String> = m.local.split('/').filter(|s| !s.is_empty()).map(str::to_lowercase).collect();
            (!local.is_empty() && lower.len() >= local.len() && lower[..local.len()] == local[..]).then_some((m, local.len()))
        })
        .max_by_key(|(_, n)| *n);
    match best {
        Some((m, n)) => {
            let rest = segs[n..].to_vec();
            Ok(Located { share: m.name.clone(), internal: join_internal(&m.local, &rest), rest })
        }
        None => {
            let names: Vec<&str> = maps.iter().map(|m| m.name.as_str()).collect();
            Err(FsError::Other(format!(
                "«{}» no está dentro de un recurso compartido SMB conocido del equipo ({}). Escribe la ruta de red, p. ej. \\\\{host}\\Recurso\\carpeta.",
                segs.join("\\"),
                if names.is_empty() { "ninguno".into() } else { names.join(", ") }
            )))
        }
    }
}

fn join_internal(local: &str, rest: &[String]) -> String {
    let mut p = local.trim_end_matches('/').to_string();
    for s in rest {
        p.push('/');
        p.push_str(s);
    }
    p
}

// ---------------------------------------------------------------- Sesión SMB de la conexión

pub struct SmbSession {
    host: String,
    maps: Vec<ShareMap>,
    backend: Backend,
    /// Solo en pruebas: carpeta local que reemplaza a `\\host` (cada recurso es una subcarpeta).
    #[cfg(test)]
    test_root: Option<std::path::PathBuf>,
}

enum Backend {
    #[cfg(windows)]
    Native(native::Native),
    #[cfg(not(windows))]
    Python(python::PyWorker),
}

impl SmbSession {
    /// Abre la sesión SMB con las credenciales de la conexión (se comprueba al primer acceso real).
    pub async fn connect(host: &str, user: &str, password: Zeroizing<String>, timeout: Duration, maps: Vec<ShareMap>) -> Result<Self, String> {
        #[cfg(windows)]
        let backend = Backend::Native(native::Native::new(host, user, password));
        #[cfg(not(windows))]
        let backend = Backend::Python(python::PyWorker::start(host, 445, user, password, timeout).await?);
        #[cfg(windows)]
        let _ = timeout;
        Ok(Self {
            host: host.to_string(),
            maps,
            backend,
            #[cfg(test)]
            test_root: None,
        })
    }

    pub fn shares(&self) -> &[ShareMap] {
        &self.maps
    }

    fn target(&self, share: &str, rest: &[String]) -> String {
        #[cfg(test)]
        if let Some(root) = &self.test_root {
            let mut p = root.join(share);
            for s in rest {
                p.push(s);
            }
            return p.to_string_lossy().into_owned();
        }
        let mut p = format!("\\\\{}\\{}", self.host, share);
        if rest.is_empty() {
            p.push('\\');
        }
        for s in rest {
            p.push('\\');
            p.push_str(s);
        }
        p
    }

    async fn stat(&self, unc: &str) -> Result<Meta, FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.stat(unc).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.stat(unc).await,
        }
    }

    async fn list(&self, unc: &str) -> Result<Vec<DirEntry>, FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.list(unc).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.list(unc).await,
        }
    }

    async fn mkdir(&self, unc: &str) -> Result<(), FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.op(unc, |p| std::fs::create_dir(p)).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.simple("mkdir", unc, None).await,
        }
    }

    async fn remove_file(&self, unc: &str) -> Result<(), FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.op(unc, |p| std::fs::remove_file(p)).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.simple("rm", unc, None).await,
        }
    }

    async fn remove_dir(&self, unc: &str) -> Result<(), FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.op(unc, |p| std::fs::remove_dir(p)).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.simple("rmdir", unc, None).await,
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => {
                let to = to.to_string();
                n.op(from, move |p| std::fs::rename(p, &to)).await
            }
            #[cfg(not(windows))]
            Backend::Python(p) => p.simple("rename", from, Some(to)).await,
        }
    }

    async fn open_read(&self, unc: &str) -> Result<Reader, FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.open_read(unc).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.open_read(unc).await,
        }
    }

    async fn open_write(&self, unc: &str) -> Result<Writer, FsError> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.open_write(unc).await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.open_write(unc).await,
        }
    }

    async fn free_space(&self, unc: &str) -> Option<u64> {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.free_space(unc).await,
            // smbprotocol no expone el espacio libre del recurso: la subida lo comprueba al escribir.
            #[cfg(not(windows))]
            Backend::Python(_) => {
                let _ = unc;
                None
            }
        }
    }

    /// Cierra las conexiones SMB abiertas por Noctis (y termina el trabajador en Linux).
    pub async fn close(&self) {
        match &self.backend {
            #[cfg(windows)]
            Backend::Native(n) => n.close().await,
            #[cfg(not(windows))]
            Backend::Python(p) => p.close().await,
        }
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn kind_from_str(k: &str) -> Kind {
    match k {
        "dir" => Kind::Dir,
        "file" => Kind::File,
        "link" => Kind::Symlink,
        _ => Kind::Other,
    }
}

// ---------------------------------------------------------------- Cliente Windows (pila SMB del sistema)

#[cfg(windows)]
mod native {
    use super::*;
    use std::collections::HashSet;
    use std::os::windows::fs::MetadataExt;
    use std::sync::Mutex;

    /// Atributo de punto de reanálisis: enlaces simbólicos, uniones y similares.
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

    pub struct Native {
        user: String,
        password: Zeroizing<String>,
        /// Recursos `\\host\recurso` autenticados por Noctis en esta sesión.
        connected: Mutex<HashSet<String>>,
    }

    pub(super) fn meta_from_std(m: &std::fs::Metadata) -> Meta {
        let kind = if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || m.file_type().is_symlink() {
            Kind::Symlink
        } else if m.is_dir() {
            Kind::Dir
        } else if m.is_file() {
            Kind::File
        } else {
            Kind::Other
        };
        let mtime = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as u32);
        Meta { kind, size: (kind == Kind::File).then_some(m.len()), mtime }
    }

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// `\\host\recurso` de una ruta UNC; `None` para rutas locales (pruebas).
    fn share_root(unc: &str) -> Option<String> {
        let rest = unc.strip_prefix("\\\\")?;
        let mut parts = rest.split('\\');
        let host = parts.next()?;
        let share = parts.next().filter(|s| !s.is_empty())?;
        Some(format!("\\\\{host}\\{share}"))
    }

    fn wnet_error(code: u32, share: &str) -> FsError {
        match code {
            5 => FsError::PermissionDenied,
            86 | 1326 | 1327 | 1330 | 1331 | 1909 => FsError::Other(format!("SMB rechazó el usuario o la contraseña para {share}.")),
            1219 => FsError::Other(format!(
                "Windows ya tiene una conexión a este equipo con otra cuenta. Ciérrala y vuelve a intentarlo: net use {share} /delete"
            )),
            53 | 1203 => FsError::Other(format!("No se encontró la ruta de red {share}: revisa la IP y que el puerto 445 (SMB) esté accesible.")),
            67 => FsError::Other(format!("El recurso compartido {share} no existe en el equipo.")),
            1222 => FsError::Other("La red no está disponible.".into()),
            _ => FsError::Other(format!("No se pudo conectar a {share} (error de Windows {code}).")),
        }
    }

    impl Native {
        pub fn new(_host: &str, user: &str, password: Zeroizing<String>) -> Self {
            Self { user: user.to_string(), password, connected: Mutex::new(HashSet::new()) }
        }

        /// Autentica el recurso de `unc` con la cuenta de la sesión (una vez por recurso).
        async fn ensure(&self, unc: &str) -> Result<(), FsError> {
            let Some(root) = share_root(unc) else { return Ok(()) };
            let key = root.to_lowercase();
            if self.connected.lock().map(|c| c.contains(&key)).unwrap_or(false) {
                return Ok(());
            }
            let user = self.user.clone();
            let password = Zeroizing::new(wide(self.password.as_str()));
            let root2 = root.clone();
            let code = tokio::task::spawn_blocking(move || {
                use windows_sys::Win32::NetworkManagement::WNet::{WNetAddConnection2W, NETRESOURCEW, RESOURCETYPE_DISK};
                let mut remote = wide(&root2);
                let user_w = wide(&user);
                let res = NETRESOURCEW { dwType: RESOURCETYPE_DISK, lpRemoteName: remote.as_mut_ptr(), ..Default::default() };
                // SAFETY: todas las cadenas terminan en 0 y viven durante la llamada.
                unsafe { WNetAddConnection2W(&res, password.as_ptr(), user_w.as_ptr(), 0) }
            })
            .await
            .map_err(|e| FsError::Other(e.to_string()))?;
            if code != 0 {
                return Err(wnet_error(code, &root));
            }
            if let Ok(mut c) = self.connected.lock() {
                c.insert(key);
            }
            Ok(())
        }

        pub async fn stat(&self, unc: &str) -> Result<Meta, FsError> {
            self.ensure(unc).await?;
            let m = tokio::fs::symlink_metadata(unc).await?;
            Ok(meta_from_std(&m))
        }

        pub async fn list(&self, unc: &str) -> Result<Vec<DirEntry>, FsError> {
            self.ensure(unc).await?;
            let mut rd = tokio::fs::read_dir(unc).await?;
            let mut out = Vec::new();
            while let Some(e) = rd.next_entry().await? {
                // En Windows, los atributos de la entrada no siguen enlaces.
                let meta = e.metadata().await?;
                out.push(DirEntry { name: e.file_name().to_string_lossy().into_owned(), meta: meta_from_std(&meta) });
            }
            Ok(out)
        }

        pub async fn op<F>(&self, unc: &str, f: F) -> Result<(), FsError>
        where
            F: FnOnce(&str) -> io::Result<()> + Send + 'static,
        {
            self.ensure(unc).await?;
            let p = unc.to_string();
            tokio::task::spawn_blocking(move || f(&p)).await.map_err(|e| FsError::Other(e.to_string()))??;
            Ok(())
        }

        pub async fn open_read(&self, unc: &str) -> Result<Reader, FsError> {
            self.ensure(unc).await?;
            Ok(Box::new(tokio::fs::File::open(unc).await?))
        }

        pub async fn open_write(&self, unc: &str) -> Result<Writer, FsError> {
            self.ensure(unc).await?;
            Ok(Box::new(tokio::fs::File::create(unc).await?))
        }

        pub async fn free_space(&self, unc: &str) -> Option<u64> {
            self.ensure(unc).await.ok()?;
            let dir = format!("{}\\", unc.trim_end_matches('\\'));
            tokio::task::spawn_blocking(move || {
                use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
                let w = wide(&dir);
                let mut free = 0u64;
                // SAFETY: cadena terminada en 0; punteros de salida válidos o nulos.
                let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
                (ok != 0).then_some(free)
            })
            .await
            .ok()
            .flatten()
        }

        pub async fn close(&self) {
            let shares: Vec<String> = self.connected.lock().map(|mut c| c.drain().collect()).unwrap_or_default();
            let _ = tokio::task::spawn_blocking(move || {
                use windows_sys::Win32::NetworkManagement::WNet::WNetCancelConnection2W;
                for s in shares {
                    let w = wide(&s);
                    // SAFETY: cadena terminada en 0.
                    unsafe { WNetCancelConnection2W(w.as_ptr(), 0, 1) };
                }
            })
            .await;
        }
    }
}

// ---------------------------------------------------------------- Cliente Linux (Python + smbprotocol)

#[cfg_attr(windows, allow(dead_code))]
const PYTHON_SMB_WORKER: &str = r#"import sys, json, base64, stat, errno
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
def send(o):
    sys.stdout.write(json.dumps(o, ensure_ascii=False) + "\n"); sys.stdout.flush()
cfg = json.loads(sys.stdin.readline())
try:
    import smbclient
except ImportError as e:
    send({"ok": False, "kind": "ImportError", "msg": str(e)}); sys.exit(2)
try:
    smbclient.register_session(cfg["host"], username=cfg["user"], password=cfg["password"], port=int(cfg["port"]),
                               connection_timeout=max(2, int(cfg["timeoutMs"]) // 1000))
    cfg["password"] = None
except Exception as e:
    send({"ok": False, "kind": type(e).__name__, "msg": str(e)}); sys.exit(1)
send({"ok": True})
# Cada operación reutiliza la sesión registrada (mismo puerto y usuario); sin esto smbclient
# usaría el puerto 445 y una sesión anónima.
K = {"port": int(cfg["port"]), "username": cfg["user"]}
def meta(s):
    attrs = getattr(s, "st_file_attributes", 0) or 0
    if attrs & 0x400 or stat.S_ISLNK(s.st_mode): k = "link"
    elif stat.S_ISDIR(s.st_mode): k = "dir"
    elif stat.S_ISREG(s.st_mode): k = "file"
    else: k = "other"
    return {"k": k, "size": int(s.st_size), "mtime": int(s.st_mtime)}
def kind(e):
    n = getattr(e, "errno", None)
    if n == errno.ENOENT: return "notfound"
    if n in (errno.EACCES, errno.EPERM): return "denied"
    return "other"
handles = {}
nid = 1
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line); rid = req.get("id"); op = req.get("op"); p = req.get("p")
    try:
        if op == "stat":
            send({"id": rid, "m": meta(smbclient.stat(p, follow_symlinks=False, **K))})
        elif op == "list":
            base = p.rstrip("\\")
            send({"id": rid, "l": [{"n": e.name, "m": meta(smbclient.stat(base + "\\" + e.name, follow_symlinks=False, **K))}
                                   for e in smbclient.scandir(p, **K)]})
        elif op == "mkdir":
            smbclient.mkdir(p, **K); send({"id": rid})
        elif op == "rm":
            smbclient.remove(p, **K); send({"id": rid})
        elif op == "rmdir":
            smbclient.rmdir(p, **K); send({"id": rid})
        elif op == "rename":
            smbclient.rename(p, req["to"], **K); send({"id": rid})
        elif op == "open":
            f = smbclient.open_file(p, mode="wb" if req.get("w") else "rb", **K)
            h = nid; nid += 1; handles[h] = f; send({"id": rid, "h": h})
        elif op == "read":
            d = handles[req["h"]].read(int(req["n"])); send({"id": rid, "d": base64.b64encode(d).decode()})
        elif op == "write":
            handles[req["h"]].write(base64.b64decode(req["d"])); send({"id": rid})
        elif op == "close":
            f = handles.pop(req["h"], None)
            if f is not None: f.close()
            send({"id": rid})
        else:
            send({"id": rid, "err": "other", "msg": "operación desconocida"})
    except Exception as e:
        send({"id": rid, "err": kind(e), "msg": "%s: %s" % (type(e).__name__, e)})"#;

#[cfg(not(windows))]
mod python {
    use super::*;
    use base64::engine::general_purpose::STANDARD as B64;
    use base64::Engine;
    use serde_json::{json, Value};
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    use tokio::process::{Child, ChildStdin, ChildStdout, Command};
    use tokio::sync::Mutex;

    struct Proc {
        child: Child,
        stdin: ChildStdin,
        stdout: BufReader<ChildStdout>,
        next_id: u64,
        broken: bool,
    }

    pub struct PyWorker {
        proc: Arc<Mutex<Proc>>,
        timeout: Duration,
    }

    fn interpreter() -> std::path::PathBuf {
        if let Some(p) = std::env::var_os("NOCTIS_PYTHON") {
            return p.into();
        }
        if let Some(home) = std::env::var_os("HOME") {
            let venv = std::path::Path::new(&home).join("lab-linux/bin/python3");
            if venv.is_file() {
                return venv;
            }
        }
        "python3".into()
    }

    async fn call(proc: &Mutex<Proc>, mut req: Value, timeout: Duration) -> Result<Value, FsError> {
        let mut p = proc.lock().await;
        if p.broken {
            return Err(FsError::Other("El cliente SMB local dejó de responder; vuelve a conectar.".into()));
        }
        let id = p.next_id;
        p.next_id += 1;
        req["id"] = json!(id);
        let line = req.to_string() + "\n";
        let io = async {
            p.stdin.write_all(line.as_bytes()).await?;
            p.stdin.flush().await?;
            let mut out = String::new();
            p.stdout.read_line(&mut out).await?;
            Ok::<String, io::Error>(out)
        };
        let out = match tokio::time::timeout(timeout, io).await {
            Ok(Ok(o)) if !o.trim().is_empty() => o,
            Ok(_) | Err(_) => {
                p.broken = true;
                let _ = p.child.start_kill();
                return Err(FsError::Timeout);
            }
        };
        let v: Value = serde_json::from_str(out.trim()).map_err(|_| FsError::Other("Respuesta SMB no válida.".into()))?;
        if let Some(kind) = v.get("err").and_then(Value::as_str) {
            let msg = v.get("msg").and_then(Value::as_str).unwrap_or_default().to_string();
            return Err(match kind {
                "notfound" => FsError::NotFound,
                "denied" => FsError::PermissionDenied,
                _ => FsError::Other(msg),
            });
        }
        Ok(v)
    }

    fn meta(v: &Value) -> Meta {
        let kind = kind_from_str(v.get("k").and_then(Value::as_str).unwrap_or(""));
        Meta {
            kind,
            size: (kind == Kind::File).then(|| v.get("size").and_then(Value::as_u64)).flatten(),
            mtime: v.get("mtime").and_then(Value::as_u64).map(|t| t as u32),
        }
    }

    impl PyWorker {
        pub async fn start(host: &str, port: u16, user: &str, password: Zeroizing<String>, timeout: Duration) -> Result<Self, String> {
            let mut child = Command::new(interpreter())
                .arg("-I")
                .arg("-c")
                .arg(PYTHON_SMB_WORKER)
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .map_err(|e| format!("No se pudo iniciar Python 3 para SMB: {e}"))?;
            let mut stdin = child.stdin.take().ok_or("Sin entrada estándar.")?;
            let mut stdout = BufReader::new(child.stdout.take().ok_or("Sin salida estándar.")?);
            let hello = Zeroizing::new(
                json!({"host": host, "port": port, "user": user, "password": password.as_str(), "timeoutMs": timeout.as_millis() as u64}).to_string() + "\n",
            );
            let handshake = async {
                stdin.write_all(hello.as_bytes()).await?;
                stdin.flush().await?;
                let mut line = String::new();
                stdout.read_line(&mut line).await?;
                Ok::<String, io::Error>(line)
            };
            let line = tokio::time::timeout(timeout * 2 + Duration::from_secs(20), handshake)
                .await
                .map_err(|_| "La conexión SMB superó el tiempo de espera.".to_string())?
                .map_err(|e| format!("El cliente SMB local terminó: {e}"))?;
            let v: Value = serde_json::from_str(line.trim()).map_err(|_| "El cliente SMB local no respondió correctamente.".to_string())?;
            if v.get("ok").and_then(Value::as_bool) != Some(true) {
                let kind = v.get("kind").and_then(Value::as_str).unwrap_or_default();
                let msg = v.get("msg").and_then(Value::as_str).unwrap_or_default();
                return Err(if kind == "ImportError" {
                    format!("Para los archivos de Windows desde Linux se necesita smbprotocol (~/lab-linux/bin/pip install smbprotocol). Detalle: {msg}")
                } else {
                    format!("No se pudo abrir la sesión SMB: {msg}")
                });
            }
            Ok(Self { proc: Arc::new(Mutex::new(Proc { child, stdin, stdout, next_id: 1, broken: false })), timeout })
        }

        pub async fn stat(&self, unc: &str) -> Result<Meta, FsError> {
            let v = call(&self.proc, json!({"op": "stat", "p": unc}), self.timeout).await?;
            Ok(meta(v.get("m").unwrap_or(&Value::Null)))
        }

        pub async fn list(&self, unc: &str) -> Result<Vec<DirEntry>, FsError> {
            let v = call(&self.proc, json!({"op": "list", "p": unc}), self.timeout).await?;
            Ok(v.get("l")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(|e| Some(DirEntry { name: e.get("n")?.as_str()?.to_string(), meta: meta(e.get("m")?) }))
                        .collect()
                })
                .unwrap_or_default())
        }

        pub async fn simple(&self, op: &str, unc: &str, to: Option<&str>) -> Result<(), FsError> {
            call(&self.proc, json!({"op": op, "p": unc, "to": to}), self.timeout).await.map(|_| ())
        }

        async fn open(&self, unc: &str, write: bool) -> Result<u64, FsError> {
            let v = call(&self.proc, json!({"op": "open", "p": unc, "w": write}), self.timeout).await?;
            v.get("h").and_then(Value::as_u64).ok_or_else(|| FsError::Other("Sin identificador de archivo.".into()))
        }

        pub async fn open_read(&self, unc: &str) -> Result<Reader, FsError> {
            let h = self.open(unc, false).await?;
            let (tx, rx) = mpsc::channel::<io::Result<Vec<u8>>>(4);
            let proc = self.proc.clone();
            let timeout = self.timeout;
            tokio::spawn(async move {
                loop {
                    match call(&proc, json!({"op": "read", "h": h, "n": PY_CHUNK}), timeout).await {
                        Ok(v) => {
                            let data = v.get("d").and_then(Value::as_str).and_then(|d| B64.decode(d).ok()).unwrap_or_default();
                            let eof = data.is_empty();
                            if eof || tx.send(Ok(data)).await.is_err() {
                                break;
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(io::Error::other(e.to_string()))).await;
                            break;
                        }
                    }
                }
                let _ = call(&proc, json!({"op": "close", "h": h}), timeout).await;
            });
            Ok(Box::new(ChannelReader { rx, buf: Vec::new(), pos: 0 }))
        }

        pub async fn open_write(&self, unc: &str) -> Result<Writer, FsError> {
            let h = self.open(unc, true).await?;
            let (tx, mut rx) = mpsc::channel::<Vec<u8>>(4);
            let (done_tx, done_rx) = oneshot::channel::<io::Result<()>>();
            let proc = self.proc.clone();
            let timeout = self.timeout;
            tokio::spawn(async move {
                let mut result = Ok(());
                while let Some(chunk) = rx.recv().await {
                    for part in chunk.chunks(PY_CHUNK) {
                        if let Err(e) = call(&proc, json!({"op": "write", "h": h, "d": B64.encode(part)}), timeout).await {
                            result = Err(io::Error::other(e.to_string()));
                            break;
                        }
                    }
                    if result.is_err() {
                        break;
                    }
                }
                drop(rx);
                if let Err(e) = call(&proc, json!({"op": "close", "h": h}), timeout).await {
                    if result.is_ok() {
                        result = Err(io::Error::other(e.to_string()));
                    }
                }
                let _ = done_tx.send(result);
            });
            Ok(Box::new(ChannelWriter::new(tx, done_rx)))
        }

        pub async fn close(&self) {
            let mut p = self.proc.lock().await;
            let _ = p.stdin.shutdown().await;
            if tokio::time::timeout(Duration::from_secs(3), p.child.wait()).await.is_err() {
                let _ = p.child.start_kill();
            }
            p.broken = true;
        }
    }
}

/// Lector alimentado por bloques (el trabajador Python los envía por un canal).
#[cfg_attr(windows, allow(dead_code))]
struct ChannelReader {
    rx: mpsc::Receiver<io::Result<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
}

impl AsyncRead for ChannelReader {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut ReadBuf<'_>) -> Poll<io::Result<()>> {
        loop {
            if self.pos < self.buf.len() {
                let n = (self.buf.len() - self.pos).min(out.remaining());
                let start = self.pos;
                out.put_slice(&self.buf[start..start + n]);
                self.pos += n;
                return Poll::Ready(Ok(()));
            }
            match self.rx.poll_recv(cx) {
                Poll::Ready(Some(Ok(data))) => {
                    self.buf = data;
                    self.pos = 0;
                    if self.buf.is_empty() {
                        return Poll::Ready(Ok(()));
                    }
                }
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(e)),
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

/// Escritor que entrega bloques a una tarea; `shutdown` espera a que el archivo quede cerrado.
#[cfg_attr(windows, allow(dead_code))]
struct ChannelWriter {
    tx: Option<tokio_util::sync::PollSender<Vec<u8>>>,
    done: oneshot::Receiver<io::Result<()>>,
    finished: Option<io::Result<()>>,
}

#[cfg_attr(windows, allow(dead_code))]
impl ChannelWriter {
    fn new(tx: mpsc::Sender<Vec<u8>>, done: oneshot::Receiver<io::Result<()>>) -> Self {
        Self { tx: Some(tokio_util::sync::PollSender::new(tx)), done, finished: None }
    }

    /// Resultado final de la tarea (error real si terminó antes de tiempo).
    fn poll_done(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Some(r) = &self.finished {
            return Poll::Ready(match r {
                Ok(()) => Ok(()),
                Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
            });
        }
        match Pin::new(&mut self.done).poll(cx) {
            Poll::Ready(r) => {
                let r = r.unwrap_or_else(|_| Err(io::Error::other("La escritura SMB terminó inesperadamente.")));
                let copy = match &r {
                    Ok(()) => Ok(()),
                    Err(e) => Err(io::Error::new(e.kind(), e.to_string())),
                };
                self.finished = Some(r);
                Poll::Ready(copy)
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

use std::future::Future;

impl AsyncWrite for ChannelWriter {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, data: &[u8]) -> Poll<io::Result<usize>> {
        let Some(tx) = self.tx.as_mut() else {
            return Poll::Ready(Err(io::Error::new(io::ErrorKind::BrokenPipe, "escritura cerrada")));
        };
        match tx.poll_reserve(cx) {
            Poll::Ready(Ok(())) => {
                let len = data.len();
                match tx.send_item(data.to_vec()) {
                    Ok(()) => Poll::Ready(Ok(len)),
                    Err(_) => self.poll_done(cx).map(|r| r.and(Err(io::Error::other("La escritura SMB se interrumpió.")))),
                }
            }
            // La tarea terminó (error remoto): se informa su causa real.
            Poll::Ready(Err(_)) => self.poll_done(cx).map(|r| r.and(Err(io::Error::other("La escritura SMB se interrumpió.")))),
            Poll::Pending => Poll::Pending,
        }
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        // Cerrar el canal: la tarea escribe lo pendiente, cierra el archivo y confirma.
        self.tx = None;
        self.poll_done(cx)
    }
}

#[cfg(test)]
impl SmbSession {
    /// Sesión real por el trabajador Python contra un servidor SMB en un puerto distinto de 445.
    #[cfg(not(windows))]
    pub async fn connect_on_port(host: &str, port: u16, user: &str, password: Zeroizing<String>, maps: Vec<ShareMap>) -> Result<Self, String> {
        let backend = Backend::Python(python::PyWorker::start(host, port, user, password, Duration::from_secs(10)).await?);
        Ok(Self { host: host.to_string(), maps, backend, test_root: None })
    }

    /// Sesión de prueba sobre una carpeta local (cada recurso es una subcarpeta de `root`).
    #[cfg(windows)]
    pub fn for_test(root: std::path::PathBuf, maps: Vec<ShareMap>) -> Self {
        Self {
            host: "10.0.0.5".into(),
            maps,
            backend: Backend::Native(native::Native::new("10.0.0.5", "EQUIPO\\prueba", Zeroizing::new(String::new()))),
            test_root: Some(root),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn maps() -> Vec<ShareMap> {
        vec![ShareMap::new("Laboratorio", "C:\\Laboratorio"), ShareMap::new("EvaluacionSemestral", "D:\\Eval")]
    }

    #[test]
    fn maps_drive_and_network_paths() {
        let m = maps();
        let l = locate("192.168.10.223", &m, "C:/Laboratorio/JChen/Archivos").unwrap();
        assert_eq!((l.share.as_str(), l.rest.clone()), ("Laboratorio", vec!["JChen".to_string(), "Archivos".to_string()]));
        assert_eq!(l.internal, "C:/Laboratorio/JChen/Archivos");
        // Formato devuelto por OpenSSH (`/C:/...`) y mayúsculas distintas.
        assert_eq!(locate("192.168.10.223", &m, "/c:/laboratorio/JChen").unwrap().share, "Laboratorio");
        // Ruta de red con carpeta local conocida → formato de unidad (sirve para las órdenes PSRP).
        let r = locate("192.168.10.223", &m, "\\\\192.168.10.223\\EvaluacionSemestral\\turno1").unwrap();
        assert_eq!(r.internal, "D:/Eval/turno1");
        // Recurso sin carpeta local conocida: se conserva como ruta de red.
        let u = locate("192.168.10.223", &m, "//192.168.10.223/Otro/x").unwrap();
        assert_eq!(u.internal, "//192.168.10.223/Otro/x");
        // Rechazos: otro equipo, «..», fuera de los recursos.
        assert!(locate("192.168.10.223", &m, "//10.0.0.9/Laboratorio/x").is_err());
        assert!(locate("192.168.10.223", &m, "C:/Laboratorio/JChen/../../Windows").is_err());
        assert!(locate("192.168.10.223", &m, "C:/Windows/System32").is_err());
        assert!(locate("192.168.10.223", &m, "C:/LaboratorioX/a").is_err(), "prefijo parcial no cuenta");
    }

    #[test]
    fn parses_share_table() {
        let out = "SHARE|Laboratorio|C:\\Laboratorio\nSHARE|ADMIN$|C:\\Windows\nSHARE|Raro|\\\\otro\\x\nSIN_CONSULTA|Acceso denegado";
        assert_eq!(parse_shares(out), vec![ShareMap::new("Laboratorio", "C:\\Laboratorio")]);
    }

    /// Operaciones reales sobre carpetas locales con el mismo cliente que usa las rutas UNC:
    /// crear, escribir, leer, renombrar, listar, espacio libre y rechazo de uniones (junction).
    #[cfg(windows)]
    #[tokio::test]
    async fn native_operations_and_junction_rejection() {
        use crate::remote_fs::RemoteFs;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let root = std::env::temp_dir().join(format!("noctis-smb-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("Laboratorio").join("JChen")).unwrap();
        std::fs::create_dir_all(root.join("fuera")).unwrap();
        let session = Arc::new(SmbSession::for_test(root.clone(), vec![ShareMap::new("Laboratorio", "C:\\Laboratorio")]));
        let fs = RemoteFs::Smb(SmbFs::new(session));

        assert_eq!(fs.canonicalize("/C:/Laboratorio/JChen").await.unwrap(), "C:/Laboratorio/JChen");
        fs.create_dir("C:/Laboratorio/JChen/Archivos").await.unwrap();
        let mut w = fs.open_write("C:/Laboratorio/JChen/Archivos/.a.parcial").await.unwrap();
        w.write_all("contenido ñ".as_bytes()).await.unwrap();
        w.shutdown().await.unwrap();
        drop(w);
        fs.rename("C:/Laboratorio/JChen/Archivos/.a.parcial", "C:/Laboratorio/JChen/Archivos/a.txt").await.unwrap();
        let mut r = fs.open_read("C:/Laboratorio/JChen/Archivos/a.txt").await.unwrap();
        let mut s = String::new();
        r.read_to_string(&mut s).await.unwrap();
        assert_eq!(s, "contenido ñ");
        let list = fs.read_dir("C:/Laboratorio/JChen/Archivos").await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].meta.size, Some("contenido ñ".len() as u64));
        assert!(fs.free_space("C:/Laboratorio/JChen").await.unwrap_or(1) > 0);
        assert!(matches!(fs.metadata("C:/Laboratorio/JChen/nada").await, Err(FsError::NotFound)));
        fs.write("C:/Laboratorio/JChen/m.csv", b"x,y").await.unwrap();
        assert_eq!(fs.read("C:/Laboratorio/JChen/m.csv").await.unwrap(), b"x,y");

        // Unión que apunta fuera del espacio: se detecta y no se sigue.
        let link = root.join("Laboratorio").join("JChen").join("salida");
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(&link)
            .arg(root.join("fuera"))
            .output()
            .unwrap();
        assert!(status.status.success(), "mklink /J");
        assert_eq!(fs.symlink_metadata("C:/Laboratorio/JChen/salida").await.unwrap().kind, Kind::Symlink);
        assert!(fs.canonicalize("C:/Laboratorio/JChen/salida").await.is_err());
        // Quitar la unión no borra su destino.
        fs.remove_dir("C:/Laboratorio/JChen/salida").await.unwrap();
        assert!(root.join("fuera").exists());

        fs.remove_file("C:/Laboratorio/JChen/Archivos/a.txt").await.unwrap();
        fs.remove_dir("C:/Laboratorio/JChen/Archivos").await.unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Trabajador Python (cliente Linux) contra un servidor Samba real.
    /// Requiere `NOCTIS_TEST_SMB=puerto:usuario:recurso:carpeta_local_del_recurso` y la clave en
    /// `NOCTIS_TEST_SMB_PASS` (solo para esta prueba). Ejecutar con `cargo test -- --ignored`.
    #[cfg(not(windows))]
    #[tokio::test]
    #[ignore = "requiere un servidor Samba de prueba (NOCTIS_TEST_SMB)"]
    async fn python_worker_against_samba() {
        use crate::remote_fs::RemoteFs;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let cfg = std::env::var("NOCTIS_TEST_SMB").expect("NOCTIS_TEST_SMB");
        let parts: Vec<&str> = cfg.splitn(4, ':').collect();
        let (port, user, share, local) = (parts[0].parse::<u16>().unwrap(), parts[1], parts[2], std::path::Path::new(parts[3]));
        let pass = Zeroizing::new(std::env::var("NOCTIS_TEST_SMB_PASS").expect("NOCTIS_TEST_SMB_PASS"));
        let maps = vec![ShareMap::new(share, "C:\\Laboratorio")];

        // Credenciales erróneas: se rechazan al abrir la sesión, sin quedar a medias.
        let bad = SmbSession::connect_on_port("127.0.0.1", port, user, Zeroizing::new("incorrecta".into()), maps.clone()).await;
        assert!(bad.is_err(), "una clave errónea no debe abrir sesión");

        let session = Arc::new(SmbSession::connect_on_port("127.0.0.1", port, user, pass, maps).await.expect("sesión SMB"));
        let fs = RemoteFs::Smb(SmbFs::new(session.clone()));
        let base = format!("C:/Laboratorio/prueba-{}", uuid::Uuid::new_v4().simple());
        fs.create_dir(&base).await.unwrap();
        assert_eq!(fs.canonicalize(&base).await.unwrap(), base);
        fs.create_dir(format!("{base}/Archivos")).await.unwrap();

        // Archivo grande (varios bloques) con escritura parcial + renombrado, como hace la subida.
        let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 251) as u8).collect();
        let mut w = fs.open_write(format!("{base}/Archivos/.g.parcial")).await.unwrap();
        w.write_all(&data).await.unwrap();
        w.shutdown().await.unwrap();
        drop(w);
        fs.rename(format!("{base}/Archivos/.g.parcial"), format!("{base}/Archivos/grande.bin")).await.unwrap();
        let mut r = fs.open_read(format!("{base}/Archivos/grande.bin")).await.unwrap();
        let mut back = Vec::new();
        r.read_to_end(&mut back).await.unwrap();
        assert!(back == data, "el contenido leído por SMB debe ser idéntico");

        // Archivo vacío y texto UTF-8.
        fs.write(format!("{base}/vacio.txt"), b"").await.unwrap();
        assert_eq!(fs.metadata(format!("{base}/vacio.txt")).await.unwrap().size, Some(0));
        fs.write(format!("{base}/m.csv"), "Martínez,ñ".as_bytes()).await.unwrap();
        assert_eq!(fs.read(format!("{base}/m.csv")).await.unwrap(), "Martínez,ñ".as_bytes());

        let mut names: Vec<String> = fs.read_dir(&base).await.unwrap().into_iter().map(|e| e.name).collect();
        names.sort();
        assert_eq!(names, vec!["Archivos", "m.csv", "vacio.txt"]);
        assert!(matches!(fs.metadata(format!("{base}/nada")).await, Err(FsError::NotFound)));
        assert!(fs.metadata(format!("{base}/Archivos")).await.unwrap().is_dir());

        // Enlace del lado del servidor que apunta fuera del recurso: no debe poder recorrerse.
        let fuera = std::env::temp_dir().join(format!("noctis-fuera-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&fuera).unwrap();
        std::fs::write(fuera.join("secreto.txt"), "no").unwrap();
        let rel = base.trim_start_matches("C:/Laboratorio/");
        std::os::unix::fs::symlink(&fuera, local.join(rel).join("salida")).unwrap();
        let escaped = match fs.canonicalize(format!("{base}/salida")).await {
            Err(_) => false,
            Ok(_) => fs.read_dir(format!("{base}/salida")).await.map(|l| l.iter().any(|e| e.name == "secreto.txt")).unwrap_or(false),
        };
        assert!(!escaped, "un enlace hacia fuera del recurso no debe dar acceso a su contenido");
        std::fs::remove_file(local.join(rel).join("salida")).unwrap();
        assert!(fuera.join("secreto.txt").exists());
        let _ = std::fs::remove_dir_all(&fuera);

        // Limpieza por SMB.
        fs.remove_file(format!("{base}/Archivos/grande.bin")).await.unwrap();
        fs.remove_dir(format!("{base}/Archivos")).await.unwrap();
        fs.remove_file(format!("{base}/vacio.txt")).await.unwrap();
        fs.remove_file(format!("{base}/m.csv")).await.unwrap();
        fs.remove_dir(&base).await.unwrap();
        session.close().await;
    }
}
