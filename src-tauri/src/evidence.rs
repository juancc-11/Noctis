//! Registro de evidencias (acción 29, base). Cada operación se guarda:
//! 1) siempre en el historial local (`historial.jsonl`);
//! 2) en `actividad.csv` del equipo donde se actuó, si hay sesión y carpeta verificada;
//! 3) si no, en la cola local `pendientes.jsonl`, que se sincroniza después sin duplicar.
//!
//! Nunca se registran contraseñas ni material secreto.

use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;

use crate::adapters::{self, PlatformAdapter};
use crate::session::{Connection, SessionState};
use crate::store::{AppStore, Platform};

pub const HISTORY_FILE: &str = "historial.jsonl";
pub const PENDING_FILE: &str = "pendientes.jsonl";
/// Historiales retirados de la vista con "Limpiar historial": se conservan, no se borran.
pub const HISTORY_ARCHIVE_DIR: &str = "historial_archivo";

/// Historial completo (archivos archivados + actual), en orden cronológico. Lo usa el informe,
/// para que limpiar la vista nunca haga desaparecer evidencias de la sesión.
pub async fn read_full_history(dir: &Path) -> Vec<EvidenceRecord> {
    let mut files = Vec::new();
    if let Ok(mut rd) = tokio::fs::read_dir(dir.join(HISTORY_ARCHIVE_DIR)).await {
        while let Ok(Some(entry)) = rd.next_entry().await {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "jsonl") {
                files.push(path);
            }
        }
    }
    files.sort();
    let mut all = Vec::new();
    for f in files {
        all.extend(read_jsonl(&f).await);
    }
    all.extend(read_jsonl(&dir.join(HISTORY_FILE)).await);
    all
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RegistroEstado {
    /// Escrito en `actividad.csv` del equipo.
    Remoto,
    /// No se pudo escribir en el equipo; queda en la cola local.
    Pendiente,
    /// Operación local (sin equipo remoto); el historial local es su evidencia.
    Local,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceRecord {
    pub operacion: String,
    pub sesion: String,
    pub estudiante: String,
    pub equipo: String,
    pub equipo_id: Option<String>,
    pub fecha: String,
    pub accion: String,
    pub origen: Option<String>,
    pub destino: Option<String>,
    /// Parámetros no sensibles (nunca contraseñas).
    pub parametros: String,
    pub resultado: String,
    /// Diferencia operación ejecutada de operación verificada.
    pub verificado: bool,
    pub error: Option<String>,
    /// Referencia a la evidencia (instrucción, archivo, etc.).
    pub evidencia: Option<String>,
    pub registro: RegistroEstado,
}

impl EvidenceRecord {
    pub fn new(session: &SessionState, accion: &str, equipo: &str, equipo_id: Option<&str>) -> Self {
        let student = session.student();
        Self {
            operacion: uuid::Uuid::new_v4().to_string(),
            sesion: student.as_ref().map(|s| s.sesion.clone()).unwrap_or_else(|| "sin-sesion".into()),
            estudiante: student.map(|s| s.id).unwrap_or_else(|| "sin-identificar".into()),
            equipo: equipo.to_string(),
            equipo_id: equipo_id.map(str::to_string),
            fecha: now_rfc3339(),
            accion: accion.to_string(),
            origen: None,
            destino: None,
            parametros: String::new(),
            resultado: String::new(),
            verificado: false,
            error: None,
            evidencia: None,
            registro: RegistroEstado::Local,
        }
    }

    pub fn csv_line(&self, newline: &str) -> String {
        let fields = [
            self.sesion.as_str(),
            &self.operacion,
            &self.estudiante,
            &self.equipo,
            &self.fecha,
            &self.accion,
            self.origen.as_deref().unwrap_or(""),
            self.destino.as_deref().unwrap_or(""),
            &self.parametros,
            &self.resultado,
            if self.verificado { "si" } else { "no" },
            self.error.as_deref().unwrap_or(""),
            self.evidencia.as_deref().unwrap_or(""),
        ];
        let mut line = fields.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",");
        line.push_str(newline);
        line
    }
}

/// Fecha local con zona horaria, p. ej. `2026-11-23T14:05:00-03:00`.
pub fn now_rfc3339() -> String {
    chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false)
}

fn csv_field(value: &str) -> String {
    let clean: String = value.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    format!("\"{}\"", clean.replace('"', "\"\""))
}

fn newline_for(platform: Platform) -> &'static str {
    match platform {
        Platform::Windows => "\r\n",
        Platform::Linux => "\n",
    }
}

async fn append_jsonl(path: &Path, record: &EvidenceRecord) -> Result<(), String> {
    let mut line = serde_json::to_string(record).map_err(|e| e.to_string())?;
    line.push('\n');
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .await
        .map_err(|e| format!("No se pudo abrir {}: {e}", path.display()))?;
    file.write_all(line.as_bytes()).await.map_err(|e| e.to_string())
}

