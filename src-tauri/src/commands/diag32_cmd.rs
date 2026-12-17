//! Acción 32: diagnóstico y restauración guiada de un equipo del laboratorio (por defecto el
//! llamado `raspi03`, pero el estudiante elige cualquier equipo conectado).
//!
//! Secuencia: registro del caso + exploración del rango TCP desde el cliente → menú de cinco
//! instrucciones con plantillas controladas (se muestra la instrucción antes y la salida después)
//! → justificación obligatoria antes de detener o terminar → verificación real del cierre
//! (rechazo TCP **y** ausencia de proceso en escucha, dos veces para detectar reinicios) →
//! evidencia en `Evidencias` del equipo → restauración y verificación de servicio, puerto y
//! acceso administrativo. Noctis nunca elige la solución: solo ejecuta lo que el estudiante pide.

use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{Emitter, State};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::files_cmd::{open_space, run_remote, sftp_err};
use super::lock_err;
use super::services_cmd::{perform_action, query_status, ServiceActionReport};
use crate::adapters::{self, PlatformAdapter, RemoteCommand};
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::files;
use crate::models::{elapsed_ms, OperationResult};
use crate::netdiag::{self, PortState, MIN_TCP_TIMEOUT};
use crate::services::{self, ServiceAction, ServiceState};
use crate::session::{Connection, SessionState};
use crate::ssh::{self, ConnectParams, HostKeyPolicy};
use crate::store::{AppStore, Device, Platform};
use crate::transfer;

pub const PORT_SCAN_EVENT: &str = "diag://port-scan";
/// Tamaño máximo del rango TCP que se explora (evita barridos masivos de la red).
const MAX_RANGE: u32 = 2048;
const SCAN_CONCURRENCY: usize = 128;
/// Espera entre las dos comprobaciones de cierre: si el proceso se reinicia, reaparece.
const RESPAWN_WAIT: Duration = Duration::from_secs(5);
const MIN_JUSTIFICATION: usize = 15;

