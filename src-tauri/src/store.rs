//! Estado persistente local: inventario de equipos, preferencias y huellas SSH conocidas.
//! Nunca contiene contraseñas ni secretos; las credenciales viven solo en memoria (ver `session`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

pub const INVENTORY_FILE: &str = "inventario.json";
pub const PREFERENCES_FILE: &str = "preferencias.json";
pub const KNOWN_HOSTS_FILE: &str = "huellas_ssh.json";

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Windows,
    Linux,
}

impl Platform {
    pub fn label(self) -> &'static str {
        match self {
            Platform::Windows => "Windows",
            Platform::Linux => "Linux",
        }
    }
}

/// Protocolo de administración del equipo.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Protocolo {
    /// SSH (TCP 22): órdenes y SFTP. Raspberry Pi y equipos con OpenSSH Server.
    #[default]
    Ssh,
    /// PSRP sobre WinRM (TCP 5985) para órdenes y SMB (TCP 445) para archivos. Windows sin SSH.
    Winrm,
}

impl Protocolo {
    pub fn label(self) -> &'static str {
        match self {
            Protocolo::Ssh => "SSH",
            Protocolo::Winrm => "PSRP/WinRM",
        }
    }
}

fn default_ssh_port() -> u16 {
    22
}

/// Equipo registrado en el inventario (sin credenciales).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub nombre: String,
    pub direccion: String,
    pub sistema: Platform,
    #[serde(default)]
    pub descripcion: String,
    /// Puerto del protocolo de administración (22 para SSH, 5985 para WinRM). Conserva su
    /// nombre original para que los inventarios guardados sigan siendo compatibles.
    #[serde(default = "default_ssh_port")]
    pub puerto_ssh: u16,
    #[serde(default)]
    pub protocolo: Protocolo,
    /// Servicios de práctica que Noctis puede iniciar, detener o reiniciar en este equipo.
    #[serde(default)]
    pub servicios_autorizados: Vec<String>,
    /// Equipo autorizado para leer la ruta revelada por el docente (acción 31, BOSGAME).
    #[serde(default)]
    pub recuperacion_autorizada: bool,
    /// «Este equipo»: se administra mediante el puente local de Noctis (127.0.0.1), sin OpenSSH.
    #[serde(default)]
    pub local: bool,
}

/// Último estudiante registrado: solo para precargar el formulario (no contiene secretos).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LastStudent {
    pub id: String,
    pub nombre_completo: String,
    pub grupo: String,
}

/// Preferencias configurables por el usuario (intervalos, tiempos de espera y rutas).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    /// Carpeta local elegida; dentro se crea `<ID>/Recuperados`.
    pub carpeta_local: Option<String>,
    pub timeout_conexion_ms: u64,
    pub timeout_operacion_ms: u64,
    pub intervalo_monitoreo_ms: u64,
    pub ruta_base_windows: String,
    pub ruta_base_linux: String,
    pub usuario_predeterminado: String,
    pub ultimo_estudiante: Option<LastStudent>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            carpeta_local: None,
            timeout_conexion_ms: 5_000,
            timeout_operacion_ms: 15_000,
            intervalo_monitoreo_ms: 5_000,
            ruta_base_windows: "C:\\Laboratorio".into(),
            ruta_base_linux: "/srv/laboratorio".into(),
            usuario_predeterminado: "usuario".into(),
            ultimo_estudiante: None,
        }
    }
}

impl Preferences {
    pub fn base_path(&self, platform: Platform) -> &str {
        match platform {
            Platform::Windows => &self.ruta_base_windows,
            Platform::Linux => &self.ruta_base_linux,
        }
    }
}

#[derive(Default)]
pub struct AppStore {
    pub data_dir: Mutex<Option<PathBuf>>,
    pub devices: Mutex<Vec<Device>>,
    pub preferences: Mutex<Preferences>,
    /// Huellas SHA-256 aceptadas por `direccion:puerto` (primer uso confiable).
    pub known_hosts: Mutex<HashMap<String, String>>,
    /// Serializa escrituras de inventario, preferencias y evidencias.
    pub write_lock: tokio::sync::Mutex<()>,
}

impl AppStore {
    pub fn data_dir(&self) -> Result<PathBuf, String> {
        self.data_dir
            .lock()
            .map_err(|e| e.to_string())?
            .clone()
            .ok_or_else(|| "Noctis aún no terminó de inicializarse.".to_string())
    }

    pub fn preferences(&self) -> Preferences {
        self.preferences.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn devices(&self) -> Vec<Device> {
        self.devices.lock().map(|d| d.clone()).unwrap_or_default()
    }

    pub fn device(&self, id: &str) -> Result<Device, String> {
        self.devices()
            .into_iter()
            .find(|d| d.id == id)
            .ok_or_else(|| "El equipo no existe en el inventario.".to_string())
    }
}

/// Escritura atómica: archivo temporal y renombrado, para no dejar JSON a medias.
pub async fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    tokio::fs::write(&tmp, &json)
        .await
        .map_err(|e| format!("No se pudo escribir {}: {e}", tmp.display()))?;
    tokio::fs::rename(&tmp, path)
        .await
        .map_err(|e| format!("No se pudo reemplazar {}: {e}", path.display()))
}

pub fn host_key_id(device: &Device) -> String {
    format!("{}:{}", device.direccion, device.puerto_ssh)
}
