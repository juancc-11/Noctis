//! Motor de transferencias medidas (acciones 22, 23 y 31).
//!
//! Indicadores (según la guía del proyecto):
//! - porcentaje = bytes / total × 100; un archivo de 0 B no divide entre cero;
//! - velocidad actual = cambio de bytes en la ventana reciente (≈1 s) / duración de esa ventana;
//! - velocidad promedio = bytes / tiempo transcurrido de transferencia;
//! - ETA = bytes pendientes / velocidad actual; `None` ("calculando") sin medición válida.
//!
//! Las velocidades se informan en bytes por segundo; la interfaz las rotula en MiB/s (÷ 1 048 576).

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

pub const PROGRESS_EVENT: &str = "transfer://chunk-progress";
const CHUNK: usize = 64 * 1024;
const WINDOW: Duration = Duration::from_secs(1);
const EMIT_EVERY: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TransferState {
    Conectando,
    Transfiriendo,
    Verificando,
    Completado,
    Cancelado,
    Error,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferProgress {
    pub id: String,
    pub archivo: String,
    pub equipo: String,
    pub origen: String,
    pub destino: String,
    pub total_bytes: u64,
    pub bytes: u64,
    pub percent: f64,
    pub velocidad_actual_bps: Option<f64>,
    pub velocidad_promedio_bps: Option<f64>,
    pub transcurrido_ms: u64,
    pub eta_ms: Option<u64>,
    pub estado: TransferState,
}

/// Porcentaje sin dividir entre cero: un archivo vacío está al 0 % hasta completarse y al 100 % al final.
pub fn percent(bytes: u64, total: u64, done: bool) -> f64 {
    if total == 0 {
        if done { 100.0 } else { 0.0 }
    } else {
        (bytes as f64 / total as f64 * 100.0).min(100.0)
    }
}

/// Mide la transferencia y produce el estado para la interfaz.
pub struct Meter {
    pub progress: TransferProgress,
    start: Option<Instant>,
    window: VecDeque<(Instant, u64)>,
    last_emit: Option<Instant>,
}

impl Meter {
    pub fn new(id: &str, archivo: &str, equipo: &str, origen: &str, destino: &str, total: u64) -> Self {
        Self {
            progress: TransferProgress {
                id: id.into(),
                archivo: archivo.into(),
                equipo: equipo.into(),
                origen: origen.into(),
                destino: destino.into(),
                total_bytes: total,
                bytes: 0,
                percent: 0.0,
                velocidad_actual_bps: None,
                velocidad_promedio_bps: None,
                transcurrido_ms: 0,
                eta_ms: None,
                estado: TransferState::Conectando,
            },
            start: None,
            window: VecDeque::new(),
            last_emit: None,
        }
    }

    /// Inicio efectivo de la transferencia (después de conectar y abrir los archivos).
    pub fn begin(&mut self) {
        let now = Instant::now();
        self.start = Some(now);
        self.window.push_back((now, 0));
        self.progress.estado = TransferState::Transfiriendo;
    }

    pub fn elapsed(&self) -> Duration {
        self.start.map(|s| s.elapsed()).unwrap_or_default()
    }

    /// Registra bytes; devuelve `true` si conviene emitir un evento (limitado a ~7 por segundo).
    pub fn advance(&mut self, bytes: u64) -> bool {
        let now = Instant::now();
        self.progress.bytes = bytes;
        self.window.push_back((now, bytes));
        while self.window.len() > 2 && self.window.front().is_some_and(|(t, _)| now.duration_since(*t) > WINDOW) {
            self.window.pop_front();
        }
        self.recompute(now, false);
        let due = self.last_emit.is_none_or(|t| now.duration_since(t) >= EMIT_EVERY);
        if due {
            self.last_emit = Some(now);
        }
        due
    }

    fn recompute(&mut self, now: Instant, done: bool) {
        let p = &mut self.progress;
        let elapsed = self.start.map(|s| now.duration_since(s)).unwrap_or_default();
        p.transcurrido_ms = elapsed.as_millis() as u64;
        p.percent = percent(p.bytes, p.total_bytes, done);
        p.velocidad_promedio_bps = (elapsed.as_secs_f64() > 0.0).then(|| p.bytes as f64 / elapsed.as_secs_f64());
        p.velocidad_actual_bps = match (self.window.front(), self.window.back()) {
            (Some((t0, b0)), Some((t1, b1))) if t1.duration_since(*t0) >= Duration::from_millis(200) => {
                Some((b1 - b0) as f64 / t1.duration_since(*t0).as_secs_f64())
            }
            _ => None,
        };
        // Sin medición válida de velocidad, el tiempo restante queda "calculando".
        p.eta_ms = p
            .velocidad_actual_bps
            .filter(|v| *v > 0.0)
            .map(|v| (p.total_bytes.saturating_sub(p.bytes) as f64 / v * 1000.0) as u64);
    }

    pub fn finish_transfer(&mut self) {
        self.recompute(Instant::now(), true);
        self.progress.eta_ms = Some(0);
    }

    pub fn set_state(&mut self, estado: TransferState) {
        self.progress.estado = estado;
    }
}

#[derive(Debug)]
pub enum CopyError {
    Cancelled,
    Io(String),
}

/// Copia `reader` → `writer` en bloques, calcula el SHA-256 de los datos que pasan y llama a
/// `on_progress` con el medidor actualizado. Devuelve (bytes copiados, SHA-256 hexadecimal).
pub async fn copy_measured<R, W, F>(
    reader: &mut R,
    writer: &mut W,
    meter: &mut Meter,
    cancel: &CancellationToken,
    mut on_progress: F,
) -> Result<(u64, String), CopyError>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
    F: FnMut(&TransferProgress),
{
    let mut buf = vec![0u8; CHUNK];
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    meter.begin();
    on_progress(&meter.progress);
    loop {
        if cancel.is_cancelled() {
            return Err(CopyError::Cancelled);
        }
        let n = tokio::select! {
            _ = cancel.cancelled() => return Err(CopyError::Cancelled),
            r = reader.read(&mut buf) => r.map_err(|e| CopyError::Io(e.to_string()))?,
        };
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n]).await.map_err(|e| CopyError::Io(e.to_string()))?;
        hasher.update(&buf[..n]);
        total += n as u64;
        if meter.advance(total) {
            on_progress(&meter.progress);
        }
    }
    writer.flush().await.map_err(|e| CopyError::Io(e.to_string()))?;
    writer.shutdown().await.map_err(|e| CopyError::Io(e.to_string()))?;
    meter.finish_transfer();
    on_progress(&meter.progress);
    Ok((total, hex(&hasher.finalize())))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// SHA-256 de un archivo local (para verificar lo que realmente quedó en disco).
