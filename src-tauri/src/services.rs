//! Servicios (acciones 16 a 19): estados normalizados, validación de nombres y protección
//! del acceso administrativo. El servicio nunca se deduce por un número de puerto.

use serde::{Deserialize, Serialize};

use crate::store::Platform;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceAction {
    Iniciar,
    Detener,
    Reiniciar,
}

/// Cómo se solicita la acción en Linux con una cuenta restringida.
#[derive(Debug, Clone, Copy)]
pub enum Elevation<'a> {
    /// `systemctl --no-ask-password`: funciona si el equipo lo autoriza con polkit.
    Ninguna,
    /// `sudo -n systemctl …`: regla de sudo sin contraseña (p. ej. limitada al servicio de prácticas).
    SudoSinClave,
    /// `sudo -S systemctl …` con la contraseña de la sesión por la entrada estándar.
    SudoConClave(&'a str),
}

impl ServiceAction {
    pub fn verb_linux(self) -> &'static str {
        match self {
            ServiceAction::Iniciar => "start",
            ServiceAction::Detener => "stop",
            ServiceAction::Reiniciar => "restart",
        }
    }
    pub fn cmdlet_windows(self) -> &'static str {
        match self {
            ServiceAction::Iniciar => "Start-Service",
            ServiceAction::Detener => "Stop-Service",
            ServiceAction::Reiniciar => "Restart-Service",
        }
    }
    /// Estado que debe observarse después de la acción.
    pub fn expected(self) -> ServiceState {
        match self {
            ServiceAction::Detener => ServiceState::Detenido,
            _ => ServiceState::Activo,
        }
    }
    pub fn evidence_action(self) -> &'static str {
        match self {
            ServiceAction::Iniciar => "17 Iniciar servicio",
            ServiceAction::Detener => "18 Detener servicio",
            ServiceAction::Reiniciar => "19 Reiniciar servicio",
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Activo,
    Detenido,
    Fallido,
    Iniciando,
    Deteniendo,
    Pausado,
    NoExiste,
    Desconocido,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServiceInfo {
    pub nombre: String,
    pub descripcion: Option<String>,
    pub estado: ServiceState,
    /// Estado tal como lo informa el sistema (p. ej. "active (running)" o "Running").
    pub estado_original: String,
    /// Tipo de inicio (enabled/disabled, Automatic/Manual/Disabled).
    pub inicio: Option<String>,
    pub pid: Option<u32>,
    /// Memoria del proceso principal (Linux MemoryCurrent del servicio; Windows Working Set del proceso).
    pub memoria: Option<u64>,
}

/// Servicios que mantienen el acceso administrativo o la red: nunca se controlan desde Noctis.
const PROTECTED: [&str; 14] = [
    "ssh", "sshd", "ssh.socket", "openssh-server", "ssh-agent", "networking", "networkmanager", "systemd-networkd",
    "systemd-resolved", "dbus", "systemd-logind", "winrm", "lanmanserver", "rpcss",
];

pub fn is_protected(name: &str) -> bool {
    let base = name.trim().trim_end_matches(".service").to_ascii_lowercase();
    PROTECTED.contains(&base.as_str())
}

/// Nombre de servicio validado según la plataforma (sin espacios, comillas ni separadores de órdenes).
pub fn validate_service_name(platform: Platform, raw: &str) -> Result<String, String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 128 {
        return Err("El nombre del servicio debe tener entre 1 y 128 caracteres.".into());
    }
    let ok = match platform {
        Platform::Linux => name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '@' | '.' | '_' | '-' | ':')),
        Platform::Windows => name.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-')),
    };
    if !ok || name.starts_with('-') {
        return Err(format!("«{name}» no es un nombre de servicio válido para {}.", platform.label()));
    }
    Ok(name.to_string())
}

fn linux_state(active: &str, load: &str) -> ServiceState {
    if load == "not-found" {
        return ServiceState::NoExiste;
    }
    match active {
        "active" | "reloading" => ServiceState::Activo,
        "inactive" => ServiceState::Detenido,
        "failed" => ServiceState::Fallido,
        "activating" => ServiceState::Iniciando,
        "deactivating" => ServiceState::Deteniendo,
        _ => ServiceState::Desconocido,
    }
}

fn windows_state(status: &str) -> ServiceState {
    match status {
        "Running" => ServiceState::Activo,
        "Stopped" => ServiceState::Detenido,
        "StartPending" | "ContinuePending" => ServiceState::Iniciando,
        "StopPending" | "PausePending" => ServiceState::Deteniendo,
        "Paused" => ServiceState::Pausado,
        _ => ServiceState::Desconocido,
    }
}

