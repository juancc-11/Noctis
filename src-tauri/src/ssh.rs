//! Cliente SSH (russh). Separa explícitamente: red (TCP), protocolo SSH con verificación
//! de la huella del servidor, y autenticación. Ejecuta instrucciones con tiempo de espera y cancelación.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::{self, Handle};
use russh::keys::{HashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};
use serde::Serialize;
use tokio::net::TcpStream;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

/// Salida máxima conservada por instrucción (evita agotar memoria con salidas enormes).
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum NetworkState {
    Disponible,
    Rechazado,
    SinRespuesta,
    Inalcanzable,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum HostKeyState {
    Conocida,
    NuevaAceptada,
    Desconocida,
    Cambiada,
}

#[derive(Debug)]
pub enum ConnectError {
    Network { state: NetworkState, detail: String },
    HostKey { state: HostKeyState, fingerprint: String },
    Protocol(String),
    AuthRejected,
    Timeout(&'static str),
}

/// Política de verificación de la clave del servidor (primer uso confiable con confirmación).
pub struct HostKeyPolicy {
    /// Huella guardada para este equipo, si existe.
    pub expected: Option<String>,
    /// Huella que el usuario confirmó explícitamente para aceptarla por primera vez.
    pub accept: Option<String>,
}

pub struct Client {
    policy: HostKeyPolicy,
    seen: Arc<Mutex<Option<(String, HostKeyState)>>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let fingerprint = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.fingerprint(HashAlg::Sha256).to_string(),
            PublicKeyOrCertificate::Certificate(cert) => cert.public_key().fingerprint(HashAlg::Sha256).to_string(),
        };
        let (state, ok) = match (&self.policy.expected, &self.policy.accept) {
            (Some(expected), _) if *expected == fingerprint => (HostKeyState::Conocida, true),
            (Some(_), _) => (HostKeyState::Cambiada, false),
            (None, Some(accepted)) if *accepted == fingerprint => (HostKeyState::NuevaAceptada, true),
            (None, _) => (HostKeyState::Desconocida, false),
        };
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some((fingerprint, state));
        }
        Ok(ok)
    }
}

pub struct ConnectParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Zeroizing<String>,
    pub timeout: Duration,
    pub policy: HostKeyPolicy,
}

pub struct Connected {
    pub handle: Handle<Client>,
    pub fingerprint: String,
    pub host_key_state: HostKeyState,
}

