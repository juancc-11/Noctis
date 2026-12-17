//! Acceso a archivos del equipo, independiente del protocolo: SFTP (equipos con SSH) o SMB
//! (Windows administrado por WinRM). Las rutas internas usan «/» y el formato de SFTP
//! (`C:/Laboratorio/ID/...` o `/srv/laboratorio/ID/...`); SMB las traduce a `\\IP\Recurso\...`.

use std::fmt;

use russh_sftp::client::error::Error as SftpError;
use russh_sftp::client::SftpSession;
use russh_sftp::protocol::{FileType, OpenFlags, StatusCode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::smb::SmbFs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Dir,
    File,
    /// Enlace simbólico, unión (junction) u otro punto de reanálisis: nunca se sigue.
    Symlink,
    Other,
}

#[derive(Debug, Clone)]
pub struct Meta {
    pub kind: Kind,
    pub size: Option<u64>,
    /// Segundos desde 1970 (como en SFTP).
    pub mtime: Option<u32>,
}

impl Meta {
    pub fn is_dir(&self) -> bool {
        self.kind == Kind::Dir
    }
    pub fn is_regular(&self) -> bool {
        self.kind == Kind::File
    }
}

#[derive(Debug, Clone)]
pub struct DirEntry {
    pub name: String,
    /// Atributos sin seguir enlaces.
    pub meta: Meta,
}

#[derive(Debug, Clone)]
pub enum FsError {
    NotFound,
    PermissionDenied,
    Timeout,
    Other(String),
}

impl fmt::Display for FsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FsError::NotFound => write!(f, "no existe"),
            FsError::PermissionDenied => write!(f, "permiso denegado"),
            FsError::Timeout => write!(f, "sin respuesta a tiempo"),
            FsError::Other(m) => write!(f, "{m}"),
        }
    }
}

impl From<SftpError> for FsError {
    fn from(err: SftpError) -> Self {
        match &err {
            SftpError::Status(s) if s.status_code == StatusCode::NoSuchFile => FsError::NotFound,
            SftpError::Status(s) if s.status_code == StatusCode::PermissionDenied => FsError::PermissionDenied,
            SftpError::Timeout => FsError::Timeout,
            _ => FsError::Other(err.to_string()),
        }
    }
}

impl From<std::io::Error> for FsError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => FsError::NotFound,
            std::io::ErrorKind::PermissionDenied => FsError::PermissionDenied,
            std::io::ErrorKind::TimedOut => FsError::Timeout,
            _ => FsError::Other(err.to_string()),
        }
    }
}

pub type Reader = Box<dyn AsyncRead + Unpin + Send>;
pub type Writer = Box<dyn AsyncWrite + Unpin + Send>;

/// Sistema de archivos remoto de una operación (se cierra al terminar).
pub enum RemoteFs {
    Sftp(SftpSession),
    Smb(SmbFs),
}

fn sftp_meta(m: &russh_sftp::protocol::FileAttributes) -> Meta {
    let kind = if m.is_dir() {
        Kind::Dir
    } else if m.is_symlink() {
        Kind::Symlink
    } else if m.is_regular() {
        Kind::File
    } else {
        Kind::Other
    };
    Meta { kind, size: m.size, mtime: m.mtime }
}

