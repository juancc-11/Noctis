//! Acciones 16 a 19: consultar servicios y controlar el servicio de práctica autorizado.
//! Un código de salida no prueba el resultado: siempre se vuelve a consultar el estado real.

use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::State;
use tokio_util::sync::CancellationToken;

use crate::adapters::{self, PlatformAdapter};
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::services::{self, Elevation, ServiceAction, ServiceInfo, ServiceState};
use crate::session::{Connection, SessionState};
use crate::ssh::ExecError;
use crate::store::{AppStore, Device, Platform};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServicesResponse {
    pub fecha: String,
    pub servicios: Vec<ServiceInfo>,
    pub autorizados: Vec<String>,
    pub instrucciones: Vec<String>,
}

async fn exec_text(conn: &Connection, cmd: &adapters::RemoteCommand, timeout: Duration, cancel: &CancellationToken) -> Result<(Option<u32>, String, String), String> {
    match conn.exec_cancellable(&cmd.command, cmd.stdin.as_deref(), timeout, cancel).await {
        Ok(out) => Ok((out.exit_code, out.stdout, out.stderr)),
        Err(ExecError::Timeout) => Err(format!("Sin respuesta en {:.0} s (tiempo de espera agotado).", timeout.as_secs_f32())),
        Err(e) => Err(e.to_string()),
    }
}

pub(crate) async fn query_status(conn: &Connection, adapter: &dyn PlatformAdapter, platform: Platform, name: &str, timeout: Duration, cancel: &CancellationToken) -> Result<Option<ServiceInfo>, String> {
    let cmd = adapter.service_status(name);
    let (code, stdout, stderr) = exec_text(conn, &cmd, timeout, cancel).await?;
    if code != Some(0) && stdout.trim().is_empty() {
        return Err(format!("No se pudo consultar el servicio: {}", if stderr.is_empty() { "sin detalle".into() } else { stderr }));
    }
    let list = services::parse_services(platform, &stdout)?;
    Ok(list.into_iter().next().filter(|s| s.estado != ServiceState::NoExiste))
}

fn session_for(store: &AppStore, session: &SessionState, device_id: &str) -> Result<(Device, Arc<Connection>), String> {
    let device = store.device(device_id)?;
    let conn = session.live_connection(device_id)?;
    Ok((device, conn))
}

// ---------------------------------------------------------------- 16 Consultar servicios