pub async fn connect(params: ConnectParams) -> Result<Connected, ConnectError> {
    // 1. Red: conexión TCP con su propio tiempo de espera.
    let addr = (params.host.as_str(), params.port);
    let stream = match tokio::time::timeout(params.timeout, TcpStream::connect(addr)).await {
        Err(_) => {
            return Err(ConnectError::Network {
                state: NetworkState::SinRespuesta,
                detail: format!("Sin respuesta en {} s", params.timeout.as_secs_f32()),
            })
        }
        Ok(Err(err)) => {
            let state = match err.kind() {
                std::io::ErrorKind::ConnectionRefused => NetworkState::Rechazado,
                std::io::ErrorKind::TimedOut => NetworkState::SinRespuesta,
                _ => NetworkState::Inalcanzable,
            };
            return Err(ConnectError::Network { state, detail: err.to_string() });
        }
        Ok(Ok(stream)) => stream,
    };
    let _ = stream.set_nodelay(true);

    // 2. Protocolo SSH y verificación de la huella del servidor.
    let seen = Arc::new(Mutex::new(None));
    let handler = Client { policy: params.policy, seen: seen.clone() };
    let config = Arc::new(client::Config {
        inactivity_timeout: None,
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        nodelay: true,
        ..Default::default()
    });
    let handshake = tokio::time::timeout(params.timeout, client::connect_stream(config, stream, handler)).await;
    let seen_key = seen.lock().ok().and_then(|s| s.clone());
    let mut handle = match handshake {
        Err(_) => return Err(ConnectError::Timeout("negociación SSH")),
        Ok(Ok(handle)) => handle,
        Ok(Err(err)) => {
            return Err(match seen_key {
                Some((fingerprint, state @ (HostKeyState::Desconocida | HostKeyState::Cambiada))) => {
                    ConnectError::HostKey { state, fingerprint }
                }
                _ => ConnectError::Protocol(err.to_string()),
            })
        }
    };
    let (fingerprint, host_key_state) =
        seen_key.ok_or_else(|| ConnectError::Protocol("El servidor no presentó clave de host.".into()))?;

    // 3. Autenticación por contraseña (la contraseña no se copia ni se registra).
    let auth = tokio::time::timeout(
        params.timeout,
        handle.authenticate_password(params.user.as_str(), params.password.as_str()),
    )
    .await;
    match auth {
        Err(_) => Err(ConnectError::Timeout("autenticación")),
        Ok(Err(err)) => Err(ConnectError::Protocol(err.to_string())),
        Ok(Ok(result)) if !result.success() => Err(ConnectError::AuthRejected),
        Ok(Ok(_)) => Ok(Connected { handle, fingerprint, host_key_state }),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecOutput {
    pub exit_code: Option<u32>,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
}

#[derive(Debug)]
pub enum ExecError {
    Timeout,
    Cancelled,
    Channel(String),
}

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ExecError::Timeout => write!(f, "La instrucción superó el tiempo de espera."),
            ExecError::Cancelled => write!(f, "La operación fue cancelada."),
            ExecError::Channel(e) => write!(f, "Error del canal SSH: {e}"),
        }
    }
}

/// Ejecuta una instrucción remota. `stdin` envía datos sin incluirlos en la línea de órdenes.
pub async fn exec(
    handle: &Handle<Client>,
    command: &str,
    stdin: Option<&[u8]>,
    timeout: Duration,
    cancel: &CancellationToken,
) -> Result<ExecOutput, ExecError> {
    let work = async {
        let mut channel = handle
            .channel_open_session()
            .await
            .map_err(|e| ExecError::Channel(e.to_string()))?;
        channel
            .exec(true, command)
            .await
            .map_err(|e| ExecError::Channel(e.to_string()))?;
        if let Some(data) = stdin {
            channel.data(data).await.map_err(|e| ExecError::Channel(e.to_string()))?;
        }
        channel.eof().await.map_err(|e| ExecError::Channel(e.to_string()))?;

        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        let mut exit_code = None;
        let mut truncated = false;
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { ref data } => append_capped(&mut stdout, data, &mut truncated),
                ChannelMsg::ExtendedData { ref data, .. } => append_capped(&mut stderr, data, &mut truncated),
                ChannelMsg::ExitStatus { exit_status } => exit_code = Some(exit_status),
                _ => {}
            }
        }
        Ok(ExecOutput {
            exit_code,
            stdout: String::from_utf8_lossy(&stdout).trim_end().to_string(),
            stderr: clean_stderr(&String::from_utf8_lossy(&stderr)),
            truncated,
        })
    };
    tokio::select! {
        _ = cancel.cancelled() => Err(ExecError::Cancelled),
        result = tokio::time::timeout(timeout, work) => result.unwrap_or(Err(ExecError::Timeout)),
    }
}

/// Convierte la salida de error CLIXML de PowerShell en texto legible; deja igual el resto.
pub fn clean_stderr(raw: &str) -> String {
    if !raw.contains("#< CLIXML") {
        return raw.trim_end().to_string();
    }
    let mut lines = Vec::new();
    for part in raw.split("<S S=\"Error\">").skip(1) {
        let text = part.split("</S>").next().unwrap_or_default();
        let text = text
            .replace("_x000D__x000A_", "\n")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&");
        lines.push(text);
    }
    lines.concat().lines().map(str::trim_end).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\n")
}