pub async fn read_jsonl(path: &Path) -> Vec<EvidenceRecord> {
    match tokio::fs::read_to_string(path).await {
        Ok(text) => text.lines().filter_map(|l| serde_json::from_str(l).ok()).collect(),
        Err(_) => Vec::new(),
    }
}

async fn rewrite_jsonl(path: &Path, records: &[EvidenceRecord]) -> Result<(), String> {
    let mut text = String::new();
    for r in records {
        text.push_str(&serde_json::to_string(r).map_err(|e| e.to_string())?);
        text.push('\n');
    }
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, text).await.map_err(|e| e.to_string())?;
    tokio::fs::rename(&tmp, path).await.map_err(|e| e.to_string())
}

/// Escribe el registro en `actividad.csv` del equipo. Con `check_duplicate`, primero comprueba
/// si la operación ya existe allí (sincronización sin duplicar).
async fn write_remote(conn: &Connection, base: &str, record: &EvidenceRecord, timeout: Duration, check_duplicate: bool) -> Result<(), String> {
    let adapter: &dyn PlatformAdapter = adapters::for_platform(conn.platform);
    if check_duplicate {
        let probe = adapter.activity_contains(base, &record.estudiante, &record.operacion);
        let out = conn.exec(&probe.command, probe.stdin.as_deref(), timeout).await.map_err(|e| e.to_string())?;
        if out.exit_code == Some(0) {
            return Ok(()); // ya estaba registrada
        }
    }
    let cmd = adapter.append_activity(base, &record.estudiante, &record.csv_line(newline_for(conn.platform)));
    let out = conn.exec(&cmd.command, cmd.stdin.as_deref(), timeout).await.map_err(|e| e.to_string())?;
    match out.exit_code {
        Some(0) => Ok(()),
        code => Err(format!(
            "actividad.csv no se actualizó (código {}): {}",
            code.map_or("desconocido".into(), |c| c.to_string()),
            if out.stderr.is_empty() { out.stdout } else { out.stderr }
        )),
    }
}

/// Registra una evidencia y devuelve dónde quedó guardada.
pub async fn record(store: &AppStore, session: &SessionState, mut rec: EvidenceRecord) -> RegistroEstado {
    let prefs = store.preferences();
    let timeout = Duration::from_millis(prefs.timeout_operacion_ms);

    rec.registro = match rec.equipo_id.as_deref() {
        None => RegistroEstado::Local,
        Some(device_id) => {
            let writable = session
                .connection(device_id)
                .filter(|c| c.is_alive() && c.folder_ready.load(std::sync::atomic::Ordering::SeqCst));
            match writable {
                Some(conn) => {
                    let base = prefs.base_path(conn.platform).to_string();
                    match write_remote(&conn, &base, &rec, timeout, false).await {
                        Ok(()) => RegistroEstado::Remoto,
                        Err(_) => RegistroEstado::Pendiente,
                    }
                }
                None => RegistroEstado::Pendiente,
            }
        }
    };

    if let Ok(dir) = store.data_dir() {
        let _guard = store.write_lock.lock().await;
        let _ = append_jsonl(&dir.join(HISTORY_FILE), &rec).await;
        if rec.registro == RegistroEstado::Pendiente {
            let _ = append_jsonl(&dir.join(PENDING_FILE), &rec).await;
        }
    }
    rec.registro
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncReport {
    pub sincronizadas: usize,
    pub pendientes: usize,
    pub errores: Vec<String>,
}

/// Envía las evidencias pendientes a los equipos con sesión activa y carpeta verificada.
pub async fn sync_pending(store: &AppStore, session: &SessionState) -> Result<SyncReport, String> {
    let dir = store.data_dir()?;
    let path = dir.join(PENDING_FILE);
    let prefs = store.preferences();
    let timeout = Duration::from_millis(prefs.timeout_operacion_ms);
    let current_student = session.student().map(|s| s.id);

    let _guard = store.write_lock.lock().await;
    let pending = read_jsonl(&path).await;
    let mut remaining = Vec::new();
    let mut report = SyncReport { sincronizadas: 0, pendientes: 0, errores: Vec::new() };

    for rec in pending {
        let target = rec
            .equipo_id
            .as_deref()
            .and_then(|id| session.connection(id))
            .filter(|c| c.is_alive() && c.folder_ready.load(std::sync::atomic::Ordering::SeqCst))
            // Solo a la carpeta del mismo estudiante que generó el registro.
            .filter(|_| current_student.as_deref() == Some(rec.estudiante.as_str()));
        match target {
            Some(conn) => {
                let base = prefs.base_path(conn.platform).to_string();
                match write_remote(&conn, &base, &rec, timeout, true).await {
                    Ok(()) => report.sincronizadas += 1,
                    Err(err) => {
                        report.errores.push(format!("{}: {err}", rec.equipo));
                        remaining.push(rec);
                    }
                }
            }
            None => remaining.push(rec),
        }
    }
    report.pendientes = remaining.len();
    rewrite_jsonl(&path, &remaining).await?;
    Ok(report)
}
