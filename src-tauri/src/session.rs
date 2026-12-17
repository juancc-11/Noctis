//! Estado de la sesión de trabajo: identidad del estudiante y conexiones activas (SSH o PSRP/WinRM).
//! Las contraseñas solo existen aquí, en memoria, y se borran al desconectar (`Zeroizing`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::client::Handle;
use serde::Serialize;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::psrp::PsrpClient;
use crate::ssh::{self, Client, ExecError, ExecOutput};
use crate::store::Platform;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentIdentity {
    pub id: String,
    pub nombre_completo: String,
    pub grupo: String,
    /// Identificador único de la sesión de trabajo (separa sesiones en las evidencias).
    pub sesion: String,
    pub registrado_en: String,
}

/// Canal de administración con el equipo.
pub enum Transport {
    /// SSH: órdenes por canales de sesión y archivos por SFTP.
    Ssh(Handle<Client>),
    /// PSRP sobre WinRM (TCP 5985): órdenes PowerShell; los archivos van por SMB.
    Psrp(Arc<PsrpClient>),
}

impl Transport {
    pub fn is_closed(&self) -> bool {
        match self {
            Transport::Ssh(h) => h.is_closed(),
            Transport::Psrp(c) => c.is_closed(),
        }
    }

    pub fn protocol_label(&self) -> &'static str {
        match self {
            Transport::Ssh(_) => "SSH",
            Transport::Psrp(_) => "PSRP/WinRM",
        }
    }

    pub async fn exec(&self, command: &str, stdin: Option<&[u8]>, timeout: Duration, cancel: &CancellationToken) -> Result<ExecOutput, ExecError> {
        match self {
            Transport::Ssh(h) => ssh::exec(h, command, stdin, timeout, cancel).await,
            Transport::Psrp(c) => c.exec(command, stdin, timeout, cancel).await,
        }
    }

    pub async fn close(&self) {
        match self {
            Transport::Ssh(h) => ssh::disconnect(h).await,
            Transport::Psrp(c) => c.close().await,
        }
    }
}

pub struct Connection {
    pub device_id: String,
    pub device_name: String,
    pub platform: Platform,
    pub user: String,
    pub password: Zeroizing<String>,
    pub transport: Transport,
    pub cancel: CancellationToken,
    pub in_flight: AtomicUsize,
    pub connected_at: String,
    pub remote_hostname: String,
    pub fingerprint: String,
    pub warnings: Vec<String>,
    /// La carpeta del estudiante quedó preparada y verificada en esta sesión.
    pub folder_ready: AtomicBool,
    /// Sesión SMB para los archivos (solo equipos WinRM); se abre al primer acceso.
    pub smb: tokio::sync::OnceCell<Arc<crate::smb::SmbSession>>,
}

/// Contador de operaciones en curso: se decrementa al terminar aunque haya error.
struct InFlight<'a>(&'a AtomicUsize);
impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Connection {
    pub fn is_alive(&self) -> bool {
        !self.transport.is_closed() && !self.cancel.is_cancelled()
    }

    pub async fn exec(&self, command: &str, stdin: Option<&[u8]>, timeout: Duration) -> Result<ExecOutput, ExecError> {
        self.exec_cancellable(command, stdin, timeout, &self.cancel).await
    }

    /// Ejecuta con un token propio (hijo del de la sesión): se cancela por la operación
    /// o al cerrar la conexión.
    pub async fn exec_cancellable(
        &self,
        command: &str,
        stdin: Option<&[u8]>,
        timeout: Duration,
        cancel: &CancellationToken,
    ) -> Result<ExecOutput, ExecError> {
        if !self.is_alive() {
            return Err(ExecError::Channel("La sesión con el equipo ya no está activa.".into()));
        }
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        let _guard = InFlight(&self.in_flight);
        self.transport.exec(command, stdin, timeout, cancel).await
    }

    /// Canal SSH para SFTP. Los equipos administrados por WinRM usan SMB (ver `files_cmd::open_fs`).
    pub fn ssh_handle(&self) -> Result<&Handle<Client>, String> {
        match &self.transport {
            Transport::Ssh(h) => Ok(h),
            Transport::Psrp(_) => Err(format!(
                "{} se administra por WinRM: sus archivos se manejan por SMB, no por SFTP.",
                self.device_name
            )),
        }
    }
}

#[derive(Default)]
pub struct SessionState {
    pub student: Mutex<Option<StudentIdentity>>,
    pub connections: Mutex<HashMap<String, Arc<Connection>>>,
    /// Operaciones en curso que la interfaz puede cancelar por su identificador.
    pub operations: Mutex<HashMap<String, CancellationToken>>,
}

/// Registro de una operación cancelable; se elimina del mapa al terminar.
pub struct OperationGuard<'a> {
    session: &'a SessionState,
    id: String,
    pub token: CancellationToken,
}

impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        if let Ok(mut ops) = self.session.operations.lock() {
            ops.remove(&self.id);
        }
    }
}

impl SessionState {
    pub fn student(&self) -> Option<StudentIdentity> {
        self.student.lock().ok().and_then(|s| s.clone())
    }

    pub fn require_student(&self) -> Result<StudentIdentity, String> {
        self.student()
            .ok_or_else(|| "Crea tu perfil (Equipos y conexiones) antes de operar sobre los equipos.".to_string())
    }

    pub fn connection(&self, device_id: &str) -> Option<Arc<Connection>> {
        self.connections.lock().ok().and_then(|c| c.get(device_id).cloned())
    }

    pub fn all_connections(&self) -> Vec<Arc<Connection>> {
        self.connections
            .lock()
            .map(|c| c.values().cloned().collect())
            .unwrap_or_default()
    }

    /// Registra una operación cancelable ligada a la conexión (`op_id` lo genera la interfaz).
    pub fn begin_operation(&self, op_id: &str, conn: &Connection) -> Result<OperationGuard<'_>, String> {
        self.register_operation(op_id, conn.cancel.child_token())
    }

    /// Operación local (sin sesión SSH, p. ej. pruebas de red desde el cliente).
    pub fn begin_local_operation(&self, op_id: &str) -> Result<OperationGuard<'_>, String> {
        self.register_operation(op_id, CancellationToken::new())
    }

    fn register_operation(&self, op_id: &str, token: CancellationToken) -> Result<OperationGuard<'_>, String> {
        let valid = !op_id.is_empty() && op_id.len() <= 64 && op_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if !valid {
            return Err("Identificador de operación no válido.".into());
        }
        self.operations.lock().map_err(|e| e.to_string())?.insert(op_id.to_string(), token.clone());
        Ok(OperationGuard { session: self, id: op_id.to_string(), token })
    }

    /// Cancela una operación en curso. Devuelve `false` si ya había terminado.
    pub fn cancel_operation(&self, op_id: &str) -> bool {
        match self.operations.lock().ok().and_then(|ops| ops.get(op_id).cloned()) {
            Some(token) => {
                token.cancel();
                true
            }
            None => false,
        }
    }

    pub fn live_connection(&self, device_id: &str) -> Result<Arc<Connection>, String> {
        match self.connection(device_id) {
            Some(conn) if conn.is_alive() => Ok(conn),
            Some(_) => Err("La sesión con este equipo se perdió. Vuelve a conectar.".into()),
            None => Err("No hay sesión autenticada con este equipo. Conéctate primero.".into()),
        }
    }
}
