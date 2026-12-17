//! Acciones 20 a 26 y 31: explorar, crear carpetas, transferir con medición e integridad,
//! copiar, respaldar y restaurar en el espacio del estudiante, y recuperar desde la ruta revelada.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use russh_sftp::client::SftpSession;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};
use tokio_util::sync::CancellationToken;

use crate::adapters::{self, PlatformAdapter, RemoteCommand};
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::files::{self, FileCheck, FileComparison, ManifestEntry};
use crate::models::{elapsed_ms, OperationResult};
use crate::paths::{self, RemoteRoot};
use crate::remote_fs::{FsError, Kind, RemoteFs};
use crate::session::{Connection, SessionState, StudentIdentity, Transport};
use crate::smb::{self, ShareMap, SmbFs, SmbSession};
use crate::ssh::ExecError;
use crate::store::{AppStore, Device, Platform};
use crate::transfer::{self, CopyError, Meter, TransferProgress, TransferState, PROGRESS_EVENT};

// ---------------------------------------------------------------- Infraestructura común

/// Error de archivos (SFTP o SMB) explicado en lenguaje del usuario.
pub(crate) fn sftp_err(err: FsError, what: &str) -> String {
    match &err {
        FsError::NotFound => format!("{what}: no existe en el equipo."),
        FsError::PermissionDenied => format!("{what}: la cuenta no tiene permiso."),
        FsError::Timeout => format!("{what}: el equipo no respondió a tiempo."),
        FsError::Other(m) => format!("{what}: {m}"),
    }
}

pub(crate) fn is_not_found(err: &FsError) -> bool {
    matches!(err, FsError::NotFound)
}

/// Sistema de archivos del equipo: SFTP por SSH, o SMB para Windows administrado por WinRM.
pub(crate) async fn open_fs(store: &AppStore, device: &Device, conn: &Connection, timeout: Duration) -> Result<RemoteFs, String> {
    match &conn.transport {
        Transport::Ssh(_) => Ok(RemoteFs::Sftp(open_sftp(conn, timeout).await?)),
        Transport::Psrp(_) => {
            let session = conn.smb.get_or_try_init(|| smb_session(store, device, conn, timeout)).await?;
            Ok(RemoteFs::Smb(SmbFs::new(session.clone())))
        }
    }
}

/// Abre la sesión SMB de la conexión con la tabla de recursos compartidos del equipo. Si la cuenta
/// no puede consultarla, se usa la carpeta base configurada y el recurso del mismo nombre
/// (`C:\Laboratorio` ↔ `\\IP\Laboratorio`).
async fn smb_session(store: &AppStore, device: &Device, conn: &Connection, timeout: Duration) -> Result<Arc<SmbSession>, String> {
    let base = store.preferences().ruta_base_windows;
    let mut maps = match conn.exec(smb::SHARES_QUERY, None, timeout.max(Duration::from_secs(30))).await {
        Ok(out) => smb::parse_shares(&out.stdout),
        Err(_) => Vec::new(),
    };
    let base_norm = base.replace('\\', "/").trim_end_matches('/').to_lowercase();
    if !maps.iter().any(|m| m.local.to_lowercase() == base_norm) {
        let name = base.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or("Laboratorio").to_string();
        maps.push(ShareMap::new(&name, &base));
    }
    let session = SmbSession::connect(&device.direccion, &conn.user, zeroize::Zeroizing::new(conn.password.as_str().to_string()), timeout, maps).await?;
    Ok(Arc::new(session))
}

pub(crate) async fn open_sftp(conn: &Connection, timeout: Duration) -> Result<SftpSession, String> {
    let channel = conn.ssh_handle()?.channel_open_session().await.map_err(|e| format!("No se pudo abrir un canal SSH: {e}"))?;
    channel
        .request_subsystem(true, "sftp")
        .await
        .map_err(|e| format!("El equipo no ofrece SFTP: {e}"))?;
    let sftp = SftpSession::new(channel.into_stream())
        .await
        .map_err(|e| format!("No se pudo iniciar SFTP (¿está habilitado el subsistema sftp en el servidor?): {e}"))?;
    sftp.set_timeout(timeout.as_secs().max(5));
    Ok(sftp)
}

pub(crate) async fn run_remote(conn: &Connection, cmd: &RemoteCommand, timeout: Duration, cancel: &CancellationToken) -> Result<(Option<u32>, String, String), String> {
    match conn.exec_cancellable(&cmd.command, cmd.stdin.as_deref(), timeout, cancel).await {
        Ok(o) => Ok((o.exit_code, o.stdout, o.stderr)),
        Err(ExecError::Timeout) => Err("El equipo no respondió dentro del tiempo de espera.".into()),
        Err(e) => Err(e.to_string()),
    }
}

/// Espacio del estudiante en un equipo, con la raíz resuelta en el propio equipo.
pub(crate) struct Space {
    pub(crate) device: Device,
    pub(crate) conn: Arc<Connection>,
    pub(crate) student: StudentIdentity,
    pub(crate) fs: RemoteFs,
    pub(crate) root: RemoteRoot,
    pub(crate) root_real: String,
    pub(crate) timeout: Duration,
}

impl Space {
    pub(crate) fn platform(&self) -> Platform {
        self.device.sistema
    }

    pub(crate) fn adapter(&self) -> &'static dyn PlatformAdapter {
        adapters::for_platform(self.device.sistema)
    }

    pub(crate) fn native(&self, sftp_path: &str) -> String {
        paths::native(self.platform(), sftp_path)
    }

    /// Resuelve una ruta existente y exige que siga dentro del espacio (bloquea `..` y enlaces hacia afuera).
    pub(crate) async fn resolve(&self, segments: &[String]) -> Result<String, String> {
        let candidate = self.root.join(segments);
        let real = self
            .fs
            .canonicalize(candidate.clone())
            .await
            .map_err(|e| sftp_err(e, &format!("«{}»", self.native(&candidate))))?
            .to_string();
        if !paths::is_inside(self.platform(), &self.root_real, &real) {
            return Err(format!("«{}» queda fuera del espacio asignado ({}).", self.native(&candidate), self.native(&self.root_real)));
        }
        Ok(real)
    }

    /// Ruta relativa a la raíz para mostrar (p. ej. `Archivos/fotos`).
    pub(crate) fn relative(&self, real: &str) -> String {
        let root = paths::native(self.platform(), &self.root_real).replace('\\', "/");
        let path = paths::native(self.platform(), real).replace('\\', "/");
        path.get(root.len()..).unwrap_or("").trim_start_matches('/').to_string()
    }
}

pub(crate) async fn open_space(store: &AppStore, session: &SessionState, device_id: &str) -> Result<Space, String> {
    let student = session.require_student()?;
    let device = store.device(device_id)?;
    let conn = session.live_connection(device_id)?;
    let prefs = store.preferences();
    let timeout = Duration::from_millis(prefs.timeout_operacion_ms);
    let fs = open_fs(store, &device, &conn, timeout).await?;
    let root = RemoteRoot::new(device.sistema, prefs.base_path(device.sistema), &student.id);
    let root_real = match fs.canonicalize(root.sftp.clone()).await {
        Ok(p) => p.to_string(),
        Err(e) if is_not_found(&e) => {
            return Err(format!(
                "Tu espacio de trabajo aún no existe en {} ({}). Prepáralo en Equipos y conexiones.",
                device.nombre,
                paths::native(device.sistema, &root.sftp)
            ))
        }
        Err(e) => return Err(sftp_err(e, "Espacio de trabajo")),
    };
    Ok(Space { device, conn, student, fs, root, root_real, timeout })
}

fn fail<T>(destino: &str, msg: impl Into<String>, start: Instant) -> Result<OperationResult<T>, String> {
    Ok(OperationResult::failed(destino.to_string(), msg, elapsed_ms(start)))
}

pub(crate) fn mtime_rfc3339(mtime: Option<u32>) -> Option<String> {
    let secs = i64::from(mtime?);
    chrono::DateTime::from_timestamp(secs, 0).map(|d| d.with_timezone(&chrono::Local).to_rfc3339_opts(chrono::SecondsFormat::Secs, false))
}

// ---------------------------------------------------------------- 20 Explorar

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderEntry {
    pub nombre: String,
    /// carpeta, archivo, enlace u otro. Los enlaces no se recorren.
    pub tipo: String,
    pub bytes: Option<u64>,
    pub modificado: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderListing {
    /// Ruta relativa a la raíz del estudiante ("" = raíz) o ruta revelada.
    pub ruta: String,
    pub ruta_absoluta: String,
    pub entradas: Vec<FolderEntry>,
    pub total_bytes: u64,
}

pub(crate) fn kind_label(kind: Kind) -> &'static str {
    match kind {
        Kind::Dir => "carpeta",
        Kind::File => "archivo",
        Kind::Symlink => "enlace",
        Kind::Other => "otro",
    }
}

