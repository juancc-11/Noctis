//! Inicialización real de la aplicación. Cada fase emite `app://init-progress`
//! para que el splash avance solo con trabajo efectivamente realizado.

use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, State};

use crate::models::{elapsed_ms, OperationResult};
use crate::store::{AppStore, Device, Preferences, INVENTORY_FILE, KNOWN_HOSTS_FILE, PREFERENCES_FILE};

pub const INIT_EVENT: &str = "app://init-progress";
const TOTAL_PHASES: u8 = 5;

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseState {
    EnCurso,
    Completada,
    Advertencia,
    Fallida,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitProgress {
    pub fase: u8,
    pub total: u8,
    pub etiqueta: String,
    pub estado: PhaseState,
    pub detalle: Option<String>,
    /// Porcentaje de fases terminadas (0–100).
    pub percent: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InitSummary {
    pub carpeta_datos: String,
    pub equipos: Vec<Device>,
    pub inventario_valido: bool,
    pub preferencias: Preferences,
    pub carpeta_local_disponible: Option<bool>,
    pub advertencias: Vec<String>,
}

struct Reporter<'a> {
    app: &'a AppHandle,
}

impl Reporter<'_> {
    fn emit(&self, fase: u8, etiqueta: &str, estado: PhaseState, detalle: Option<String>) {
        let terminadas = match estado {
            PhaseState::EnCurso => fase.saturating_sub(1),
            _ => fase,
        };
        let payload = InitProgress {
            fase,
            total: TOTAL_PHASES,
            etiqueta: etiqueta.to_string(),
            estado,
            detalle,
            percent: f64::from(terminadas) * 100.0 / f64::from(TOTAL_PHASES),
        };
        // Si la ventana aún no escucha, el resultado final igualmente llega por `invoke`.
        let _ = self.app.emit(INIT_EVENT, payload);
    }
}