impl RemoteFs {
    /// Protocolo para mensajes y evidencias.
    pub fn protocol(&self) -> &'static str {
        match self {
            RemoteFs::Sftp(_) => "SFTP",
            RemoteFs::Smb(_) => "SMB",
        }
    }

    /// Ruta real de un elemento existente. SFTP resuelve enlaces en el servidor; SMB rechaza
    /// cualquier enlace o unión en el camino (no se siguen).
    pub async fn canonicalize(&self, path: impl AsRef<str>) -> Result<String, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(s.canonicalize(path.to_string()).await?),
            RemoteFs::Smb(s) => s.canonicalize(path).await,
        }
    }

    /// Atributos siguiendo enlaces (SMB: los enlaces se informan como tales, sin seguirlos).
    pub async fn metadata(&self, path: impl AsRef<str>) -> Result<Meta, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(sftp_meta(&s.metadata(path.to_string()).await?)),
            RemoteFs::Smb(s) => s.stat(path).await,
        }
    }

    /// Atributos sin seguir enlaces.
    pub async fn symlink_metadata(&self, path: impl AsRef<str>) -> Result<Meta, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(sftp_meta(&s.symlink_metadata(path.to_string()).await?)),
            RemoteFs::Smb(s) => s.stat(path).await,
        }
    }

    pub async fn try_exists(&self, path: impl AsRef<str>) -> Result<bool, FsError> {
        let path = path.as_ref();
        match self.symlink_metadata(path).await {
            Ok(_) => Ok(true),
            Err(FsError::NotFound) => Ok(false),
            Err(e) => Err(e),
        }
    }

    /// Contenido de una carpeta (sin «.» ni «..»), con atributos sin seguir enlaces.
    pub async fn read_dir(&self, path: impl AsRef<str>) -> Result<Vec<DirEntry>, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => {
                let dir = s.read_dir(path.to_string()).await?;
                Ok(dir
                    .filter_map(|e| {
                        let name = e.file_name().to_string();
                        if name == "." || name == ".." {
                            return None;
                        }
                        let m = e.metadata();
                        let kind = match e.file_type() {
                            FileType::Dir => Kind::Dir,
                            FileType::File => Kind::File,
                            FileType::Symlink => Kind::Symlink,
                            FileType::Other => Kind::Other,
                        };
                        Some(DirEntry { name, meta: Meta { kind, size: m.size, mtime: m.mtime } })
                    })
                    .collect())
            }
            RemoteFs::Smb(s) => s.read_dir(path).await,
        }
    }

    pub async fn create_dir(&self, path: impl AsRef<str>) -> Result<(), FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(s.create_dir(path.to_string()).await?),
            RemoteFs::Smb(s) => s.create_dir(path).await,
        }
    }

    pub async fn remove_file(&self, path: impl AsRef<str>) -> Result<(), FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(s.remove_file(path.to_string()).await?),
            RemoteFs::Smb(s) => s.remove_file(path).await,
        }
    }

    pub async fn remove_dir(&self, path: impl AsRef<str>) -> Result<(), FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(s.remove_dir(path.to_string()).await?),
            RemoteFs::Smb(s) => s.remove_dir(path).await,
        }
    }

    pub async fn rename(&self, from: impl AsRef<str>, to: impl AsRef<str>) -> Result<(), FsError> {
        let (from, to) = (from.as_ref(), to.as_ref());
        match self {
            RemoteFs::Sftp(s) => Ok(s.rename(from.to_string(), to.to_string()).await?),
            RemoteFs::Smb(s) => s.rename(from, to).await,
        }
    }

    pub async fn open_read(&self, path: impl AsRef<str>) -> Result<Reader, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(Box::new(s.open(path.to_string()).await?)),
            RemoteFs::Smb(s) => s.open_read(path).await,
        }
    }

    /// Crea o trunca el archivo para escribir.
    pub async fn open_write(&self, path: impl AsRef<str>) -> Result<Writer, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(Box::new(
                s.open_with_flags(path.to_string(), OpenFlags::CREATE | OpenFlags::TRUNCATE | OpenFlags::WRITE).await?,
            )),
            RemoteFs::Smb(s) => s.open_write(path).await,
        }
    }

    pub async fn read(&self, path: impl AsRef<str>) -> Result<Vec<u8>, FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(s.read(path.to_string()).await?),
            RemoteFs::Smb(_) => {
                let mut r = self.open_read(path).await?;
                let mut buf = Vec::new();
                r.read_to_end(&mut buf).await?;
                Ok(buf)
            }
        }
    }

    pub async fn write(&self, path: impl AsRef<str>, data: &[u8]) -> Result<(), FsError> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => Ok(s.write(path.to_string(), data).await?),
            RemoteFs::Smb(_) => {
                let mut w = self.open_write(path).await?;
                w.write_all(data).await?;
                w.flush().await?;
                w.shutdown().await?;
                Ok(())
            }
        }
    }

    /// Bytes libres para la cuenta en el volumen de `path`, si el servidor lo informa.
    pub async fn free_space(&self, path: impl AsRef<str>) -> Option<u64> {
        let path = path.as_ref();
        match self {
            RemoteFs::Sftp(s) => match s.fs_info(path.to_string()).await {
                Ok(Some(fs)) => Some(fs.blocks_avail.saturating_mul(fs.fragment_size.max(1))),
                _ => None,
            },
            RemoteFs::Smb(s) => s.free_space(path).await,
        }
    }

    /// Cierra la sesión SFTP de la operación (la sesión SMB es de la conexión y sigue abierta).
    pub async fn close(&self) {
        if let RemoteFs::Sftp(s) = self {
            let _ = s.close().await;
        }
    }
}