#[tauri::command]
pub async fn list_services(
    device_id: String,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<ServicesResponse>, String> {
    let start = Instant::now();
    let (device, conn) = match session_for(&store, &session, &device_id) {
        Ok(v) => v,
        Err(e) => return Ok(OperationResult::failed("servicios", e, elapsed_ms(start))),
    };
    let guard = match session.begin_operation(&op_id, &conn) {
        Ok(g) => g,
        Err(e) => return Ok(OperationResult::failed(device.nombre, e, elapsed_ms(start))),
    };
    let adapter = adapters::for_platform(device.sistema);
    let cmd = adapter.services();
    let timeout = Duration::from_millis(store.preferences().timeout_operacion_ms.max(20_000));
    let outcome = exec_text(&conn, &cmd, timeout, &guard.token)
        .await
        .and_then(|(code, stdout, stderr)| {
            if code != Some(0) && stdout.trim().is_empty() {
                Err(format!("El equipo respondió con código {code:?}: {stderr}"))
            } else {
                services::parse_services(device.sistema, &stdout)
            }
        });
    drop(guard);

    let mut rec = EvidenceRecord::new(&session, "16 Consultar servicios", &device.nombre, Some(&device.id));
    match &outcome {
        Ok(list) => {
            let activos = list.iter().filter(|s| s.estado == ServiceState::Activo).count();
            rec.resultado = "completado".into();
            rec.verificado = !list.is_empty();
            rec.evidencia = Some(format!("servicios={}; activos={activos}", list.len()));
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;

    let tiempo = elapsed_ms(start);
    Ok(match outcome {
        Ok(servicios) => OperationResult::completed(
            device.nombre.clone(),
            ServicesResponse { fecha: now_rfc3339(), servicios, autorizados: device.servicios_autorizados.clone(), instrucciones: vec![cmd.instruccion] },
            tiempo,
        ),
        Err(e) => OperationResult::failed(device.nombre, e, tiempo),
    })
}

// ---------------------------------------------------------------- 17, 18 y 19 Controlar servicio

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub ms: u64,
    pub estado: ServiceState,
    pub original: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceActionReport {
    pub servicio: String,
    pub accion: ServiceAction,
    pub antes: Option<ServiceInfo>,
    pub despues: Option<ServiceInfo>,
    pub esperado: ServiceState,
    /// Código de salida de la solicitud (no prueba el resultado por sí solo).
    pub codigo_salida: Option<u32>,
    pub salida: String,
    /// Estados observados al volver a consultar tras la solicitud.
    pub transiciones: Vec<Transition>,
    pub verificado: bool,
    pub advertencias: Vec<String>,
    pub instrucciones: Vec<String>,
}

fn clip(text: &str) -> String {
    let t = text.trim();
    if t.chars().count() > 1500 { format!("{}…", t.chars().take(1500).collect::<String>()) } else { t.to_string() }
}

/// Pasos verificables de una acción sobre un servicio: estado previo, solicitud y nueva consulta
/// hasta observar el estado esperado. Devuelve el informe y, si lo hubo, el error que impidió completarla.
pub(crate) async fn perform_action(
    conn: &Connection,
    platform: Platform,
    name: &str,
    accion: ServiceAction,
    timeout: Duration,
    cancel: &CancellationToken,
) -> (ServiceActionReport, Option<String>) {
    let adapter = adapters::for_platform(platform);
    let name = name.to_string();
    let mut report = ServiceActionReport {
        servicio: name.clone(),
        accion,
        antes: None,
        despues: None,
        esperado: accion.expected(),
        codigo_salida: None,
        salida: String::new(),
        transiciones: Vec::new(),
        verificado: false,
        advertencias: Vec::new(),
        instrucciones: vec![adapter.service_status(&name).instruccion],
    };

    let mut error: Option<String> = None;
    // 1. Estado antes de actuar.
    match query_status(conn, adapter, platform, &name, timeout, cancel).await {
        Ok(Some(info)) => report.antes = Some(info),
        Ok(None) => error = Some(format!("El servicio «{name}» no existe en el equipo.")),
        Err(e) => error = Some(e),
    }

    // 2. Solicitud. Linux con cuenta restringida: `systemctl` directo (autorizado por polkit); si
    // pide autorización, `sudo -n systemctl` (regla de sudo del servicio); si sudo pide contraseña,
    // `sudo -S` con la de la sesión por la entrada estándar.
    if error.is_none() {
        let mut attempt = adapter.service_control(&name, accion, Elevation::Ninguna);
        report.instrucciones.push(attempt.instruccion.clone());
        let mut result = exec_text(conn, &attempt, timeout, cancel).await;
        let mut first_error = String::new();
        if platform == Platform::Linux {
            if matches!(&result, Ok((code, _, stderr)) if needs_authorization(*code, stderr)) {
                if let Ok((_, _, stderr)) = &result {
                    first_error = stderr.trim().to_string();
                }
                attempt = adapter.service_control(&name, accion, Elevation::SudoSinClave);
                report.instrucciones.push(attempt.instruccion.clone());
                result = exec_text(conn, &attempt, timeout, cancel).await;
            }
            if matches!(&result, Ok((code, _, stderr)) if *code != Some(0) && (stderr.contains("password is required") || stderr.contains("terminal is required"))) {
                attempt = adapter.service_control(&name, accion, Elevation::SudoConClave(conn.password.as_str()));
                report.instrucciones.push(attempt.instruccion.clone());
                result = exec_text(conn, &attempt, timeout, cancel).await;
            }
        }
        match result {
            Ok((code, stdout, stderr)) => {
                report.codigo_salida = code;
                report.salida = clip(&format!("{stdout}\n{stderr}"));
                if code != Some(0) {
                    if !first_error.is_empty() {
                        report.salida = clip(&format!("{first_error}\n{}", report.salida));
                    }
                    let lower = report.salida.to_lowercase();
                    let hint = if lower.contains("not in the sudoers")
                        || lower.contains("may not run sudo")
                        || lower.contains("not allowed to execute")
                        || lower.contains("access is denied")
                        || lower.contains("acceso denegado")
                        || lower.contains("cannot open")
                    {
                        " La cuenta no tiene permiso para controlar este servicio (ni por polkit ni por sudo): confirma con el responsable que es el servicio de prácticas autorizado."
                    } else {
                        ""
                    };
                    report.advertencias.push(format!("La solicitud terminó con código {}.{hint}", code.map_or("desconocido".into(), |c| c.to_string())));
                }
            }
            Err(e) => error = Some(e),
        }
    }

    // 3. Verificación: volver a consultar hasta ver el estado esperado o agotar el plazo.
    if error.is_none() {
        let poll_start = Instant::now();
        let limit = timeout.min(Duration::from_secs(15));
        loop {
            match query_status(conn, adapter, platform, &name, timeout, cancel).await {
                Ok(Some(info)) => {
                    if report.transiciones.last().is_none_or(|t| t.estado != info.estado) {
                        report.transiciones.push(Transition { ms: elapsed_ms(poll_start), estado: info.estado, original: info.estado_original.clone() });
                    }
                    let reached = info.estado == report.esperado;
                    report.despues = Some(info);
                    if reached {
                        break;
                    }
                }
                Ok(None) => {
                    error = Some("El servicio dejó de existir durante la verificación.".into());
                    break;
                }
                Err(e) => {
                    error = Some(e);
                    break;
                }
            }
            if poll_start.elapsed() >= limit || cancel.is_cancelled() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let state_ok = report.despues.as_ref().is_some_and(|d| d.estado == report.esperado);
        report.verificado = state_ok;
        if !state_ok && error.is_none() {
            report.advertencias.push(format!(
                "Tras {:.1} s el servicio está «{}», no «{}».",
                elapsed_ms(poll_start) as f64 / 1000.0,
                report.despues.as_ref().map_or("desconocido".into(), |d| d.estado_original.clone()),
                match report.esperado {
                    ServiceState::Activo => "activo",
                    _ => "detenido",
                }
            ));
        }
        // Reinicio: el PID principal debe cambiar; si no cambia, el reinicio no está demostrado.
        if accion == ServiceAction::Reiniciar && state_ok {
            let before = report.antes.as_ref().and_then(|a| a.pid);
            let after = report.despues.as_ref().and_then(|d| d.pid);
            if let (Some(b), Some(a)) = (before, after) {
                if a == b {
                    report.advertencias.push(format!("El PID principal no cambió ({a}): el proceso pudo no reiniciarse."));
                    report.verificado = false;
                }
            }
        }
    }
    (report, error)
}

#[tauri::command]
pub async fn control_service(
    device_id: String,
    nombre: String,
    accion: ServiceAction,
    confirmado: bool,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<ServiceActionReport>, String> {
    let start = Instant::now();
    let (device, conn) = match session_for(&store, &session, &device_id) {
        Ok(v) => v,
        Err(e) => return Ok(OperationResult::failed("servicios", e, elapsed_ms(start))),
    };
    let destino = device.nombre.clone();
    let fail = |msg: String| Ok(OperationResult::failed(destino.clone(), msg, elapsed_ms(start)));
    if !confirmado {
        return fail("Confirma el equipo y el servicio antes de ejecutar la acción.".into());
    }
    let name = match services::validate_service_name(device.sistema, &nombre) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    if services::is_protected(&name) {
        return fail(format!("«{name}» mantiene el acceso administrativo o la red: Noctis no lo controla."));
    }
    if !device.servicios_autorizados.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
        return fail(format!("«{name}» no está autorizado para {}. Agrégalo como servicio de práctica en el inventario.", device.nombre));
    }
    let guard = match session.begin_operation(&op_id, &conn) {
        Ok(g) => g,
        Err(e) => return fail(e),
    };
    let cancel = guard.token.clone();
    let timeout = Duration::from_millis(store.preferences().timeout_operacion_ms);
    let (report, error) = perform_action(&conn, device.sistema, &name, accion, timeout, &cancel).await;
    let cancelled = cancel.is_cancelled();
    drop(guard);

    let mut rec = EvidenceRecord::new(&session, accion.evidence_action(), &device.nombre, Some(&device.id));
    rec.parametros = format!("servicio={name}");
    rec.resultado = if cancelled { "cancelado".into() } else if error.is_some() { "fallido".into() } else { "completado".into() };
    rec.verificado = report.verificado;
    rec.error = error.clone().or_else(|| (!report.advertencias.is_empty()).then(|| report.advertencias.join(" | ")));
    rec.evidencia = Some(format!(
        "antes={}; despues={}; codigo={}; pid_antes={}; pid_despues={}",
        report.antes.as_ref().map_or("?".into(), |a| a.estado_original.clone()),
        report.despues.as_ref().map_or("?".into(), |d| d.estado_original.clone()),
        report.codigo_salida.map_or("?".into(), |c| c.to_string()),
        report.antes.as_ref().and_then(|a| a.pid).map_or("-".into(), |p| p.to_string()),
        report.despues.as_ref().and_then(|d| d.pid).map_or("-".into(), |p| p.to_string()),
    ));
    evidence::record(&store, &session, rec).await;

    let tiempo = elapsed_ms(start);
    Ok(match (error, cancelled) {
        (_, true) => OperationResult::failed_with(destino, report, "Operación cancelada.", tiempo),
        (Some(e), _) => OperationResult::failed_with(destino, report, e, tiempo),
        (None, _) if report.verificado => OperationResult::completed(destino, report, tiempo),
        (None, _) => {
            let msg = report.advertencias.join(" ");
            OperationResult::failed_with(destino, report, msg, tiempo)
        }
    })
}

/// `systemctl` sin privilegios rechazado por polkit: se debe intentar con sudo.
fn needs_authorization(code: Option<u32>, stderr: &str) -> bool {
    let l = stderr.to_lowercase();
    code != Some(0)
        && (l.contains("authentication required")
            || l.contains("access denied")
            || l.contains("not authorized")
            || l.contains("permission denied")
            || l.contains("polkit")
            || l.contains("interactive authentication"))
}

#[cfg(test)]
mod tests {
    //! Servidor SSH en memoria que imita `systemctl` y `sudo` para comprobar que la acción
    //! se verifica con una nueva consulta y no con el código de salida.
    use super::*;
    use crate::session::Connection;
    use crate::ssh::{self, ConnectParams, HostKeyPolicy};
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::{HashAlg, PrivateKey};
    use russh::server::{self, Auth, Msg, Session};
    use russh::{Channel, ChannelId};
    use std::sync::atomic::{AtomicBool, AtomicUsize};
    use std::sync::Mutex;
    use zeroize::Zeroizing;

    #[derive(Clone, Copy, PartialEq)]
    enum Scenario {
        Normal,
        NeedsPassword,
        /// La orden devuelve 0, pero el servicio termina en "failed".
        FailsAfterStart,
        /// El reinicio no cambia el PID principal.
        SamePid,
    }

    struct Svc {
        active: &'static str,
        sub: &'static str,
        pid: u32,
        scenario: Scenario,
    }

    #[derive(Clone)]
    struct Fake {
        svc: Arc<Mutex<Svc>>,
        cmd: Arc<Mutex<String>>,
        stdin: Arc<Mutex<Vec<u8>>>,
    }

    impl Fake {
        fn apply(&self, cmd: &str) {
            let mut s = self.svc.lock().unwrap();
            if cmd.contains(" restart ") || cmd.contains("'restart'") {
                (s.active, s.sub) = ("active", "running");
                if s.scenario != Scenario::SamePid {
                    s.pid += 100;
                }
            } else if cmd.contains(" start ") || cmd.contains("'start'") {
                if s.scenario == Scenario::FailsAfterStart {
                    (s.active, s.sub, s.pid) = ("failed", "failed", 0);
                } else {
                    (s.active, s.sub) = ("active", "running");
                    s.pid += 100;
                }
            } else if cmd.contains(" stop ") || cmd.contains("'stop'") {
                (s.active, s.sub, s.pid) = ("inactive", "dead", 0);
            }
        }
    }

    impl server::Handler for Fake {
        type Error = russh::Error;
        async fn auth_password(&mut self, _u: &str, _p: &str) -> Result<Auth, Self::Error> {
            Ok(Auth::Accept)
        }
        async fn channel_open_session(&mut self, _c: Channel<Msg>, reply: server::ChannelOpenHandle, _s: &mut Session) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }
        async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
            *self.cmd.lock().unwrap() = String::from_utf8_lossy(data).into_owned();
            self.stdin.lock().unwrap().clear();
            session.channel_success(channel)?;
            Ok(())
        }
        async fn data(&mut self, _c: ChannelId, data: &[u8], _s: &mut Session) -> Result<(), Self::Error> {
            self.stdin.lock().unwrap().extend_from_slice(data);
            Ok(())
        }
        async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
            let cmd = self.cmd.lock().unwrap().clone();
            let stdin = String::from_utf8_lossy(&self.stdin.lock().unwrap()).into_owned();
            let scenario = self.svc.lock().unwrap().scenario;
            let (out, err, code): (String, &str, u32) = if cmd.contains("systemctl show") {
                let s = self.svc.lock().unwrap();
                (
                    format!(
                        "Id=practica.service\nDescription=Servicio de practica\nLoadState=loaded\nActiveState={}\nSubState={}\nUnitFileState=disabled\nMainPID={}\nMemoryCurrent=[not set]\n",
                        s.active, s.sub, s.pid
                    ),
                    "",
                    0,
                )
            } else if cmd.starts_with("systemctl --no-ask-password") && scenario == Scenario::NeedsPassword {
                (String::new(), "Failed to stop practica.service: Interactive authentication required.
", 1)
            } else if cmd.starts_with("sudo -n") && scenario == Scenario::NeedsPassword {
                (String::new(), "sudo: a password is required\n", 1)
            } else if cmd.starts_with("sudo -S") && stdin != "secreto\n" {
                (String::new(), "Sorry, try again.\n", 1)
            } else {
                self.apply(&cmd);
                (String::new(), "", 0)
            };
            if !out.is_empty() {
                session.data(channel, out.into_bytes())?;
            }
            if !err.is_empty() {
                session.extended_data(channel, 1, err.as_bytes().to_vec())?;
            }
            session.exit_status_request(channel, code)?;
            session.eof(channel)?;
            session.close(channel)?;
            Ok(())
        }
    }

    async fn setup(active: &'static str, pid: u32, scenario: Scenario) -> Connection {
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[3; 32]));
        let fingerprint = key.public_key().fingerprint(HashAlg::Sha256).to_string();
        let config = Arc::new(server::Config { keys: vec![key], ..Default::default() });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let fake = Fake {
            svc: Arc::new(Mutex::new(Svc { active, sub: if active == "active" { "running" } else { "dead" }, pid, scenario })),
            cmd: Arc::default(),
            stdin: Arc::default(),
        };
        tokio::spawn(async move {
            if let Ok((sock, _)) = listener.accept().await {
                if let Ok(running) = server::run_stream(config, sock, fake).await {
                    let _ = running.await;
                }
            }
        });
        let connected = ssh::connect(ConnectParams {
            host: "127.0.0.1".into(),
            port,
            user: "adminlab".into(),
            password: Zeroizing::new("secreto".into()),
            timeout: Duration::from_secs(3),
            policy: HostKeyPolicy { expected: Some(fingerprint), accept: None },
        })
        .await
        .expect("conexión de prueba");
        Connection {
            device_id: "raspi03".into(),
            device_name: "raspi03".into(),
            platform: Platform::Linux,
            user: "adminlab".into(),
            password: Zeroizing::new("secreto".into()),
            transport: crate::session::Transport::Ssh(connected.handle),
            cancel: CancellationToken::new(),
            in_flight: AtomicUsize::new(0),
            connected_at: String::new(),
            remote_hostname: String::new(),
            fingerprint: connected.fingerprint,
            warnings: Vec::new(),
            folder_ready: AtomicBool::new(false),
        smb: tokio::sync::OnceCell::new(),
        }
    }

    async fn act(conn: &Connection, accion: ServiceAction) -> (ServiceActionReport, Option<String>) {
        perform_action(conn, Platform::Linux, "practica", accion, Duration::from_secs(3), &CancellationToken::new()).await
    }

    #[tokio::test]
    async fn start_verified_by_requery() {
        let conn = setup("inactive", 0, Scenario::Normal).await;
        let (r, err) = act(&conn, ServiceAction::Iniciar).await;
        assert!(err.is_none(), "{err:?}");
        assert_eq!(r.antes.unwrap().estado, ServiceState::Detenido);
        assert_eq!(r.despues.unwrap().estado, ServiceState::Activo);
        assert!(r.verificado);
        assert_eq!(r.codigo_salida, Some(0));
    }

    #[tokio::test]
    async fn sudo_password_fallback_and_stop() {
        let conn = setup("active", 500, Scenario::NeedsPassword).await;
        let (r, err) = act(&conn, ServiceAction::Detener).await;
        assert!(err.is_none(), "{err:?}");
        // Orden de intentos con cuenta restringida: polkit, sudo sin contraseña, sudo con contraseña;
        // siempre `systemctl <acción> <servicio>` simple (coincide con una regla de sudo del servicio).
        let tries: Vec<&String> = r.instrucciones.iter().filter(|i| i.contains("stop 'practica'")).collect();
        assert_eq!(tries.len(), 3, "{tries:?}");
        assert!(tries[0].starts_with("systemctl --no-ask-password stop 'practica'"), "{}", tries[0]);
        assert!(tries[1].starts_with("sudo -n systemctl stop 'practica'"), "{}", tries[1]);
        assert!(tries[2].starts_with("sudo -S -p '' systemctl stop 'practica'"), "{}", tries[2]);
        assert!(tries.iter().all(|i| !i.contains("sh -c")), "la acción va sin envoltorio sh -c");
        assert!(r.instrucciones.iter().all(|i| !i.contains("secreto")), "la contraseña nunca aparece en la instrucción");
        assert_eq!(r.despues.unwrap().estado, ServiceState::Detenido);
        assert!(r.verificado);
    }

    #[tokio::test]
    async fn exit_code_zero_is_not_enough() {
        let conn = setup("inactive", 0, Scenario::FailsAfterStart).await;
        let (r, _) = act(&conn, ServiceAction::Iniciar).await;
        assert_eq!(r.codigo_salida, Some(0));
        assert_eq!(r.despues.unwrap().estado, ServiceState::Fallido);
        assert!(!r.verificado, "código 0 con servicio fallido no es éxito");
        assert!(!r.advertencias.is_empty());
    }

    #[tokio::test]
    async fn restart_requires_new_pid() {
        let conn = setup("active", 700, Scenario::SamePid).await;
        let (r, _) = act(&conn, ServiceAction::Reiniciar).await;
        assert_eq!(r.despues.as_ref().unwrap().estado, ServiceState::Activo);
        assert!(!r.verificado, "mismo PID: reinicio no demostrado");
        let conn = setup("active", 700, Scenario::Normal).await;
        let (r, _) = act(&conn, ServiceAction::Reiniciar).await;
        assert!(r.verificado);
        assert_ne!(r.antes.unwrap().pid, r.despues.unwrap().pid);
    }
}
