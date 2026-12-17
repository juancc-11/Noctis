//! Consulta del historial local y sincronización de evidencias pendientes.

use std::collections::HashSet;
use std::time::Instant;

use serde::Serialize;
use tauri::State;

use crate::evidence::{self, EvidenceRecord, SyncReport, HISTORY_ARCHIVE_DIR, HISTORY_FILE, PENDING_FILE};
use crate::models::{elapsed_ms, OperationResult};
use crate::session::SessionState;
use crate::store::AppStore;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceOverview {
    /// Registros más recientes primero.
    pub historial: Vec<EvidenceRecord>,
    pub pendientes: Vec<String>,
    pub total: usize,
}

#[tauri::command]
pub async fn get_evidence(limit: Option<usize>, store: State<'_, AppStore>) -> Result<OperationResult<EvidenceOverview>, String> {
    let start = Instant::now();
    let dir = store.data_dir()?;
    let mut historial = evidence::read_jsonl(&dir.join(HISTORY_FILE)).await;
    let pendientes: Vec<String> = evidence::read_jsonl(&dir.join(PENDING_FILE)).await.into_iter().map(|r| r.operacion).collect();
    let pending_set: HashSet<&str> = pendientes.iter().map(String::as_str).collect();
    // El estado actual de cada registro: si ya salió de la cola, quedó escrito en el equipo.
    for rec in historial.iter_mut() {
        if rec.registro == evidence::RegistroEstado::Pendiente && !pending_set.contains(rec.operacion.as_str()) {
            rec.registro = evidence::RegistroEstado::Remoto;
        }
    }
    let total = historial.len();
    historial.reverse();
    historial.truncate(limit.unwrap_or(200));
    Ok(OperationResult::completed("local", EvidenceOverview { historial, pendientes, total }, elapsed_ms(start)))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearHistoryReport {
    pub archivados: usize,
    /// Archivo donde quedaron conservados los registros retirados de la vista.
    pub archivo: Option<String>,
    /// Registros aún pendientes de sincronizar: no se tocan.
    pub pendientes_conservados: usize,
}

/// Limpia la vista del historial local. Los registros se archivan (no se borran): el informe y
/// la cola de pendientes los siguen usando, y `actividad.csv` de los equipos no se modifica.
#[tauri::command]
pub async fn clear_history(confirmado: bool, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<ClearHistoryReport>, String> {
    let start = Instant::now();
    if !confirmado {
        return Ok(OperationResult::failed("local", "Confirma antes de limpiar el historial.", elapsed_ms(start)));
    }
    let dir = store.data_dir()?;
    let pendientes_conservados = evidence::read_jsonl(&dir.join(PENDING_FILE)).await.len();
    let outcome: Result<(usize, Option<String>), String> = async {
        let _guard = store.write_lock.lock().await;
        let current = dir.join(HISTORY_FILE);
        let archivados = evidence::read_jsonl(&current).await.len();
        if archivados == 0 {
            return Ok((0, None));
        }
        let archive_dir = dir.join(HISTORY_ARCHIVE_DIR);
        tokio::fs::create_dir_all(&archive_dir).await.map_err(|e| format!("No se pudo crear {}: {e}", archive_dir.display()))?;
        let target = archive_dir.join(format!("historial_{}.jsonl", chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")));
        tokio::fs::rename(&current, &target).await.map_err(|e| format!("No se pudo archivar el historial: {e}"))?;
        Ok((archivados, Some(target.display().to_string())))
    }
    .await;
    let tiempo = elapsed_ms(start);
    match outcome {
        Ok((archivados, archivo)) => {
            if archivados > 0 {
                let mut rec = EvidenceRecord::new(&session, "Limpiar historial local", "local", None);
                rec.parametros = format!("archivados={archivados}");
                rec.resultado = "completado".into();
                rec.verificado = true;
                rec.evidencia = archivo.clone().map(|a| format!("archivo={a}"));
                evidence::record(&store, &session, rec).await;
            }
            Ok(OperationResult::completed("local", ClearHistoryReport { archivados, archivo, pendientes_conservados }, tiempo))
        }
        Err(e) => Ok(OperationResult::failed("local", e, tiempo)),
    }
}

#[tauri::command]
pub async fn sync_pending_evidence(
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<SyncReport>, String> {
    let start = Instant::now();
    match evidence::sync_pending(&store, &session).await {
        Ok(report) => Ok(OperationResult::completed("laboratorio", report, elapsed_ms(start))),
        Err(e) => Ok(OperationResult::failed("laboratorio", e, elapsed_ms(start))),
    }
}
