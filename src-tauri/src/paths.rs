//! Rutas del espacio del estudiante (acciones 20 a 26) y de la ruta revelada (acción 31).
//!
//! Defensa en dos capas contra salir del espacio asignado:
//! 1. Cada segmento se valida (sin `..`, separadores, comodines ni caracteres prohibidos).
//! 2. La ruta se resuelve en el equipo (SFTP `realpath`) y debe seguir dentro de la raíz
//!    resuelta del estudiante; así un enlace simbólico que apunte afuera queda rechazado.

use crate::store::Platform;

const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Nombre de un archivo o carpeta válido en Windows y Linux (se exige el más restrictivo).
pub fn validate_segment(raw: &str) -> Result<String, String> {
    let name = raw.to_string();
    if name.is_empty() || name.chars().count() > 200 {
        return Err("El nombre debe tener entre 1 y 200 caracteres.".into());
    }
    if name == "." || name == ".." {
        return Err("«.» y «..» no son nombres válidos.".into());
    }
    if let Some(c) = name.chars().find(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err(format!("El nombre contiene un carácter no permitido: «{}».", c.escape_default()));
    }
    if name.ends_with(' ') || name.ends_with('.') || name.starts_with(' ') {
        return Err("El nombre no puede empezar con espacio ni terminar en espacio o punto.".into());
    }
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    if WINDOWS_RESERVED.contains(&stem.as_str()) {
        return Err(format!("«{name}» es un nombre reservado en Windows."));
    }
    Ok(name)
}

/// Ruta relativa dentro del espacio del estudiante, escrita con «/» (p. ej. `Archivos/fotos`).
pub fn parse_relative(raw: &str) -> Result<Vec<String>, String> {
    raw.split(['/', '\\'])
        .filter(|s| !s.is_empty())
        .map(validate_segment)
        .collect()
}

/// Raíz del estudiante en un equipo, en formato SFTP y en formato nativo para mostrar.
#[derive(Debug, Clone)]
pub struct RemoteRoot {
    pub platform: Platform,
    /// Ruta para SFTP (Windows: `C:/Laboratorio/ID`; Linux: `/srv/laboratorio/ID`).
    pub sftp: String,
}

impl RemoteRoot {
    pub fn new(platform: Platform, base: &str, student_id: &str) -> Self {
        let sftp = match platform {
            Platform::Windows => format!("{}/{}", base.replace('\\', "/").trim_end_matches('/'), student_id),
            Platform::Linux => format!("{}/{}", base.trim_end_matches('/'), student_id),
        };
        Self { platform, sftp }
    }

    pub fn join(&self, segments: &[String]) -> String {
        let mut path = self.sftp.clone();
        for s in segments {
            path.push('/');
            path.push_str(s);
        }
        path
    }
}

/// Ruta SFTP a ruta nativa para mostrar y para instrucciones remotas (`C:/a/b` → `C:\a\b`).
pub fn native(platform: Platform, sftp_path: &str) -> String {
    match platform {
        Platform::Windows => normalize_windows(sftp_path).replace('/', "\\"),
        Platform::Linux => sftp_path.to_string(),
    }
}

/// OpenSSH para Windows devuelve rutas como `/C:/Laboratorio/ID`: se quita la barra inicial.
fn normalize_windows(path: &str) -> String {
    let p = path.replace('\\', "/");
    let b = p.as_bytes();
    if b.len() >= 3 && b[0] == b'/' && b[1].is_ascii_alphabetic() && b[2] == b':' {
        p[1..].to_string()
    } else {
        p
    }
}

fn comparable(platform: Platform, path: &str) -> String {
    match platform {
        Platform::Windows => normalize_windows(path).trim_end_matches('/').to_ascii_lowercase(),
        Platform::Linux => path.trim_end_matches('/').to_string(),
    }
}

/// `true` si `resolved` (ya resuelta en el equipo) está dentro de `root_resolved` o es la raíz.
pub fn is_inside(platform: Platform, root_resolved: &str, resolved: &str) -> bool {
    let root = comparable(platform, root_resolved);
    let path = comparable(platform, resolved);
    path == root || path.starts_with(&format!("{root}/"))
}

