//! Acciones 2 y 8 a 12: consultas de monitoreo con intervalo de muestreo, tiempo de espera
//! y cancelación por operación. Los valores provienen siempre del equipo remoto.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::State;
use tokio_util::sync::CancellationToken;

use crate::adapters::{self, RemoteCommand};
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::monitoring::{self, CpuReading, DeviceInfo, Disk, MemoryReading, ProcessList};
use crate::session::{Connection, SessionState};
use crate::ssh::ExecError;
use crate::store::AppStore;

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MonitorKind {
    Info,
    Cpu,
    Memoria,
    Almacenamiento,
    Procesos,
    /// CPU + RAM + almacenamiento en paralelo (resumen del panel principal).
    Resumen,
}

impl MonitorKind {
    fn action(self) -> &'static str {
        match self {
            MonitorKind::Info => "8 Consultar información del equipo",
            MonitorKind::Cpu => "9 Consultar uso de CPU",
            MonitorKind::Memoria => "10 Consultar uso de RAM",
            MonitorKind::Almacenamiento => "11 Consultar almacenamiento",
            MonitorKind::Procesos => "12 Consultar procesos",
            MonitorKind::Resumen => "2 Resumen de recursos",
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MonitorResponse {
    pub fecha: String,
    pub muestreo_ms: u64,
    pub info: Option<DeviceInfo>,
    pub cpu: Option<CpuReading>,
    pub memoria: Option<MemoryReading>,
    pub almacenamiento: Option<Vec<Disk>>,
    pub procesos: Option<ProcessList>,
    /// Instrucciones reales enviadas al equipo.
    pub instrucciones: Vec<String>,
    /// Errores por consulta (un resumen puede fallar parcialmente).
    pub errores: Vec<String>,
}

/// Ejecuta una consulta y devuelve la salida estándar o un error comprensible.
async fn run(conn: &Connection, cmd: &RemoteCommand, timeout: Duration, cancel: &CancellationToken) -> Result<String, String> {
    match conn.exec_cancellable(&cmd.command, cmd.stdin.as_deref(), timeout, cancel).await {
        Ok(out) if out.exit_code == Some(0) => Ok(out.stdout),
        Ok(out) => Err(format!(
            "El equipo respondió con código {}: {}",
            out.exit_code.map_or("desconocido".into(), |c| c.to_string()),
            first_line(if out.stderr.is_empty() { &out.stdout } else { &out.stderr })
        )),
        Err(ExecError::Timeout) => Err(format!("Sin respuesta en {:.1} s (tiempo de espera agotado).", timeout.as_secs_f32())),
        Err(e) => Err(e.to_string()),
    }
}

fn first_line(text: &str) -> &str {
    text.lines().find(|l| !l.trim().is_empty()).unwrap_or("sin detalle")
}

#[tauri::command]
pub async fn query_monitor(
    device_id: String,
    tipo: MonitorKind,
    op_id: String,
    muestreo_ms: Option<u64>,
    registrar: bool,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<MonitorResponse>, String> {
    let start = Instant::now();
    let device = match store.device(&device_id) {
        Ok(d) => d,
        Err(e) => return Ok(OperationResult::failed("inventario", e, elapsed_ms(start))),
    };
    let destino = device.nombre.clone();
    let conn: Arc<Connection> = match session.live_connection(&device_id) {
        Ok(c) => c,
        Err(e) => return Ok(OperationResult::failed(destino, e, elapsed_ms(start))),
    };
    let sample = muestreo_ms.unwrap_or(1000);
    if !(250..=10_000).contains(&sample) {
        return Ok(OperationResult::failed(destino, "El intervalo de muestreo debe estar entre 0,25 y 10 s.", elapsed_ms(start)));
    }
    let guard = match session.begin_operation(&op_id, &conn) {
        Ok(g) => g,
        Err(e) => return Ok(OperationResult::failed(destino, e, elapsed_ms(start))),
    };
    let prefs = store.preferences();
    // El muestreo forma parte de la consulta: se suma al tiempo de espera configurado.
    // Procesos recorre todo el sistema y en Windows compila
    // un ayudante: con el equipo ocupado pueden tardar más que una consulta simple.
    let base_ms = if tipo == MonitorKind::Procesos { prefs.timeout_operacion_ms.max(30_000) } else { prefs.timeout_operacion_ms };
    let timeout = Duration::from_millis(base_ms + sample);
    let adapter = adapters::for_platform(device.sistema);
    let platform = device.sistema;
    let cancel = &guard.token;
    let mut resp = MonitorResponse { muestreo_ms: sample, ..Default::default() };

    macro_rules! query {
        ($cmd:expr, $parse:path) => {{
            let cmd = $cmd;
            resp.instrucciones.push(cmd.instruccion.clone());
            run(&conn, &cmd, timeout, cancel).await.and_then(|out| $parse(platform, &out))
        }};
    }

    match tipo {
        MonitorKind::Info => match query!(adapter.device_info(), monitoring::parse_info) {
            Ok(v) => resp.info = Some(v),
            Err(e) => resp.errores.push(format!("Información: {e}")),
        },
        MonitorKind::Cpu => match query!(adapter.cpu(sample), monitoring::parse_cpu) {
            Ok(v) => resp.cpu = Some(v),
            Err(e) => resp.errores.push(format!("CPU: {e}")),
        },
        MonitorKind::Memoria => match query!(adapter.memory(), monitoring::parse_memory) {
            Ok(v) => resp.memoria = Some(v),
            Err(e) => resp.errores.push(format!("RAM: {e}")),
        },
        MonitorKind::Almacenamiento => match query!(adapter.storage(), monitoring::parse_storage) {
            Ok(v) => resp.almacenamiento = Some(v),
            Err(e) => resp.errores.push(format!("Almacenamiento: {e}")),
        },
        MonitorKind::Procesos => match query!(adapter.processes(sample), monitoring::parse_processes) {
            Ok(v) => resp.procesos = Some(v),
            Err(e) => resp.errores.push(format!("Procesos: {e}")),
        },
        MonitorKind::Resumen => {
            // Tres canales SSH en paralelo sobre la misma sesión.
            let (cpu_cmd, mem_cmd, disk_cmd) = (adapter.cpu(sample), adapter.memory(), adapter.storage());
            resp.instrucciones.extend([cpu_cmd.instruccion.clone(), mem_cmd.instruccion.clone(), disk_cmd.instruccion.clone()]);
            let (cpu, mem, disk) = tokio::join!(
                run(&conn, &cpu_cmd, timeout, cancel),
                run(&conn, &mem_cmd, timeout, cancel),
                run(&conn, &disk_cmd, timeout, cancel),
            );
            match cpu.and_then(|o| monitoring::parse_cpu(platform, &o)) {
                Ok(v) => resp.cpu = Some(v),
                Err(e) => resp.errores.push(format!("CPU: {e}")),
            }
            match mem.and_then(|o| monitoring::parse_memory(platform, &o)) {
                Ok(v) => resp.memoria = Some(v),
                Err(e) => resp.errores.push(format!("RAM: {e}")),
            }
            match disk.and_then(|o| monitoring::parse_storage(platform, &o)) {
                Ok(v) => resp.almacenamiento = Some(v),
                Err(e) => resp.errores.push(format!("Almacenamiento: {e}")),
            }
        }
    }
    let cancelled = guard.token.is_cancelled();
    drop(guard);
    resp.fecha = now_rfc3339();

    let got_data = resp.info.is_some() || resp.cpu.is_some() || resp.memoria.is_some() || resp.almacenamiento.is_some() || resp.procesos.is_some();
    if registrar || !got_data {
        // Las consultas automáticas exitosas no se registran una por una; los fallos siempre.
        let mut rec = EvidenceRecord::new(&session, tipo.action(), &device.nombre, Some(&device.id));
        rec.parametros = format!("muestreo_ms={sample}; automatica={}", !registrar);
        rec.resultado = if cancelled { "cancelado" } else if resp.errores.is_empty() { "completado" } else { "fallido" }.into();
        // Verificada: datos coherentes (porcentajes en rango y usado ≤ total).
        rec.verificado = resp.errores.is_empty() && is_consistent(&resp);
        rec.error = (!resp.errores.is_empty()).then(|| resp.errores.join(" | "));
        rec.evidencia = Some(summary(&resp));
        evidence::record(&store, &session, rec).await;
    }

    let tiempo = elapsed_ms(start);
    if cancelled {
        return Ok(OperationResult::failed_with(destino, resp, "Consulta cancelada.", tiempo));
    }
    if resp.errores.is_empty() {
        Ok(OperationResult::completed(destino, resp, tiempo))
    } else {
        let msg = resp.errores.join(" · ");
        Ok(OperationResult::failed_with(destino, resp, msg, tiempo))
    }
}

fn is_consistent(r: &MonitorResponse) -> bool {
    let cpu_ok = r.cpu.as_ref().is_none_or(|c| (0.0..=100.0).contains(&c.porcentaje));
    let mem_ok = r.memoria.as_ref().is_none_or(|m| m.disponible <= m.total);
    let disk_ok = r.almacenamiento.as_ref().is_none_or(|d| d.iter().all(|x| x.usado <= x.total));
    cpu_ok && mem_ok && disk_ok
}

fn summary(r: &MonitorResponse) -> String {
    let mut parts = Vec::new();
    if let Some(i) = &r.info {
        parts.push(format!("sistema={}", i.sistema.as_deref().unwrap_or("no disponible")));
    }
    if let Some(c) = &r.cpu {
        parts.push(format!("cpu={:.1}% en {} ms", c.porcentaje, c.intervalo_ms));
    }
    if let Some(m) = &r.memoria {
        parts.push(format!("ram_usada={} de {} bytes", m.usada, m.total));
    }
    if let Some(d) = &r.almacenamiento {
        parts.push(format!("unidades={}", d.len()));
    }
    if let Some(p) = &r.procesos {
        parts.push(format!("procesos={}", p.procesos.len()));
    }
    parts.join("; ")
}

#[tauri::command]
pub fn cancel_operation(op_id: String, session: State<'_, SessionState>) -> bool {
    session.cancel_operation(&op_id)
}