pub async fn sha256_local(path: &std::path::Path) -> Result<String, String> {
    let mut file = tokio::fs::File::open(path).await.map_err(|e| e.to_string())?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; CHUNK];
    loop {
        let n = file.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_file_never_divides_by_zero() {
        assert_eq!(percent(0, 0, false), 0.0);
        assert_eq!(percent(0, 0, true), 100.0);
        assert_eq!(percent(512, 1024, false), 50.0);
        assert!(percent(5, 0, false).is_finite());
    }

    #[tokio::test]
    async fn copies_hashes_and_measures() {
        let data: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        let expected = hex(&Sha256::digest(&data));
        let mut reader = std::io::Cursor::new(data.clone());
        let mut out = Vec::new();
        let mut meter = Meter::new("t1", "datos.bin", "raspi01", "local", "remoto", data.len() as u64);
        let mut events = 0;
        let (n, sha) = copy_measured(&mut reader, &mut out, &mut meter, &CancellationToken::new(), |_| events += 1).await.unwrap();
        assert_eq!(n, data.len() as u64);
        assert_eq!(sha, expected);
        assert_eq!(out, data);
        assert_eq!(meter.progress.percent, 100.0);
        assert!(events >= 2, "al menos inicio y fin");
    }

    #[tokio::test]
    async fn empty_file_completes_at_100() {
        let mut reader = std::io::Cursor::new(Vec::<u8>::new());
        let mut out = Vec::new();
        let mut meter = Meter::new("t2", "vacio.txt", "raspi01", "a", "b", 0);
        let (n, sha) = copy_measured(&mut reader, &mut out, &mut meter, &CancellationToken::new(), |_| {}).await.unwrap();
        assert_eq!(n, 0);
        assert_eq!(sha, "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855", "SHA-256 de 0 bytes");
        assert_eq!(meter.progress.percent, 100.0);
    }

    #[tokio::test]
    async fn cancellation_stops_copy() {
        let token = CancellationToken::new();
        token.cancel();
        let mut reader = std::io::Cursor::new(vec![1u8; 10]);
        let mut out = Vec::new();
        let mut meter = Meter::new("t3", "x", "e", "a", "b", 10);
        assert!(matches!(copy_measured(&mut reader, &mut out, &mut meter, &token, |_| {}).await, Err(CopyError::Cancelled)));
    }

    #[test]
    fn eta_is_calculating_without_measurement() {
        let mut m = Meter::new("t4", "x", "e", "a", "b", 1000);
        m.begin();
        m.advance(10);
        assert_eq!(m.progress.velocidad_actual_bps, None);
        assert_eq!(m.progress.eta_ms, None, "sin medición válida: calculando");
    }
}
