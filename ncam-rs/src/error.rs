//! Tipos de error de NCam-RS.
//!
//! Centraliza los fallos del daemon para que cada módulo devuelva `Result`
//! y el `main` pueda decidir entre seguir o terminar.

use std::fmt;

/// Errores que puede producir el daemon.
#[derive(Debug)]
pub enum Error {
    /// Problema de I/O (sockets, ficheros, etc.).
    Io(std::io::Error),
    /// Error al parsear la configuración.
    Config(String),
    /// Error al bindear/escuchar un puerto.
    Bind(String),
    /// Error en el protocolo newcamd.
    Protocol(String),
    /// Error interno general.
    Other(String),
}

impl Error {
    pub fn config(msg: impl Into<String>) -> Self {
        Error::Config(msg.into())
    }

    pub fn bind(msg: impl Into<String>) -> Self {
        Error::Bind(msg.into())
    }

    pub fn protocol(msg: impl Into<String>) -> Self {
        Error::Protocol(msg.into())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io(e) => write!(f, "error de I/O: {e}"),
            Error::Config(msg) => write!(f, "error de configuración: {msg}"),
            Error::Bind(msg) => write!(f, "error de puerto: {msg}"),
            Error::Protocol(msg) => write!(f, "error de protocolo: {msg}"),
            Error::Other(msg) => write!(f, "error: {msg}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

/// Tipo de resultado interno.
pub type Result<T> = std::result::Result<T, Error>;
