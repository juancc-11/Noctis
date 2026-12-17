//! Comandos expuestos a la interfaz. Todos devuelven el contrato
//! `OperationResult { destino, estado, resultado, error, tiempo }`.

pub mod connection;
pub mod diag32_cmd;
pub mod evidence_cmd;
pub mod files_cmd;
pub mod folders;
pub mod inventory;
pub mod maintenance_cmd;
pub mod monitoring_cmd;
pub mod network_cmd;
pub mod report_cmd;
pub mod services_cmd;
pub mod student;

/// Errores internos (bloqueos envenenados) como texto para la interfaz.
pub(crate) fn lock_err<E: std::fmt::Display>(err: E) -> String {
    format!("Error interno de estado: {err}")
}
