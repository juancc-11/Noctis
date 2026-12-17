//! Validación de toda entrada que llega desde la interfaz.
//! Ningún valor se usa en una instrucción remota sin pasar por aquí.

use std::net::IpAddr;
use std::path::{Component, Path};

use crate::store::Platform;

const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

pub fn validate_relative_path(path: &str) -> Result<(), String> {
    let path = Path::new(path);
    if path.is_absolute() {
        return Err("Solo se permiten rutas dentro de tu espacio de trabajo".to_string());
    }
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir | Component::Prefix(_) | Component::RootDir))
    {
        return Err("La ruta contiene componentes no permitidos".to_string());
    }
    Ok(())
}

/// Identificador del estudiante: se usa como nombre de carpeta en Windows y Linux.
/// Sin separadores, puntos ni secuencias que permitan salir del directorio.
pub fn validate_student_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    let len = id.chars().count();
    if !(2..=40).contains(&len) {
        return Err("El identificador debe tener entre 2 y 40 caracteres.".into());
    }
    let mut chars = id.chars();
    if !chars.next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return Err("El identificador debe empezar con una letra (por ejemplo AMartinez).".into());
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return Err("Usa solo letras sin tilde, números, guion o guion bajo; sin espacios, puntos ni barras.".into());
    }
    if WINDOWS_RESERVED.iter().any(|r| r.eq_ignore_ascii_case(id)) {
        return Err(format!("«{id}» es un nombre reservado en Windows."));
    }
    Ok(id.to_string())
}

pub fn validate_full_name(raw: &str) -> Result<String, String> {
    let name = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let len = name.chars().count();
    if !(3..=80).contains(&len) {
        return Err("El nombre completo debe tener entre 3 y 80 caracteres.".into());
    }
    if !name.chars().all(|c| c.is_alphabetic() || c == ' ' || c == '\'' || c == '-' || c == '.') {
        return Err("El nombre solo admite letras, espacios, apóstrofo, guion y punto.".into());
    }
    Ok(name)
}

pub fn validate_group(raw: &str) -> Result<String, String> {
    let group = raw.trim();
    let len = group.chars().count();
    if !(1..=30).contains(&len) {
        return Err("El grupo debe tener entre 1 y 30 caracteres.".into());
    }
    if !group.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.')) {
        return Err("El grupo solo admite letras, números, espacio, guion, guion bajo y punto.".into());
    }
    Ok(group.to_string())
}

/// Nombre del equipo en el inventario (no es un nombre de usuario).
pub fn validate_device_name(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    let len = name.len();
    if !(1..=32).contains(&len) {
        return Err("El nombre del equipo debe tener entre 1 y 32 caracteres.".into());
    }
    if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err("El nombre del equipo solo admite letras, números, guion y guion bajo.".into());
    }
    Ok(name.to_string())
}

/// Dirección IPv4/IPv6 o nombre de host DNS/mDNS.
pub fn validate_address(raw: &str) -> Result<String, String> {
    let addr = raw.trim();
    if addr.parse::<IpAddr>().is_ok() {
        return Ok(addr.to_string());
    }
    let looks_numeric = addr.chars().all(|c| c.is_ascii_digit() || c == '.');
    if looks_numeric {
        return Err(format!("«{addr}» no es una dirección IPv4 válida (cuatro números de 0 a 255)."));
    }
    let valid_host = !addr.is_empty()
        && addr.len() <= 253
        && addr.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
        });
    if valid_host {
        Ok(addr.to_ascii_lowercase())
    } else {
        Err(format!("«{addr}» no es una dirección IP ni un nombre de host válido."))
    }
}

pub fn validate_port(port: u16) -> Result<u16, String> {
    if port == 0 {
        Err("El puerto debe estar entre 1 y 65535.".into())
    } else {
        Ok(port)
    }
}

/// Usuario de la cuenta remota (p. ej. `adminlab`), o `EQUIPO\usuario` para cuentas de Windows
/// (p. ej. `BOSGAME-SRV\Semestral`).
pub fn validate_username(raw: &str) -> Result<String, String> {
    let user = raw.trim();
    if let Some((domain, name)) = user.split_once('\\') {
        let domain_ok = (1..=15).contains(&domain.len())
            && domain.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
        if !domain_ok {
            return Err("El equipo o dominio (antes de la barra invertida) admite hasta 15 letras, números, punto, guion y guion bajo.".into());
        }
        validate_account_name(name)?;
        return Ok(format!("{domain}\\{name}"));
    }
    validate_account_name(user)?;
    Ok(user.to_string())
}