pub(crate) async fn read_folder(fs: &RemoteFs, real: &str) -> Result<Vec<FolderEntry>, String> {
    let dir = fs.read_dir(real).await.map_err(|e| sftp_err(e, "Carpeta"))?;
    let mut entries: Vec<FolderEntry> = dir
        .into_iter()
        .map(|entry| {
            let tipo = kind_label(entry.meta.kind);
            FolderEntry {
                nombre: entry.name,
                tipo: tipo.into(),
                bytes: (tipo == "archivo").then_some(entry.meta.size).flatten(),
                modificado: mtime_rfc3339(entry.meta.mtime),
            }
        })
        .collect();
    entries.sort_by_key(|e| (e.tipo != "carpeta", e.nombre.to_lowercase()));
    Ok(entries)
}

#[tauri::command]
pub async fn list_folder(device_id: String, ruta: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<FolderListing>, String> {
    let start = Instant::now();
    let segments = match paths::parse_relative(&ruta) {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let outcome = async {
        let real = space.resolve(&segments).await?;
        let meta = space.fs.metadata(real.clone()).await.map_err(|e| sftp_err(e, "Carpeta"))?;
        if !meta.is_dir() {
            return Err("La ruta indicada no es una carpeta.".to_string());
        }
        let entradas = read_folder(&space.fs, &real).await?;
        Ok(FolderListing {
            ruta: space.relative(&real),
            ruta_absoluta: space.native(&real),
            total_bytes: entradas.iter().filter_map(|e| e.bytes).sum(),
            entradas,
        })
    }
    .await;
    let _ = space.fs.close().await;

    let mut rec = EvidenceRecord::new(&session, "20 Explorar carpeta del estudiante", &space.device.nombre, Some(&space.device.id));
    match &outcome {
        Ok(l) => {
            rec.destino = Some(l.ruta_absoluta.clone());
            rec.resultado = "completado".into();
            rec.verificado = true;
            rec.evidencia = Some(format!("entradas={}; bytes={}", l.entradas.len(), l.total_bytes));
        }
        Err(e) => {
            rec.parametros = format!("ruta={ruta}");
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(l) => OperationResult::completed(space.device.nombre, l, elapsed_ms(start)),
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}

// ---------------------------------------------------------------- 21 Crear subcarpeta

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CreateFolderReport {
    pub ruta_absoluta: String,
    /// Ya existía: no se modificó nada.
    pub existia: bool,
    pub verificado: bool,
}

#[tauri::command]
pub async fn create_folder(device_id: String, ruta: String, nombre: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<CreateFolderReport>, String> {
    let start = Instant::now();
    let (segments, name) = match (paths::parse_relative(&ruta), paths::validate_segment(nombre.trim())) {
        (Ok(s), Ok(n)) => (s, n),
        (Err(e), _) | (_, Err(e)) => return fail("archivos", e, start),
    };
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let outcome = async {
        let parent = space.resolve(&segments).await?;
        let target = format!("{}/{}", parent.trim_end_matches('/'), name);
        let existia = match space.fs.symlink_metadata(target.clone()).await {
            Ok(m) if m.is_dir() => true,
            Ok(_) => return Err(format!("Ya existe un archivo o enlace llamado «{name}»; no se modificó.")),
            Err(e) if is_not_found(&e) => false,
            Err(e) => return Err(sftp_err(e, "Subcarpeta")),
        };
        if !existia {
            space.fs.create_dir(target.clone()).await.map_err(|e| sftp_err(e, "No se pudo crear la carpeta"))?;
        }
        // Confirmación independiente: la carpeta existe y quedó dentro del espacio.
        let real = space.resolve(&[segments.clone(), vec![name.clone()]].concat()).await?;
        let verificado = space.fs.metadata(real.clone()).await.map(|m| m.is_dir()).unwrap_or(false);
        Ok(CreateFolderReport { ruta_absoluta: space.native(&real), existia, verificado })
    }
    .await;
    let _ = space.fs.close().await;

    let mut rec = EvidenceRecord::new(&session, "21 Crear subcarpeta", &space.device.nombre, Some(&space.device.id));
    rec.parametros = format!("ruta={ruta}; nombre={name}");
    match &outcome {
        Ok(r) => {
            rec.destino = Some(r.ruta_absoluta.clone());
            rec.resultado = if r.existia { "ya_existia".into() } else { "completado".into() };
            rec.verificado = r.verificado;
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(r) => OperationResult::completed(space.device.nombre, r, elapsed_ms(start)),
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}

// ---------------------------------------------------------------- 22, 23 y 31 Transferencias

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Integrity {
    /// SHA-256 de origen y destino calculados y comparados: coinciden.
    Verificada,
    NoCoincide,
    /// No se llegó a comparar (cancelación, error o conflicto).
    NoVerificada,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferReport {
    pub id: String,
    pub archivo: String,
    pub equipo: String,
    pub origen: String,
    pub destino: String,
    pub total_bytes: u64,
    pub bytes: u64,
    pub estado: TransferState,
    /// El destino ya existe: se necesita confirmar antes de sobrescribir.
    pub conflicto: bool,
    pub sha256_origen: Option<String>,
    pub sha256_destino: Option<String>,
    pub integridad: Integrity,
    pub tiempo_conexion_ms: u64,
    pub tiempo_transferencia_ms: u64,
    pub tiempo_verificacion_ms: u64,
    pub velocidad_promedio_bps: Option<f64>,
    pub instrucciones: Vec<String>,
}

impl TransferReport {
    fn new(meter: &Meter) -> Self {
        let p = &meter.progress;
        Self {
            id: p.id.clone(),
            archivo: p.archivo.clone(),
            equipo: p.equipo.clone(),
            origen: p.origen.clone(),
            destino: p.destino.clone(),
            total_bytes: p.total_bytes,
            bytes: 0,
            estado: TransferState::Conectando,
            conflicto: false,
            sha256_origen: None,
            sha256_destino: None,
            integridad: Integrity::NoVerificada,
            tiempo_conexion_ms: 0,
            tiempo_transferencia_ms: 0,
            tiempo_verificacion_ms: 0,
            velocidad_promedio_bps: None,
            instrucciones: Vec::new(),
        }
    }
}

fn emit(app: &AppHandle, meter: &Meter) {
    let _ = app.emit(PROGRESS_EVENT, &meter.progress);
}

fn finish(app: &AppHandle, meter: &mut Meter, report: &mut TransferReport, estado: TransferState) {
    meter.set_state(estado);
    report.estado = estado;
    report.bytes = meter.progress.bytes;
    report.velocidad_promedio_bps = meter.progress.velocidad_promedio_bps;
    emit(app, meter);
}

async fn remote_hash(conn: &Connection, adapter: &dyn PlatformAdapter, native: &str, timeout: Duration, cancel: &CancellationToken, report: &mut TransferReport) -> Result<String, String> {
    let cmd = adapter.hash_file(native);
    report.instrucciones.push(cmd.instruccion.clone());
    let (code, out, err) = run_remote(conn, &cmd, timeout, cancel).await?;
    match (code, files::parse_hash(&out)) {
        (Some(0), Some(h)) => Ok(h),
        _ => Err(format!("No se pudo calcular el SHA-256 en el equipo: {}", if err.is_empty() { out } else { err })),
    }
}

/// Carpeta local `<carpeta elegida>/<ID>/Recuperados` (se crea si falta).
async fn local_recovered_dir(store: &AppStore, student: &StudentIdentity) -> Result<PathBuf, String> {
    let base = store
        .preferences()
        .carpeta_local
        .ok_or("Elige la carpeta local de trabajo en Equipos y conexiones.")?;
    let dir = Path::new(&base).join(&student.id).join("Recuperados");
    tokio::fs::create_dir_all(&dir).await.map_err(|e| format!("No se pudo preparar {}: {e}", dir.display()))?;
    Ok(dir)
}

/// Descarga verificada (acciones 23 y 31): SHA-256 de origen en el equipo, transferencia a
/// `<nombre>.parcial`, SHA-256 del archivo escrito en disco y, solo si coinciden, renombrado final.
#[allow(clippy::too_many_arguments)]
async fn download_verified(
    on_progress: &(dyn Fn(&TransferProgress) + Sync),
    conn: &Connection,
    fs: &RemoteFs,
    platform: Platform,
    remote_real: &str,
    local_dir: &Path,
    sobrescribir: bool,
    cancel: &CancellationToken,
    meter: &mut Meter,
    report: &mut TransferReport,
    timeout: Duration,
) -> Result<(), String> {
    let adapter = adapters::for_platform(platform);
    let name = paths::validate_segment(remote_real.rsplit('/').next().unwrap_or_default())
        .map_err(|e| format!("El nombre del archivo no es válido para guardarlo localmente: {e}"))?;
    let final_path = local_dir.join(&name);
    let partial = local_dir.join(format!("{name}.parcial"));
    report.destino = final_path.display().to_string();
    meter.progress.destino = report.destino.clone();
    if tokio::fs::metadata(&final_path).await.is_ok() && !sobrescribir {
        report.conflicto = true;
        return Err(format!("«{name}» ya existe en {}. Confirma si quieres sobrescribirlo.", local_dir.display()));
    }

    let verify_start = Instant::now();
    let native = paths::native(platform, remote_real);
    // Ruta de red sin carpeta local conocida: la suma de origen se calcula leyendo el original por SMB
    // (PowerShell remoto no puede abrir rutas de red con las credenciales de la sesión).
    let origin = if native.starts_with("\\\\") {
        hash_via_fs(fs, remote_real, cancel).await?
    } else {
        remote_hash(conn, adapter, &native, timeout, cancel, report).await?
    };
    report.sha256_origen = Some(origin.clone());
    let mut verify_ms = elapsed_ms(verify_start);

    let mut remote = fs.open_read(remote_real).await.map_err(|e| sftp_err(e, "Archivo de origen"))?;
    let mut local = tokio::fs::File::create(&partial).await.map_err(|e| format!("No se pudo crear {}: {e}", partial.display()))?;
    let result = transfer::copy_measured(&mut remote, &mut local, meter, cancel, on_progress).await;
    drop(local);
    report.tiempo_transferencia_ms = meter.elapsed().as_millis() as u64;
    report.bytes = meter.progress.bytes;
    match result {
        Err(CopyError::Cancelled) => {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err("Transferencia cancelada: se eliminó el archivo parcial.".into());
        }
        Err(CopyError::Io(e)) => {
            let _ = tokio::fs::remove_file(&partial).await;
            let hint = if e.to_lowercase().contains("space") || e.contains("espacio") { " Falta espacio en el disco local." } else { "" };
            return Err(format!("La transferencia se interrumpió: {e}.{hint} Se eliminó el archivo parcial."));
        }
        Ok(_) => {}
    }

    // Verificación: se vuelve a leer lo que quedó en disco.
    meter.set_state(TransferState::Verificando);
    on_progress(&meter.progress);
    let v2 = Instant::now();
    let written = transfer::sha256_local(&partial).await?;
    verify_ms += elapsed_ms(v2);
    report.tiempo_verificacion_ms = verify_ms;
    report.sha256_destino = Some(written.clone());
    if written != origin || meter.progress.bytes != meter.progress.total_bytes {
        report.integridad = Integrity::NoCoincide;
        let _ = tokio::fs::remove_file(&partial).await;
        return Err("Las sumas SHA-256 de origen y destino no coinciden: el archivo se descartó.".into());
    }
    report.integridad = Integrity::Verificada;
    if sobrescribir {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&partial, &final_path).await.map_err(|e| format!("No se pudo renombrar el archivo verificado: {e}"))?;
    Ok(())
}

/// SHA-256 de un archivo remoto leyéndolo por el sistema de archivos (sin modificarlo).
async fn hash_via_fs(fs: &RemoteFs, path: &str, cancel: &CancellationToken) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncReadExt;
    let mut r = fs.open_read(path).await.map_err(|e| sftp_err(e, "Archivo de origen"))?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = tokio::select! {
            _ = cancel.cancelled() => return Err("Operación cancelada.".into()),
            r = r.read(&mut buf) => r.map_err(|e| format!("No se pudo leer el original para su SHA-256: {e}"))?,
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(transfer::hex(&hasher.finalize()))
}

fn record_transfer(session: &SessionState, accion: &str, device: &Device, report: &TransferReport, error: &Option<String>) -> EvidenceRecord {
    let mut rec = EvidenceRecord::new(session, accion, &device.nombre, Some(&device.id));
    rec.origen = Some(report.origen.clone());
    rec.destino = Some(report.destino.clone());
    rec.parametros = format!("archivo={}; bytes_total={}", report.archivo, report.total_bytes);
    rec.resultado = match report.estado {
        TransferState::Completado => "completado",
        TransferState::Cancelado => "cancelado",
        _ if report.conflicto => "requiere_confirmacion",
        _ => "fallido",
    }
    .into();
    rec.verificado = report.integridad == Integrity::Verificada;
    rec.error = error.clone();
    rec.evidencia = Some(format!(
        "bytes={}; t_conexion_ms={}; t_transferencia_ms={}; t_verificacion_ms={}; sha256_origen={}; sha256_destino={}",
        report.bytes,
        report.tiempo_conexion_ms,
        report.tiempo_transferencia_ms,
        report.tiempo_verificacion_ms,
        report.sha256_origen.as_deref().unwrap_or("-"),
        report.sha256_destino.as_deref().unwrap_or("-")
    ));
    rec
}

fn transfer_result(device: &str, report: TransferReport, error: Option<String>, start: Instant) -> OperationResult<TransferReport> {
    match error {
        None => OperationResult::completed(device.to_string(), report, elapsed_ms(start)),
        Some(e) => OperationResult::failed_with(device.to_string(), report, e, elapsed_ms(start)),
    }
}

/// Subida verificada (acción 22): archivo temporal oculto `.nombre.parcial`, SHA-256 calculado al leer
/// el origen, SHA-256 calculado por el equipo sobre lo recibido y, si coinciden, renombrado final.
#[allow(clippy::too_many_arguments)]
async fn upload_core(
    space: &Space,
    local: &Path,
    size: u64,
    name: &str,
    segments: &[String],
    sobrescribir: bool,
    cancel: &CancellationToken,
    meter: &mut Meter,
    report: &mut TransferReport,
    on_progress: &(dyn Fn(&TransferProgress) + Sync),
) -> Result<(), String> {
    let dir = space.resolve(segments).await?;
    let final_path = format!("{}/{}", dir.trim_end_matches('/'), name);
    let partial = format!("{}/.{}.parcial", dir.trim_end_matches('/'), name);
    report.destino = space.native(&final_path);
    meter.progress.destino = report.destino.clone();
    let exists = match space.fs.symlink_metadata(final_path.clone()).await {
        Ok(m) if m.is_dir() => return Err(format!("Ya existe una carpeta llamada «{name}» en el destino.")),
        Ok(_) => true,
        Err(e) if is_not_found(&e) => false,
        Err(e) => return Err(sftp_err(e, "Destino")),
    };
    if exists && !sobrescribir {
        report.conflicto = true;
        return Err(format!("«{name}» ya existe en {}. Confirma si quieres sobrescribirlo.", space.native(&dir)));
    }
    // Falta de espacio: se comprueba antes de transferir cuando el servidor lo informa.
    if let Some(free) = space.fs.free_space(&dir).await {
        if free > 0 && free < size {
            return Err(format!("No hay espacio suficiente en el equipo: libres {free} bytes, se necesitan {}.", size));
        }
    }

    let mut source = tokio::fs::File::open(local).await.map_err(|e| format!("No se pudo abrir el archivo local: {e}"))?;
    let mut remote = space
        .fs
        .open_write(&partial)
        .await
        .map_err(|e| sftp_err(e, "No se pudo crear el archivo en el equipo"))?;
    let result = transfer::copy_measured(&mut source, &mut remote, meter, cancel, on_progress).await;
    drop(remote);
    report.tiempo_transferencia_ms = meter.elapsed().as_millis() as u64;
    report.bytes = meter.progress.bytes;
    let origin = match result {
        Ok((_, sha)) => sha,
        Err(CopyError::Cancelled) => {
            let _ = space.fs.remove_file(partial.clone()).await;
            return Err("Transferencia cancelada: se eliminó el archivo parcial del equipo.".into());
        }
        Err(CopyError::Io(e)) => {
            let _ = space.fs.remove_file(partial.clone()).await;
            return Err(format!("La transferencia se interrumpió: {e}. Se eliminó el archivo parcial del equipo."));
        }
    };
    report.sha256_origen = Some(origin.clone());

    meter.set_state(TransferState::Verificando);
    on_progress(&meter.progress);
    let v = Instant::now();
    let dest_hash = remote_hash(&space.conn, space.adapter(), &space.native(&partial), space.timeout, cancel, report).await;
    report.tiempo_verificacion_ms = elapsed_ms(v);
    let dest_hash = match dest_hash {
        Ok(h) => h,
        Err(e) => {
            let _ = space.fs.remove_file(partial.clone()).await;
            return Err(e);
        }
    };
    report.sha256_destino = Some(dest_hash.clone());
    if dest_hash != origin {
        report.integridad = Integrity::NoCoincide;
        let _ = space.fs.remove_file(partial.clone()).await;
        return Err("Las sumas SHA-256 de origen y destino no coinciden: el archivo se descartó en el equipo.".into());
    }
    report.integridad = Integrity::Verificada;
    if exists {
        space.fs.remove_file(final_path.clone()).await.map_err(|e| sftp_err(e, "No se pudo reemplazar el archivo existente"))?;
    }
    space.fs.rename(partial.clone(), final_path.clone()).await.map_err(|e| sftp_err(e, "No se pudo renombrar el archivo verificado"))?;
    Ok(())

}

/// Acción 22: enviar un archivo del cliente a la carpeta del estudiante.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn upload_file(
    app: AppHandle,
    device_id: String,
    op_id: String,
    origen_local: String,
    ruta_destino: String,
    sobrescribir: bool,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<TransferReport>, String> {
    let start = Instant::now();
    let local = PathBuf::from(&origen_local);
    let meta = match tokio::fs::metadata(&local).await {
        Ok(m) if m.is_file() => m,
        Ok(_) => return fail("archivos", "El origen no es un archivo.", start),
        Err(e) => return fail("archivos", format!("No se puede leer {origen_local}: {e}"), start),
    };
    let file_name = local.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = match paths::validate_segment(&file_name) {
        Ok(n) => n,
        Err(e) => return fail("archivos", format!("Renombra el archivo antes de enviarlo: {e}"), start),
    };
    let segments = match paths::parse_relative(&ruta_destino) {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let device_name = store.device(&device_id).map(|d| d.nombre).unwrap_or_else(|_| "archivos".into());
    let mut meter = Meter::new(&op_id, &name, &device_name, &local.display().to_string(), "", meta.len());
    let mut report = TransferReport::new(&meter);
    emit(&app, &meter);

    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => {
            finish(&app, &mut meter, &mut report, TransferState::Error);
            return Ok(transfer_result(&device_name, report, Some(e), start));
        }
    };
    report.tiempo_conexion_ms = elapsed_ms(start);
    let guard = match session.begin_operation(&op_id, &space.conn) {
        Ok(g) => g,
        Err(e) => return fail(&device_name, e, start),
    };
    let cancel = guard.token.clone();

    let outcome = upload_core(&space, &local, meta.len(), &name, &segments, sobrescribir, &cancel, &mut meter, &mut report, &|p: &TransferProgress| {
        let _ = app.emit(PROGRESS_EVENT, p);
    })
    .await;
    let cancelled = cancel.is_cancelled();
    drop(guard);
    let _ = space.fs.close().await;

    let estado = match (&outcome, cancelled) {
        (_, true) => TransferState::Cancelado,
        (Ok(()), _) => TransferState::Completado,
        _ => TransferState::Error,
    };
    finish(&app, &mut meter, &mut report, estado);
    let error = outcome.err();
    let rec = record_transfer(&session, "22 Enviar archivo", &space.device, &report, &error);
    evidence::record(&store, &session, rec).await;
    Ok(transfer_result(&device_name, report, error, start))
}

/// Acción 23: descargar un archivo de la carpeta del estudiante a `<ID>/Recuperados`.
#[tauri::command]
pub async fn download_file(
    app: AppHandle,
    device_id: String,
    op_id: String,
    ruta_archivo: String,
    sobrescribir: bool,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<TransferReport>, String> {
    let start = Instant::now();
    let segments = match paths::parse_relative(&ruta_archivo) {
        Ok(s) if !s.is_empty() => s,
        Ok(_) => return fail("archivos", "Selecciona un archivo.", start),
        Err(e) => return fail("archivos", e, start),
    };
    let device_name = store.device(&device_id).map(|d| d.nombre).unwrap_or_else(|_| "archivos".into());
    let name = segments.last().cloned().unwrap_or_default();
    let mut meter = Meter::new(&op_id, &name, &device_name, "", "", 0);
    let mut report = TransferReport::new(&meter);
    emit(&app, &meter);
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => {
            finish(&app, &mut meter, &mut report, TransferState::Error);
            return Ok(transfer_result(&device_name, report, Some(e), start));
        }
    };
    report.tiempo_conexion_ms = elapsed_ms(start);
    let guard = match session.begin_operation(&op_id, &space.conn) {
        Ok(g) => g,
        Err(e) => return fail(&device_name, e, start),
    };
    let cancel = guard.token.clone();
    let outcome: Result<(), String> = async {
        let real = space.resolve(&segments).await?;
        let meta = space.fs.metadata(real.clone()).await.map_err(|e| sftp_err(e, "Archivo"))?;
        if !meta.is_regular() {
            return Err("Solo se pueden descargar archivos (no carpetas ni enlaces).".into());
        }
        meter.progress.total_bytes = meta.size.unwrap_or(0);
        meter.progress.origen = space.native(&real);
        report.total_bytes = meter.progress.total_bytes;
        report.origen = meter.progress.origen.clone();
        let local_dir = local_recovered_dir(&store, &space.student).await?;
        download_verified(&|p: &TransferProgress| {
            let _ = app.emit(PROGRESS_EVENT, p);
        }, &space.conn, &space.fs, space.platform(), &real, &local_dir, sobrescribir, &cancel, &mut meter, &mut report, space.timeout).await
    }
    .await;
    let cancelled = cancel.is_cancelled();
    drop(guard);
    let _ = space.fs.close().await;
    let estado = match (&outcome, cancelled) {
        (_, true) => TransferState::Cancelado,
        (Ok(()), _) => TransferState::Completado,
        _ => TransferState::Error,
    };
    finish(&app, &mut meter, &mut report, estado);
    let error = outcome.err();
    let rec = record_transfer(&session, "23 Descargar archivo", &space.device, &report, &error);
    evidence::record(&store, &session, rec).await;
    Ok(transfer_result(&device_name, report, error, start))
}

// ---------------------------------------------------------------- 31 Ruta revelada

/// Abre la sesión SFTP en el equipo autorizado para la ruta revelada (solo lectura).
async fn revealed_context(store: &AppStore, session: &SessionState, device_id: &str) -> Result<(Device, Arc<Connection>, StudentIdentity, RemoteFs, Duration), String> {
    let student = session.require_student()?;
    let device = store.device(device_id)?;
    if !device.recuperacion_autorizada {
        return Err(format!("{} no permite recuperar archivos desde otras carpetas. Actívalo al editar el equipo en el inventario.", device.nombre));
    }
    let conn = session.live_connection(device_id)?;
    let timeout = Duration::from_millis(store.preferences().timeout_operacion_ms);
    let fs = open_fs(store, &device, &conn, timeout).await?;
    Ok((device, conn, student, fs, timeout))
}

#[tauri::command]
pub async fn list_revealed(device_id: String, ruta: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<FolderListing>, String> {
    let start = Instant::now();
    let (device, _conn, _student, sftp, _t) = match revealed_context(&store, &session, &device_id).await {
        Ok(c) => c,
        Err(e) => return fail("ruta revelada", e, start),
    };
    let outcome = async {
        let path = paths::validate_revealed(device.sistema, &ruta)?;
        let shown = paths::native(device.sistema, &path);
        let real = sftp.canonicalize(path.clone()).await.map_err(|e| sftp_err(e, &format!("«{shown}»")))?.to_string();
        let meta = sftp.metadata(real.clone()).await.map_err(|e| sftp_err(e, &format!("«{shown}»")))?;
        if !meta.is_dir() {
            return Err(format!("«{shown}» no es una carpeta."));
        }
        let entradas = read_folder(&sftp, &real).await?;
        Ok(FolderListing { ruta: shown, ruta_absoluta: paths::native(device.sistema, &real), total_bytes: entradas.iter().filter_map(|e| e.bytes).sum(), entradas })
    }
    .await;
    let _ = sftp.close().await;
    let mut rec = EvidenceRecord::new(&session, "31 Listar ruta revelada", &device.nombre, Some(&device.id));
    rec.origen = Some(ruta.trim().to_string());
    rec.resultado = if outcome.is_ok() { "completado".into() } else { "fallido".into() };
    rec.verificado = outcome.is_ok();
    rec.error = outcome.as_ref().err().cloned();
    rec.evidencia = outcome.as_ref().ok().map(|l| format!("entradas={}", l.entradas.len()));
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(l) => OperationResult::completed(device.nombre, l, elapsed_ms(start)),
        Err(e) => OperationResult::failed(device.nombre, e, elapsed_ms(start)),
    })
}

/// Acción 31: descarga verificada desde la ruta revelada; el original solo se lee.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn recover_file(
    app: AppHandle,
    device_id: String,
    op_id: String,
    ruta: String,
    archivo: String,
    sobrescribir: bool,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<TransferReport>, String> {
    let start = Instant::now();
    let device_name = store.device(&device_id).map(|d| d.nombre).unwrap_or_else(|_| "ruta revelada".into());
    let mut meter = Meter::new(&op_id, archivo.trim(), &device_name, "", "", 0);
    let mut report = TransferReport::new(&meter);
    emit(&app, &meter);
    let (device, conn, student, sftp, timeout) = match revealed_context(&store, &session, &device_id).await {
        Ok(c) => c,
        Err(e) => {
            finish(&app, &mut meter, &mut report, TransferState::Error);
            return Ok(transfer_result(&device_name, report, Some(e), start));
        }
    };
    report.tiempo_conexion_ms = elapsed_ms(start);
    let guard = match session.begin_operation(&op_id, &conn) {
        Ok(g) => g,
        Err(e) => return fail(&device_name, e, start),
    };
    let cancel = guard.token.clone();
    let outcome: Result<(), String> = async {
        let folder = paths::validate_revealed(device.sistema, &ruta)?;
        let name = paths::validate_segment(archivo.trim())?;
        let folder_real = sftp.canonicalize(folder.clone()).await.map_err(|e| sftp_err(e, "Carpeta revelada"))?.to_string();
        let file_path = format!("{}/{}", folder_real.trim_end_matches('/'), name);
        let meta = sftp.metadata(file_path.clone()).await.map_err(|e| sftp_err(e, &format!("«{name}»")))?;
        if !meta.is_regular() {
            return Err(format!("«{name}» no es un archivo."));
        }
        meter.progress.total_bytes = meta.size.unwrap_or(0);
        meter.progress.origen = paths::native(device.sistema, &file_path);
        report.total_bytes = meter.progress.total_bytes;
        report.origen = meter.progress.origen.clone();
        let local_dir = local_recovered_dir(&store, &student).await?;
        download_verified(&|p: &TransferProgress| {
            let _ = app.emit(PROGRESS_EVENT, p);
        }, &conn, &sftp, device.sistema, &file_path, &local_dir, sobrescribir, &cancel, &mut meter, &mut report, timeout).await
    }
    .await;
    let cancelled = cancel.is_cancelled();
    drop(guard);
    let _ = sftp.close().await;
    let estado = match (&outcome, cancelled) {
        (_, true) => TransferState::Cancelado,
        (Ok(()), _) => TransferState::Completado,
        _ => TransferState::Error,
    };
    finish(&app, &mut meter, &mut report, estado);
    let error = outcome.err();
    let rec = record_transfer(&session, "31 Recuperar archivo desde ruta revelada", &device, &report, &error);
    evidence::record(&store, &session, rec).await;
    Ok(transfer_result(&device_name, report, error, start))
}

// ---------------------------------------------------------------- 24 Copiar

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyReport {
    pub origen: String,
    pub destino: String,
    /// Nombre ocupado: se propone uno libre y no se copia nada.
    pub conflicto: bool,
    pub sugerencia: Option<String>,
    pub sha256_origen: Option<String>,
    pub sha256_copia: Option<String>,
    pub original_conservado: bool,
    pub verificado: bool,
    pub instrucciones: Vec<String>,
}

#[tauri::command]
pub async fn copy_file(
    device_id: String,
    ruta_origen: String,
    ruta_destino: String,
    nombre: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<CopyReport>, String> {
    let start = Instant::now();
    let (src_segments, dst_segments, name) = match (paths::parse_relative(&ruta_origen), paths::parse_relative(&ruta_destino), paths::validate_segment(nombre.trim())) {
        (Ok(a), Ok(b), Ok(n)) if !a.is_empty() => (a, b, n),
        (Ok(_), Ok(_), Ok(_)) => return fail("archivos", "Selecciona el archivo que quieres copiar.", start),
        (Err(e), _, _) | (_, Err(e), _) | (_, _, Err(e)) => return fail("archivos", e, start),
    };
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let cancel = space.conn.cancel.child_token();
    let mut report = CopyReport {
        origen: String::new(),
        destino: String::new(),
        conflicto: false,
        sugerencia: None,
        sha256_origen: None,
        sha256_copia: None,
        original_conservado: false,
        verificado: false,
        instrucciones: Vec::new(),
    };
    let outcome: Result<(), String> = async {
        let src = space.resolve(&src_segments).await?;
        if !space.fs.metadata(src.clone()).await.map_err(|e| sftp_err(e, "Origen"))?.is_regular() {
            return Err("El origen debe ser un archivo.".into());
        }
        let dir = space.resolve(&dst_segments).await?;
        let dst = format!("{}/{}", dir.trim_end_matches('/'), name);
        report.origen = space.native(&src);
        report.destino = space.native(&dst);
        // Colisión: se busca un nombre libre y se pide confirmarlo; nunca se sobrescribe.
        if space.fs.try_exists(dst.clone()).await.unwrap_or(false) {
            report.conflicto = true;
            for n in 1..100 {
                let candidate = paths::copy_name(&name, n);
                if !space.fs.try_exists(format!("{}/{}", dir.trim_end_matches('/'), candidate)).await.unwrap_or(true) {
                    report.sugerencia = Some(candidate);
                    break;
                }
            }
            return Err(format!("Ya existe «{name}» en el destino. Usa otro nombre{}.", report.sugerencia.as_ref().map(|s| format!(" (sugerido: «{s}»)")).unwrap_or_default()));
        }
        let cmd = space.adapter().copy_file(&report.origen, &report.destino);
        report.instrucciones.push(cmd.instruccion.clone());
        let (code, out, err) = run_remote(&space.conn, &cmd, space.timeout, &cancel).await?;
        if code != Some(0) {
            return Err(format!("La copia falló (código {:?}): {}", code, if err.is_empty() { out } else { err }));
        }
        // Verificación: sumas de ambos archivos y existencia del original.
        let h1 = space.adapter().hash_file(&report.origen);
        let h2 = space.adapter().hash_file(&report.destino);
        report.instrucciones.extend([h1.instruccion.clone(), h2.instruccion.clone()]);
        let (a, b) = tokio::join!(run_remote(&space.conn, &h1, space.timeout, &cancel), run_remote(&space.conn, &h2, space.timeout, &cancel));
        report.sha256_origen = a.ok().and_then(|(_, o, _)| files::parse_hash(&o));
        report.sha256_copia = b.ok().and_then(|(_, o, _)| files::parse_hash(&o));
        report.original_conservado = space.fs.try_exists(src.clone()).await.unwrap_or(false);
        report.verificado = report.original_conservado && report.sha256_origen.is_some() && report.sha256_origen == report.sha256_copia;
        if !report.verificado {
            return Err("La copia no se pudo verificar: las sumas SHA-256 no coinciden o falta el original.".into());
        }
        Ok(())
    }
    .await;
    let _ = space.fs.close().await;
    let mut rec = EvidenceRecord::new(&session, "24 Copiar archivo", &space.device.nombre, Some(&space.device.id));
    rec.origen = Some(report.origen.clone());
    rec.destino = Some(report.destino.clone());
    rec.resultado = if outcome.is_ok() { "completado".into() } else if report.conflicto { "conflicto_nombre".into() } else { "fallido".into() };
    rec.verificado = report.verificado;
    rec.error = outcome.as_ref().err().cloned();
    rec.evidencia = report.sha256_copia.as_ref().map(|h| format!("sha256={h}"));
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(()) => OperationResult::completed(space.device.nombre, report, elapsed_ms(start)),
        Err(e) => OperationResult::failed_with(space.device.nombre, report, e, elapsed_ms(start)),
    })
}

// ---------------------------------------------------------------- 25 y 26 Respaldo y restauración

const RESPALDOS: &str = "Respaldos";
/// Carpeta de archivos recuperados para comparación (estructura del manual).
const RESTAURACIONES: &str = "Restaurados";
/// Nombre usado por versiones anteriores de Noctis: tampoco se respalda.
const RESTAURACIONES_ANTERIOR: &str = "Restauraciones";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub nombre: String,
    pub paquete: String,
    pub bytes: u64,
    pub fecha: Option<String>,
    pub manifiesto: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupReport {
    pub nombre: String,
    pub origen: String,
    pub paquete: String,
    pub manifiesto: String,
    pub archivos: Vec<ManifestEntry>,
    pub total_bytes: u64,
    pub paquete_bytes: u64,
    pub paquete_sha256: Option<String>,
    pub fecha: String,
    pub instrucciones: Vec<String>,
}

#[tauri::command]
pub async fn list_backups(device_id: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<Vec<BackupInfo>>, String> {
    let start = Instant::now();
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let ext = format!(".{}", space.adapter().backup_extension());
    let outcome = async {
        let dir = space.resolve(&[RESPALDOS.to_string()]).await?;
        let entries = read_folder(&space.fs, &dir).await?;
        let names: std::collections::HashSet<String> = entries.iter().map(|e| e.nombre.clone()).collect();
        Ok::<_, String>(
            entries
                .iter()
                .filter(|e| e.tipo == "archivo" && e.nombre.ends_with(&ext))
                .map(|e| {
                    let nombre = e.nombre.trim_end_matches(&ext).to_string();
                    BackupInfo {
                        manifiesto: names.contains(&format!("{nombre}.manifest.csv")),
                        paquete: space.native(&format!("{}/{}", dir, e.nombre)),
                        bytes: e.bytes.unwrap_or(0),
                        fecha: e.modificado.clone(),
                        nombre,
                    }
                })
                .collect::<Vec<_>>(),
        )
    }
    .await;
    let _ = space.fs.close().await;
    Ok(match outcome {
        Ok(v) => OperationResult::completed(space.device.nombre, v, elapsed_ms(start)),
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}

async fn hash_tree(space: &Space, dir_native: &str, raiz: bool, cancel: &CancellationToken, instrucciones: &mut Vec<String>) -> Result<Vec<ManifestEntry>, String> {
    let cmd = space.adapter().hash_tree(dir_native, raiz);
    instrucciones.push(cmd.instruccion.clone());
    // Calcular sumas de muchos archivos puede tardar: se amplía el tiempo de espera.
    let (code, out, err) = run_remote(&space.conn, &cmd, space.timeout * 4, cancel).await?;
    if code != Some(0) {
        return Err(format!("No se pudo listar los archivos con sus sumas: {}", if err.is_empty() { out } else { err }));
    }
    files::parse_hash_tree(space.platform(), &out)
}

/// Acción 25: empaqueta una carpeta personal en Respaldos con manifiesto (ruta, bytes, SHA-256).
#[tauri::command]
pub async fn create_backup(device_id: String, ruta_carpeta: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<BackupReport>, String> {
    let start = Instant::now();
    let segments = match paths::parse_relative(&ruta_carpeta) {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    // Evitar incluir el respaldo dentro de sí mismo: no se respalda Respaldos ni Restaurados.
    if segments.first().is_some_and(|s| [RESPALDOS, RESTAURACIONES, RESTAURACIONES_ANTERIOR].iter().any(|p| s.eq_ignore_ascii_case(p))) {
        return fail("archivos", "No se puede respaldar Respaldos ni Restaurados (el respaldo se incluiría a sí mismo).", start);
    }
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let cancel = space.conn.cancel.child_token();
    let mut instrucciones = Vec::new();
    let fecha = now_rfc3339();
    let outcome: Result<BackupReport, String> = async {
        let src = space.resolve(&segments).await?;
        if !space.fs.metadata(src.clone()).await.map_err(|e| sftp_err(e, "Carpeta"))?.is_dir() {
            return Err("Selecciona una carpeta para respaldar.".into());
        }
        let backups_dir = space.resolve(&[RESPALDOS.to_string()]).await?;
        let raiz = segments.is_empty();
        let label = segments.last().map(|s| s.replace(' ', "_")).unwrap_or_else(|| "carpeta_completa".into());
        let nombre = format!("respaldo_{label}_{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
        let paquete_sftp = format!("{backups_dir}/{nombre}.{}", space.adapter().backup_extension());
        let manifest_sftp = format!("{backups_dir}/{nombre}.manifest.csv");
        let src_native = space.native(&src);

        // 1. Manifiesto del contenido a respaldar (antes de empaquetar).
        let archivos = hash_tree(&space, &src_native, raiz, &cancel, &mut instrucciones).await?;
        if archivos.is_empty() {
            return Err("La carpeta no contiene archivos que respaldar.".into());
        }
        // 2. Paquete.
        let cmd = space.adapter().backup_create(&src_native, &space.native(&paquete_sftp), raiz);
        instrucciones.push(cmd.instruccion.clone());
        let (code, out, err) = run_remote(&space.conn, &cmd, space.timeout * 6, &cancel).await?;
        if code != Some(0) {
            return Err(format!("No se pudo crear el paquete (código {:?}): {}", code, if err.is_empty() { out } else { err }));
        }
        // 3. Suma del paquete y escritura del manifiesto junto a él.
        let hp = space.adapter().hash_file(&space.native(&paquete_sftp));
        instrucciones.push(hp.instruccion.clone());
        let paquete_sha256 = run_remote(&space.conn, &hp, space.timeout * 2, &cancel).await.ok().and_then(|(_, o, _)| files::parse_hash(&o));
        let newline = if space.platform() == Platform::Windows { "\r\n" } else { "\n" };
        let csv = files::manifest_csv(&nombre, &fecha, &src_native, paquete_sha256.as_deref().unwrap_or("-"), &archivos, newline);
        space.fs.write(manifest_sftp.clone(), csv.as_bytes()).await.map_err(|e| sftp_err(e, "No se pudo escribir el manifiesto"))?;
        let paquete_bytes = space.fs.metadata(paquete_sftp.clone()).await.ok().and_then(|m| m.size).unwrap_or(0);
        Ok(BackupReport {
            nombre,
            origen: src_native,
            paquete: space.native(&paquete_sftp),
            manifiesto: space.native(&manifest_sftp),
            total_bytes: archivos.iter().map(|a| a.bytes).sum(),
            archivos,
            paquete_bytes,
            paquete_sha256,
            fecha: fecha.clone(),
            instrucciones: Vec::new(),
        })
    }
    .await;
    let _ = space.fs.close().await;
    let mut rec = EvidenceRecord::new(&session, "25 Crear respaldo", &space.device.nombre, Some(&space.device.id));
    rec.parametros = format!("carpeta={ruta_carpeta}");
    match &outcome {
        Ok(r) => {
            rec.origen = Some(r.origen.clone());
            rec.destino = Some(r.paquete.clone());
            rec.resultado = "completado".into();
            rec.verificado = r.paquete_sha256.is_some() && r.paquete_bytes > 0;
            rec.evidencia = Some(format!("manifiesto={}; archivos={}; bytes={}", r.manifiesto, r.archivos.len(), r.total_bytes));
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(mut r) => {
            r.instrucciones = instrucciones;
            OperationResult::completed(space.device.nombre, r, elapsed_ms(start))
        }
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreReport {
    pub respaldo: String,
    pub destino: String,
    pub comparacion: Vec<FileComparison>,
    pub coinciden: usize,
    pub esperados: usize,
    pub verificado: bool,
    pub instrucciones: Vec<String>,
}

/// Acción 26: restaura en `Restaurados/<respaldo>_<fecha>` y compara con el manifiesto.
#[tauri::command]
pub async fn restore_backup(device_id: String, nombre: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<RestoreReport>, String> {
    let start = Instant::now();
    let name = match paths::validate_segment(nombre.trim()) {
        Ok(n) => n,
        Err(e) => return fail("archivos", e, start),
    };
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return fail("archivos", e, start),
    };
    let cancel = space.conn.cancel.child_token();
    let mut instrucciones = Vec::new();
    let outcome: Result<RestoreReport, String> = async {
        let backups_dir = space.resolve(&[RESPALDOS.to_string()]).await?;
        let paquete = format!("{backups_dir}/{name}.{}", space.adapter().backup_extension());
        let manifest_path = format!("{backups_dir}/{name}.manifest.csv");
        let manifest_bytes = space.fs.read(manifest_path.clone()).await.map_err(|e| sftp_err(e, "Manifiesto del respaldo"))?;
        let manifest = files::parse_manifest_csv(&String::from_utf8_lossy(&manifest_bytes))?;

        // Carpeta separada: Restaurados/<respaldo>_<fecha> (los originales no se tocan).
        let restorations = space.root.join(&[RESTAURACIONES.to_string()]);
        if !space.fs.try_exists(restorations.clone()).await.unwrap_or(false) {
            space.fs.create_dir(restorations.clone()).await.map_err(|e| sftp_err(e, "No se pudo crear Restaurados"))?;
        }
        let restorations_real = space.resolve(&[RESTAURACIONES.to_string()]).await?;
        let target = format!("{restorations_real}/{name}_{}", chrono::Local::now().format("%Y%m%d-%H%M%S"));
        let cmd = space.adapter().backup_restore(&space.native(&paquete), &space.native(&target));
        instrucciones.push(cmd.instruccion.clone());
        let (code, out, err) = run_remote(&space.conn, &cmd, space.timeout * 6, &cancel).await?;
        if code != Some(0) {
            return Err(format!("No se pudo extraer el respaldo (código {:?}): {}", code, if err.is_empty() { out } else { err }));
        }
        // Comparación archivo por archivo contra el manifiesto.
        let restored = hash_tree(&space, &space.native(&target), false, &cancel, &mut instrucciones).await?;
        let comparacion = files::compare(&manifest, &restored);
        let coinciden = comparacion.iter().filter(|c| c.estado == FileCheck::Coincide).count();
        Ok(RestoreReport {
            respaldo: name.clone(),
            destino: space.native(&target),
            verificado: coinciden == manifest.len() && comparacion.len() == manifest.len(),
            esperados: manifest.len(),
            coinciden,
            comparacion,
            instrucciones: Vec::new(),
        })
    }
    .await;
    let _ = space.fs.close().await;
    let mut rec = EvidenceRecord::new(&session, "26 Restaurar respaldo", &space.device.nombre, Some(&space.device.id));
    rec.origen = Some(name.clone());
    match &outcome {
        Ok(r) => {
            rec.destino = Some(r.destino.clone());
            rec.resultado = if r.verificado { "completado".into() } else { "diferencias".into() };
            rec.verificado = r.verificado;
            rec.evidencia = Some(format!("coinciden={}/{}", r.coinciden, r.esperados));
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(mut r) => {
            r.instrucciones = instrucciones;
            if r.verificado {
                OperationResult::completed(space.device.nombre, r, elapsed_ms(start))
            } else {
                let msg = format!("La restauración no coincide con el manifiesto: {} de {} archivos iguales.", r.coinciden, r.esperados);
                OperationResult::failed_with(space.device.nombre, r, msg, elapsed_ms(start))
            }
        }
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}

#[cfg(test)]
mod tests {
    //! Servidor SSH + SFTP en memoria sobre una carpeta temporal real: prueba de punta a punta del
    //! cliente (explorar, crear, contención, subir, descargar, integridad y cancelación).
    use super::*;
    use crate::session::Connection;
    use crate::ssh::{self, ConnectParams, HostKeyPolicy};
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::{HashAlg, PrivateKey};
    use russh::server::{self, Auth, Msg, Session};
    use russh::{Channel, ChannelId};
    use russh_sftp::protocol::{Attrs, Data, File, FileAttributes, Handle, Name, OpenFlags, SftpHandle, SftpString, Status, StatusCode, Version};
    use sha2::{Digest, Sha256};
    use std::collections::HashMap;
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;
    use zeroize::Zeroizing;

    /// Enlace de directorio que apunta fuera del espacio: junction en Windows, enlace simbólico en Linux.
    fn make_dir_link(link: &std::path::Path, target: &std::path::Path) {
        #[cfg(windows)]
        let out = {
            let o = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J", &link.to_string_lossy().replace('/', "\\"), &target.to_string_lossy().replace('/', "\\")])
                .output()
                .unwrap();
            format!("{} {}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
        };
        #[cfg(not(windows))]
        let out = std::os::unix::fs::symlink(target, link).err().map(|e| e.to_string()).unwrap_or_default();
        assert!(link.exists(), "no se pudo crear el enlace de prueba: {out}");
    }

    // ---------- Sistema de archivos SFTP de prueba ----------
    enum H {
        File(std::fs::File),
        Dir(Option<Vec<File>>),
    }

    struct Fs {
        root: PathBuf,
        handles: HashMap<String, H>,
        next: u32,
    }

    fn strip_unc(p: &Path) -> String {
        p.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/")
    }

    impl Fs {
        fn map(&self, p: &str) -> PathBuf {
            self.root.join(p.trim_start_matches('/'))
        }
        fn unmap(&self, real: &Path) -> String {
            let root = strip_unc(&std::fs::canonicalize(&self.root).unwrap());
            let real = strip_unc(real);
            match real.strip_prefix(&root) {
                Some(rest) => format!("/{}", rest.trim_start_matches('/')),
                None => real, // fuera de la raíz virtual (p. ej. un enlace que escapa)
            }
        }
        fn handle(&mut self, h: H) -> SftpHandle {
            self.next += 1;
            let key = self.next.to_string();
            self.handles.insert(key.clone(), h);
            SftpHandle::from(key)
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

    impl russh_sftp::server::Handler for Fs {
        type Error = StatusCode;
        fn unimplemented(&self) -> Self::Error {
            StatusCode::OpUnsupported
        }
        async fn init(&mut self, _v: u32, _e: HashMap<String, String>) -> Result<Version, Self::Error> {
            Ok(Version::new())
        }
        async fn realpath(&mut self, id: u32, path: SftpString) -> Result<Name, Self::Error> {
            let real = std::fs::canonicalize(self.map(&path.to_string())).map_err(io)?;
            Ok(Name { id, files: vec![File::dummy(self.unmap(&real))] })
        }
        async fn stat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
            let m = std::fs::metadata(self.map(&path.to_string())).map_err(io)?;
            Ok(Attrs { id, attrs: FileAttributes::from(&m) })
        }
        async fn lstat(&mut self, id: u32, path: SftpString) -> Result<Attrs, Self::Error> {
            let m = std::fs::symlink_metadata(self.map(&path.to_string())).map_err(io)?;
            Ok(Attrs { id, attrs: FileAttributes::from(&m) })
        }
        async fn opendir(&mut self, id: u32, path: SftpString) -> Result<Handle, Self::Error> {
            let mut files = Vec::new();
            for e in std::fs::read_dir(self.map(&path.to_string())).map_err(io)? {
                let e = e.map_err(io)?;
                let m = std::fs::symlink_metadata(e.path()).map_err(io)?;
                files.push(File::new(e.file_name().to_string_lossy().into_owned(), FileAttributes::from(&m)));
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
                .write(flags.contains(OpenFlags::WRITE))
                .create(flags.contains(OpenFlags::CREATE))
                .truncate(flags.contains(OpenFlags::TRUNCATE))
                .open(self.map(&filename.to_string()))
                .map_err(io)?;
            Ok(Handle { id, handle: self.handle(H::File(file)) })
        }
        async fn read(&mut self, id: u32, handle: SftpHandle, offset: u64, len: u32) -> Result<Data, Self::Error> {
            let Some(H::File(f)) = self.handles.get_mut(&key(&handle)) else { return Err(StatusCode::Failure) };
            f.seek(SeekFrom::Start(offset)).map_err(io)?;
            let mut buf = vec![0u8; len as usize];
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
            self.handles.remove(&key(&handle));
            Ok(ok(id))
        }
        async fn remove(&mut self, id: u32, filename: SftpString) -> Result<Status, Self::Error> {
            let path = self.map(&filename.to_string());
            let meta = std::fs::symlink_metadata(&path).map_err(io)?;
            if meta.file_type().is_symlink() {
                // Enlace: se borra el enlace, nunca su destino (en Windows una junction se borra con remove_dir).
                std::fs::remove_file(&path).or_else(|_| std::fs::remove_dir(&path)).map_err(io)?;
            } else {
                std::fs::remove_file(&path).map_err(io)?;
            }
            Ok(ok(id))
        }
        async fn rmdir(&mut self, id: u32, path: SftpString) -> Result<Status, Self::Error> {
            std::fs::remove_dir(self.map(&path.to_string())).map_err(io)?;
            Ok(ok(id))
        }
        async fn mkdir(&mut self, id: u32, path: SftpString, _a: FileAttributes) -> Result<Status, Self::Error> {
            std::fs::create_dir(self.map(&path.to_string())).map_err(io)?;
            Ok(ok(id))
        }
        async fn rename(&mut self, id: u32, old: SftpString, new: SftpString) -> Result<Status, Self::Error> {
            std::fs::rename(self.map(&old.to_string()), self.map(&new.to_string())).map_err(io)?;
            Ok(ok(id))
        }
    }

    // ---------- Servidor SSH: subsistema SFTP + `sha256sum` ----------
    #[derive(Clone)]
    struct Srv {
        root: PathBuf,
        channels: Arc<Mutex<HashMap<ChannelId, Channel<Msg>>>>,
        cmd: Arc<Mutex<String>>,
    }

    impl server::Handler for Srv {
        type Error = russh::Error;
        async fn auth_password(&mut self, _u: &str, _p: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }
        async fn channel_open_session(&mut self, channel: Channel<Msg>, reply: server::ChannelOpenHandle, _s: &mut Session) -> Result<(), Self::Error> {
            self.channels.lock().unwrap().insert(channel.id(), channel);
            reply.accept().await;
            Ok(())
        }
        async fn subsystem_request(&mut self, channel_id: ChannelId, name: &str, session: &mut Session) -> Result<(), Self::Error> {
            let channel = self.channels.lock().unwrap().remove(&channel_id);
            match (name, channel) {
                ("sftp", Some(channel)) => {
                    session.channel_success(channel_id)?;
                    let fs = Fs { root: self.root.clone(), handles: HashMap::new(), next: 0 };
                    tokio::spawn(russh_sftp::server::run(channel.into_stream(), fs));
                }
                _ => session.channel_failure(channel_id)?,
            }
            Ok(())
        }
        async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
            *self.cmd.lock().unwrap() = String::from_utf8_lossy(data).into_owned();
            session.channel_success(channel)?;
            Ok(())
        }
        async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
            // Solo se atiende `sh -c 'sha256sum -- "$1"' noctis '<ruta>'`.
            let cmd = self.cmd.lock().unwrap().clone();
            let path = cmd.rsplit('\'').nth(1).unwrap_or_default().to_string();
            let real = self.root.join(path.trim_start_matches('/'));
            let (out, code) = match std::fs::read(&real) {
                Ok(bytes) if cmd.contains("sha256sum") => {
                    let mut hash: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
                    if path.contains("corrupto") {
                        hash = "0".repeat(64); // el equipo informa otra suma: la integridad debe fallar
                    }
                    (format!("{hash}  {path}\n"), 0)
                }
                _ => (String::new(), 1),
            };
            session.data(channel, out.into_bytes())?;
            session.exit_status_request(channel, code)?;
            session.eof(channel)?;
            session.close(channel)?;
            Ok(())
        }
    }

    struct Env {
        _tmp: PathBuf,
        local: PathBuf,
        space: Space,
    }

    async fn setup(name: &str) -> Env {
        let tmp = std::env::temp_dir().join(format!("noctis-sftp-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let srv_root = tmp.join("srv");
        let student_root = srv_root.join("srv/laboratorio/AMartinez");
        std::fs::create_dir_all(student_root.join("Archivos")).unwrap();
        std::fs::create_dir_all(student_root.join("Respaldos")).unwrap();
        std::fs::write(student_root.join("Archivos/informe final.txt"), "Alonso Martínez").unwrap();
        std::fs::write(student_root.join("Archivos/corrupto.bin"), vec![9u8; 1000]).unwrap();
        std::fs::create_dir_all(srv_root.join("secreto")).unwrap();
        // Enlace (junction) dentro del espacio que apunta fuera de él.
        let link = student_root.join("fuga");
        make_dir_link(&link, &srv_root.join("secreto"));
        let local = tmp.join("local");
        std::fs::create_dir_all(&local).unwrap();

        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[5; 32]));
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let config = Arc::new(server::Config { keys: vec![key], ..Default::default() });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let srv = Srv { root: srv_root.clone(), channels: Arc::default(), cmd: Arc::default() };
        tokio::spawn(async move {
            if let Ok((sock, _)) = listener.accept().await {
                if let Ok(running) = server::run_stream(config, sock, srv).await {
                    let _ = running.await;
                }
            }
        });
        let connected = ssh::connect(ConnectParams {
            host: "127.0.0.1".into(),
            port,
            user: "adminlab".into(),
            password: Zeroizing::new("x".into()),
            timeout: Duration::from_secs(3),
            policy: HostKeyPolicy { expected: Some(fingerprint), accept: None },
        })
        .await
        .expect("conexión de prueba");
        let conn = Arc::new(Connection {
            device_id: "raspi01".into(),
            device_name: "raspi01".into(),
            platform: Platform::Linux,
            user: "adminlab".into(),
            password: Zeroizing::new("x".into()),
            transport: crate::session::Transport::Ssh(connected.handle),
            cancel: CancellationToken::new(),
            in_flight: AtomicUsize::new(0),
            connected_at: String::new(),
            remote_hostname: String::new(),
            fingerprint: connected.fingerprint,
            warnings: Vec::new(),
            folder_ready: AtomicBool::new(true),
            smb: tokio::sync::OnceCell::new(),
        });
        let timeout = Duration::from_secs(5);
        let sftp = open_sftp(&conn, timeout).await.expect("sftp");
        let root = RemoteRoot::new(Platform::Linux, "/srv/laboratorio", "AMartinez");
        let root_real = sftp.canonicalize(root.sftp.clone()).await.unwrap().to_string();
        let device = Device {
            id: "raspi01".into(),
            nombre: "raspi01".into(),
            direccion: "127.0.0.1".into(),
            sistema: Platform::Linux,
            descripcion: String::new(),
            puerto_ssh: port,
            protocolo: crate::store::Protocolo::Ssh,
            servicios_autorizados: Vec::new(),
            recuperacion_autorizada: false,
            local: false,
        };
        let student = StudentIdentity { id: "AMartinez".into(), nombre_completo: "Alonso Martínez".into(), grupo: "SO".into(), sesion: "S1".into(), registrado_en: String::new() };
        Env { _tmp: tmp, local, space: Space { device, conn, student, fs: RemoteFs::Sftp(sftp), root, root_real, timeout } }
    }

    fn seg(path: &str) -> Vec<String> {
        paths::parse_relative(path).unwrap()
    }

    #[tokio::test]
    async fn explore_create_and_containment() {
        let env = setup("explorar").await;
        let s = &env.space;
        let root = s.resolve(&[]).await.unwrap();
        let entries = read_folder(&s.fs, &root).await.unwrap();
        let names: Vec<_> = entries.iter().map(|e| (e.nombre.as_str(), e.tipo.as_str())).collect();
        println!("raíz: {names:?}");
        assert!(names.contains(&("Archivos", "carpeta")));
        // El enlace que apunta fuera del espacio no se puede recorrer.
        let escape = s.resolve(&seg("fuga")).await;
        assert!(escape.is_err(), "el enlace hacia afuera debe rechazarse");
        println!("enlace rechazado: {}", escape.unwrap_err());
        // Crear subcarpeta y repetir (ya existe, sin borrar).
        s.fs.create_dir(format!("{root}/Nueva carpeta")).await.unwrap();
        let created = s.resolve(&seg("Nueva carpeta")).await.unwrap();
        assert!(s.fs.metadata(created).await.unwrap().is_dir());
        assert_eq!(s.relative(&s.resolve(&seg("Archivos")).await.unwrap()), "Archivos");
    }

    #[tokio::test]
    async fn upload_verified_conflict_and_empty() {
        let env = setup("subir").await;
        let s = &env.space;
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 253) as u8).collect();
        let local = env.local.join("datos prueba.bin");
        std::fs::write(&local, &data).unwrap();
        let up = |sobrescribir: bool, file: PathBuf| async move {
            let size = std::fs::metadata(&file).unwrap().len();
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            let mut meter = Meter::new("op", &name, "raspi01", "local", "", size);
            let mut report = TransferReport::new(&meter);
            let events = std::sync::Mutex::new(Vec::new());
            let r = upload_core(s, &file, size, &name, &seg("Archivos"), sobrescribir, &CancellationToken::new(), &mut meter, &mut report, &|p| {
                events.lock().unwrap().push((p.estado, p.percent))
            })
            .await;
            (r, report, events.into_inner().unwrap())
        };
        let (r, report, events) = up(false, local.clone()).await;
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(report.integridad, Integrity::Verificada);
        assert_eq!(report.sha256_origen, report.sha256_destino);
        assert!(events.iter().any(|(e, _)| *e == TransferState::Verificando), "pasa por verificando");
        let remote = env._tmp.join("srv/srv/laboratorio/AMartinez/Archivos/datos prueba.bin");
        assert_eq!(std::fs::read(&remote).unwrap(), data);
        assert!(!env._tmp.join("srv/srv/laboratorio/AMartinez/Archivos/.datos prueba.bin.parcial").exists(), "no queda parcial");
        // Mismo nombre sin confirmar: conflicto, no se toca el archivo.
        let (r, report, _) = up(false, local.clone()).await;
        assert!(r.is_err() && report.conflicto);
        // Con confirmación: se sobrescribe y se verifica.
        std::fs::write(&local, b"version 2").unwrap();
        let (r, report, _) = up(true, local.clone()).await;
        assert!(r.is_ok() && report.integridad == Integrity::Verificada, "{r:?}");
        assert_eq!(std::fs::read(&remote).unwrap(), b"version 2");
        // Archivo vacío: 100 % sin dividir entre cero y SHA-256 del contenido vacío.
        let empty = env.local.join("vacio.txt");
        std::fs::write(&empty, b"").unwrap();
        let (r, report, events) = up(false, empty).await;
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(report.sha256_destino.as_deref(), Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
        assert!(events.iter().all(|(_, p)| p.is_finite()));
    }

    #[tokio::test]
    async fn temp_analysis_and_cleanup_never_follow_links() {
        use crate::commands::maintenance_cmd::{delete_entry, walk};
        let env = setup("temporales").await;
        let s = &env.space;
        let student = env._tmp.join("srv/srv/laboratorio/AMartinez");
        std::fs::create_dir_all(student.join("Temporales/cache/sub")).unwrap();
        std::fs::write(student.join("Temporales/a.tmp"), vec![1u8; 1000]).unwrap();
        std::fs::write(student.join("Temporales/cache/b.tmp"), vec![2u8; 2000]).unwrap();
        std::fs::write(student.join("Temporales/cache/sub/c.tmp"), vec![3u8; 3000]).unwrap();
        // Enlace dentro de Temporales hacia una carpeta externa con un archivo que NO debe borrarse.
        let outside = env._tmp.join("srv/secreto/importante.txt");
        std::fs::write(&outside, "no borrar").unwrap();
        let link = student.join("Temporales/cache/enlace");
        let target = env._tmp.join("srv/secreto");
        make_dir_link(&link, &target);

        let temp_real = s.resolve(&seg("Temporales")).await.unwrap();
        let (entries, truncated) = walk(&s.fs, &temp_real).await.unwrap();
        println!("análisis: {:?}", entries.iter().map(|e| (&e.ruta, &e.tipo, e.bytes)).collect::<Vec<_>>());
        assert!(!truncated);
        let cache = entries.iter().find(|e| e.ruta == "cache").unwrap();
        assert_eq!(cache.bytes, 5000, "tamaño de carpeta = suma de su contenido, sin seguir el enlace");
        assert!(entries.iter().any(|e| e.ruta == "cache/enlace" && e.tipo == "enlace"));
        assert!(!entries.iter().any(|e| e.ruta.starts_with("cache/enlace/")), "no recorre el enlace");

        // Limpiar la carpeta completa: se borra el enlace, nunca el contenido de su destino.
        let freed = delete_entry(&s.fs, &format!("{temp_real}/cache")).await.unwrap();
        assert_eq!(freed, 5000);
        assert!(!student.join("Temporales/cache").exists());
        assert!(outside.exists(), "el archivo externo apuntado por el enlace sigue intacto");
        assert!(student.join("Temporales/a.tmp").exists(), "lo no seleccionado se conserva");
        let (after, _) = walk(&s.fs, &temp_real).await.unwrap();
        assert_eq!(after.iter().map(|e| e.bytes).sum::<u64>(), 1000);
    }

    #[tokio::test]
    async fn download_verified_mismatch_and_cancel() {
        let env = setup("bajar").await;
        let s = &env.space;
        let local = &env.local;
        let run = |file: &'static str, cancel: CancellationToken| async move {
            let real = s.resolve(&seg(&format!("Archivos/{file}"))).await.unwrap();
            let size = s.fs.metadata(real.clone()).await.unwrap().size.unwrap_or(0);
            let mut meter = Meter::new("op", file, "raspi01", &real, "", size);
            let mut report = TransferReport::new(&meter);
            let r = download_verified(&|_| {}, &s.conn, &s.fs, Platform::Linux, &real, local, false, &cancel, &mut meter, &mut report, s.timeout).await;
            (r, report)
        };
        let (r, report) = run("informe final.txt", CancellationToken::new()).await;
        assert!(r.is_ok(), "{r:?}");
        assert_eq!(report.integridad, Integrity::Verificada);
        assert_eq!(std::fs::read_to_string(env.local.join("informe final.txt")).unwrap(), "Alonso Martínez");
        // El equipo informa otra suma: no se da por completado y no queda archivo.
        let (r, report) = run("corrupto.bin", CancellationToken::new()).await;
        assert!(r.is_err());
        assert_eq!(report.integridad, Integrity::NoCoincide);
        assert!(!env.local.join("corrupto.bin").exists() && !env.local.join("corrupto.bin.parcial").exists());
        // Cancelación: sin archivo final ni parcial.
        let token = CancellationToken::new();
        token.cancel();
        std::fs::remove_file(env.local.join("informe final.txt")).unwrap();
        let (r, _) = run("informe final.txt", token).await;
        assert!(r.is_err());
        assert!(!env.local.join("informe final.txt").exists() && !env.local.join("informe final.txt.parcial").exists());
    }
}
