//! Logging simple y sin dependencias.
//!
//! Cada registro lleva nivel, marca de tiempo y mensaje, y se escribe en la
//! consola y (opcionalmente) en un fichero. Los niveles siguen la convención
//! OSCam: `s` = system, `d` = debug, `c` = client, `h` = http.

use std::fs::OpenOptions;
use std::io::Write;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

/// Nivel de detalle del log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error = 0,
    Warn = 1,
    Info = 2,
    Debug = 3,
}

impl Level {
    fn tag(self) -> &'static str {
        match self {
            Level::Error => "E",
            Level::Warn => "W",
            Level::Info => "I",
            Level::Debug => "D",
        }
    }
}

/// El logger global. `stdout` siempre; `file` opcional.
static LEVELS: [AtomicU8; 4] = [
    AtomicU8::new(2), // Error
    AtomicU8::new(2), // Warn
    AtomicU8::new(2), // Info
    AtomicU8::new(1), // Debug (por defecto solo hasta Info)
];

static FILE: Mutex<Option<std::fs::File>> = Mutex::new(None);

/// Activa el log en fichero (best-effort).
pub fn set_file(path: &str) {
    if let Ok(f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        *FILE.lock().unwrap() = Some(f);
    }
}

/// Ajusta el nivel máximo de un tipo de registro.
pub fn set_level(level: Level) {
    let v = level as u8;
    for slot in LEVELS.iter() {
        slot.store(v, Ordering::Relaxed);
    }
}

fn enabled(level: Level) -> bool {
    let idx = level as usize;
    LEVELS[idx].load(Ordering::Relaxed) >= level as u8
}

fn emit(level: Level, target: &str, msg: String) {
    if !enabled(level) {
        return;
    }
    let line = format!("[{}] {} | {}\n", level.tag(), target, msg);
    let _ = std::io::stdout().write_all(line.as_bytes());
    if let Ok(mut guard) = FILE.lock() {
        if let Some(f) = guard.as_mut() {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

macro_rules! log_at {
    ($level:expr, $target:expr, $($arg:tt)*) => {
        $crate::log::emit($level, $target, format!($($arg)*))
    };
}

/// Log de sistema.
pub fn system(msg: impl AsRef<str>) {
    log_at!(Level::Info, "system", "{}", msg.as_ref());
}

/// Log de debug de sistema.
pub fn debug(msg: impl AsRef<str>) {
    log_at!(Level::Debug, "system", "{}", msg.as_ref());
}

/// Log de error.
pub fn error(msg: impl AsRef<str>) {
    log_at!(Level::Error, "system", "{}", msg.as_ref());
}

/// Log de cliente (protocolos).
pub fn client(msg: impl AsRef<str>) {
    log_at!(Level::Debug, "client", "{}", msg.as_ref());
}

/// Log del WebIf/HTTP.
pub fn http(msg: impl AsRef<str>) {
    log_at!(Level::Info, "http", "{}", msg.as_ref());
}
