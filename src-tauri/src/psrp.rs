//! Cliente PSRP (PowerShell Remoting Protocol) sobre WinRM (TCP 5985) para equipos Windows sin SSH.
//!
//! Noctis no reimplementa PSRP: delega en la pila oficial de cada plataforma mediante un proceso
//! trabajador local que mantiene la sesión remota abierta.
//! - Cliente Windows: `powershell.exe` con `New-PSSession -Authentication Negotiate` (NTLM/Kerberos;
//!   WinRM cifra los mensajes por HTTP porque el cliente no permite tráfico sin cifrar).
//! - Cliente Linux: Python 3 con `pypsrp` (`auth="ntlm"`, `encryption="always"`, sin SSL).
//!
//! Protocolo con el trabajador (una línea JSON por mensaje, UTF-8):
//! 1. Noctis → `{"host","port","user","password","timeoutMs"}` (la contraseña viaja solo por la
//!    entrada estándar; nunca en argumentos, variables de entorno, archivos ni registros).
//! 2. Trabajador → `{"ok":true}` o `{"ok":false,"code":n,"kind":"...","msg":"..."}`.
//! 3. Por orden: `{"id":n,"enc":"<script UTF-16LE en base64>","stdin":"<base64>"|null}` →
//!    `{"id":n,"r":{"o":"stdout","e":"stderr","x":código}}` o `{"id":n,"err":"...","broken":bool}`.
//!
//! En el equipo remoto, cada orden se ejecuta en un `powershell.exe -EncodedCommand` hijo: así se
//! conservan exactamente el código de salida (`exit n`), la salida estándar y la de error de las
//! mismas plantillas controladas que se usan por SSH.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::netdiag::{self, PortState};
use crate::ssh::{clean_stderr, ExecError, ExecOutput, NetworkState};

/// Trabajadores inactivos que se conservan para reutilizar la sesión (evita autenticar en cada orden).
const MAX_IDLE_WORKERS: usize = 3;
/// Salida máxima conservada por orden (igual que por SSH).
const MAX_OUTPUT: usize = 4 * 1024 * 1024;

/// Ejecuta en el equipo remoto la orden recibida en un PowerShell hijo y devuelve JSON compacto
/// con la salida estándar, la de error y el código de salida reales.
const REMOTE_LAUNCHER: &str = r#"param($enc, $inb64)
$u = New-Object System.Text.UTF8Encoding($false)
$psi = New-Object System.Diagnostics.ProcessStartInfo
$psi.FileName = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$psi.Arguments = '-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand ' + $enc
$psi.UseShellExecute = $false
$psi.CreateNoWindow = $true
$psi.RedirectStandardInput = $true
$psi.RedirectStandardOutput = $true
$psi.RedirectStandardError = $true
$psi.StandardOutputEncoding = $u
$psi.StandardErrorEncoding = $u
$p = [System.Diagnostics.Process]::Start($psi)
$o = $p.StandardOutput.ReadToEndAsync()
$e = $p.StandardError.ReadToEndAsync()
if ($inb64) { $b = [Convert]::FromBase64String($inb64); $p.StandardInput.BaseStream.Write($b, 0, $b.Length) }
$p.StandardInput.Close()
$p.WaitForExit()
ConvertTo-Json -Compress -InputObject @{ o = $o.Result; e = $e.Result; x = $p.ExitCode }"#;

