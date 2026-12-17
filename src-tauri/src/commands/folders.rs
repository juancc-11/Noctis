//! Acción 7: preparar la carpeta del estudiante en cada equipo accesible y en la carpeta local.
//! Conserva lo existente, informa cada destino por separado y verifica en un paso independiente.

use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::{AppHandle, Manager};
use tokio::task::JoinSet;

use crate::adapters::{self, parse_items, ItemStatus, STUDENT_SUBFOLDERS};
use crate::evidence::{self, now_rfc3339, EvidenceRecord, SyncReport};
use crate::models::{elapsed_ms, OperationResult};
use crate::session::{Connection, SessionState, StudentIdentity};
use crate::store::{AppStore, Device, Preferences};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderState {
    Completado,
    Fallido,
    SinSesion,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceFolderResult {
    pub device_id: Option<String>,
    pub equipo: String,
    pub ruta: String,
    pub estado: FolderState,
    /// Resultado de la ejecución (CREADO / EXISTE / FALLO por elemento).
    pub elementos: Vec<ItemStatus>,
    /// Resultado de la comprobación independiente (OK / NO por elemento).
    pub verificacion: Vec<ItemStatus>,
    pub verificado: bool,
    pub instrucciones: Vec<String>,
    pub error: Option<String>,
    pub tiempo: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrepareReport {
    pub local: DeviceFolderResult,
    pub equipos: Vec<DeviceFolderResult>,
    pub sincronizacion: Option<SyncReport>,
}

fn identification_text(student: &StudentIdentity, device: &str, platform: &str) -> String {
    format!(
        "Noctis — identificación del estudiante\n\
         Nombre completo: {}\nGrupo: {}\nIdentificador: {}\nSesión: {}\n\
         Registrado: {}\nEquipo: {} ({})\n",
        student.nombre_completo,
        student.grupo,
        student.id,
        student.sesion,
        now_rfc3339(),
        device,
        platform
    )
}

#[tauri::command]
pub async fn prepare_student_folders(app: AppHandle) -> Result<OperationResult<PrepareReport>, String> {
    let start = Instant::now();
    let store = app.state::<AppStore>();
    let session = app.state::<SessionState>();
    let student = match session.require_student() {
        Ok(s) => s,
        Err(e) => return Ok(OperationResult::failed("laboratorio", e, elapsed_ms(start))),
    };
    let prefs = store.preferences();

    // Cada equipo se prepara en paralelo; un fallo no detiene a los demás.
    let mut tasks = JoinSet::new();
    for device in store.devices() {
        let conn = session.connection(&device.id).filter(|c| c.is_alive());
        let (student, prefs) = (student.clone(), prefs.clone());
        tasks.spawn(async move { prepare_remote(device, conn, &student, &prefs).await });
    }
    let local = prepare_local(&student, &prefs).await;
    let mut equipos = Vec::new();
    while let Some(joined) = tasks.join_next().await {
        if let Ok(result) = joined {
            equipos.push(result);
        }
    }
    equipos.sort_by(|a, b| a.equipo.cmp(&b.equipo));

    // Evidencia por destino (ya puede escribirse en actividad.csv si quedó verificada).
    for result in equipos.iter().chain(std::iter::once(&local)) {
        let mut rec = EvidenceRecord::new(&session, "7 Preparar carpeta del estudiante", &result.equipo, result.device_id.as_deref());
        rec.destino = Some(result.ruta.clone());
        rec.parametros = format!("estudiante={}", student.id);
        rec.resultado = match result.estado {
            FolderState::Completado => "completado",
            FolderState::Fallido => "fallido",
            FolderState::SinSesion => "sin_sesion",
        }
        .into();
        rec.verificado = result.verificado;
        rec.error = result.error.clone();
        rec.evidencia = Some(
            result
                .elementos
                .iter()
                .map(|i| format!("{}:{}", i.elemento, i.estado))
                .collect::<Vec<_>>()
                .join(" "),
        );
        evidence::record(&store, &session, rec).await;
    }

    // Con las carpetas listas, enviar las evidencias que estaban pendientes.
    let sincronizacion = evidence::sync_pending(&store, &session).await.ok();

    let completos = equipos.iter().filter(|e| e.verificado).count();
    let report = PrepareReport { local, equipos, sincronizacion };
    let total = report.equipos.len();
    if completos == 0 && total > 0 {
        return Ok(OperationResult::failed_with(
            "laboratorio",
            report,
            "No se pudo preparar la carpeta en ningún equipo. Revisa las conexiones.",
            elapsed_ms(start),
        ));
    }
    Ok(OperationResult::completed("laboratorio", report, elapsed_ms(start)))
}

async fn prepare_remote(device: Device, conn: Option<Arc<Connection>>, student: &StudentIdentity, prefs: &Preferences) -> DeviceFolderResult {
    let start = Instant::now();
    let adapter = adapters::for_platform(device.sistema);
    let base = prefs.base_path(device.sistema).to_string();
    let mut result = DeviceFolderResult {
        device_id: Some(device.id.clone()),
        equipo: device.nombre.clone(),
        ruta: adapter.student_dir(&base, &student.id),
        estado: FolderState::Fallido,
        elementos: Vec::new(),
        verificacion: Vec::new(),
        verificado: false,
        instrucciones: Vec::new(),
        error: None,
        tiempo: 0,
    };
    let Some(conn) = conn else {
        result.estado = FolderState::SinSesion;
        result.error = Some("No hay sesión autenticada con este equipo; conéctate y vuelve a preparar.".into());
        result.tiempo = elapsed_ms(start);
        return result;
    };
    let timeout = Duration::from_millis(prefs.timeout_operacion_ms);
    let ident = identification_text(student, &device.nombre, device.sistema.label());

    // 1. Ejecución sin privilegios.
    let prepare = adapter.prepare_folder(&base, &student.id, &ident);
    result.instrucciones.push(prepare.instruccion.clone());
    let mut outcome = conn.exec(&prepare.command, prepare.stdin.as_deref(), timeout).await;

    // 2. Linux: si la ruta base requiere root, crear y asignar la carpeta con sudo (sin y con contraseña).
    if matches!(&outcome, Ok(out) if out.exit_code == Some(4)) {
        let mut granted = false;
        let mut detail = String::new();
        for password in [None, Some(conn.password.as_str())] {
            let Some(cmd) = adapter.prepare_folder_privileged(&base, &student.id, &conn.user, password) else { break };
            result.instrucciones.push(cmd.instruccion.clone());
            match conn.exec(&cmd.command, cmd.stdin.as_deref(), timeout).await {
                Ok(out) if out.exit_code == Some(0) => {
                    granted = true;
                    break;
                }
                Ok(out) => detail = if out.stderr.is_empty() { out.stdout } else { out.stderr },
                Err(e) => detail = e.to_string(),
            }
        }
        if !granted {
            result.error = Some(format!(
                "Sin permiso para crear {} y la cuenta no pudo usar sudo ({}). Pide al responsable del equipo permisos sobre {base}.",
                result.ruta,
                detail.lines().last().unwrap_or("sin detalle")
            ));
            result.tiempo = elapsed_ms(start);
            return result;
        }
        outcome = conn.exec(&prepare.command, prepare.stdin.as_deref(), timeout).await;
    }

    match outcome {
        Ok(out) => {
            result.elementos = parse_items(&out.stdout);
            if out.exit_code != Some(0) {
                result.error = Some(format!(
                    "La creación terminó con código {}{}",
                    out.exit_code.map_or("desconocido".into(), |c| c.to_string()),
                    if out.stderr.is_empty() { String::new() } else { format!(": {}", out.stderr) }
                ));
            }
        }
        Err(e) => {
            result.error = Some(e.to_string());
            result.tiempo = elapsed_ms(start);
            return result;
        }
    }

    // 3. Verificación independiente: qué existe realmente en el equipo.
    let verify = adapter.verify_folder(&base, &student.id);
    result.instrucciones.push(verify.instruccion.clone());
    match conn.exec(&verify.command, verify.stdin.as_deref(), timeout).await {
        Ok(out) => {
            result.verificacion = parse_items(&out.stdout);
            let all_present = result.verificacion.iter().filter(|i| i.estado == "OK").count() == STUDENT_SUBFOLDERS.len() + 3;
            let writable = result.verificacion.iter().any(|i| i.estado == "ESCRIBIBLE");
            result.verificado = all_present && writable;
            if !result.verificado && result.error.is_none() {
                result.error = Some(if all_present {
                    "La estructura existe, pero actividad.csv no admite escritura con esta cuenta.".into()
                } else {
                    "La verificación encontró elementos faltantes.".into()
                });
            }
        }
        Err(e) => result.error = Some(format!("No se pudo verificar: {e}")),
    }
    conn.folder_ready.store(result.verificado, Ordering::SeqCst);
    result.estado = if result.verificado { FolderState::Completado } else { FolderState::Fallido };
    result.tiempo = elapsed_ms(start);
    result
}

/// Carpeta local: `<carpeta elegida>/<ID>/Recuperados` (y `Informes` para el informe individual).
async fn prepare_local(student: &StudentIdentity, prefs: &Preferences) -> DeviceFolderResult {
    let start = Instant::now();
    let mut result = DeviceFolderResult {
        device_id: None,
        equipo: "Equipo local".into(),
        ruta: String::new(),
        estado: FolderState::Fallido,
        elementos: Vec::new(),
        verificacion: Vec::new(),
        verificado: false,
        instrucciones: Vec::new(),
        error: None,
        tiempo: 0,
    };
    let Some(base) = prefs.carpeta_local.as_deref() else {
        result.error = Some("Elige la carpeta local de trabajo para crear <ID>/Recuperados.".into());
        result.tiempo = elapsed_ms(start);
        return result;
    };
    let root = std::path::Path::new(base).join(&student.id);
    result.ruta = root.display().to_string();
    for sub in ["Recuperados", "Informes"] {
        let path = root.join(sub);
        let existed = tokio::fs::metadata(&path).await.map(|m| m.is_dir()).unwrap_or(false);
        let item = if existed {
            ItemStatus { estado: "EXISTE".into(), elemento: sub.into(), detalle: None }
        } else {
            match tokio::fs::create_dir_all(&path).await {
                Ok(()) => ItemStatus { estado: "CREADO".into(), elemento: sub.into(), detalle: None },
                Err(e) => ItemStatus { estado: "FALLO".into(), elemento: sub.into(), detalle: Some(e.to_string()) },
            }
        };
        result.elementos.push(item);
        let ok = tokio::fs::metadata(&path).await.map(|m| m.is_dir()).unwrap_or(false);
        result.verificacion.push(ItemStatus { estado: if ok { "OK" } else { "NO" }.into(), elemento: sub.into(), detalle: None });
    }
    result.verificado = result.verificacion.iter().all(|i| i.estado == "OK");
    result.estado = if result.verificado { FolderState::Completado } else { FolderState::Fallido };
    if !result.verificado {
        result.error = Some("No se pudo crear la carpeta local; revisa los permisos.".into());
    }
    result.tiempo = elapsed_ms(start);
    result
}