#[tauri::command]
pub async fn initialize_app(
    app: AppHandle,
    store: State<'_, AppStore>,
) -> Result<OperationResult<InitSummary>, String> {
    let start = Instant::now();
    let reporter = Reporter { app: &app };
    let mut advertencias = Vec::new();

    // Fase 1: carpeta de datos de la aplicación.
    const F1: &str = "Preparando carpeta de datos de Noctis";
    reporter.emit(1, F1, PhaseState::EnCurso, None);
    let data_dir = match app.path().app_data_dir() {
        Ok(dir) => dir,
        Err(err) => {
            let msg = format!("No se pudo determinar la carpeta de datos del usuario ({err}).");
            reporter.emit(1, F1, PhaseState::Fallida, Some(msg.clone()));
            return Ok(OperationResult::failed("local", msg, elapsed_ms(start)));
        }
    };
    if let Err(err) = tokio::fs::create_dir_all(&data_dir).await {
        let msg = format!(
            "No se pudo crear {}: {err}. Comprueba los permisos de tu carpeta de usuario.",
            data_dir.display()
        );
        reporter.emit(1, F1, PhaseState::Fallida, Some(msg.clone()));
        return Ok(OperationResult::failed("local", msg, elapsed_ms(start)));
    }
    reporter.emit(1, F1, PhaseState::Completada, Some(data_dir.display().to_string()));

    // Fase 2: permiso de escritura real (archivo de prueba creado y eliminado).
    const F2: &str = "Validando permiso de escritura";
    reporter.emit(2, F2, PhaseState::EnCurso, None);
    if let Err(msg) = probe_write(&data_dir).await {
        reporter.emit(2, F2, PhaseState::Fallida, Some(msg.clone()));
        return Ok(OperationResult::failed("local", msg, elapsed_ms(start)));
    }
    reporter.emit(2, F2, PhaseState::Completada, Some("Escritura comprobada".into()));

    // Fase 3: inventario local.
    const F3: &str = "Cargando inventario local";
    reporter.emit(3, F3, PhaseState::EnCurso, None);
    let (equipos, inventario_valido) = match read_json::<Vec<Device>>(&data_dir.join(INVENTORY_FILE)).await {
        Ok(None) => {
            reporter.emit(3, F3, PhaseState::Completada, Some("Inventario vacío".into()));
            (Vec::new(), true)
        }
        Ok(Some(list)) => {
            reporter.emit(3, F3, PhaseState::Completada, Some(format!("{} equipo(s) registrados", list.len())));
            (list, true)
        }
        Err(err) => {
            let msg = format!(
                "{INVENTORY_FILE} no es válido ({err}). No se modificó el archivo; revísalo o regístralo de nuevo."
            );
            reporter.emit(3, F3, PhaseState::Advertencia, Some(msg.clone()));
            advertencias.push(msg);
            (Vec::new(), false)
        }
    };

    // Fase 4: preferencias.
    const F4: &str = "Cargando preferencias";
    reporter.emit(4, F4, PhaseState::EnCurso, None);
    let preferencias = match read_json::<Preferences>(&data_dir.join(PREFERENCES_FILE)).await {
        Ok(None) => {
            reporter.emit(4, F4, PhaseState::Completada, Some("Valores predeterminados".into()));
            Preferences::default()
        }
        Ok(Some(mut prefs)) => {
            // Valor predeterminado de versiones anteriores: se sustituye por el genérico.
            if prefs.usuario_predeterminado == "adminlab" {
                prefs.usuario_predeterminado = Preferences::default().usuario_predeterminado;
            }
            reporter.emit(4, F4, PhaseState::Completada, Some("Preferencias guardadas".into()));
            prefs
        }
        Err(err) => {
            let msg = format!("{PREFERENCES_FILE} no es válido ({err}). Se usan valores predeterminados.");
            reporter.emit(4, F4, PhaseState::Advertencia, Some(msg.clone()));
            advertencias.push(msg);
            Preferences::default()
        }
    };

    // Fase 5: carpeta local de trabajo del estudiante.
    const F5: &str = "Comprobando carpeta local de trabajo";
    reporter.emit(5, F5, PhaseState::EnCurso, None);
    let carpeta_local_disponible = match &preferencias.carpeta_local {
        None => {
            reporter.emit(5, F5, PhaseState::Completada, Some("Sin configurar".into()));
            None
        }
        Some(path) => {
            let ok = tokio::fs::metadata(path).await.map(|m| m.is_dir()).unwrap_or(false);
            if ok {
                reporter.emit(5, F5, PhaseState::Completada, Some(format!("Disponible: {path}")));
            } else {
                let msg = format!("La carpeta local {path} no existe o no es accesible. Elige otra en Equipos y conexiones.");
                reporter.emit(5, F5, PhaseState::Advertencia, Some(msg.clone()));
                advertencias.push(msg);
            }
            Some(ok)
        }
    };

    // Huellas SSH aceptadas previamente (no son secretos).
    let known_hosts = match read_json::<std::collections::HashMap<String, String>>(&data_dir.join(KNOWN_HOSTS_FILE)).await {
        Ok(map) => map.unwrap_or_default(),
        Err(err) => {
            advertencias.push(format!("{KNOWN_HOSTS_FILE} no es válido ({err}); se pedirá confirmar las huellas de nuevo."));
            Default::default()
        }
    };
    *store.known_hosts.lock().map_err(|e| e.to_string())? = known_hosts;

    *store.data_dir.lock().map_err(|e| e.to_string())? = Some(data_dir.clone());
    *store.devices.lock().map_err(|e| e.to_string())? = equipos.clone();
    *store.preferences.lock().map_err(|e| e.to_string())? = preferencias.clone();

    let summary = InitSummary {
        carpeta_datos: data_dir.display().to_string(),
        equipos,
        inventario_valido,
        preferencias,
        carpeta_local_disponible,
        advertencias,
    };
    Ok(OperationResult::completed("local", summary, elapsed_ms(start)))
}

async fn probe_write(dir: &Path) -> Result<(), String> {
    let probe: PathBuf = dir.join(".noctis-prueba-escritura");
    tokio::fs::write(&probe, b"noctis")
        .await
        .map_err(|err| format!("No se puede escribir en {}: {err}.", dir.display()))?;
    tokio::fs::remove_file(&probe)
        .await
        .map_err(|err| format!("Se escribió pero no se pudo eliminar el archivo de prueba: {err}."))
}

/// Lee un JSON; `Ok(None)` si el archivo no existe.
async fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, String> {
    match tokio::fs::read(path).await {
        Ok(bytes) => serde_json::from_slice(&bytes).map(Some).map_err(|e| e.to_string()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}
