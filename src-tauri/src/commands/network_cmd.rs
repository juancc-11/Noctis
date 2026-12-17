//! Acciones 13, 14 y 15: configuración de red remota, conectividad y puertos autorizados.

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::adapters;
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::netdiag::{self, NetworkConfig, PortState, MIN_TCP_TIMEOUT};
use crate::session::SessionState;
use crate::ssh::ExecError;
use crate::store::AppStore;
use crate::validators;

/// Origen de las pruebas 14 y 15: siempre el equipo del estudiante.
const ORIGEN: &str = "Equipo cliente (este computador)";

struct Target {
    etiqueta: String,
    device_id: Option<String>,
    ip: Ipv4Addr,
}

/// Destino: un equipo del inventario (por id) o una dirección escrita, siempre dentro de la LAN.
async fn resolve_target(store: &AppStore, destino: &str) -> Result<Target, String> {
    let (etiqueta, device_id, host) = match store.device(destino) {
        Ok(d) => (d.nombre.clone(), Some(d.id.clone()), d.direccion.clone()),
        Err(_) => {
            let host = validators::validate_address(destino)?;
            (host.clone(), None, host)
        }
    };
    let ip = netdiag::resolve_ipv4(&host).await?;
    if !netdiag::is_lan(ip) {
        return Err(format!("{ip} no pertenece a tu red local; Noctis solo prueba destinos de la red local."));
    }
    Ok(Target { etiqueta, device_id, ip })
}

// ---------------------------------------------------------------- 13 Configuración de red

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetworkResponse {
    pub fecha: String,
    pub config: NetworkConfig,
    pub instrucciones: Vec<String>,
}

