//! Acciones 4 y 5: establecer y cerrar una conexión autenticada (SSH o PSRP/WinRM).
//! Se distingue red (TCP), huella del servidor, autenticación y verificación del destino.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::lock_err;
use crate::adapters;
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::psrp::{PsrpClient, PsrpConnectError, PsrpParams};
use crate::session::{Connection, SessionState, Transport};
use crate::ssh::{self, ConnectError, ConnectParams, HostKeyPolicy, HostKeyState, NetworkState};
use crate::local_bridge::{self, LocalBridge};
use crate::store::{host_key_id, write_json_atomic, AppStore, Device, Platform, Protocolo, INVENTORY_FILE, KNOWN_HOSTS_FILE};
use crate::validators;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionInfo {
    pub device_id: String,
    pub usuario: String,
    pub conectado_desde: String,
    pub hostname_remoto: String,
    pub huella: String,
    /// Protocolo de la sesión: «SSH» o «PSRP/WinRM».
    pub protocolo: String,
    pub activa: bool,
    pub operaciones_en_curso: usize,
    pub carpeta_lista: bool,
    pub advertencias: Vec<String>,
}

impl ConnectionInfo {
    fn from(conn: &Connection) -> Self {
        Self {
            device_id: conn.device_id.clone(),
            usuario: conn.user.clone(),
            conectado_desde: conn.connected_at.clone(),
            hostname_remoto: conn.remote_hostname.clone(),
            huella: conn.fingerprint.clone(),
            protocolo: conn.transport.protocol_label().to_string(),
            activa: conn.is_alive(),
            operaciones_en_curso: conn.in_flight.load(Ordering::SeqCst),
            carpeta_lista: conn.folder_ready.load(Ordering::SeqCst),
            advertencias: conn.warnings.clone(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ConnectReport {
    /// `None` si no se llegó a probar la red (p. ej. falta el estudiante).
    pub red: Option<NetworkState>,
    pub huella: Option<String>,
    pub estado_huella: Option<HostKeyState>,
    pub autenticado: bool,
    pub hostname_remoto: Option<String>,
    pub sistema_remoto: Option<String>,
    pub destino_verificado: bool,
    pub instruccion_verificacion: Option<String>,
    pub advertencias: Vec<String>,
    pub conexion: Option<ConnectionInfo>,
}

#[tauri::command]
pub async fn connect_device(
    device_id: String,
    usuario: String,
    contrasena: String,
    aceptar_huella: Option<String>,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<ConnectReport>, String> {
    let start = Instant::now();
    // La contraseña pasa a memoria que se borra al liberarse.
    let password = Zeroizing::new(contrasena);
    let report = ConnectReport::default();

    let device = match store.device(&device_id) {
        Ok(d) => d,
        Err(e) => return Ok(OperationResult::failed("inventario", e, elapsed_ms(start))),
    };
    let destino = device.nombre.clone();
    if let Err(e) = session.require_student() {
        return Ok(OperationResult::failed_with(destino, report, e, elapsed_ms(start)));
    }
    let user = match validators::validate_username(&usuario) {
        Ok(u) => u,
        Err(e) => return Ok(OperationResult::failed_with(destino, report, e, elapsed_ms(start))),
    };
    if password.is_empty() {
        return Ok(OperationResult::failed_with(destino, report, "Escribe la contraseña de la cuenta.", elapsed_ms(start)));
    }
    if user.contains('\\') && device.sistema == Platform::Linux {
        return Ok(OperationResult::failed_with(destino, report, "Las cuentas de Linux no llevan equipo ni dominio: escribe solo el usuario (p. ej. semestral).", elapsed_ms(start)));
    }
    if let Some(existing) = session.connection(&device_id) {
        if existing.is_alive() {
            return Ok(OperationResult::failed_with(destino, report, "Ya hay una sesión activa con este equipo.", elapsed_ms(start)));
        }
        // Sesión perdida: se descarta antes de reconectar.
        session.connections.lock().map_err(lock_err)?.remove(&device_id);
    }

    establish(&store, &session, device, user, password, aceptar_huella, None, start, report).await
}

/// Conexión, verificación del destino y registro, común a los equipos del inventario y al
/// puente local. `fixed_fingerprint`: huella conocida de antemano (puente local), que no se guarda.
#[allow(clippy::too_many_arguments)]
async fn establish(
    store: &AppStore,
    session: &SessionState,
    device: Device,
    user: String,
    password: Zeroizing<String>,
    aceptar_huella: Option<String>,
    fixed_fingerprint: Option<String>,
    start: Instant,
    mut report: ConnectReport,
) -> Result<OperationResult<ConnectReport>, String> {
    let destino = device.nombre.clone();
    let prefs = store.preferences();
    let connect_timeout = Duration::from_millis(prefs.timeout_conexion_ms);

    let mut rec = EvidenceRecord::new(session, "4 Establecer conexión autenticada", &device.nombre, Some(&device.id));
    rec.destino = Some(format!("{}:{}", device.direccion, device.puerto_ssh));
    rec.parametros = format!("usuario={user}; protocolo={}; sistema={}", device.protocolo.label(), device.sistema.label());

    let (transport, fingerprint) = match device.protocolo {
        Protocolo::Ssh => {
            let key_id = host_key_id(&device);
            let persist_key = fixed_fingerprint.is_none();
            let expected = match fixed_fingerprint {
                Some(f) => Some(f),
                None => store.known_hosts.lock().map_err(lock_err)?.get(&key_id).cloned(),
            };
            let params = ConnectParams {
                host: device.direccion.clone(),
                port: device.puerto_ssh,
                user: user.clone(),
                password: password.clone(),
                timeout: connect_timeout,
                policy: HostKeyPolicy { expected, accept: aceptar_huella.clone() },
            };
            let connected = match ssh::connect(params).await {
                Ok(c) => c,
                Err(err) => {
                    let msg = describe_connect_error(&err, &device.direccion, device.puerto_ssh, prefs.timeout_conexion_ms, &mut report);
                    rec.resultado = "fallido".into();
                    rec.error = Some(msg.clone());
                    // Una huella sin confirmar no es un fallo del equipo: se registra igualmente como intento.
                    evidence::record(store, session, rec).await;
                    return Ok(OperationResult::failed_with(destino, report, msg, elapsed_ms(start)));
                }
            };
            report.huella = Some(connected.fingerprint.clone());
            report.estado_huella = Some(connected.host_key_state);

            // Guardar la huella confirmada por el usuario (primer uso).
            if persist_key && connected.host_key_state == HostKeyState::NuevaAceptada {
                let snapshot = {
                    let mut hosts = store.known_hosts.lock().map_err(lock_err)?;
                    hosts.insert(key_id, connected.fingerprint.clone());
                    hosts.clone()
                };
                if let Ok(dir) = store.data_dir() {
                    let _guard = store.write_lock.lock().await;
                    if let Err(e) = write_json_atomic(&dir.join(KNOWN_HOSTS_FILE), &snapshot).await {
                        report.advertencias.push(format!("La huella no se pudo guardar: {e}"));
                    }
                }
            }
            (Transport::Ssh(connected.handle), connected.fingerprint)
        }
        Protocolo::Winrm => {
            let params = PsrpParams {
                host: device.direccion.clone(),
                port: device.puerto_ssh,
                user: user.clone(),
                password: password.clone(),
                timeout: connect_timeout,
            };
            match PsrpClient::connect(params).await {
                Ok(client) => (Transport::Psrp(client), String::new()),
                Err(err) => {
                    let msg = describe_psrp_error(&err, &device.direccion, device.puerto_ssh, prefs.timeout_conexion_ms, &mut report);
                    rec.resultado = "fallido".into();
                    rec.error = Some(msg.clone());
                    evidence::record(store, session, rec).await;
                    return Ok(OperationResult::failed_with(destino, report, msg, elapsed_ms(start)));
                }
            }
        }
    };
    report.red = Some(NetworkState::Disponible);
    report.autenticado = true;

    // Verificar que se llegó al destino correcto: nombre del equipo y sistema operativo reales.
    let adapter = adapters::for_platform(device.sistema);
    let identity = adapter.identity();
    report.instruccion_verificacion = Some(identity.instruccion.clone());
    // La primera orden por PSRP incluye el arranque de PowerShell remoto: margen mínimo de 30 s.
    let op_timeout = match device.protocolo {
        Protocolo::Ssh => Duration::from_millis(prefs.timeout_operacion_ms),
        Protocolo::Winrm => Duration::from_millis(prefs.timeout_operacion_ms.max(30_000)),
    };
    let probe_cancel = CancellationToken::new();
    let mut hostname = String::new();
    match transport.exec(&identity.command, identity.stdin.as_deref(), op_timeout, &probe_cancel).await {
        Ok(out) if out.exit_code == Some(0) => {
            let mut lines = out.stdout.lines().map(str::trim).filter(|l| !l.is_empty());
            hostname = lines.next().unwrap_or_default().to_string();
            let os = lines.next().unwrap_or_default().to_string();
            report.hostname_remoto = Some(hostname.clone()).filter(|h| !h.is_empty());
            report.sistema_remoto = Some(os.clone()).filter(|o| !o.is_empty());
            let os_ok = adapter.os_matches(&os);
            if !os_ok {
                report.advertencias.push(format!(
                    "El inventario indica {}, pero el equipo respondió «{}». Revisa el sistema registrado.",
                    device.sistema.label(),
                    if os.is_empty() { "sin datos" } else { &os }
                ));
            }
            if !device.local && !hostname.is_empty() && !hostname.eq_ignore_ascii_case(&device.nombre) {
                report.advertencias.push(format!(
                    "El equipo se identifica como «{hostname}» y en el inventario se llama «{}». Confirma que la IP es la correcta.",
                    device.nombre
                ));
            }
            report.destino_verificado = os_ok;
        }
        Ok(out) => report.advertencias.push(format!(
            "No se pudo verificar la identidad del equipo (código {}): {}",
            out.exit_code.map_or("desconocido".into(), |c| c.to_string()),
            if out.stderr.is_empty() { out.stdout } else { out.stderr }
        )),
        Err(e) => report.advertencias.push(format!("No se pudo verificar la identidad del equipo: {e}")),
    }

    let conn = Arc::new(Connection {
        device_id: device.id.clone(),
        device_name: device.nombre.clone(),
        platform: device.sistema,
        user,
        password,
        transport,
        cancel: CancellationToken::new(),
        in_flight: AtomicUsize::new(0),
        connected_at: now_rfc3339(),
        remote_hostname: hostname,
        fingerprint,
        warnings: report.advertencias.clone(),
        folder_ready: AtomicBool::new(false),
        smb: tokio::sync::OnceCell::new(),
    });
    report.conexion = Some(ConnectionInfo::from(&conn));
    session.connections.lock().map_err(lock_err)?.insert(device.id.clone(), conn);

    rec.resultado = "completado".into();
    rec.verificado = report.destino_verificado;
    rec.evidencia = report.hostname_remoto.as_ref().map(|h| format!("hostname={h}"));
    if !report.advertencias.is_empty() {
        rec.error = Some(report.advertencias.join(" | "));
    }
    evidence::record(store, session, rec).await;

    Ok(OperationResult::completed(destino, report, elapsed_ms(start)))
}

/// Nombre con el que «Este equipo» aparece en el inventario.
pub const LOCAL_DEVICE_NAME: &str = "EsteEquipo";

/// Conecta el propio computador mediante el puente local (sin OpenSSH Server). Crea o actualiza
/// el equipo «EsteEquipo» (127.0.0.1, puerto del puente) y usa credenciales que solo existen en memoria.
#[tauri::command]
pub async fn connect_local(
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
    bridge: State<'_, LocalBridge>,
) -> Result<OperationResult<ConnectReport>, String> {
    let start = Instant::now();
    let report = ConnectReport::default();
    if let Err(e) = session.require_student() {
        return Ok(OperationResult::failed_with(LOCAL_DEVICE_NAME, report, e, elapsed_ms(start)));
    }
    let info = match bridge.ensure().await {
        Ok(i) => i,
        Err(e) => return Ok(OperationResult::failed_with(LOCAL_DEVICE_NAME, report, e, elapsed_ms(start))),
    };

    // Equipo local en el inventario: se conservan sus servicios autorizados y permisos.
    let mut devices = store.devices();
    let existing = devices.iter().find(|d| d.local).cloned();
    let device = Device {
        id: existing.as_ref().map(|d| d.id.clone()).unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        nombre: existing.as_ref().map(|d| d.nombre.clone()).unwrap_or_else(|| LOCAL_DEVICE_NAME.into()),
        direccion: "127.0.0.1".into(),
        sistema: local_bridge::current_platform(),
        descripcion: existing
            .as_ref()
            .map(|d| d.descripcion.clone())
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "Este computador, mediante el puente local de Noctis".into()),
        puerto_ssh: info.port,
        protocolo: crate::store::Protocolo::Ssh,
        servicios_autorizados: existing.as_ref().map(|d| d.servicios_autorizados.clone()).unwrap_or_default(),
        recuperacion_autorizada: existing.as_ref().is_some_and(|d| d.recuperacion_autorizada),
        local: true,
    };
    if let Some(conn) = session.connection(&device.id) {
        if conn.is_alive() {
            return Ok(OperationResult::failed_with(device.nombre, report, "Este equipo ya tiene una sesión activa.", elapsed_ms(start)));
        }
        session.connections.lock().map_err(lock_err)?.remove(&device.id);
    }
    match devices.iter_mut().find(|d| d.id == device.id) {
        Some(d) => *d = device.clone(),
        None => devices.push(device.clone()),
    }
    if let Ok(dir) = store.data_dir() {
        let _guard = store.write_lock.lock().await;
        if let Err(e) = write_json_atomic(&dir.join(INVENTORY_FILE), &devices).await {
            return Ok(OperationResult::failed_with(device.nombre, report, e, elapsed_ms(start)));
        }
    }
    *store.devices.lock().map_err(lock_err)? = devices;

    let user = info.user.clone();
    let password = info.password.clone();
    establish(&store, &session, device, user, password, None, Some(info.fingerprint), start, report).await
}

fn describe_connect_error(err: &ConnectError, host: &str, port: u16, timeout_ms: u64, report: &mut ConnectReport) -> String {
    match err {
        ConnectError::Network { state, detail } => {
            report.red = Some(*state);
            match state {
                NetworkState::Rechazado => format!(
                    "El equipo {host} respondió, pero rechazó la conexión en el puerto {port}: el servicio SSH no está activo o usa otro puerto."
                ),
                NetworkState::SinRespuesta => format!(
                    "Sin respuesta de {host}:{port} en {:.1} s. Esto no prueba que esté apagado: puede haber un firewall o la IP no es correcta.",
                    timeout_ms as f64 / 1000.0
                ),
                _ => format!("No hay ruta hacia {host} ({detail}). Comprueba la IP y que estés conectado a la misma red local."),
            }
        }
        ConnectError::HostKey { state, fingerprint } => {
            report.red = Some(NetworkState::Disponible);
            report.huella = Some(fingerprint.clone());
            report.estado_huella = Some(*state);
            match state {
                HostKeyState::Cambiada => format!(
                    "La huella del servidor cambió ({fingerprint}). Puede ser una reinstalación o una suplantación: no se envió la contraseña. Confírmalo con el responsable del equipo antes de olvidar la huella guardada."
                ),
                _ => format!("Primera conexión con este equipo. Compara la huella {fingerprint} con la del equipo y confírmala para continuar."),
            }
        }
        ConnectError::AuthRejected => {
            report.red = Some(NetworkState::Disponible);
            "La red y el servicio SSH responden, pero el usuario o la contraseña fueron rechazados.".into()
        }
        ConnectError::Timeout(stage) => {
            report.red = Some(NetworkState::Disponible);
            format!("El equipo aceptó la conexión TCP, pero la {stage} superó el tiempo de espera.")
        }
        ConnectError::Protocol(detail) => {
            report.red = Some(NetworkState::Disponible);
            format!("El puerto respondió, pero no se completó la sesión SSH ({detail}). ¿Es realmente un servidor SSH?")
        }
    }
}

fn describe_psrp_error(err: &PsrpConnectError, host: &str, port: u16, timeout_ms: u64, report: &mut ConnectReport) -> String {
    match err {
        PsrpConnectError::Network { state, detail } => {
            report.red = Some(*state);
            match state {
                NetworkState::Rechazado => format!(
                    "El equipo {host} respondió, pero rechazó la conexión en el puerto {port}: WinRM no está activo o usa otro puerto."
                ),
                NetworkState::SinRespuesta => format!(
                    "Sin respuesta de {host}:{port} en {:.1} s. Esto no prueba que esté apagado: puede haber un firewall o la IP no es correcta.",
                    timeout_ms as f64 / 1000.0
                ),
                _ => format!("No hay ruta hacia {host} ({detail}). Comprueba la IP y que estés conectado a la misma red local."),
            }
        }
        PsrpConnectError::AuthRejected(detail) => {
            report.red = Some(NetworkState::Disponible);
            format!("WinRM responde en {host}:{port}, pero el usuario o la contraseña fueron rechazados. Usa el formato EQUIPO\\usuario. ({detail})")
        }
        PsrpConnectError::TrustedHosts(_) => {
            report.red = Some(NetworkState::Disponible);
            format!(
                "WinRM responde, pero este computador aún no confía en {host} para conectarse por IP. En PowerShell como administrador ejecuta: Set-Item WSMan:\\localhost\\Client\\TrustedHosts -Value \"{host}\" -Concatenate -Force"
            )
        }
        PsrpConnectError::ClientMissing(detail) => {
            if cfg!(windows) {
                format!("No se pudo iniciar Windows PowerShell en este computador para usar PSRP ({detail}).")
            } else {
                format!("Para conectar con Windows desde Linux se necesita Python 3 con pypsrp (por ejemplo: python3 -m venv ~/lab-linux && ~/lab-linux/bin/pip install pypsrp). Detalle: {detail}")
            }
        }
        PsrpConnectError::Protocol(detail) => {
            report.red = Some(NetworkState::Disponible);
            format!("El puerto {port} respondió, pero no se completó la sesión PSRP/WinRM ({detail}).")
        }
        PsrpConnectError::Timeout => {
            report.red = Some(NetworkState::Disponible);
            "El equipo aceptó la conexión TCP, pero la negociación PSRP/WinRM superó el tiempo de espera.".into()
        }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DisconnectReport {
    pub operaciones_canceladas: usize,
    pub sesion_cerrada: bool,
}

#[tauri::command]
pub async fn disconnect_device(
    device_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<DisconnectReport>, String> {
    let start = Instant::now();
    let destino = store.device(&device_id).map(|d| d.nombre).unwrap_or_else(|_| device_id.clone());
    let Some(conn) = session.connections.lock().map_err(lock_err)?.remove(&device_id) else {
        return Ok(OperationResult::failed(destino, "No hay una sesión con este equipo.", elapsed_ms(start)));
    };

    // Cancelar primero las consultas asociadas y luego liberar la sesión (SSH o PSRP).
    let canceladas = conn.in_flight.load(Ordering::SeqCst);
    conn.cancel.cancel();
    // Primero se liberan las conexiones SMB que Noctis abrió para los archivos (equipos WinRM).
    if let Some(smb) = conn.smb.get() {
        smb.close().await;
    }
    conn.transport.close().await;
    // Dar margen breve para que el transporte se cierre de verdad.
    for _ in 0..20 {
        if conn.transport.is_closed() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let cerrada = conn.transport.is_closed();
    drop(conn); // libera la contraseña en memoria (Zeroizing)

    let mut rec = EvidenceRecord::new(&session, "5 Cerrar conexión", &destino, Some(&device_id));
    rec.parametros = format!("operaciones_canceladas={canceladas}");
    rec.resultado = "completado".into();
    rec.verificado = cerrada;
    if !cerrada {
        rec.error = Some("El transporte no confirmó el cierre; la sesión se descartó en Noctis.".into());
    }
    evidence::record(&store, &session, rec).await;

    Ok(OperationResult::completed(
        destino,
        DisconnectReport { operaciones_canceladas: canceladas, sesion_cerrada: cerrada },
        elapsed_ms(start),
    ))
}

/// Sale de Noctis de forma ordenada: cancela las operaciones en curso, cierra cada sesión
/// como la acción 5 (con su evidencia) y termina la aplicación. La confirmación la pide la interfaz.
#[tauri::command]
pub async fn exit_app(app: tauri::AppHandle, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<(), String> {
    for token in session.operations.lock().map_err(lock_err)?.values() {
        token.cancel();
    }
    let ids: Vec<String> = session.connections.lock().map_err(lock_err)?.keys().cloned().collect();
    for id in ids {
        // Un equipo que no responde no debe impedir la salida.
        let _ = tokio::time::timeout(Duration::from_secs(5), disconnect_device(id, store.clone(), session.clone())).await;
    }
    app.exit(0);
    Ok(())
}

#[tauri::command]
pub fn list_connections(session: State<'_, SessionState>) -> Vec<ConnectionInfo> {
    session.all_connections().iter().map(|c| ConnectionInfo::from(c)).collect()
}

/// Olvida la huella guardada de un equipo (solo tras confirmar con el docente un cambio legítimo).
#[tauri::command]
pub async fn forget_host_key(
    device_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<bool>, String> {
    let start = Instant::now();
    let device = match store.device(&device_id) {
        Ok(d) => d,
        Err(e) => return Ok(OperationResult::failed("inventario", e, elapsed_ms(start))),
    };
    let snapshot = {
        let mut hosts = store.known_hosts.lock().map_err(lock_err)?;
        hosts.remove(&host_key_id(&device));
        hosts.clone()
    };
    let dir = store.data_dir()?;
    {
        let _guard = store.write_lock.lock().await;
        if let Err(e) = write_json_atomic(&dir.join(KNOWN_HOSTS_FILE), &snapshot).await {
            return Ok(OperationResult::failed(device.nombre, e, elapsed_ms(start)));
        }
    }
    let mut rec = EvidenceRecord::new(&session, "4 Olvidar huella SSH", &device.nombre, None);
    rec.resultado = "completado".into();
    rec.verificado = true;
    evidence::record(&store, &session, rec).await;
    Ok(OperationResult::completed(device.nombre, true, elapsed_ms(start)))
}
