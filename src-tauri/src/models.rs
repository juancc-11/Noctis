use serde::{Deserialize, Serialize};

/// Estado final de una operación. Se serializa en minúsculas para el frontend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OperationStatus {
    Pendiente,
    Ejecutando,
    Completado,
    Fallido,
    Cancelado,
}

/// Contrato obligatorio de toda operación backend:
/// destino, estado, resultado, error y tiempo (duración en milisegundos).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OperationResult<T> {
    pub destino: String,
    pub estado: OperationStatus,
    pub resultado: Option<T>,
    pub error: Option<String>,
    pub tiempo: u64,
}

impl<T> OperationResult<T> {
    pub fn completed(destino: impl Into<String>, resultado: T, tiempo: u64) -> Self {
        Self {
            destino: destino.into(),
            estado: OperationStatus::Completado,
            resultado: Some(resultado),
            error: None,
            tiempo,
        }
    }

    /// Fallo que conserva un resultado parcial (p. ej. estado de red aunque falle la autenticación).
    pub fn failed_with(destino: impl Into<String>, resultado: T, error: impl Into<String>, tiempo: u64) -> Self {
        Self {
            destino: destino.into(),
            estado: OperationStatus::Fallido,
            resultado: Some(resultado),
            error: Some(error.into()),
            tiempo,
        }
    }

    pub fn failed(destino: impl Into<String>, error: impl Into<String>, tiempo: u64) -> Self {
        Self {
            destino: destino.into(),
            estado: OperationStatus::Fallido,
            resultado: None,
            error: Some(error.into()),
            tiempo,
        }
    }
}

/// Milisegundos transcurridos desde `start`, acotados a u64.
pub fn elapsed_ms(start: std::time::Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