/// Interpreta la salida de `systemctl show` (bloques `Clave=valor` separados por línea en blanco)
/// o el JSON del adaptador de Windows.
pub fn parse_services(platform: Platform, stdout: &str) -> Result<Vec<ServiceInfo>, String> {
    match platform {
        Platform::Linux => {
            let mut list = Vec::new();
            for block in stdout.replace("\r\n", "\n").split("\n\n") {
                let kv: std::collections::HashMap<&str, &str> = block.lines().filter_map(|l| l.split_once('=')).collect();
                let Some(id) = kv.get("Id").filter(|v| !v.is_empty()) else { continue };
                let active = kv.get("ActiveState").copied().unwrap_or("");
                let sub = kv.get("SubState").copied().unwrap_or("");
                let load = kv.get("LoadState").copied().unwrap_or("");
                list.push(ServiceInfo {
                    nombre: id.trim_end_matches(".service").to_string(),
                    descripcion: kv.get("Description").map(|d| d.to_string()).filter(|d| !d.is_empty()),
                    estado: linux_state(active, load),
                    estado_original: if sub.is_empty() { active.to_string() } else { format!("{active} ({sub})") },
                    inicio: kv.get("UnitFileState").map(|v| v.to_string()).filter(|v| !v.is_empty()),
                    pid: kv.get("MainPID").and_then(|v| v.parse().ok()).filter(|p| *p > 0),
                    // "[not set]" o valores enormes (sin límite) cuando la contabilidad no está activa.
                    memoria: kv.get("MemoryCurrent").and_then(|v| v.parse::<u64>().ok()).filter(|m| *m < u64::MAX / 2),
                });
            }
            if list.is_empty() && !stdout.trim().is_empty() {
                return Err("La salida de systemctl no tiene el formato esperado.".into());
            }
            Ok(list)
        }
        Platform::Windows => {
            #[derive(Deserialize)]
            struct W {
                nombre: String,
                descripcion: Option<String>,
                estado: String,
                inicio: Option<String>,
                pid: Option<u32>,
                memoria: Option<u64>,
            }
            let trimmed = stdout.trim();
            if trimmed == "NOEXISTE" {
                return Ok(Vec::new());
            }
            let payload = trimmed.find(['[', '{']).map(|i| &trimmed[i..]).ok_or("La respuesta no contiene datos JSON.")?;
            let list: Vec<W> = if payload.starts_with('[') {
                serde_json::from_str(payload)
            } else {
                serde_json::from_str::<W>(payload).map(|w| vec![w])
            }
            .map_err(|e| format!("Respuesta inesperada: {e}"))?;
            Ok(list
                .into_iter()
                .map(|w| ServiceInfo {
                    estado: windows_state(&w.estado),
                    estado_original: w.estado,
                    nombre: w.nombre,
                    descripcion: w.descripcion.filter(|d| !d.is_empty()),
                    inicio: w.inicio,
                    pid: w.pid.filter(|p| *p > 0),
                    memoria: w.memoria,
                })
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_protection() {
        assert!(validate_service_name(Platform::Linux, "practica-noctis.service").is_ok());
        assert!(validate_service_name(Platform::Linux, "getty@tty1").is_ok());
        assert!(validate_service_name(Platform::Linux, "x; reboot").is_err());
        assert!(validate_service_name(Platform::Linux, "--now").is_err());
        assert!(validate_service_name(Platform::Windows, "Spooler").is_ok());
        assert!(validate_service_name(Platform::Windows, "Mi Servicio").is_err());
        assert!(is_protected("ssh.service"));
        assert!(is_protected("sshd"));
        assert!(is_protected("WinRM"));
        assert!(!is_protected("practica-noctis"));
    }

    #[test]
    fn linux_services() {
        let out = "Id=ssh.service\nDescription=OpenBSD Secure Shell server\nLoadState=loaded\nActiveState=active\nSubState=running\nUnitFileState=enabled\nMainPID=612\nMemoryCurrent=4200448\n\nId=practica.service\nDescription=Servicio de practica\nLoadState=loaded\nActiveState=inactive\nSubState=dead\nUnitFileState=disabled\nMainPID=0\nMemoryCurrent=[not set]\n\nId=nada.service\nLoadState=not-found\nActiveState=inactive\nSubState=dead\nMainPID=0\n";
        let l = parse_services(Platform::Linux, out).unwrap();
        assert_eq!(l.len(), 3);
        assert_eq!(l[0].estado, ServiceState::Activo);
        assert_eq!(l[0].pid, Some(612));
        assert_eq!(l[0].estado_original, "active (running)");
        assert_eq!(l[1].estado, ServiceState::Detenido);
        assert_eq!(l[1].memoria, None);
        assert_eq!(l[2].estado, ServiceState::NoExiste);
    }

    #[test]
    fn windows_services() {
        let out = r#"[{"nombre":"Spooler","descripcion":"Print Spooler","estado":"Running","inicio":"Automatic","pid":3012,"memoria":9000000},{"nombre":"Fax","descripcion":"Fax","estado":"Stopped","inicio":"Manual","pid":null,"memoria":null}]"#;
        let w = parse_services(Platform::Windows, out).unwrap();
        assert_eq!(w[0].estado, ServiceState::Activo);
        assert_eq!(w[1].estado, ServiceState::Detenido);
        assert!(parse_services(Platform::Windows, "NOEXISTE").unwrap().is_empty());
    }
}