fn append_capped(buf: &mut Vec<u8>, data: &[u8], truncated: &mut bool) {
    let room = MAX_OUTPUT.saturating_sub(buf.len());
    if data.len() > room {
        *truncated = true;
    }
    buf.extend_from_slice(&data[..data.len().min(room)]);
}

pub async fn disconnect(handle: &Handle<Client>) {
    let _ = handle.disconnect(Disconnect::ByApplication, "Sesión cerrada por Noctis", "es").await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(host: &str, port: u16, timeout_ms: u64) -> ConnectParams {
        ConnectParams {
            host: host.into(),
            port,
            user: "adminlab".into(),
            password: Zeroizing::new("x".into()),
            timeout: Duration::from_millis(timeout_ms),
            policy: HostKeyPolicy { expected: None, accept: None },
        }
    }

    #[tokio::test]
    async fn refused_port_is_rejected_not_timeout() {
        // Puerto libre en localhost: el sistema responde con RST (conexión rechazada).
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        match connect(params("127.0.0.1", port, 3000)).await {
            Err(ConnectError::Network { state, .. }) => assert_eq!(state, NetworkState::Rechazado),
            other => panic!("se esperaba rechazo, se obtuvo {:?}", other.err()),
        }
    }

    #[tokio::test]
    async fn non_ssh_service_is_protocol_error() {
        // Servicio que acepta TCP pero no habla SSH.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut sock, _)) = listener.accept().await {
                use tokio::io::AsyncWriteExt;
                let _ = sock.write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n").await;
            }
        });
        match connect(params("127.0.0.1", port, 3000)).await {
            Err(ConnectError::Protocol(_)) | Err(ConnectError::Timeout(_)) => {}
            other => panic!("se esperaba error de protocolo, se obtuvo {:?}", other.err()),
        }
    }

    // ---------- Servidor SSH de prueba en memoria (russh::server) ----------
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::PrivateKey;
    use russh::server::{self, Auth, Msg, Session};
    use russh::{Channel, ChannelId};

    struct TestServer {
        cmd: Option<String>,
        stdin: Vec<u8>,
    }

    impl server::Handler for TestServer {
        type Error = russh::Error;

        async fn auth_password(&mut self, user: &str, password: &str) -> Result<Auth, Self::Error> {
            Ok(if user == "adminlab" && password == "secreto" { Auth::Accept } else { Auth::reject() })
        }

        async fn channel_open_session(&mut self, _c: Channel<Msg>, reply: server::ChannelOpenHandle, _s: &mut Session) -> Result<(), Self::Error> {
            reply.accept().await;
            Ok(())
        }

        async fn exec_request(&mut self, channel: ChannelId, data: &[u8], session: &mut Session) -> Result<(), Self::Error> {
            self.cmd = Some(String::from_utf8_lossy(data).into_owned());
            session.channel_success(channel)?;
            Ok(())
        }

        async fn data(&mut self, _channel: ChannelId, data: &[u8], _s: &mut Session) -> Result<(), Self::Error> {
            self.stdin.extend_from_slice(data);
            Ok(())
        }

        async fn channel_eof(&mut self, channel: ChannelId, session: &mut Session) -> Result<(), Self::Error> {
            // "eco": devuelve stdin; cualquier otra orden responde como un Linux llamado raspi-test.
            let (out, code) = match self.cmd.as_deref() {
                Some("eco") => (self.stdin.clone(), 0),
                Some("falla") => (b"FALLO|x".to_vec(), 3),
                _ => (b"raspi-test
Linux 6.6.31
".to_vec(), 0),
            };
            session.data(channel, out)?;
            session.exit_status_request(channel, code)?;
            session.eof(channel)?;
            session.close(channel)?;
            Ok(())
        }
    }

    /// Arranca un servidor de un solo cliente con la clave de host derivada de `seed`.
    async fn spawn_server(seed: u8) -> u16 {
        let key = PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]));
        let config = Arc::new(server::Config {
            keys: vec![key],
            auth_rejection_time: Duration::from_millis(10),
            auth_rejection_time_initial: Some(Duration::from_millis(0)),
            ..Default::default()
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((sock, _)) = listener.accept().await {
                if let Ok(running) = server::run_stream(config, sock, TestServer { cmd: None, stdin: Vec::new() }).await {
                    let _ = running.await;
                }
            }
        });
        port
    }

    fn with_policy(port: u16, password: &str, expected: Option<String>, accept: Option<String>) -> ConnectParams {
        let mut p = params("127.0.0.1", port, 3000);
        p.password = Zeroizing::new(password.into());
        p.policy = HostKeyPolicy { expected, accept };
        p
    }

    #[tokio::test]
    async fn host_key_lifecycle_and_exec() {
        // 1. Primera conexión: huella desconocida, no se envía la contraseña.
        let port = spawn_server(7).await;
        let fp = match connect(with_policy(port, "secreto", None, None)).await {
            Err(ConnectError::HostKey { state: HostKeyState::Desconocida, fingerprint }) => fingerprint,
            other => panic!("se esperaba huella desconocida: {:?}", other.err()),
        };
        assert!(fp.starts_with("SHA256:"));

        // 2. Huella confirmada por el usuario: conecta, autentica y ejecuta.
        let port = spawn_server(7).await;
        let ok = connect(with_policy(port, "secreto", None, Some(fp.clone()))).await.expect("debe conectar");
        assert_eq!(ok.host_key_state, HostKeyState::NuevaAceptada);
        assert_eq!(ok.fingerprint, fp);
        let cancel = CancellationToken::new();
        let out = exec(&ok.handle, "hostname; uname -sr", None, Duration::from_secs(3), &cancel).await.unwrap();
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(out.stdout, "raspi-test
Linux 6.6.31");
        // stdin llega íntegro (UTF-8) sin pasar por la línea de órdenes.
        let out = exec(&ok.handle, "eco", Some("Nombre: Alonso Martínez
".as_bytes()), Duration::from_secs(3), &cancel).await.unwrap();
        assert_eq!(out.stdout, "Nombre: Alonso Martínez");
        let out = exec(&ok.handle, "falla", None, Duration::from_secs(3), &cancel).await.unwrap();
        assert_eq!(out.exit_code, Some(3));
        // Cancelación: una operación cancelada no espera al tiempo de espera.
        cancel.cancel();
        assert!(matches!(exec(&ok.handle, "eco", None, Duration::from_secs(3), &cancel).await, Err(ExecError::Cancelled)));
        disconnect(&ok.handle).await;

        // 3. Huella conocida + contraseña incorrecta: autenticación rechazada (no error de red).
        let port = spawn_server(7).await;
        match connect(with_policy(port, "incorrecta", Some(fp.clone()), None)).await {
            Err(ConnectError::AuthRejected) => {}
            other => panic!("se esperaba autenticación rechazada: {:?}", other.err()),
        }

        // 4. El servidor cambia de clave: se bloquea aunque la contraseña sea correcta.
        let port = spawn_server(9).await;
        match connect(with_policy(port, "secreto", Some(fp), None)).await {
            Err(ConnectError::HostKey { state: HostKeyState::Cambiada, .. }) => {}
            other => panic!("se esperaba huella cambiada: {:?}", other.err()),
        }
    }

    #[tokio::test]
    #[ignore = "depende de la red local: ejecutar con --ignored"]
    async fn silent_host_is_no_response() {
        // Dirección no enrutable que descarta paquetes: sin respuesta (no "apagado").
        match connect(params("10.255.255.1", 22, 1500)).await {
            Err(ConnectError::Network { state, .. }) => {
                assert!(matches!(state, NetworkState::SinRespuesta | NetworkState::Inalcanzable), "{state:?}")
            }
            other => panic!("se esperaba sin respuesta, se obtuvo {:?}", other.err()),
        }
    }
}