/// Ruta revelada por el docente (acción 31): absoluta, sin `..` ni comodines; admite espacios.
pub fn validate_revealed(platform: Platform, raw: &str) -> Result<String, String> {
    let path = raw.trim().trim_matches('"').trim();
    if path.is_empty() {
        return Err("Escribe o pega la carpeta de origen.".into());
    }
    if path.chars().any(|c| c.is_control() || matches!(c, '*' | '?' | '"' | '<' | '>' | '|')) {
        return Err("La ruta contiene caracteres no permitidos (comodines, comillas o de control).".into());
    }
    let unified = path.replace('\\', "/");
    if unified.split('/').any(|s| s == "..") {
        return Err("La ruta no puede contener «..».".into());
    }
    match platform {
        Platform::Windows => {
            // Ruta de red de un recurso compartido: \\equipo\recurso\carpeta (se lee por SMB).
            if let Some(rest) = unified.strip_prefix("//") {
                let parts: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
                if parts.len() < 2 || unified.contains(':') {
                    return Err(format!("«{path}» no es una ruta de red válida (ejemplo: \\\\192.168.10.223\\Recurso\\Carpeta)."));
                }
                return Ok(format!("//{}", parts.join("/")));
            }
            let b = unified.as_bytes();
            let ok = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'/';
            if !ok || unified[2..].contains(':') {
                return Err(format!("«{path}» no es una ruta absoluta de Windows (ejemplo: C:\\Datos\\Compartido)."));
            }
            Ok(unified.trim_end_matches('/').to_string())
        }
        Platform::Linux => {
            if !unified.starts_with('/') {
                return Err(format!("«{path}» no es una ruta absoluta de Linux."));
            }
            Ok(unified.trim_end_matches('/').to_string())
        }
    }
}

/// Nombre libre para una copia: `informe.txt` → `informe (copia 1).txt`.
pub fn copy_name(name: &str, n: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} (copia {n}).{ext}"),
        _ => format!("{name} (copia {n})"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments() {
        assert!(validate_segment("Informe final.pdf").is_ok());
        assert!(validate_segment("..").is_err());
        assert!(validate_segment("a/b").is_err());
        assert!(validate_segment("a\\b").is_err());
        assert!(validate_segment("x:y").is_err());
        assert!(validate_segment("nul.txt").is_err());
        assert!(validate_segment("fin.").is_err());
        assert!(parse_relative("Archivos/../../etc").is_err());
        assert_eq!(parse_relative("/Archivos//fotos/").unwrap(), vec!["Archivos", "fotos"]);
        assert!(parse_relative("").unwrap().is_empty());
    }

    #[test]
    fn containment() {
        let w = Platform::Windows;
        assert!(is_inside(w, "/C:/Laboratorio/AMartinez", "C:/laboratorio/amartinez/Archivos"));
        assert!(is_inside(w, "C:/Laboratorio/AMartinez", "/C:/Laboratorio/AMartinez"));
        assert!(!is_inside(w, "C:/Laboratorio/AMartinez", "C:/Laboratorio/AMartinezX/a"));
        assert!(!is_inside(w, "C:/Laboratorio/AMartinez", "C:/Windows"));
        let l = Platform::Linux;
        assert!(is_inside(l, "/srv/laboratorio/AMartinez", "/srv/laboratorio/AMartinez/Archivos/x"));
        assert!(!is_inside(l, "/srv/laboratorio/AMartinez", "/etc/passwd"), "enlace resuelto fuera del espacio");
        assert!(!is_inside(l, "/srv/laboratorio/AMartinez", "/srv/laboratorio/amartinez"), "Linux distingue mayúsculas");
        assert_eq!(native(w, "/C:/Laboratorio/A/b c.txt"), "C:\\Laboratorio\\A\\b c.txt");
    }

    #[test]
    fn revealed() {
        assert_eq!(validate_revealed(Platform::Windows, "  \"C:\\Evaluacion\\Carpeta secreta\\\" ").unwrap(), "C:/Evaluacion/Carpeta secreta");
        assert!(validate_revealed(Platform::Windows, "C:\\a\\..\\Windows").is_err());
        assert!(validate_revealed(Platform::Windows, "Evaluacion\\x").is_err());
        assert!(validate_revealed(Platform::Windows, "C:\\*.txt").is_err());
        assert!(validate_revealed(Platform::Linux, "/srv/evaluacion con espacios").is_ok());
        assert_eq!(
            validate_revealed(Platform::Windows, "\\\\192.168.10.223\\EvaluacionSemestral\\Turno 1\\").unwrap(),
            "//192.168.10.223/EvaluacionSemestral/Turno 1"
        );
        assert!(validate_revealed(Platform::Windows, "\\\\192.168.10.223").is_err());
        assert!(validate_revealed(Platform::Windows, "\\\\192.168.10.223\\R\\..\\x").is_err());
        assert_eq!(native(Platform::Windows, "//192.168.10.223/R/a.txt"), "\\\\192.168.10.223\\R\\a.txt");
        assert_eq!(copy_name("informe.final.txt", 2), "informe.final (copia 2).txt");
        assert_eq!(copy_name("LEEME", 1), "LEEME (copia 1)");
    }
}