fn validate_account_name(user: &str) -> Result<(), String> {
    let len = user.len();
    if !(1..=32).contains(&len) {
        return Err("El usuario debe tener entre 1 y 32 caracteres.".into());
    }
    let mut chars = user.chars();
    let first_ok = chars.next().is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    if !first_ok || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
        return Err("El usuario solo admite letras, números, punto, guion y guion bajo (o EQUIPO\\usuario en Windows).".into());
    }
    Ok(())
}

pub fn validate_description(raw: &str) -> Result<String, String> {
    let text = raw.trim();
    if text.chars().count() > 120 {
        return Err("La descripción admite como máximo 120 caracteres.".into());
    }
    if text.chars().any(char::is_control) {
        return Err("La descripción no puede contener saltos de línea ni caracteres de control.".into());
    }
    Ok(text.to_string())
}

/// Ruta base absoluta del laboratorio en el sistema de destino.
pub fn validate_base_path(platform: Platform, raw: &str) -> Result<String, String> {
    let path = raw.trim();
    let segment_ok = |s: &str| {
        !s.is_empty() && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
    };
    match platform {
        Platform::Windows => {
            let bytes = path.as_bytes();
            let drive_ok = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && bytes[2] == b'\\';
            let rest = path.get(3..).unwrap_or("").trim_end_matches('\\');
            if !drive_ok || rest.is_empty() || !rest.split('\\').all(segment_ok) {
                return Err(format!("«{path}» no es una ruta base de Windows válida (ejemplo: C:\\Laboratorio)."));
            }
            Ok(format!("{}\\{}", &path[..2], rest))
        }
        Platform::Linux => {
            let rest = path.strip_prefix('/').unwrap_or("").trim_end_matches('/');
            if !path.starts_with('/') || rest.is_empty() || !rest.split('/').all(segment_ok) {
                return Err(format!("«{path}» no es una ruta base de Linux válida (ejemplo: /srv/laboratorio)."));
            }
            Ok(format!("/{rest}"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn student_ids() {
        assert!(validate_student_id("AMartinez").is_ok());
        assert!(validate_student_id(" jc_99-x ").is_ok());
        assert!(validate_student_id("../etc").is_err());
        assert!(validate_student_id("A.Martinez").is_err());
        assert!(validate_student_id("A\\B").is_err());
        assert!(validate_student_id("con").is_err());
        assert!(validate_student_id("1abc").is_err());
        assert!(validate_student_id("Martínez").is_err());
    }

    #[test]
    fn addresses() {
        assert!(validate_address("192.168.1.13").is_ok());
        assert!(validate_address("raspi01.local").is_ok());
        assert!(validate_address("192.168.1.300").is_err());
        assert!(validate_address("host;rm -rf").is_err());
        assert!(validate_address("-bad").is_err());
    }

    #[test]
    fn base_paths() {
        assert_eq!(validate_base_path(Platform::Windows, "C:\\Laboratorio\\").unwrap(), "C:\\Laboratorio");
        assert_eq!(validate_base_path(Platform::Linux, "/srv/laboratorio/").unwrap(), "/srv/laboratorio");
        assert!(validate_base_path(Platform::Linux, "/srv/../etc").is_err());
        assert!(validate_base_path(Platform::Linux, "srv").is_err());
        assert!(validate_base_path(Platform::Windows, "C:\\Lab;del").is_err());
        assert!(validate_base_path(Platform::Windows, "C:\\").is_err());
    }

    #[test]
    fn names() {
        assert!(validate_full_name("Alonso Martínez").is_ok());
        assert!(validate_full_name("Ana; rm").is_err());
        assert!(validate_username("adminlab").is_ok());
        assert!(validate_username("admin lab").is_err());
        assert_eq!(validate_username(" BOSGAME-SRV\\Semestral ").unwrap(), "BOSGAME-SRV\\Semestral");
        assert!(validate_username("\\Semestral").is_err());
        assert!(validate_username("EQUIPO\\").is_err());
        assert!(validate_username("A\\B\\C").is_err());
    }
}