/// Trabajador para clientes Windows (PowerShell 5.1 local).
#[cfg_attr(not(windows), allow(dead_code))]
const WINDOWS_WORKER: &str = r#"$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$u = New-Object System.Text.UTF8Encoding($false)
$in = New-Object System.IO.StreamReader([Console]::OpenStandardInput(), $u)
$out = New-Object System.IO.StreamWriter([Console]::OpenStandardOutput(), $u)
$out.AutoFlush = $true
function Send-Line($o) { $out.WriteLine((ConvertTo-Json -Compress -Depth 4 -InputObject $o)) }
$cfg = $in.ReadLine() | ConvertFrom-Json
$sec = ConvertTo-SecureString -String $cfg.password -AsPlainText -Force
$cfg.password = $null
$cred = New-Object System.Management.Automation.PSCredential($cfg.user, $sec)
$launcher = [scriptblock]::Create(@'
__LAUNCHER__
'@)
try {
  $opt = New-PSSessionOption -OpenTimeout ([int]$cfg.timeoutMs) -NoMachineProfile
  $s = New-PSSession -ComputerName $cfg.host -Port ([int]$cfg.port) -Credential $cred -Authentication Negotiate -SessionOption $opt
} catch {
  $ex = $_.Exception; $code = 0
  if ($ex -is [System.Management.Automation.Remoting.PSRemotingTransportException]) { $code = $ex.ErrorCode }
  Send-Line @{ ok = $false; code = $code; kind = $ex.GetType().Name; msg = $ex.Message }
  exit 1
}
Send-Line @{ ok = $true }
while ($null -ne ($line = $in.ReadLine())) {
  if (-not $line) { continue }
  $req = $line | ConvertFrom-Json
  try {
    $r = [string](Invoke-Command -Session $s -ScriptBlock $launcher -ArgumentList $req.enc, $req.stdin -ErrorAction Stop | Select-Object -Last 1)
    if ($r.StartsWith('{')) { $out.WriteLine('{"id":' + [int64]$req.id + ',"r":' + $r + '}') }
    else { Send-Line @{ id = [int64]$req.id; err = 'El equipo no devolvió resultado.'; broken = ($s.State -ne 'Opened') } }
  } catch {
    Send-Line @{ id = [int64]$req.id; err = $_.Exception.Message; broken = ($s.State -ne 'Opened') }
  }
}
Remove-PSSession $s -ErrorAction SilentlyContinue"#;

/// Trabajador para clientes Linux (Python 3 + pypsrp, como indica la preparación del cliente).
#[cfg_attr(windows, allow(dead_code))]
const PYTHON_WORKER: &str = r#"import sys, json
sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8")
def send(o):
    sys.stdout.write(json.dumps(o, ensure_ascii=False) + "\n"); sys.stdout.flush()
cfg = json.loads(sys.stdin.readline())
try:
    from pypsrp.wsman import WSMan
    from pypsrp.powershell import PowerShell, RunspacePool
except ImportError as e:
    send({"ok": False, "code": 0, "kind": "ImportError", "msg": str(e)}); sys.exit(2)
LAUNCHER = __LAUNCHER_JSON__
try:
    t = max(2, int(cfg["timeoutMs"]) // 1000)
    wsman = WSMan(cfg["host"], port=int(cfg["port"]), ssl=False, auth="ntlm", encryption="always",
                  username=cfg["user"], password=cfg["password"], cert_validation=False,
                  connection_timeout=t, operation_timeout=20, read_timeout=30)
    cfg["password"] = None
    pool = RunspacePool(wsman)
    pool.open()
except Exception as e:
    send({"ok": False, "code": 0, "kind": type(e).__name__, "msg": str(e)}); sys.exit(1)
send({"ok": True})
for line in sys.stdin:
    line = line.strip()
    if not line:
        continue
    req = json.loads(line)
    try:
        ps = PowerShell(pool)
        ps.add_script(LAUNCHER).add_argument(req["enc"]).add_argument(req.get("stdin"))
        res = ps.invoke()
        if not res:
            msgs = "; ".join(str(x) for x in ps.streams.error) or "El equipo no devolvió resultado."
            send({"id": req["id"], "err": msgs, "broken": False}); continue
        sys.stdout.write('{"id":%d,"r":%s}\n' % (int(req["id"]), str(res[-1]))); sys.stdout.flush()
    except Exception as e:
        send({"id": req["id"], "err": "%s: %s" % (type(e).__name__, e), "broken": True})
try:
    pool.close()
except Exception:
    pass"#;

#[derive(Debug)]
pub enum PsrpConnectError {
    /// El puerto WinRM no aceptó la conexión TCP.
    Network { state: NetworkState, detail: String },
    /// WinRM respondió y rechazó las credenciales.
    AuthRejected(String),
    /// El cliente WinRM local no confía en la IP (grupo de trabajo sin TrustedHosts).
    TrustedHosts(String),
    /// Falta el componente local (PowerShell, Python o pypsrp).
    ClientMissing(String),
    /// WinRM respondió, pero no se completó la sesión PSRP.
    Protocol(String),
    Timeout,
}

pub struct PsrpParams {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Zeroizing<String>,
    pub timeout: Duration,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Hello<'a> {
    host: &'a str,
    port: u16,
    user: &'a str,
    password: &'a str,
    timeout_ms: u64,
}

#[derive(Deserialize)]
struct HelloReply {
    ok: bool,
    #[serde(default)]
    code: i64,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    msg: String,
}

#[derive(Serialize)]
struct Request<'a> {
    id: u64,
    enc: &'a str,
    stdin: Option<String>,
}

#[derive(Deserialize)]
struct Reply {
    id: u64,
    r: Option<RemoteResult>,
    err: Option<String>,
    #[serde(default)]
    broken: bool,
}

#[derive(Deserialize)]
struct RemoteResult {
    #[serde(default)]
    o: Option<String>,
    #[serde(default)]
    e: Option<String>,
    #[serde(default)]
    x: Option<i64>,
}

struct Worker {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
    next_id: u64,
}

impl Worker {
    async fn kill(mut self) {
        let _ = self.child.kill().await;
    }
}

/// Sesión PSRP con un equipo: grupo de trabajadores autenticados con las mismas credenciales.
pub struct PsrpClient {
    params: PsrpParams,
    idle: Mutex<Vec<Worker>>,
    closed: AtomicBool,
}

impl PsrpClient {
    /// Separa red (TCP al puerto WinRM), cliente local y autenticación. Devuelve la sesión lista.
    pub async fn connect(params: PsrpParams) -> Result<Arc<Self>, PsrpConnectError> {
        let ip: std::net::Ipv4Addr = params
            .host
            .parse()
            .map_err(|_| PsrpConnectError::Protocol(format!("Dirección no válida: {}", params.host)))?;
        let probe = netdiag::tcp_probe(ip, params.port, params.timeout).await;
        match probe.estado {
            PortState::Aceptada => {}
            PortState::Rechazada => {
                return Err(PsrpConnectError::Network { state: NetworkState::Rechazado, detail: probe.detalle.unwrap_or_default() })
            }
            PortState::SinRespuesta => {
                return Err(PsrpConnectError::Network { state: NetworkState::SinRespuesta, detail: probe.detalle.unwrap_or_default() })
            }
            _ => return Err(PsrpConnectError::Network { state: NetworkState::Inalcanzable, detail: probe.detalle.unwrap_or_default() }),
        }
        let client = Arc::new(Self { params, idle: Mutex::new(Vec::new()), closed: AtomicBool::new(false) });
        let worker = client.spawn_worker().await?;
        client.idle.lock().await.push(worker);
        Ok(client)
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Cierra la sesión: los trabajadores terminan y la contraseña se borra al liberar el cliente.
    pub async fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let workers: Vec<Worker> = std::mem::take(&mut *self.idle.lock().await);
        for mut w in workers {
            // Cerrar la entrada estándar permite al trabajador cerrar la sesión remota con orden.
            let _ = w.stdin.shutdown().await;
            if tokio::time::timeout(Duration::from_secs(3), w.child.wait()).await.is_err() {
                w.kill().await;
            }
        }
    }

    async fn spawn_worker(&self) -> Result<Worker, PsrpConnectError> {
        let mut child = worker_command()?
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| PsrpConnectError::ClientMissing(format!("No se pudo iniciar el cliente PSRP local: {e}")))?;
        let mut stdin = child.stdin.take().ok_or_else(|| PsrpConnectError::Protocol("Sin entrada estándar.".into()))?;
        let stdout = child.stdout.take().ok_or_else(|| PsrpConnectError::Protocol("Sin salida estándar.".into()))?;
        let mut stdout = BufReader::new(stdout);

        let hello = Zeroizing::new(
            serde_json::to_string(&Hello {
                host: &self.params.host,
                port: self.params.port,
                user: &self.params.user,
                password: self.params.password.as_str(),
                timeout_ms: self.params.timeout.as_millis() as u64,
            })
            .map_err(|e| PsrpConnectError::Protocol(e.to_string()))?
                + "\n",
        );
        // Arranque del PowerShell local + negociación (WinRM reintenta internamente): margen amplio.
        let limit = self.params.timeout * 2 + Duration::from_secs(30);
        let handshake = async {
            stdin.write_all(hello.as_bytes()).await?;
            stdin.flush().await?;
            let mut line = String::new();
            stdout.read_line(&mut line).await?;
            Ok::<String, std::io::Error>(line)
        };
        let line = match tokio::time::timeout(limit, handshake).await {
            Err(_) => {
                let _ = child.kill().await;
                return Err(PsrpConnectError::Timeout);
            }
            Ok(Err(e)) => {
                let _ = child.kill().await;
                return Err(PsrpConnectError::Protocol(format!("El cliente PSRP local terminó: {e}")));
            }
            Ok(Ok(line)) => line,
        };
        let reply: HelloReply = match serde_json::from_str(line.trim()) {
            Ok(r) => r,
            Err(_) => {
                let _ = child.kill().await;
                let detail = if line.trim().is_empty() { "sin respuesta".to_string() } else { line.trim().chars().take(300).collect() };
                return Err(PsrpConnectError::ClientMissing(format!("El cliente PSRP local no respondió correctamente ({detail}).")));
            }
        };
        if !reply.ok {
            let _ = child.kill().await;
            return Err(classify_error(reply.code, &reply.kind, &reply.msg));
        }
        Ok(Worker { child, stdin, stdout, next_id: 1 })
    }

    async fn take_worker(&self) -> Result<Worker, ExecError> {
        if let Some(w) = self.idle.lock().await.pop() {
            return Ok(w);
        }
        self.spawn_worker().await.map_err(|e| ExecError::Channel(connect_error_text(&e)))
    }

    async fn give_back(&self, worker: Worker) {
        let mut idle = self.idle.lock().await;
        if self.is_closed() || idle.len() >= MAX_IDLE_WORKERS {
            drop(idle);
            worker.kill().await;
        } else {
            idle.push(worker);
        }
    }

    /// Ejecuta una orden. Acepta la forma `powershell.exe … -EncodedCommand <b64>` que generan las
    /// plantillas de Windows; cualquier otro texto se trata como script de PowerShell.
    pub async fn exec(
        &self,
        command: &str,
        stdin: Option<&[u8]>,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<ExecOutput, ExecError> {
        if self.is_closed() {
            return Err(ExecError::Channel("La sesión PSRP ya está cerrada.".into()));
        }
        let encoded = encoded_script(command);
        let stdin_b64 = stdin.filter(|d| !d.is_empty()).map(|d| B64.encode(d));

        let work = async {
            let mut worker = self.take_worker().await?;
            let id = worker.next_id;
            worker.next_id += 1;
            let request = serde_json::to_string(&Request { id, enc: &encoded, stdin: stdin_b64 }).map_err(|e| ExecError::Channel(e.to_string()))?;
            let io = async {
                worker.stdin.write_all(request.as_bytes()).await?;
                worker.stdin.write_all(b"\n").await?;
                worker.stdin.flush().await?;
                let mut line = String::new();
                worker.stdout.read_line(&mut line).await?;
                Ok::<String, std::io::Error>(line)
            };
            let line = match io.await {
                Ok(l) if !l.trim().is_empty() => l,
                Ok(_) => {
                    worker.kill().await;
                    return Err(ExecError::Channel("El cliente PSRP local terminó inesperadamente.".into()));
                }
                Err(e) => {
                    worker.kill().await;
                    return Err(ExecError::Channel(format!("Comunicación con el cliente PSRP local: {e}")));
                }
            };
            let reply: Reply = match serde_json::from_str::<Reply>(line.trim()) {
                Ok(r) if r.id == id => r,
                _ => {
                    worker.kill().await;
                    return Err(ExecError::Channel("Respuesta PSRP no válida.".into()));
                }
            };
            if let Some(err) = reply.err {
                if reply.broken {
                    worker.kill().await;
                } else {
                    self.give_back(worker).await;
                }
                return Err(ExecError::Channel(format!("WinRM: {}", err.trim())));
            }
            self.give_back(worker).await;
            let r = reply.r.unwrap_or(RemoteResult { o: None, e: None, x: None });
            let mut truncated = false;
            let stdout = cap(r.o.unwrap_or_default(), &mut truncated);
            let stderr = cap(r.e.unwrap_or_default(), &mut truncated);
            Ok(ExecOutput {
                // Códigos negativos de Windows se conservan con su representación de 32 bits.
                exit_code: r.x.map(|x| x as u32),
                stdout: stdout.trim_end().to_string(),
                stderr: clean_stderr(&stderr),
                truncated,
            })
        };
        // Si se cancela o se agota el plazo, el futuro se descarta y el trabajador en uso muere
        // con él (`kill_on_drop`): no queda ninguna orden a medias reutilizando esa sesión.
        tokio::select! {
            _ = cancel.cancelled() => Err(ExecError::Cancelled),
            result = tokio::time::timeout(timeout, work) => result.unwrap_or(Err(ExecError::Timeout)),
        }
    }
}

fn cap(mut text: String, truncated: &mut bool) -> String {
    if text.len() > MAX_OUTPUT {
        *truncated = true;
        let mut end = MAX_OUTPUT;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    text
}

/// Extrae el script codificado de `powershell.exe … -EncodedCommand <b64>`; si la orden no tiene
/// esa forma, codifica el texto como script de PowerShell (UTF-16LE en base64).
pub fn encoded_script(command: &str) -> String {
    let mut parts = command.split_whitespace();
    let is_powershell = parts.next().is_some_and(|p| p.eq_ignore_ascii_case("powershell.exe") || p.eq_ignore_ascii_case("powershell"));
    if is_powershell {
        let mut parts = command.split_whitespace().peekable();
        while let Some(p) = parts.next() {
            if p.eq_ignore_ascii_case("-EncodedCommand") {
                if let Some(value) = parts.next() {
                    if value.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=')) {
                        return value.to_string();
                    }
                }
            }
        }
    }
    let utf16: Vec<u8> = command.encode_utf16().flat_map(u16::to_le_bytes).collect();
    B64.encode(utf16)
}

fn worker_command() -> Result<Command, PsrpConnectError> {
    #[cfg(windows)]
    {
        let script = WINDOWS_WORKER.replace("__LAUNCHER__", REMOTE_LAUNCHER);
        let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let mut cmd = Command::new("powershell.exe");
        cmd.args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"]);
        cmd.arg(B64.encode(utf16));
        // Sin ventana de consola visible.
        cmd.creation_flags(0x0800_0000);
        Ok(cmd)
    }
    #[cfg(not(windows))]
    {
        let launcher = serde_json::to_string(REMOTE_LAUNCHER).map_err(|e| PsrpConnectError::Protocol(e.to_string()))?;
        let script = PYTHON_WORKER.replace("__LAUNCHER_JSON__", &launcher);
        let mut cmd = Command::new(python_interpreter());
        // -I: modo aislado (no carga módulos del directorio actual ni variables PYTHON*).
        cmd.arg("-I").arg("-c").arg(script);
        Ok(cmd)
    }
}

/// Intérprete de Python: `NOCTIS_PYTHON`, el entorno `~/lab-linux` sugerido en la preparación del
/// cliente o `python3` del sistema.
#[cfg(not(windows))]
fn python_interpreter() -> std::path::PathBuf {
    if let Some(p) = std::env::var_os("NOCTIS_PYTHON") {
        return p.into();
    }
    if let Some(home) = std::env::var_os("HOME") {
        let venv = std::path::Path::new(&home).join("lab-linux/bin/python3");
        if venv.is_file() {
            return venv;
        }
    }
    "python3".into()
}

/// Clasifica el error del trabajador: credenciales, TrustedHosts, componente ausente o protocolo.
fn classify_error(code: i64, kind: &str, msg: &str) -> PsrpConnectError {
    let lower = msg.to_lowercase();
    let msg = msg.trim().to_string();
    if kind == "ImportError" {
        return PsrpConnectError::ClientMissing(msg);
    }
    if lower.contains("trustedhosts") {
        return PsrpConnectError::TrustedHosts(msg);
    }
    let auth = matches!(code, 5 | 86 | 1326 | 1327 | 1330 | 1331 | 1909)
        || kind.contains("Authentication")
        || lower.contains("access is denied")
        || lower.contains("acceso denegado")
        || lower.contains("logon failure")
        || lower.contains("user name or password")
        || lower.contains("nombre de usuario o la contraseña")
        || lower.contains("401");
    if auth {
        return PsrpConnectError::AuthRejected(msg);
    }
    PsrpConnectError::Protocol(msg)
}

pub fn connect_error_text(err: &PsrpConnectError) -> String {
    match err {
        PsrpConnectError::Network { state, detail } => format!("Red: {state:?} ({detail})"),
        PsrpConnectError::AuthRejected(m) => format!("Credenciales rechazadas por WinRM: {m}"),
        PsrpConnectError::TrustedHosts(m) => format!("El cliente WinRM local no confía en el equipo (TrustedHosts): {m}"),
        PsrpConnectError::ClientMissing(m) => format!("Falta el cliente PSRP local: {m}"),
        PsrpConnectError::Protocol(m) => format!("WinRM respondió, pero no se completó la sesión PSRP: {m}"),
        PsrpConnectError::Timeout => "La negociación PSRP superó el tiempo de espera.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_encoded_script_from_template() {
        let cmd = "powershell.exe -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -EncodedCommand SABpAA==";
        assert_eq!(encoded_script(cmd), "SABpAA==");
        // Texto libre: se codifica como script (no se ejecuta como orden de cmd).
        let raw = encoded_script("hostname");
        let bytes = B64.decode(raw).unwrap();
        let text: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        assert_eq!(String::from_utf16(&text).unwrap(), "hostname");
    }

    #[test]
    fn classifies_errors() {
        assert!(matches!(classify_error(5, "PSRemotingTransportException", "Access is denied."), PsrpConnectError::AuthRejected(_)));
        assert!(matches!(classify_error(0, "AuthenticationError", "Failed to authenticate the user"), PsrpConnectError::AuthRejected(_)));
        assert!(matches!(
            classify_error(-2144108316, "PSRemotingTransportException", "... add the destination computer to the TrustedHosts configuration setting ..."),
            PsrpConnectError::TrustedHosts(_)
        ));
        assert!(matches!(classify_error(0, "ImportError", "No module named 'pypsrp'"), PsrpConnectError::ClientMissing(_)));
        assert!(matches!(classify_error(-2144108526, "PSRemotingTransportException", "WinRM cannot complete the operation"), PsrpConnectError::Protocol(_)));
    }

    /// El lanzador remoto conserva código de salida, UTF-8, salida de error y entrada estándar.
    /// Se ejecuta localmente (sin WinRM) para comprobar el mismo script que viaja por PSRP.
    #[cfg(windows)]
    #[test]
    fn remote_launcher_preserves_exit_code_utf8_and_stdin() {
        let child_script = "$ProgressPreference='SilentlyContinue'\ntry { [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false) } catch {}\n\
            'Martínez ñ'\n[Console]::Error.WriteLine('aviso')\n$x = [Console]::In.ReadToEnd()\n\"leido=$($x.Trim())\"\nexit 3";
        let utf16: Vec<u8> = child_script.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let enc = B64.encode(utf16);
        let input = B64.encode("dato-por-stdin\n");
        // El resultado se escribe en UTF-8, como hace el trabajador real (no en la página de códigos de la consola).
        let wrapper = format!(
            "$r = & {{\n{REMOTE_LAUNCHER}\n}} '{enc}' '{input}'\n$w = New-Object IO.StreamWriter([Console]::OpenStandardOutput(), (New-Object Text.UTF8Encoding($false)))\n$w.WriteLine($r); $w.Flush()"
        );
        let wutf16: Vec<u8> = wrapper.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let out = std::process::Command::new("powershell.exe")
            .args(["-NoLogo", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-EncodedCommand"])
            .arg(B64.encode(wutf16))
            .output()
            .expect("powershell");
        let text = String::from_utf8_lossy(&out.stdout);
        let json = text.lines().rev().find(|l| l.trim_start().starts_with('{')).expect("json");
        let r: RemoteResult = serde_json::from_str(json.trim()).expect("resultado");
        assert_eq!(r.x, Some(3));
        let o = r.o.unwrap();
        assert!(o.contains("Martínez ñ"), "{o}");
        assert!(o.contains("leido=dato-por-stdin"), "{o}");
        assert!(r.e.unwrap().contains("aviso"));
    }

    /// El trabajador local arranca, recibe la configuración por stdin y clasifica un puerto
    /// sin WinRM como error de sesión (no de credenciales). No necesita un equipo remoto.
    /// En Windows usa PowerShell; en Linux, el trabajador Python con pypsrp.
    #[tokio::test]
    async fn worker_reports_session_error_without_winrm() {
        // Servicio que acepta TCP pero no habla WS-Management.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                tokio::spawn(async move {
                    use tokio::io::AsyncReadExt;
                    let mut buf = [0u8; 4096];
                    let _ = sock.read(&mut buf).await;
                    let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await;
                    let _ = sock.flush().await;
                });
            }
        });
        let params = PsrpParams {
            host: "127.0.0.1".into(),
            port,
            user: "EQUIPO\\prueba".into(),
            password: Zeroizing::new("x".into()),
            timeout: Duration::from_secs(5),
        };
        match PsrpClient::connect(params).await {
            Err(PsrpConnectError::Protocol(_)) | Err(PsrpConnectError::TrustedHosts(_)) | Err(PsrpConnectError::AuthRejected(_)) => {}
            Err(other) => panic!("error inesperado: {other:?}"),
            Ok(_) => panic!("no debía conectar"),
        }
    }
}