#[tauri::command]
pub async fn query_network(
    device_id: String,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<NetworkResponse>, String> {
    let start = Instant::now();
    let device = match store.device(&device_id) {
        Ok(d) => d,
        Err(e) => return Ok(OperationResult::failed("inventario", e, elapsed_ms(start))),
    };
    let conn = match session.live_connection(&device_id) {
        Ok(c) => c,
        Err(e) => return Ok(OperationResult::failed(device.nombre, e, elapsed_ms(start))),
    };
    let guard = match session.begin_operation(&op_id, &conn) {
        Ok(g) => g,
        Err(e) => return Ok(OperationResult::failed(device.nombre, e, elapsed_ms(start))),
    };
    let cmd = adapters::for_platform(device.sistema).network_config();
    let timeout = Duration::from_millis(store.preferences().timeout_operacion_ms);
    let outcome = match conn.exec_cancellable(&cmd.command, None, timeout, &guard.token).await {
        Ok(out) if out.exit_code == Some(0) => netdiag::parse_network(device.sistema, &out.stdout),
        Ok(out) => Err(format!("El equipo respondió con código {:?}: {}", out.exit_code, if out.stderr.is_empty() { out.stdout } else { out.stderr })),
        Err(ExecError::Timeout) => Err("Sin respuesta dentro del tiempo de espera.".into()),
        Err(e) => Err(e.to_string()),
    };
    drop(guard);

    let mut rec = EvidenceRecord::new(&session, "13 Consultar configuración de red", &device.nombre, Some(&device.id));
    match &outcome {
        Ok(cfg) => {
            rec.resultado = "completado".into();
            rec.verificado = !cfg.interfaces.is_empty();
            rec.evidencia = Some(format!(
                "interfaces={}; ipv4={}",
                cfg.interfaces.len(),
                cfg.interfaces.iter().flat_map(|i| i.ipv4.iter().map(|e| e.ip.clone())).collect::<Vec<_>>().join(" ")
            ));
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;

    let tiempo = elapsed_ms(start);
    Ok(match outcome {
        Ok(config) => OperationResult::completed(
            device.nombre,
            NetworkResponse { fecha: now_rfc3339(), config, instrucciones: vec![cmd.instruccion] },
            tiempo,
        ),
        Err(e) => OperationResult::failed(device.nombre, e, tiempo),
    })
}

// ---------------------------------------------------------------- 14 Conectividad

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConnectivityMethod {
    Icmp,
    Tcp,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attempt {
    pub numero: u8,
    pub respondio: bool,
    pub tiempo_ms: Option<f64>,
    pub detalle: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectivityReport {
    pub destino: String,
    pub ip: String,
    pub origen: String,
    pub metodo: ConnectivityMethod,
    pub descripcion_metodo: String,
    pub puerto: Option<u16>,
    pub intentos: Vec<Attempt>,
    pub enviados: u8,
    pub recibidos: u8,
    pub perdida_pct: f64,
    pub minimo_ms: Option<f64>,
    pub promedio_ms: Option<f64>,
    pub maximo_ms: Option<f64>,
    /// "responde", "parcial" o "sin_respuesta" (nunca "apagado").
    pub estado: String,
    pub interpretacion: String,
    pub cancelada: bool,
    pub fecha: String,
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn test_connectivity(
    destino: String,
    metodo: ConnectivityMethod,
    puerto: Option<u16>,
    intentos: u8,
    timeout_ms: u64,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<ConnectivityReport>, String> {
    let start = Instant::now();
    let fail = |msg: String| Ok(OperationResult::failed(destino.clone(), msg, elapsed_ms(start)));
    if !(1..=10).contains(&intentos) {
        return fail("El número de intentos debe estar entre 1 y 10.".into());
    }
    let min_timeout = if metodo == ConnectivityMethod::Tcp { MIN_TCP_TIMEOUT.as_millis() as u64 } else { 500 };
    if !(min_timeout..=10_000).contains(&timeout_ms) {
        return fail(format!("El tiempo de espera debe estar entre {:.1} y 10 s.", min_timeout as f64 / 1000.0));
    }
    let target = match resolve_target(&store, &destino).await {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let port = match metodo {
        ConnectivityMethod::Icmp => None,
        ConnectivityMethod::Tcp => {
            let default = target.device_id.as_deref().and_then(|id| store.device(id).ok()).map(|d| d.puerto_ssh).unwrap_or(22);
            match validators::validate_port(puerto.unwrap_or(default)) {
                Ok(p) => Some(p),
                Err(e) => return fail(e),
            }
        }
    };
    let guard = match session.begin_local_operation(&op_id) {
        Ok(g) => g,
        Err(e) => return fail(e),
    };
    let timeout = Duration::from_millis(timeout_ms);
    let mut attempts = Vec::new();
    for numero in 1..=intentos {
        if guard.token.is_cancelled() {
            break;
        }
        let attempt = match metodo {
            ConnectivityMethod::Icmp => {
                let probe = tokio::select! {
                    _ = guard.token.cancelled() => break,
                    p = netdiag::icmp_probe(target.ip, timeout) => p,
                };
                Attempt { numero, respondio: probe.respondio, tiempo_ms: probe.tiempo_ms, detalle: probe.detalle }
            }
            ConnectivityMethod::Tcp => {
                let probe = tokio::select! {
                    _ = guard.token.cancelled() => break,
                    p = netdiag::tcp_probe(target.ip, port.unwrap_or(22), timeout) => p,
                };
                // Para conectividad, aceptada o rechazada prueban que el equipo responde.
                let respondio = matches!(probe.estado, PortState::Aceptada | PortState::Rechazada);
                let detalle = Some(match probe.estado {
                    PortState::Aceptada => "conexión aceptada".to_string(),
                    PortState::Rechazada => "conexión rechazada (el equipo respondió)".to_string(),
                    _ => probe.detalle.unwrap_or_else(|| "sin respuesta".into()),
                });
                Attempt { numero, respondio, tiempo_ms: probe.tiempo_ms, detalle }
            }
        };
        attempts.push(attempt);
        if numero < intentos {
            tokio::select! {
                _ = guard.token.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            }
        }
    }
    let cancelada = guard.token.is_cancelled();
    drop(guard);

    let times: Vec<f64> = attempts.iter().filter_map(|a| a.tiempo_ms.filter(|_| a.respondio)).collect();
    let enviados = attempts.len() as u8;
    let recibidos = attempts.iter().filter(|a| a.respondio).count() as u8;
    let estado = if recibidos == 0 { "sin_respuesta" } else if recibidos < enviados { "parcial" } else { "responde" };
    let descripcion_metodo = match (metodo, port) {
        (ConnectivityMethod::Icmp, _) => "Eco ICMP (ping) enviado desde este computador".to_string(),
        (ConnectivityMethod::Tcp, Some(p)) => format!("Conexión TCP al puerto {p} (mide el establecimiento de la conexión)"),
        (ConnectivityMethod::Tcp, None) => "Conexión TCP".to_string(),
    };
    let interpretacion = match (estado, metodo) {
        ("responde", _) => format!("{} respondió a todos los intentos.", target.etiqueta),
        ("parcial", _) => format!("{} respondió a {recibidos} de {enviados} intentos: hay pérdida de paquetes.", target.etiqueta),
        (_, ConnectivityMethod::Icmp) => format!(
            "Sin respuesta al eco ICMP. Esto no prueba que {} esté apagado: puede bloquear el ping. Prueba el método TCP con un puerto conocido.",
            target.etiqueta
        ),
        _ => format!("Sin respuesta en el puerto indicado. No prueba que {} esté apagado: el puerto puede estar filtrado.", target.etiqueta),
    };
    let report = ConnectivityReport {
        destino: target.etiqueta.clone(),
        ip: target.ip.to_string(),
        origen: ORIGEN.into(),
        metodo,
        descripcion_metodo,
        puerto: port,
        enviados,
        recibidos,
        perdida_pct: if enviados > 0 { 100.0 * f64::from(enviados - recibidos) / f64::from(enviados) } else { 0.0 },
        minimo_ms: times.iter().copied().reduce(f64::min),
        promedio_ms: (!times.is_empty()).then(|| times.iter().sum::<f64>() / times.len() as f64),
        maximo_ms: times.iter().copied().reduce(f64::max),
        intentos: attempts,
        estado: estado.into(),
        interpretacion,
        cancelada,
        fecha: now_rfc3339(),
    };

    let mut rec = EvidenceRecord::new(&session, "14 Probar conectividad", &target.etiqueta, None);
    rec.origen = Some(ORIGEN.into());
    rec.destino = Some(match port {
        Some(p) => format!("{}:{p}", target.ip),
        None => target.ip.to_string(),
    });
    rec.parametros = format!("metodo={:?}; intentos={intentos}; espera_ms={timeout_ms}", metodo).to_lowercase();
    rec.resultado = if cancelada { "cancelado".into() } else { report.estado.clone() };
    rec.verificado = !cancelada;
    rec.evidencia = Some(format!(
        "recibidos={}/{}; promedio_ms={}",
        report.recibidos,
        report.enviados,
        report.promedio_ms.map_or("n/d".into(), |v| format!("{v:.2}"))
    ));
    evidence::record(&store, &session, rec).await;

    Ok(OperationResult::completed(target.etiqueta, report, elapsed_ms(start)))
}

// ---------------------------------------------------------------- 15 Puerto autorizado

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortReport {
    pub destino: String,
    pub ip: String,
    pub puerto: u16,
    pub estado: PortState,
    pub tiempo_ms: Option<f64>,
    pub espera_ms: u64,
    pub interpretacion: String,
    pub fecha: String,
}

#[tauri::command]
pub async fn check_port(
    destino: String,
    puerto: u16,
    timeout_ms: u64,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<PortReport>, String> {
    let start = Instant::now();
    let fail = |msg: String| Ok(OperationResult::failed(destino.clone(), msg, elapsed_ms(start)));
    let port = match validators::validate_port(puerto) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    let min = MIN_TCP_TIMEOUT.as_millis() as u64;
    if !(min..=15_000).contains(&timeout_ms) {
        return fail(format!("El tiempo de espera debe estar entre {} y 15 s.", min / 1000));
    }
    let target = match resolve_target(&store, &destino).await {
        Ok(t) => t,
        Err(e) => return fail(e),
    };
    let probe = netdiag::tcp_probe(target.ip, port, Duration::from_millis(timeout_ms)).await;
    let interpretacion = match probe.estado {
        PortState::Aceptada => format!("Conexión aceptada: un proceso escucha en {}:{port}. El número de puerto no identifica qué servicio es; consúltalo en el equipo.", target.ip),
        PortState::Rechazada => format!("Conexión rechazada: {} respondió, pero ningún proceso escucha en el puerto {port}.", target.etiqueta),
        PortState::SinRespuesta => format!("Resultado indeterminado: sin respuesta en {:.1} s. El puerto puede estar filtrado por un firewall o el equipo no es accesible.", timeout_ms as f64 / 1000.0),
        PortState::Inalcanzable => "Resultado indeterminado: la red local no encontró ruta hacia el destino.".into(),
    };
    let report = PortReport {
        destino: target.etiqueta.clone(),
        ip: target.ip.to_string(),
        puerto: port,
        estado: probe.estado,
        tiempo_ms: probe.tiempo_ms,
        espera_ms: timeout_ms,
        interpretacion,
        fecha: now_rfc3339(),
    };

    let mut rec = EvidenceRecord::new(&session, "15 Comprobar puerto autorizado", &target.etiqueta, None);
    rec.origen = Some(ORIGEN.into());
    rec.destino = Some(format!("{}:{port}", target.ip));
    rec.parametros = format!("puerto={port}; espera_ms={timeout_ms}");
    rec.resultado = format!("{:?}", probe.estado).to_lowercase();
    rec.verificado = matches!(probe.estado, PortState::Aceptada | PortState::Rechazada);
    rec.evidencia = probe.tiempo_ms.map(|t| format!("tiempo_ms={t:.2}"));
    rec.error = probe.detalle;
    evidence::record(&store, &session, rec).await;

    Ok(OperationResult::completed(target.etiqueta, report, elapsed_ms(start)))
}

// ---------------------------------------------------------------- 1 Diagnóstico rápido

pub const SCAN_EVENT: &str = "diag://scan-step";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanResult {
    pub device_id: String,
    pub equipo: String,
    pub ip: Option<String>,
    pub puerto: u16,
    /// Disponibilidad de red: disponible, rechazado, sin_respuesta o inalcanzable.
    pub red: crate::ssh::NetworkState,
    pub tiempo_ms: Option<f64>,
    pub detalle: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStep {
    pub completados: usize,
    pub total: usize,
    pub percent: f64,
    pub resultado: ScanResult,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuickDiagReport {
    pub resultados: Vec<ScanResult>,
    pub cancelado: bool,
    pub fecha: String,
}

/// Comprueba en paralelo la disponibilidad de red de todos los equipos del inventario
/// (conexión TCP a su puerto SSH) y emite `diag://scan-step` al terminar cada uno.
#[tauri::command]
pub async fn quick_diagnosis(
    op_id: String,
    app: tauri::AppHandle,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<QuickDiagReport>, String> {
    use crate::ssh::NetworkState;
    use tauri::Emitter;

    let start = Instant::now();
    let devices = store.devices();
    if devices.is_empty() {
        return Ok(OperationResult::failed("laboratorio", "No hay equipos registrados en el inventario.", elapsed_ms(start)));
    }
    let guard = match session.begin_local_operation(&op_id) {
        Ok(g) => g,
        Err(e) => return Ok(OperationResult::failed("laboratorio", e, elapsed_ms(start))),
    };
    let timeout = Duration::from_millis(store.preferences().timeout_conexion_ms).max(MIN_TCP_TIMEOUT);
    let total = devices.len();

    let mut tasks = tokio::task::JoinSet::new();
    for d in devices {
        tasks.spawn(async move {
            let base = |red, ip: Option<String>, tiempo_ms, detalle| ScanResult {
                device_id: d.id.clone(),
                equipo: d.nombre.clone(),
                ip,
                puerto: d.puerto_ssh,
                red,
                tiempo_ms,
                detalle,
            };
            match netdiag::resolve_ipv4(&d.direccion).await {
                Err(e) => base(NetworkState::Inalcanzable, None, None, Some(e)),
                Ok(ip) => {
                    let probe = netdiag::tcp_probe(ip, d.puerto_ssh, timeout).await;
                    let red = match probe.estado {
                        PortState::Aceptada => NetworkState::Disponible,
                        PortState::Rechazada => NetworkState::Rechazado,
                        PortState::SinRespuesta => NetworkState::SinRespuesta,
                        PortState::Inalcanzable => NetworkState::Inalcanzable,
                    };
                    base(red, Some(ip.to_string()), probe.tiempo_ms, probe.detalle)
                }
            }
        });
    }

    let mut resultados = Vec::new();
    loop {
        let next = tokio::select! {
            _ = guard.token.cancelled() => break,
            n = tasks.join_next() => n,
        };
        let Some(joined) = next else { break };
        if let Ok(resultado) = joined {
            resultados.push(resultado.clone());
            let completados = resultados.len();
            let _ = app.emit(
                SCAN_EVENT,
                ScanStep { completados, total, percent: completados as f64 * 100.0 / total as f64, resultado },
            );
        }
    }
    let cancelado = guard.token.is_cancelled();
    tasks.abort_all();
    drop(guard);
    resultados.sort_by(|a, b| a.equipo.cmp(&b.equipo));

    let mut rec = EvidenceRecord::new(&session, "1 Diagnóstico rápido de equipos", "laboratorio", None);
    rec.origen = Some("Equipo cliente (este computador)".into());
    rec.parametros = format!("equipos={total}; metodo=tcp_puerto_ssh; espera_ms={}", timeout.as_millis());
    rec.resultado = if cancelado { "cancelado" } else { "completado" }.into();
    rec.verificado = !cancelado && resultados.len() == total;
    rec.evidencia = Some(
        resultados
            .iter()
            .map(|r| format!("{}={:?}", r.equipo, r.red).to_lowercase())
            .collect::<Vec<_>>()
            .join("; "),
    );
    evidence::record(&store, &session, rec).await;

    let report = QuickDiagReport { resultados, cancelado, fecha: now_rfc3339() };
    let tiempo = elapsed_ms(start);
    Ok(if cancelado {
        OperationResult::failed_with("laboratorio", report, "Diagnóstico cancelado.", tiempo)
    } else {
        OperationResult::completed("laboratorio", report, tiempo)
    })
}