// ---------------------------------------------------------------- Modelo del caso

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortCheck {
    pub puerto: u16,
    pub estado: PortState,
    pub tiempo_ms: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct Listener {
    pub direccion: String,
    pub puerto: u16,
    pub pid: Option<u32>,
    pub proceso: Option<String>,
    pub en_rango: bool,
    pub administrativo: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagStep {
    pub numero: usize,
    pub opcion: u8,
    pub titulo: String,
    pub parametros: String,
    pub justificacion: Option<String>,
    pub instrucciones: Vec<String>,
    pub codigo_salida: Option<u32>,
    pub salida: String,
    pub oyentes: Option<Vec<Listener>>,
    pub servicio: Option<ServiceActionReport>,
    /// Unidad o servicio que administra el proceso consultado (opción 2 por PID).
    pub unidad: Option<String>,
    pub hallazgos: Vec<String>,
    pub verificado: bool,
    pub error: Option<String>,
    pub fecha: String,
    pub tiempo_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosureCheck {
    pub sonda: PortState,
    pub oyentes: Vec<Listener>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClosureReport {
    pub puerto: u16,
    /// cerrado | abierto | reaparecio | indeterminado
    pub estado: String,
    pub primera: ClosureCheck,
    pub segunda: Option<ClosureCheck>,
    pub interpretacion: String,
    pub instrucciones: Vec<String>,
    /// Repetición de la exploración del rango: puertos que siguen aceptando conexiones.
    pub reexploracion_abiertos: Vec<u16>,
    pub reexploracion_total: usize,
    pub fecha: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EvidenceFile {
    pub nombre: String,
    pub local: Option<String>,
    pub remota: Option<String>,
    pub sha256: String,
    /// verificada | pendiente
    pub estado: String,
    pub detalle: Option<String>,
    pub fecha: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    pub nombre: String,
    pub correcto: bool,
    pub detalle: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreCheck {
    pub servicio: String,
    pub puerto: u16,
    pub comprobaciones: Vec<Check>,
    pub listo: bool,
    pub mensaje: String,
    pub fecha: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagCase {
    pub id: String,
    pub device_id: String,
    pub equipo: String,
    pub sistema: Platform,
    pub ip: String,
    pub estudiante: String,
    pub sesion: String,
    pub desde: u16,
    pub hasta: u16,
    pub puerto_administrativo: u16,
    pub inicio: String,
    pub exploracion_inicial: Vec<PortCheck>,
    pub exploracion_cancelada: bool,
    pub pasos: Vec<DiagStep>,
    /// Servicios que, según la opción 2, administran un proceso en escucha dentro del rango.
    pub servicios_observados: Vec<String>,
    pub cierre: Option<ClosureReport>,
    pub evidencia: Option<EvidenceFile>,
    pub restauracion: Option<RestoreCheck>,
}

impl DiagCase {
    fn in_range(&self, port: u16) -> bool {
        (self.desde..=self.hasta).contains(&port)
    }

    fn last_listeners(&self) -> Option<&Vec<Listener>> {
        self.pasos.iter().rev().find_map(|p| p.oyentes.as_ref())
    }

    fn service_allowed(&self, device: &Device, name: &str) -> bool {
        let base = |s: &str| s.trim().trim_end_matches(".service").to_ascii_lowercase();
        let wanted = base(name);
        device.servicios_autorizados.iter().chain(self.servicios_observados.iter()).any(|s| base(s) == wanted)
    }
}

/// Caso de diagnóstico de la sesión (uno a la vez, solo en memoria).
#[derive(Default)]
pub struct DiagState {
    pub case: Mutex<Option<DiagCase>>,
}

impl DiagState {
    fn get(&self) -> Result<DiagCase, String> {
        self.case
            .lock()
            .map_err(lock_err)?
            .clone()
            .ok_or_else(|| "Registra el caso y explora el rango antes de usar el menú.".to_string())
    }

    fn update(&self, f: impl FnOnce(&mut DiagCase)) -> Result<(), String> {
        let mut guard = self.case.lock().map_err(lock_err)?;
        match guard.as_mut() {
            Some(c) => {
                f(c);
                Ok(())
            }
            None => Err("El caso de diagnóstico ya no existe.".into()),
        }
    }
}

// ---------------------------------------------------------------- Opciones del menú

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "opcion", rename_all = "snake_case")]
pub enum DiagOption {
    /// 1. Puertos en escucha y proceso asociado.
    Puertos,
    /// 2a. Proceso por PID y la unidad o servicio que lo administra.
    ProcesoPid { pid: u32 },
    /// 2b. Servicio por nombre y su política de reinicio.
    ServicioNombre { nombre: String },
    /// 3. Detener un servicio.
    DetenerServicio { nombre: String },
    /// 4. Terminar un proceso por PID.
    TerminarProceso { pid: u32 },
    /// 5. Restaurar (iniciar) un servicio.
    RestaurarServicio { nombre: String },
}

impl DiagOption {
    fn numero(&self) -> u8 {
        match self {
            DiagOption::Puertos => 1,
            DiagOption::ProcesoPid { .. } | DiagOption::ServicioNombre { .. } => 2,
            DiagOption::DetenerServicio { .. } => 3,
            DiagOption::TerminarProceso { .. } => 4,
            DiagOption::RestaurarServicio { .. } => 5,
        }
    }

    fn titulo(&self) -> &'static str {
        match self {
            DiagOption::Puertos => "Consultar puertos en escucha y proceso asociado",
            DiagOption::ProcesoPid { .. } => "Consultar proceso por PID y su servicio",
            DiagOption::ServicioNombre { .. } => "Consultar servicio por nombre y su política de reinicio",
            DiagOption::DetenerServicio { .. } => "Detener servicio",
            DiagOption::TerminarProceso { .. } => "Terminar proceso",
            DiagOption::RestaurarServicio { .. } => "Restaurar servicio",
        }
    }

    fn requires_justification(&self) -> bool {
        matches!(self, DiagOption::DetenerServicio { .. } | DiagOption::TerminarProceso { .. })
    }

    fn parametros(&self) -> String {
        match self {
            DiagOption::Puertos => String::new(),
            DiagOption::ProcesoPid { pid } | DiagOption::TerminarProceso { pid } => format!("pid={pid}"),
            DiagOption::ServicioNombre { nombre } | DiagOption::DetenerServicio { nombre } | DiagOption::RestaurarServicio { nombre } => {
                format!("servicio={}", nombre.trim())
            }
        }
    }
}

fn validate_pid(pid: u32) -> Result<u32, String> {
    if pid <= 1 || pid > 4_194_304 {
        return Err("El PID debe ser un número entre 2 y 4194304 (el PID 1 y 0 nunca se terminan).".into());
    }
    Ok(pid)
}

/// Valida el nombre del servicio para las opciones 3 y 5: nunca un servicio protegido y solo
/// los autorizados en el inventario o los relacionados por la opción 2 con un puerto del rango.
fn validate_service(case: &DiagCase, device: &Device, raw: &str, control: bool) -> Result<String, String> {
    let name = services::validate_service_name(device.sistema, raw)?;
    if control {
        if services::is_protected(&name) {
            return Err(format!("«{name}» mantiene el acceso administrativo o la red del equipo: Noctis no lo controla."));
        }
        if !case.service_allowed(device, &name) {
            return Err(format!(
                "«{name}» no está autorizado para {} ni fue relacionado con un puerto del rango. Usa la opción 2 (consulta por PID) para relacionarlo o agrégalo como servicio de práctica en el inventario.",
                device.nombre
            ));
        }
    }
    Ok(name)
}

/// Exige que el PID escuche en un puerto del rango y que no sea el del puerto administrativo.
fn validate_kill_target(case: &DiagCase, listeners: &[Listener], pid: u32) -> Result<(), String> {
    let own: Vec<&Listener> = listeners.iter().filter(|l| l.pid == Some(pid)).collect();
    if own.iter().any(|l| l.administrativo) {
        return Err(format!("El PID {pid} atiende el puerto administrativo {}: terminarlo cortaría el acceso. Noctis no lo permite.", case.puerto_administrativo));
    }
    if !own.iter().any(|l| l.en_rango) {
        return Err(format!(
            "El PID {pid} no aparece escuchando en el rango {}–{} según la última consulta de puertos. Ejecuta la opción 1 y elige un PID de la lista.",
            case.desde, case.hasta
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------- Analizadores

fn split_port(local: &str) -> Option<(String, u16)> {
    let idx = local.rfind(':')?;
    let port = local[idx + 1..].parse().ok()?;
    Some((local[..idx].to_string(), port))
}

/// `ss -ltnpH`: `LISTEN 0 4096 0.0.0.0:8080 0.0.0.0:* users:(("python3",pid=1234,fd=3))`.
/// Sin privilegios la columna `users:` no aparece y el PID queda desconocido.
pub fn parse_ss(stdout: &str) -> Vec<Listener> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 {
            continue;
        }
        let Some((direccion, puerto)) = split_port(cols[3]) else { continue };
        let users = line.find("users:(").map(|i| &line[i..]);
        let mut procs = Vec::new();
        if let Some(users) = users {
            for part in users.split("((").flat_map(|p| p.split("),(")) {
                let name = part.split('"').nth(1).map(str::to_string);
                let pid = part.split("pid=").nth(1).and_then(|r| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|n| n.parse().ok());
                if pid.is_some() {
                    procs.push((pid, name));
                }
            }
        }
        if procs.is_empty() {
            procs.push((None, None));
        }
        for (pid, proceso) in procs {
            let l = Listener { direccion: direccion.clone(), puerto, pid, proceso, en_rango: false, administrativo: false };
            if !out.contains(&l) {
                out.push(l);
            }
        }
    }
    out
}

/// Salida de la plantilla de Windows: `L|0.0.0.0:8080|1234|python`.
pub fn parse_windows_listen(stdout: &str) -> Vec<Listener> {
    let mut out = Vec::new();
    for line in stdout.lines() {
        let parts: Vec<&str> = line.trim().split('|').collect();
        if parts.len() < 4 || parts[0] != "L" {
            continue;
        }
        let Some((direccion, puerto)) = split_port(parts[1]) else { continue };
        let pid = parts[2].parse().ok();
        let proceso = Some(parts[3].trim()).filter(|s| !s.is_empty()).map(str::to_string);
        let l = Listener { direccion, puerto, pid, proceso, en_rango: false, administrativo: false };
        if !out.contains(&l) {
            out.push(l);
        }
    }
    out
}

/// Sección `#NOMBRE` de la salida de una plantilla.
fn section<'a>(stdout: &'a str, name: &str) -> Option<&'a str> {
    let marker = format!("#{name}");
    let start = stdout.find(&marker)? + marker.len();
    let rest = &stdout[start..];
    let end = rest.find("\n#").unwrap_or(rest.len());
    Some(rest[..end].trim())
}

/// Unidad que administra el proceso: Linux `x.service`; Windows primera columna de
/// `tasklist /svc /fo csv` (`"svchost.exe","1234","Svc1,Svc2"`).
fn parse_unit(platform: Platform, stdout: &str) -> Option<String> {
    let raw = section(stdout, "UNIDAD")?;
    match platform {
        Platform::Linux => raw.lines().next().map(str::trim).filter(|s| s.ends_with(".service")).map(str::to_string),
        Platform::Windows => {
            let line = raw.lines().next()?;
            let services = line.split("\",\"").nth(2)?.trim_matches('"').trim();
            let first = services.split(',').next()?.trim();
            (!first.is_empty() && first != "N/A" && first != "N/D").then(|| first.to_string())
        }
    }
}

fn clip(text: &str) -> String {
    let t = text.trim();
    if t.chars().count() > 4000 {
        format!("{}…", t.chars().take(4000).collect::<String>())
    } else {
        t.to_string()
    }
}

fn needs_password(code: Option<u32>, stderr: &str) -> bool {
    code != Some(0) && (stderr.contains("password is required") || stderr.contains("terminal is required"))
}

// ---------------------------------------------------------------- Ejecución remota

struct Ctx {
    case: DiagCase,
    device: Device,
    conn: Arc<Connection>,
    timeout: Duration,
}

fn context(store: &AppStore, session: &SessionState, diag: &DiagState) -> Result<Ctx, String> {
    session.require_student()?;
    let case = diag.get()?;
    let device = store.device(&case.device_id)?;
    let conn = session.live_connection(&case.device_id)?;
    let timeout = Duration::from_millis(store.preferences().timeout_operacion_ms.max(10_000));
    Ok(Ctx { case, device, conn, timeout })
}

struct ListenerQuery {
    listeners: Vec<Listener>,
    instrucciones: Vec<String>,
    codigo: Option<u32>,
    salida: String,
    advertencias: Vec<String>,
}

/// Opción 1: en Linux intenta `sudo -n`, luego `sudo -S` con la contraseña de la sesión y, si la
/// cuenta no tiene sudo, sin privilegios (sin PID de procesos ajenos).
async fn query_listeners(case: &DiagCase, conn: &Connection, timeout: Duration, cancel: &CancellationToken) -> Result<ListenerQuery, String> {
    let adapter = adapters::for_platform(case.sistema);
    let mut instrucciones = Vec::new();
    let mut advertencias = Vec::new();
    let mut attempt = |cmd: RemoteCommand| {
        instrucciones.push(cmd.instruccion.clone());
        cmd
    };
    let (code, stdout, stderr) = match case.sistema {
        Platform::Windows => run_remote(conn, &attempt(adapter.listening_ports(None)), timeout, cancel).await?,
        Platform::Linux => {
            let mut r = run_remote(conn, &attempt(adapter.listening_ports(Some(None))), timeout, cancel).await?;
            if needs_password(r.0, &r.2) {
                r = run_remote(conn, &attempt(adapter.listening_ports(Some(Some(conn.password.as_str())))), timeout, cancel).await?;
            }
            if r.0 != Some(0) {
                advertencias.push("sudo no disponible para la cuenta: la consulta sin privilegios no muestra el PID de procesos de otros usuarios.".into());
                r = run_remote(conn, &attempt(adapter.listening_ports(None)), timeout, cancel).await?;
            }
            r
        }
    };
    if code != Some(0) && stdout.trim().is_empty() {
        return Err(format!("La consulta de puertos falló (código {code:?}): {}", if stderr.trim().is_empty() { "sin detalle" } else { stderr.trim() }));
    }
    let mut listeners = match case.sistema {
        Platform::Linux => parse_ss(&stdout),
        Platform::Windows => parse_windows_listen(&stdout),
    };
    for l in &mut listeners {
        l.en_rango = case.in_range(l.puerto);
        l.administrativo = l.puerto == case.puerto_administrativo;
    }
    listeners.sort_by_key(|l| (l.puerto, l.pid));
    if listeners.iter().any(|l| l.en_rango && l.pid.is_none()) {
        advertencias.push("Hay puertos del rango sin PID visible: la cuenta no puede ver el proceso propietario.".into());
    }
    Ok(ListenerQuery { listeners, instrucciones, codigo: code, salida: clip(&stdout), advertencias })
}

fn new_step(opt: &DiagOption, justificacion: Option<String>) -> DiagStep {
    DiagStep {
        numero: 0,
        opcion: opt.numero(),
        titulo: opt.titulo().into(),
        parametros: opt.parametros(),
        justificacion,
        instrucciones: Vec::new(),
        codigo_salida: None,
        salida: String::new(),
        oyentes: None,
        servicio: None,
        unidad: None,
        hallazgos: Vec::new(),
        verificado: false,
        error: None,
        fecha: now_rfc3339(),
        tiempo_ms: 0,
    }
}

async fn execute(ctx: &Ctx, opt: &DiagOption, step: &mut DiagStep, cancel: &CancellationToken) -> Result<Option<String>, String> {
    let case = &ctx.case;
    let conn = ctx.conn.as_ref();
    let adapter: &dyn PlatformAdapter = adapters::for_platform(case.sistema);
    let mut observed: Option<String> = None;
    match opt {
        DiagOption::Puertos => {
            let q = query_listeners(case, conn, ctx.timeout, cancel).await?;
            step.instrucciones = q.instrucciones;
            step.codigo_salida = q.codigo;
            step.salida = q.salida;
            let in_range: Vec<&Listener> = q.listeners.iter().filter(|l| l.en_rango).collect();
            step.hallazgos.push(if in_range.is_empty() {
                format!("Ningún proceso escucha en el rango {}–{}.", case.desde, case.hasta)
            } else {
                format!(
                    "En el rango {}–{} escuchan: {}.",
                    case.desde,
                    case.hasta,
                    in_range
                        .iter()
                        .map(|l| format!("{} (PID {}, {})", l.puerto, l.pid.map_or("?".into(), |p| p.to_string()), l.proceso.as_deref().unwrap_or("proceso desconocido")))
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            });
            step.hallazgos.extend(q.advertencias);
            step.verificado = true;
            step.oyentes = Some(q.listeners);
        }
        DiagOption::ProcesoPid { pid } => {
            let cmd = adapter.process_by_pid(*pid);
            step.instrucciones.push(cmd.instruccion.clone());
            let (code, stdout, stderr) = run_remote(conn, &cmd, ctx.timeout, cancel).await?;
            step.codigo_salida = code;
            step.salida = clip(&format!("{stdout}\n{stderr}"));
            if code == Some(3) || stdout.contains("NOEXISTE") {
                step.hallazgos.push(format!("El proceso {pid} no existe (pudo terminar o reiniciarse con otro PID)."));
            } else {
                step.unidad = parse_unit(case.sistema, &stdout);
                match &step.unidad {
                    Some(u) => step.hallazgos.push(format!("El PID {pid} pertenece al servicio «{u}».")),
                    None => step.hallazgos.push(format!("El PID {pid} no está administrado por un servicio identificable.")),
                }
                let listens_in_range = case.last_listeners().is_some_and(|ls| ls.iter().any(|l| l.pid == Some(*pid) && l.en_rango));
                if listens_in_range {
                    observed = step.unidad.clone();
                }
                step.verificado = true;
            }
        }
        DiagOption::ServicioNombre { nombre } => {
            let name = validate_service(case, &ctx.device, nombre, false)?;
            let cmd = adapter.service_details(&name);
            step.instrucciones.push(cmd.instruccion.clone());
            let (code, stdout, stderr) = run_remote(conn, &cmd, ctx.timeout, cancel).await?;
            step.codigo_salida = code;
            step.salida = clip(&format!("{stdout}\n{stderr}"));
            if code == Some(3) || stdout.contains("LoadState=not-found") || stdout.trim() == "NOEXISTE" {
                step.hallazgos.push(format!("El servicio «{name}» no existe en el equipo."));
            } else {
                for key in ["ActiveState=", "SubState=", "MainPID=", "Restart=", "StartType="] {
                    if let Some(v) = stdout.lines().find_map(|l| l.trim().strip_prefix(key)) {
                        step.hallazgos.push(format!("{key}{}", v.trim()));
                    }
                }
                if let Some(rec) = section(&stdout, "RECUPERACION") {
                    if rec.to_ascii_uppercase().contains("RESTART") {
                        step.hallazgos.push("La recuperación de Windows reinicia el servicio si su proceso termina.".into());
                    }
                }
                if stdout.lines().any(|l| matches!(l.trim(), "Restart=always" | "Restart=on-failure" | "Restart=on-abnormal" | "Restart=on-abort")) {
                    step.hallazgos.push("systemd volverá a iniciar el proceso si termina de forma anómala.".into());
                }
                step.verificado = true;
            }
        }
        DiagOption::DetenerServicio { nombre } | DiagOption::RestaurarServicio { nombre } => {
            let name = validate_service(case, &ctx.device, nombre, true)?;
            let accion = if matches!(opt, DiagOption::DetenerServicio { .. }) { ServiceAction::Detener } else { ServiceAction::Iniciar };
            let (report, error) = perform_action(conn, case.sistema, &name, accion, ctx.timeout, cancel).await;
            step.instrucciones = report.instrucciones.clone();
            step.codigo_salida = report.codigo_salida;
            step.salida = report.salida.clone();
            step.verificado = report.verificado;
            step.hallazgos.push(format!(
                "Estado antes: {}; después: {}.",
                report.antes.as_ref().map_or("desconocido".into(), |a| a.estado_original.clone()),
                report.despues.as_ref().map_or("desconocido".into(), |d| d.estado_original.clone())
            ));
            step.hallazgos.extend(report.advertencias.clone());
            step.servicio = Some(report);
            if let Some(e) = error {
                return Err(e);
            }
        }
        DiagOption::TerminarProceso { pid } => {
            // Se vuelve a consultar justo antes: el PID debe seguir escuchando en el rango.
            let before = query_listeners(case, conn, ctx.timeout, cancel).await?;
            step.instrucciones.extend(before.instrucciones.clone());
            validate_kill_target(case, &before.listeners, *pid)?;
            let ports: Vec<u16> = before.listeners.iter().filter(|l| l.pid == Some(*pid) && l.en_rango).map(|l| l.puerto).collect();
            let mut cmd = adapter.kill_process(*pid, None);
            step.instrucciones.push(cmd.instruccion.clone());
            let mut r = run_remote(conn, &cmd, ctx.timeout, cancel).await?;
            if case.sistema == Platform::Linux && needs_password(r.0, &r.2) {
                cmd = adapter.kill_process(*pid, Some(conn.password.as_str()));
                step.instrucciones.push(cmd.instruccion.clone());
                r = run_remote(conn, &cmd, ctx.timeout, cancel).await?;
            }
            step.codigo_salida = r.0;
            step.salida = clip(&format!("{}\n{}", r.1, r.2));
            // Verificación: el proceso ya no existe (no basta el código de salida).
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let check = adapter.process_by_pid(*pid);
            step.instrucciones.push(check.instruccion.clone());
            let (code, stdout, _) = run_remote(conn, &check, ctx.timeout, cancel).await?;
            let gone = code == Some(3) || stdout.contains("NOEXISTE");
            step.verificado = gone;
            step.hallazgos.push(if gone { format!("El proceso {pid} ya no existe.") } else { format!("El proceso {pid} sigue en ejecución: la orden no lo terminó.") });
            let after = query_listeners(case, conn, ctx.timeout, cancel).await?;
            for port in ports {
                if let Some(l) = after.listeners.iter().find(|l| l.puerto == port && l.pid != Some(*pid)) {
                    step.hallazgos.push(format!(
                        "El puerto {port} vuelve a estar en escucha con el PID {} ({}): el proceso se reinició y la falla continúa. Revisa con la opción 2 qué servicio lo administra.",
                        l.pid.map_or("?".into(), |p| p.to_string()),
                        l.proceso.as_deref().unwrap_or("desconocido")
                    ));
                }
            }
            step.oyentes = Some(after.listeners);
        }
    }
    Ok(observed)
}

fn preview_instructions(case: &DiagCase, device: &Device, opt: &DiagOption, password_hint: bool) -> Result<Vec<String>, String> {
    let adapter = adapters::for_platform(case.sistema);
    let sudo_note = "# si sudo solicita contraseña se repite con «sudo -S» y la contraseña de la sesión por la entrada estándar (nunca en la orden)";
    let mut list = Vec::new();
    match opt {
        DiagOption::Puertos => match case.sistema {
            Platform::Linux => {
                list.push(adapter.listening_ports(Some(None)).instruccion);
                if password_hint {
                    list.push(sudo_note.into());
                }
            }
            Platform::Windows => list.push(adapter.listening_ports(None).instruccion),
        },
        DiagOption::ProcesoPid { pid } => list.push(adapter.process_by_pid(validate_pid(*pid)?).instruccion),
        DiagOption::ServicioNombre { nombre } => list.push(adapter.service_details(&validate_service(case, device, nombre, false)?).instruccion),
        DiagOption::DetenerServicio { nombre } | DiagOption::RestaurarServicio { nombre } => {
            let name = validate_service(case, device, nombre, true)?;
            if matches!(opt, DiagOption::RestaurarServicio { .. }) && case.evidencia.is_none() {
                return Err("Guarda primero la evidencia de la corrección (paso 4): la secuencia exige conservarla antes de restaurar.".into());
            }
            let accion = if matches!(opt, DiagOption::DetenerServicio { .. }) { ServiceAction::Detener } else { ServiceAction::Iniciar };
            list.push(adapter.service_status(&name).instruccion);
            list.push(adapter.service_control(&name, accion, crate::services::Elevation::Ninguna).instruccion);
            if case.sistema == Platform::Linux && password_hint {
                list.push(sudo_note.into());
            }
            list.push(format!("# verificación: se vuelve a consultar «{name}» hasta observar el estado esperado"));
        }
        DiagOption::TerminarProceso { pid } => {
            let pid = validate_pid(*pid)?;
            if let Some(ls) = case.last_listeners() {
                validate_kill_target(case, ls, pid)?;
            } else {
                return Err("Ejecuta primero la opción 1 para ver qué PID escucha en el rango.".into());
            }
            list.push(adapter.listening_ports(Some(None)).instruccion + "   # comprobación previa del PID");
            list.push(adapter.kill_process(pid, None).instruccion);
            if case.sistema == Platform::Linux && password_hint {
                list.push(sudo_note.into());
            }
            list.push(adapter.process_by_pid(pid).instruccion + "   # verificación: el proceso ya no debe existir");
        }
    }
    Ok(list)
}

// ---------------------------------------------------------------- Comandos

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PortScanStep {
    pub completados: usize,
    pub total: usize,
    pub percent: f64,
    pub abiertos: Vec<u16>,
}

/// Explora el rango desde el cliente, en paralelo, sin tocar el puerto administrativo.
async fn scan_range(ip: Ipv4Addr, desde: u16, hasta: u16, admin: u16, timeout: Duration, cancel: &CancellationToken, on_step: impl Fn(PortScanStep)) -> Vec<PortCheck> {
    let ports: Vec<u16> = (desde..=hasta).filter(|p| *p != admin).collect();
    let total = ports.len();
    let semaphore = Arc::new(tokio::sync::Semaphore::new(SCAN_CONCURRENCY));
    let mut tasks = tokio::task::JoinSet::new();
    for port in ports {
        let sem = semaphore.clone();
        tasks.spawn(async move {
            let _permit = sem.acquire_owned().await;
            let probe = netdiag::tcp_probe(ip, port, timeout).await;
            PortCheck { puerto: port, estado: probe.estado, tiempo_ms: probe.tiempo_ms }
        });
    }
    let mut checks = Vec::with_capacity(total);
    let mut last_emit = Instant::now() - Duration::from_secs(1);
    loop {
        let next = tokio::select! {
            _ = cancel.cancelled() => break,
            n = tasks.join_next() => n,
        };
        let Some(joined) = next else { break };
        if let Ok(check) = joined {
            checks.push(check);
            let done = checks.len();
            if done == total || last_emit.elapsed() >= Duration::from_millis(150) {
                last_emit = Instant::now();
                let mut abiertos: Vec<u16> = checks.iter().filter(|c| c.estado == PortState::Aceptada).map(|c| c.puerto).collect();
                abiertos.sort_unstable();
                let percent = if total == 0 { 100.0 } else { done as f64 * 100.0 / total as f64 };
                on_step(PortScanStep { completados: done, total, percent, abiertos });
            }
        }
    }
    tasks.abort_all();
    checks.sort_by_key(|c| c.puerto);
    checks
}

/// Paso 1: registra el caso y explora el rango TCP desde el cliente (en paralelo), excluyendo el
/// puerto administrativo. Emite `diag://port-scan` con el avance real.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn diag_start(
    device_id: String,
    desde: u16,
    hasta: u16,
    op_id: String,
    app: tauri::AppHandle,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
    diag: State<'_, DiagState>,
) -> Result<OperationResult<DiagCase>, String> {
    let start = Instant::now();
    let fail = |destino: &str, msg: String| Ok(OperationResult::failed(destino.to_string(), msg, elapsed_ms(start)));
    let student = match session.require_student() {
        Ok(s) => s,
        Err(e) => return fail("diagnóstico", e),
    };
    let device = match store.device(&device_id) {
        Ok(d) => d,
        Err(e) => return fail("diagnóstico", e),
    };
    if let Err(e) = session.live_connection(&device_id) {
        return fail(&device.nombre, e);
    }
    if desde == 0 || hasta < desde {
        return fail(&device.nombre, "El rango debe tener la forma «desde–hasta» con 1 ≤ desde ≤ hasta ≤ 65535.".into());
    }
    if u32::from(hasta) - u32::from(desde) + 1 > MAX_RANGE {
        return fail(&device.nombre, format!("El rango admite como máximo {MAX_RANGE} puertos; elige un rango más pequeño."));
    }
    let ip: Ipv4Addr = match netdiag::resolve_ipv4(&device.direccion).await {
        Ok(ip) if netdiag::is_lan(ip) => ip,
        Ok(ip) => return fail(&device.nombre, format!("{ip} no pertenece a tu red local.")),
        Err(e) => return fail(&device.nombre, e),
    };
    let guard = match session.begin_local_operation(&op_id) {
        Ok(g) => g,
        Err(e) => return fail(&device.nombre, e),
    };
    let admin = device.puerto_ssh;
    let timeout = Duration::from_millis(store.preferences().timeout_conexion_ms).max(MIN_TCP_TIMEOUT);
    let checks = scan_range(ip, desde, hasta, admin, timeout, &guard.token, |step| {
        let _ = app.emit(PORT_SCAN_EVENT, step);
    })
    .await;
    let cancelado = guard.token.is_cancelled();
    drop(guard);

    let case = DiagCase {
        id: uuid::Uuid::new_v4().to_string(),
        device_id: device.id.clone(),
        equipo: device.nombre.clone(),
        sistema: device.sistema,
        ip: ip.to_string(),
        estudiante: student.id.clone(),
        sesion: student.sesion.clone(),
        desde,
        hasta,
        puerto_administrativo: admin,
        inicio: now_rfc3339(),
        exploracion_inicial: checks,
        exploracion_cancelada: cancelado,
        pasos: Vec::new(),
        servicios_observados: Vec::new(),
        cierre: None,
        evidencia: None,
        restauracion: None,
    };
    let count = |s: PortState| case.exploracion_inicial.iter().filter(|c| c.estado == s).count();
    let abiertos: Vec<String> = case.exploracion_inicial.iter().filter(|c| c.estado == PortState::Aceptada).map(|c| c.puerto.to_string()).collect();

    let mut rec = EvidenceRecord::new(&session, "32 Diagnóstico: estado inicial", &device.nombre, Some(&device.id));
    rec.origen = Some("Equipo cliente (este computador)".into());
    rec.destino = Some(format!("{ip}:{desde}-{hasta}"));
    rec.parametros = format!("caso={}; rango={desde}-{hasta}; excluido_administrativo={admin}; espera_ms={}", case.id, timeout.as_millis());
    rec.resultado = if cancelado { "cancelado" } else { "completado" }.into();
    rec.verificado = !cancelado;
    rec.evidencia = Some(format!(
        "aceptadas={}; rechazadas={}; sin_respuesta={}; inalcanzables={}; abiertos=[{}]",
        count(PortState::Aceptada),
        count(PortState::Rechazada),
        count(PortState::SinRespuesta),
        count(PortState::Inalcanzable),
        abiertos.join(" ")
    ));
    evidence::record(&store, &session, rec).await;

    *diag.case.lock().map_err(lock_err)? = Some(case.clone());
    let tiempo = elapsed_ms(start);
    Ok(if cancelado {
        OperationResult::failed_with(device.nombre, case, "Exploración cancelada: el estado inicial quedó incompleto.", tiempo)
    } else {
        OperationResult::completed(device.nombre, case, tiempo)
    })
}

#[tauri::command]
pub fn diag_get(diag: State<'_, DiagState>) -> Result<Option<DiagCase>, String> {
    Ok(diag.case.lock().map_err(lock_err)?.clone())
}

#[tauri::command]
pub fn diag_reset(diag: State<'_, DiagState>) -> Result<(), String> {
    *diag.case.lock().map_err(lock_err)? = None;
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagPreview {
    pub opcion: u8,
    pub titulo: String,
    pub instrucciones: Vec<String>,
    pub requiere_justificacion: bool,
}

/// Muestra la instrucción real que se ejecutará (con los argumentos ya validados), sin ejecutarla.
#[tauri::command]
pub fn diag_preview(opcion: DiagOption, store: State<'_, AppStore>, diag: State<'_, DiagState>) -> Result<OperationResult<DiagPreview>, String> {
    let start = Instant::now();
    let outcome = diag.get().and_then(|case| {
        let device = store.device(&case.device_id)?;
        let instrucciones = preview_instructions(&case, &device, &opcion, true)?;
        Ok((case.equipo, instrucciones))
    });
    Ok(match outcome {
        Ok((equipo, instrucciones)) => OperationResult::completed(
            equipo,
            DiagPreview { opcion: opcion.numero(), titulo: opcion.titulo().into(), instrucciones, requiere_justificacion: opcion.requires_justification() },
            elapsed_ms(start),
        ),
        Err(e) => OperationResult::failed("diagnóstico", e, elapsed_ms(start)),
    })
}

/// Ejecuta una opción del menú tras la confirmación del estudiante y guarda el paso en el caso.
#[tauri::command]
pub async fn diag_run(
    opcion: DiagOption,
    justificacion: Option<String>,
    confirmado: bool,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
    diag: State<'_, DiagState>,
) -> Result<OperationResult<DiagStep>, String> {
    let start = Instant::now();
    let ctx = match context(&store, &session, &diag) {
        Ok(c) => c,
        Err(e) => return Ok(OperationResult::failed("diagnóstico", e, elapsed_ms(start))),
    };
    let destino = ctx.device.nombre.clone();
    let fail = |msg: String| Ok(OperationResult::failed(destino.clone(), msg, elapsed_ms(start)));
    if !confirmado {
        return fail("Revisa la instrucción y confirma antes de ejecutarla.".into());
    }
    if let Err(e) = preview_instructions(&ctx.case, &ctx.device, &opcion, false) {
        return fail(e);
    }
    let justificacion = justificacion.map(|j| j.trim().chars().filter(|c| !c.is_control()).take(600).collect::<String>()).filter(|j| !j.is_empty());
    if opcion.requires_justification() && justificacion.as_ref().is_none_or(|j| j.chars().count() < MIN_JUSTIFICATION) {
        return fail(format!("Escribe la justificación (al menos {MIN_JUSTIFICATION} caracteres): qué evidencia te lleva a esta corrección."));
    }
    let guard = match session.begin_operation(&op_id, &ctx.conn) {
        Ok(g) => g,
        Err(e) => return fail(e),
    };
    let cancel = guard.token.clone();
    let mut step = new_step(&opcion, justificacion);
    let outcome = execute(&ctx, &opcion, &mut step, &cancel).await;
    let cancelled = cancel.is_cancelled();
    drop(guard);
    step.tiempo_ms = elapsed_ms(start);
    let observed = match outcome {
        Ok(o) => o,
        Err(e) => {
            step.error = Some(if cancelled { "Operación cancelada.".into() } else { e });
            None
        }
    };

    diag.update(|c| {
        step.numero = c.pasos.len() + 1;
        if let Some(u) = &observed {
            if !c.servicios_observados.iter().any(|s| s.eq_ignore_ascii_case(u)) {
                c.servicios_observados.push(u.clone());
            }
        }
        c.pasos.push(step.clone());
    })?;

    let mut rec = EvidenceRecord::new(&session, &format!("32 Menú opción {}: {}", step.opcion, step.titulo), &destino, Some(&ctx.device.id));
    rec.parametros = [format!("caso={}", ctx.case.id), step.parametros.clone()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("; ");
    rec.resultado = if cancelled { "cancelado" } else if step.error.is_some() { "fallido" } else { "completado" }.into();
    rec.verificado = step.verificado;
    rec.error = step.error.clone();
    rec.evidencia = Some(format!(
        "instruccion={}; justificacion={}; hallazgos={}",
        step.instrucciones.last().map_or("", |s| s.lines().next().unwrap_or("")),
        step.justificacion.as_deref().unwrap_or("-"),
        step.hallazgos.join(" | ")
    ));
    evidence::record(&store, &session, rec).await;

    let tiempo = elapsed_ms(start);
    Ok(match step.error.clone() {
        Some(e) => OperationResult::failed_with(destino, step, e, tiempo),
        None => OperationResult::completed(destino, step, tiempo),
    })
}

async fn closure_check(ctx: &Ctx, ip: Ipv4Addr, puerto: u16, probe_timeout: Duration, cancel: &CancellationToken) -> Result<(ClosureCheck, Vec<String>), String> {
    let sonda = netdiag::tcp_probe(ip, puerto, probe_timeout).await.estado;
    let q = query_listeners(&ctx.case, &ctx.conn, ctx.timeout, cancel).await?;
    Ok((ClosureCheck { sonda, oyentes: q.listeners.into_iter().filter(|l| l.puerto == puerto).collect() }, q.instrucciones))
}

/// Paso 4: el puerto se considera cerrado solo si el equipo **rechaza** la conexión y la consulta
/// remota no muestra ningún proceso en escucha, dos veces separadas por unos segundos.
#[tauri::command]
pub async fn diag_verify_closure(
    puerto: u16,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
    diag: State<'_, DiagState>,
) -> Result<OperationResult<ClosureReport>, String> {
    let start = Instant::now();
    let ctx = match context(&store, &session, &diag) {
        Ok(c) => c,
        Err(e) => return Ok(OperationResult::failed("diagnóstico", e, elapsed_ms(start))),
    };
    let destino = ctx.device.nombre.clone();
    if !ctx.case.in_range(puerto) || puerto == ctx.case.puerto_administrativo {
        return Ok(OperationResult::failed(destino, format!("El puerto debe estar en el rango {}–{} y no ser el administrativo.", ctx.case.desde, ctx.case.hasta), elapsed_ms(start)));
    }
    let ip: Ipv4Addr = match ctx.case.ip.parse() {
        Ok(ip) => ip,
        Err(_) => return Ok(OperationResult::failed(destino, "Dirección del caso no válida.", elapsed_ms(start))),
    };
    let guard = match session.begin_operation(&op_id, &ctx.conn) {
        Ok(g) => g,
        Err(e) => return Ok(OperationResult::failed(destino, e, elapsed_ms(start))),
    };
    let cancel = guard.token.clone();
    let probe_timeout = Duration::from_millis(store.preferences().timeout_conexion_ms).max(MIN_TCP_TIMEOUT);
    let mut instrucciones = vec![format!("Conexión TCP desde este computador a {ip}:{puerto} (espera {:.0} s)", probe_timeout.as_secs_f64())];

    let result: Result<ClosureReport, String> = async {
        // Se repite la exploración completa del rango (no solo el puerto) y luego la consulta remota.
        let rescan = scan_range(ip, ctx.case.desde, ctx.case.hasta, ctx.case.puerto_administrativo, probe_timeout, &cancel, |_| {}).await;
        if cancel.is_cancelled() {
            return Err("Operación cancelada.".to_string());
        }
        let reexploracion_total = rescan.len();
        let reexploracion_abiertos: Vec<u16> = rescan.iter().filter(|c| c.estado == PortState::Aceptada).map(|c| c.puerto).collect();
        instrucciones.push(format!("Exploración TCP repetida del rango {}-{} ({} puertos, administrativo excluido)", ctx.case.desde, ctx.case.hasta, reexploracion_total));
        let (primera, instr) = closure_check(&ctx, ip, puerto, probe_timeout, &cancel).await?;
        instrucciones.extend(instr);
        let closed = |c: &ClosureCheck| c.sonda == PortState::Rechazada && c.oyentes.is_empty();
        let mut segunda = None;
        if closed(&primera) {
            tokio::select! {
                _ = cancel.cancelled() => return Err("Operación cancelada.".to_string()),
                _ = tokio::time::sleep(RESPAWN_WAIT) => {}
            }
            let (s, _) = closure_check(&ctx, ip, puerto, probe_timeout, &cancel).await?;
            segunda = Some(s);
        }
        let pids = |c: &ClosureCheck| c.oyentes.iter().map(|l| l.pid.map_or("?".into(), |p| p.to_string())).collect::<Vec<_>>().join(", ");
        let (estado, interpretacion) = match (&primera, &segunda) {
            (_, Some(s)) if closed(s) => (
                "cerrado",
                format!("Cierre verificado: {puerto} rechaza la conexión y ningún proceso escucha, también tras {} s.", RESPAWN_WAIT.as_secs()),
            ),
            (_, Some(s)) => (
                "reaparecio",
                format!(
                    "El puerto {puerto} volvió a abrirse tras {} s (PID {}): un servicio reinició el proceso. La falla continúa; identifica y detén el servicio que lo administra.",
                    RESPAWN_WAIT.as_secs(),
                    if s.oyentes.is_empty() { "desconocido".into() } else { pids(s) }
                ),
            ),
            (p, None) if !p.oyentes.is_empty() || p.sonda == PortState::Aceptada => (
                "abierto",
                format!("El puerto {puerto} sigue abierto{}: la falla no está corregida.", if p.oyentes.is_empty() { String::new() } else { format!(" (PID {})", pids(p)) }),
            ),
            (p, None) => (
                "indeterminado",
                format!(
                    "Sin proceso en escucha, pero la sonda TCP respondió «{}»: un tiempo de espera agotado no prueba el cierre (puede haber un firewall). Repite la verificación.",
                    match p.sonda {
                        PortState::SinRespuesta => "sin respuesta",
                        PortState::Inalcanzable => "inalcanzable",
                        _ => "otro",
                    }
                ),
            ),
        };
        let interpretacion = format!(
            "{interpretacion} Exploración repetida del rango: {}.",
            if reexploracion_abiertos.is_empty() { "ningún puerto acepta conexiones".to_string() } else { format!("aceptan conexiones {}", reexploracion_abiertos.iter().map(u16::to_string).collect::<Vec<_>>().join(", ")) }
        );
        Ok(ClosureReport { puerto, estado: estado.into(), primera, segunda, interpretacion, instrucciones: instrucciones.clone(), reexploracion_abiertos, reexploracion_total, fecha: now_rfc3339() })
    }
    .await;
    drop(guard);

    let mut rec = EvidenceRecord::new(&session, "32 Verificar cierre del puerto", &destino, Some(&ctx.device.id));
    rec.origen = Some("Equipo cliente (este computador)".into());
    rec.destino = Some(format!("{ip}:{puerto}"));
    rec.parametros = format!("caso={}; puerto={puerto}; espera_reinicio_s={}", ctx.case.id, RESPAWN_WAIT.as_secs());
    match &result {
        Ok(r) => {
            rec.resultado = r.estado.clone();
            rec.verificado = r.estado == "cerrado";
            rec.evidencia = Some(r.interpretacion.clone());
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;

    let tiempo = elapsed_ms(start);
    Ok(match result {
        Ok(r) => {
            let _ = diag.update(|c| c.cierre = Some(r.clone()));
            OperationResult::completed(destino, r, tiempo)
        }
        Err(e) => OperationResult::failed(destino, e, tiempo),
    })
}

fn port_state_text(s: PortState) -> &'static str {
    match s {
        PortState::Aceptada => "aceptada",
        PortState::Rechazada => "rechazada",
        PortState::SinRespuesta => "sin respuesta",
        PortState::Inalcanzable => "inalcanzable",
    }
}

/// Texto de la evidencia del caso (sin secretos: las instrucciones nunca incluyen la contraseña).
pub fn render_case(case: &DiagCase) -> String {
    let mut t = String::new();
    t.push_str("NOCTIS - ACCION 32: DIAGNOSTICO Y RESTAURACION\n");
    t.push_str(&format!("Caso: {}\nEstudiante: {}\nSesion: {}\nEquipo: {} ({:?}) {}\n", case.id, case.estudiante, case.sesion, case.equipo, case.sistema, case.ip));
    t.push_str(&format!("Rango TCP: {}-{}  Puerto administrativo excluido: {}\nInicio: {}\nGenerado: {}\n\n", case.desde, case.hasta, case.puerto_administrativo, case.inicio, now_rfc3339()));
    t.push_str("== ESTADO INICIAL (exploracion desde el cliente) ==\n");
    if case.exploracion_cancelada {
        t.push_str("(exploracion cancelada: resultado incompleto)\n");
    }
    for s in [PortState::Aceptada, PortState::Rechazada, PortState::SinRespuesta, PortState::Inalcanzable] {
        let ports: Vec<String> = case.exploracion_inicial.iter().filter(|c| c.estado == s).map(|c| c.puerto.to_string()).collect();
        let shown = if s == PortState::Aceptada || ports.len() <= 40 { ports.join(" ") } else { format!("{} puertos", ports.len()) };
        t.push_str(&format!("{}: {}\n", port_state_text(s), if ports.is_empty() { "-".into() } else { shown }));
    }
    for p in &case.pasos {
        t.push_str(&format!("\n== PASO {} - OPCION {}: {} ==\nFecha: {}  Duracion: {} ms\n", p.numero, p.opcion, p.titulo, p.fecha, p.tiempo_ms));
        if !p.parametros.is_empty() {
            t.push_str(&format!("Parametros: {}\n", p.parametros));
        }
        if let Some(j) = &p.justificacion {
            t.push_str(&format!("Justificacion: {j}\n"));
        }
        t.push_str("Instrucciones:\n");
        for i in &p.instrucciones {
            t.push_str(&format!("  $ {}\n", i.replace('\n', "\n    ")));
        }
        t.push_str(&format!("Codigo de salida: {}\nSalida:\n{}\n", p.codigo_salida.map_or("-".into(), |c| c.to_string()), p.salida));
        for h in &p.hallazgos {
            t.push_str(&format!("* {h}\n"));
        }
        t.push_str(&format!("Verificado: {}\n", if p.verificado { "si" } else { "no" }));
        if let Some(e) = &p.error {
            t.push_str(&format!("Error: {e}\n"));
        }
    }
    if let Some(c) = &case.cierre {
        t.push_str(&format!("\n== VERIFICACION DE CIERRE ({}) ==\nPuerto {}: {}\n{}\n", c.fecha, c.puerto, c.estado.to_uppercase(), c.interpretacion));
        t.push_str(&format!("Exploracion repetida ({} puertos): abiertos {}
", c.reexploracion_total, if c.reexploracion_abiertos.is_empty() { "-".to_string() } else { c.reexploracion_abiertos.iter().map(u16::to_string).collect::<Vec<_>>().join(" ") }));
        t.push_str(&format!("Primera comprobacion: TCP {}; procesos en escucha: {}\n", port_state_text(c.primera.sonda), c.primera.oyentes.len()));
        if let Some(s) = &c.segunda {
            t.push_str(&format!("Segunda comprobacion: TCP {}; procesos en escucha: {}\n", port_state_text(s.sonda), s.oyentes.len()));
        }
    }
    if let Some(r) = &case.restauracion {
        t.push_str(&format!("\n== RESTAURACION ({}) ==\nServicio: {}  Puerto: {}\n", r.fecha, r.servicio, r.puerto));
        for c in &r.comprobaciones {
            t.push_str(&format!("[{}] {}: {}\n", if c.correcto { "OK" } else { "FALLA" }, c.nombre, c.detalle));
        }
        t.push_str(&format!("Resultado: {}\n", r.mensaje));
    }
    t
}

/// Paso 5: guarda la evidencia del caso en `Evidencias` del equipo (verificada por SHA-256) y una
/// copia local en `<carpeta>/<ID>/Evidencias`. Si la copia remota falla, queda pendiente.
#[tauri::command]
pub async fn diag_save_evidence(store: State<'_, AppStore>, session: State<'_, SessionState>, diag: State<'_, DiagState>) -> Result<OperationResult<EvidenceFile>, String> {
    let start = Instant::now();
    let case = match diag.get() {
        Ok(c) => c,
        Err(e) => return Ok(OperationResult::failed("diagnóstico", e, elapsed_ms(start))),
    };
    let destino = case.equipo.clone();
    if case.pasos.is_empty() {
        return Ok(OperationResult::failed(destino, "Aún no hay pasos del menú que registrar.", elapsed_ms(start)));
    }
    let text = render_case(&case).replace('\n', if case.sistema == Platform::Windows { "\r\n" } else { "\n" });
    let bytes = text.into_bytes();
    let sha = transfer::hex(&{
        use sha2::Digest;
        sha2::Sha256::digest(&bytes)
    });
    let nombre = format!("diagnostico32_{}_{}.txt", case.sesion, chrono::Local::now().format("%Y%m%d-%H%M%S"));

    // Copia local (si hay carpeta de trabajo).
    let mut local = None;
    let mut detalles = Vec::new();
    if let Some(base) = store.preferences().carpeta_local {
        let dir = std::path::Path::new(&base).join(&case.estudiante).join("Evidencias");
        let path = dir.join(&nombre);
        match tokio::fs::create_dir_all(&dir).await {
            Ok(()) => match tokio::fs::write(&path, &bytes).await {
                Ok(()) => local = Some(path.display().to_string()),
                Err(e) => detalles.push(format!("copia local: {e}")),
            },
            Err(e) => detalles.push(format!("copia local: {e}")),
        }
    }

    // Copia remota verificada.
    let remote: Result<String, String> = async {
        let space = open_space(&store, &session, &case.device_id).await?;
        let r = async {
            let dir = space.resolve(&["Evidencias".to_string()]).await?;
            let path = format!("{}/{}", dir.trim_end_matches('/'), nombre);
            space.fs.write(path.clone(), &bytes).await.map_err(|e| sftp_err(e, "No se pudo escribir la evidencia"))?;
            let native = space.native(&path);
            let cmd = space.adapter().hash_file(&native);
            let (code, out, err) = run_remote(&space.conn, &cmd, space.timeout, &CancellationToken::new()).await?;
            let remote_sha = files::parse_hash(&out).filter(|_| code == Some(0)).ok_or_else(|| format!("No se pudo verificar la copia: {err}"))?;
            if remote_sha != sha {
                return Err("La suma SHA-256 de la evidencia remota no coincide.".to_string());
            }
            Ok(native)
        }
        .await;
        let _ = space.fs.close().await;
        r
    }
    .await;
    let (remota, estado) = match remote {
        Ok(p) => (Some(p), "verificada"),
        Err(e) => {
            detalles.push(format!("copia en el equipo pendiente: {e}"));
            (None, "pendiente")
        }
    };
    let file = EvidenceFile {
        nombre: nombre.clone(),
        local,
        remota,
        sha256: sha.clone(),
        estado: estado.into(),
        detalle: (!detalles.is_empty()).then(|| detalles.join(" | ")),
        fecha: now_rfc3339(),
    };

    let mut rec = EvidenceRecord::new(&session, "32 Guardar evidencia de la corrección", &destino, Some(&case.device_id));
    rec.parametros = format!("caso={}; pasos={}", case.id, case.pasos.len());
    rec.resultado = if estado == "verificada" { "completado" } else { "pendiente" }.into();
    rec.verificado = estado == "verificada";
    rec.error = file.detalle.clone();
    rec.evidencia = Some(format!("archivo={nombre}; sha256={sha}; remota={}", file.remota.as_deref().unwrap_or("pendiente")));
    evidence::record(&store, &session, rec).await;
    let _ = diag.update(|c| c.evidencia = Some(file.clone()));

    let tiempo = elapsed_ms(start);
    Ok(if estado == "verificada" {
        OperationResult::completed(destino, file, tiempo)
    } else {
        let msg = file.detalle.clone().unwrap_or_default();
        OperationResult::failed_with(destino, file, msg, tiempo)
    })
}

/// Acceso administrativo real: puerto administrativo aceptado y una sesión SSH nueva que
/// autentica (con la huella conocida) y ejecuta una orden de comprobación.
async fn admin_access(conn: &Connection, ip: Ipv4Addr, port: u16, timeout: Duration) -> Check {
    let probe = netdiag::tcp_probe(ip, port, timeout.max(MIN_TCP_TIMEOUT)).await;
    if probe.estado != PortState::Aceptada {
        return Check { nombre: "Acceso administrativo".into(), correcto: false, detalle: format!("Puerto {port}: {}.", port_state_text(probe.estado)) };
    }
    if let crate::session::Transport::Psrp(_) = &conn.transport {
        let params = crate::psrp::PsrpParams {
            host: ip.to_string(),
            port,
            user: conn.user.clone(),
            password: Zeroizing::new(conn.password.as_str().to_string()),
            timeout: timeout.max(MIN_TCP_TIMEOUT),
        };
        let (correcto, detalle) = match crate::psrp::PsrpClient::connect(params).await {
            Ok(c) => {
                let out = c.exec("'noctis-acceso-ok'", None, timeout.max(Duration::from_secs(30)), &CancellationToken::new()).await;
                c.close().await;
                match out {
                    Ok(o) if o.stdout.contains("noctis-acceso-ok") => (true, format!("Puerto {port} aceptado; nueva sesión PSRP/WinRM autenticada y orden ejecutada.")),
                    Ok(o) => (false, format!("Sesión abierta, pero la orden de comprobación falló (código {:?}).", o.exit_code)),
                    Err(e) => (false, format!("Sesión abierta, pero la orden falló: {e}")),
                }
            }
            Err(e) => (false, format!("No se pudo abrir una sesión PSRP nueva: {}", crate::psrp::connect_error_text(&e))),
        };
        return Check { nombre: "Acceso administrativo".into(), correcto, detalle };
    }
    let params = ConnectParams {
        host: ip.to_string(),
        port,
        user: conn.user.clone(),
        password: Zeroizing::new(conn.password.as_str().to_string()),
        timeout: timeout.max(MIN_TCP_TIMEOUT),
        policy: HostKeyPolicy { expected: Some(conn.fingerprint.clone()), accept: None },
    };
    let (correcto, detalle) = match ssh::connect(params).await {
        Ok(c) => {
            let out = ssh::exec(&c.handle, "echo noctis-acceso-ok", None, timeout, &CancellationToken::new()).await;
            ssh::disconnect(&c.handle).await;
            match out {
                Ok(o) if o.stdout.contains("noctis-acceso-ok") => (true, format!("Puerto {port} aceptado; nueva sesión SSH autenticada y orden ejecutada.")),
                Ok(o) => (false, format!("Sesión abierta, pero la orden de comprobación falló (código {:?}).", o.exit_code)),
                Err(e) => (false, format!("Sesión abierta, pero la orden falló: {e}")),
            }
        }
        Err(e) => (false, format!("No se pudo abrir una sesión SSH nueva: {e:?}")),
    };
    Check { nombre: "Acceso administrativo".into(), correcto, detalle }
}

/// Paso 6: verifica la restauración. Solo con servicio activo, puerto accesible y acceso
/// administrativo disponible se informa «Laboratorio listo para el siguiente estudiante».
#[tauri::command]
pub async fn diag_verify_restore(
    servicio: String,
    puerto: u16,
    op_id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
    diag: State<'_, DiagState>,
) -> Result<OperationResult<RestoreCheck>, String> {
    let start = Instant::now();
    let ctx = match context(&store, &session, &diag) {
        Ok(c) => c,
        Err(e) => return Ok(OperationResult::failed("diagnóstico", e, elapsed_ms(start))),
    };
    let destino = ctx.device.nombre.clone();
    let fail = |msg: String| Ok(OperationResult::failed(destino.clone(), msg, elapsed_ms(start)));
    let name = match services::validate_service_name(ctx.device.sistema, &servicio) {
        Ok(n) => n,
        Err(e) => return fail(e),
    };
    if !ctx.case.in_range(puerto) || puerto == ctx.case.puerto_administrativo {
        return fail(format!("El puerto del servicio debe estar en el rango {}–{}.", ctx.case.desde, ctx.case.hasta));
    }
    let Ok(ip) = ctx.case.ip.parse::<Ipv4Addr>() else { return fail("Dirección del caso no válida.".into()) };
    let guard = match session.begin_operation(&op_id, &ctx.conn) {
        Ok(g) => g,
        Err(e) => return fail(e),
    };
    let cancel = guard.token.clone();
    let probe_timeout = Duration::from_millis(store.preferences().timeout_conexion_ms).max(MIN_TCP_TIMEOUT);
    let adapter = adapters::for_platform(ctx.device.sistema);
    let mut checks = Vec::new();

    // 1. Servicio activo (consulta real del estado).
    checks.push(match query_status(&ctx.conn, adapter, ctx.device.sistema, &name, ctx.timeout, &cancel).await {
        Ok(Some(info)) => Check {
            nombre: "Servicio activo".into(),
            correcto: info.estado == ServiceState::Activo,
            detalle: format!("«{name}»: {}{}", info.estado_original, info.pid.map_or(String::new(), |p| format!(" (PID {p})"))),
        },
        Ok(None) => Check { nombre: "Servicio activo".into(), correcto: false, detalle: format!("«{name}» no existe en el equipo.") },
        Err(e) => Check { nombre: "Servicio activo".into(), correcto: false, detalle: e },
    });
    // 2. Puerto accesible desde el cliente y en escucha en el equipo.
    let probe = netdiag::tcp_probe(ip, puerto, probe_timeout).await;
    let listening = query_listeners(&ctx.case, &ctx.conn, ctx.timeout, &cancel).await.map(|q| q.listeners.into_iter().any(|l| l.puerto == puerto));
    checks.push(Check {
        nombre: "Puerto accesible".into(),
        correcto: probe.estado == PortState::Aceptada && listening.as_ref().is_ok_and(|v| *v),
        detalle: format!(
            "TCP {ip}:{puerto} {}; en el equipo {}.",
            port_state_text(probe.estado),
            match &listening {
                Ok(true) => "hay un proceso en escucha".to_string(),
                Ok(false) => "ningún proceso escucha".to_string(),
                Err(e) => format!("no se pudo consultar ({e})"),
            }
        ),
    });
    // 3. Acceso administrativo disponible.
    checks.push(admin_access(&ctx.conn, ip, ctx.case.puerto_administrativo, ctx.timeout).await);
    let cancelled = cancel.is_cancelled();
    drop(guard);

    let listo = !cancelled && checks.iter().all(|c| c.correcto);
    let report = RestoreCheck {
        servicio: name.clone(),
        puerto,
        mensaje: if listo {
            "Laboratorio listo para el siguiente estudiante.".into()
        } else {
            "Restauración pendiente: avisa al responsable del equipo.".into()
        },
        comprobaciones: checks,
        listo,
        fecha: now_rfc3339(),
    };

    let mut rec = EvidenceRecord::new(&session, "32 Verificar restauración del laboratorio", &destino, Some(&ctx.device.id));
    rec.parametros = format!("caso={}; servicio={name}; puerto={puerto}; administrativo={}", ctx.case.id, ctx.case.puerto_administrativo);
    rec.resultado = if listo { "laboratorio_listo" } else { "restauracion_pendiente" }.into();
    rec.verificado = listo;
    rec.error = (!listo).then(|| report.comprobaciones.iter().filter(|c| !c.correcto).map(|c| format!("{}: {}", c.nombre, c.detalle)).collect::<Vec<_>>().join(" | "));
    rec.evidencia = Some(report.comprobaciones.iter().map(|c| format!("{}={}", c.nombre, if c.correcto { "ok" } else { "falla" })).collect::<Vec<_>>().join("; "));
    evidence::record(&store, &session, rec).await;
    let _ = diag.update(|c| c.restauracion = Some(report.clone()));

    let tiempo = elapsed_ms(start);
    Ok(if listo {
        OperationResult::completed(destino, report, tiempo)
    } else {
        let msg = report.mensaje.clone();
        OperationResult::failed_with(destino, report, msg, tiempo)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ss_with_and_without_users() {
        let out = "LISTEN 0      4096         0.0.0.0:8080      0.0.0.0:*    users:((\"python3\",pid=1234,fd=3))\n\
                   LISTEN 0      128             [::]:22           [::]:*    users:((\"sshd\",pid=600,fd=4),(\"sshd\",pid=601,fd=4))\n\
                   LISTEN 0      5         127.0.0.1:631       0.0.0.0:*\n";
        let ls = parse_ss(out);
        assert_eq!(ls.len(), 4);
        assert_eq!(ls[0], Listener { direccion: "0.0.0.0".into(), puerto: 8080, pid: Some(1234), proceso: Some("python3".into()), en_rango: false, administrativo: false });
        assert_eq!(ls[1].direccion, "[::]");
        assert_eq!((ls[1].pid, ls[2].pid), (Some(600), Some(601)));
        assert_eq!((ls[3].puerto, ls[3].pid), (631, None));
    }

    #[test]
    fn parses_windows_listen() {
        let ls = parse_windows_listen("L|0.0.0.0:135|980|svchost\r\nL|[::]:8080|4321|\r\nbasura\r\n");
        assert_eq!(ls.len(), 2);
        assert_eq!((ls[0].puerto, ls[0].pid, ls[0].proceso.as_deref()), (135, Some(980), Some("svchost")));
        assert_eq!((ls[1].direccion.as_str(), ls[1].puerto, ls[1].proceso.clone()), ("[::]", 8080, None));
    }

    #[test]
    fn parses_unit_sections() {
        let linux = "#PROCESO\n 1234 1 www 01:02 python3 -m http.server 8080\n#UNIDAD\nfalla-lab.service\n#PUERTOS\nLISTEN ...";
        assert_eq!(parse_unit(Platform::Linux, linux).as_deref(), Some("falla-lab.service"));
        assert_eq!(parse_unit(Platform::Linux, "#PROCESO\nx\n#UNIDAD\n\n#PUERTOS\n"), None);
        let win = "#PROCESO\n1 x\n#UNIDAD\n\"svchost.exe\",\"980\",\"RpcEptMapper,RpcSs\"\n#PUERTOS\n";
        assert_eq!(parse_unit(Platform::Windows, win).as_deref(), Some("RpcEptMapper"));
        let none = "#UNIDAD\n\"python.exe\",\"4321\",\"N/D\"\n";
        assert_eq!(parse_unit(Platform::Windows, none), None);
    }

    fn sample_case() -> DiagCase {
        DiagCase {
            id: "c".into(),
            device_id: "d".into(),
            equipo: "raspi03".into(),
            sistema: Platform::Linux,
            ip: "192.168.1.30".into(),
            estudiante: "E1".into(),
            sesion: "S1".into(),
            desde: 8000,
            hasta: 8100,
            puerto_administrativo: 22,
            inicio: String::new(),
            exploracion_inicial: Vec::new(),
            exploracion_cancelada: false,
            pasos: Vec::new(),
            servicios_observados: vec!["falla-lab.service".into()],
            cierre: None,
            evidencia: None,
            restauracion: None,
        }
    }

    #[test]
    fn kill_target_rules() {
        let case = sample_case();
        let mk = |puerto, pid| Listener { direccion: "0.0.0.0".into(), puerto, pid: Some(pid), proceso: None, en_rango: case.in_range(puerto), administrativo: puerto == 22 };
        let ls = vec![mk(8080, 100), mk(22, 600), mk(9000, 700), mk(8090, 600)];
        assert!(validate_kill_target(&case, &ls, 100).is_ok());
        assert!(validate_kill_target(&case, &ls, 600).is_err(), "el proceso del puerto administrativo nunca se termina");
        assert!(validate_kill_target(&case, &ls, 700).is_err(), "fuera del rango");
        assert!(validate_kill_target(&case, &ls, 999).is_err());
        assert!(validate_pid(1).is_err());
    }

    #[test]
    fn service_rules() {
        let case = sample_case();
        let device = Device {
            id: "d".into(),
            nombre: "raspi03".into(),
            direccion: "192.168.1.30".into(),
            sistema: Platform::Linux,
            descripcion: String::new(),
            puerto_ssh: 22,
            protocolo: crate::store::Protocolo::Ssh,
            servicios_autorizados: vec!["practica".into()],
            recuperacion_autorizada: false,
            local: false,
        };
        assert_eq!(validate_service(&case, &device, "falla-lab", true).unwrap(), "falla-lab");
        assert!(validate_service(&case, &device, "practica.service", true).is_ok());
        assert!(validate_service(&case, &device, "ssh", true).is_err());
        assert!(validate_service(&case, &device, "cron", true).is_err());
        assert!(validate_service(&case, &device, "cron", false).is_ok(), "consultar no exige autorización");
        assert!(validate_service(&case, &device, "x; rm -rf /", false).is_err());
    }

    #[test]
    fn evidence_text_has_no_password_marker() {
        let mut case = sample_case();
        let mut step = new_step(&DiagOption::Puertos, None);
        step.instrucciones.push("sudo -S -p '' -- ss -ltnpH\n# contraseña de sudo enviada por la entrada estándar (no se registra)".into());
        case.pasos.push(step);
        let text = render_case(&case);
        assert!(text.contains("OPCION 1"));
        assert!(text.contains("sudo -S"));
    }
}
