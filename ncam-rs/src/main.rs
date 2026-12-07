//! NCam-NG en Rust: daemon principal.
//!
//! Uso:
//! ```text
//! ncam -c <directorio-config> [-d <loglevel>] [-V]
//! ```
//!
//! - `-c`   directorio con `ncam.conf` (por defecto `/etc/ncam`).
//! - `-d`   nivel de log: 0=error, 1=info, 2=debug (por defecto 1).
//! - `-V`   muestra la versión y sale.

use ncam::config;
use ncam::log;
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    let mut conf_dir = "/etc/ncam".to_string();
    let mut loglevel = 1;
    let mut show_version = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-c" | "--config-dir" => {
                if let Some(v) = args.next() {
                    conf_dir = v;
                }
            }
            "-d" | "--loglevel" => {
                if let Some(v) = args.next() {
                    loglevel = v.parse().unwrap_or(1);
                }
            }
            "-V" | "--version" => show_version = true,
            "-h" | "--help" => {
                print_help();
                return;
            }
            _ => {}
        }
    }

    if show_version {
        println!("NCam-NG (Rust) {VERSION}");
        return;
    }

    log::set_level(match loglevel {
        0 => log::Level::Error,
        2 => log::Level::Debug,
        _ => log::Level::Info,
    });

    let cfg = match config::load_dir(&conf_dir) {
        Ok(c) => c,
        Err(e) => {
            log::error(format!("configuración inválida: {e}"));
            std::process::exit(1);
        }
    };

    if !cfg.logfile.is_empty() {
        log::set_file(&cfg.logfile);
    }

    log::system(format!("NCam-NG (Rust) {VERSION} iniciando"));
    log::system(format!("config dir: {conf_dir}"));

    // Estado compartido: motor de caché.
    let cache = Arc::new(ncam::cache::CacheEngine::new(cfg.cache));

    // --- WebIf ---
    let webif_listener = match TcpListener::bind(("0.0.0.0", cfg.webif.http_port)) {
        Ok(l) => l,
        Err(e) => {
            log::error(format!("no puedo bindear WebIf {}: {e}", cfg.webif.http_port));
            std::process::exit(1);
        }
    };
    let webif_state = Arc::new(ncam::webif::WebifState {
        cache: cache.clone(),
        user: cfg.webif.http_user.clone(),
        pwd: cfg.webif.http_pwd.clone(),
    });
    let webif_handle = {
        let ws = webif_state.clone();
        thread::spawn(move || {
            if let Err(e) = ncam::webif::serve(webif_listener, ws) {
                log::error(format!("WebIf finalizado: {e}"));
            }
        })
    };

    // --- Monitor (opcional, puerto no privilegiado) ---
    let _monitor_handle = {
        let port = cfg.monitor.port;
        thread::spawn(move || {
            if let Ok(l) = TcpListener::bind(("0.0.0.0", port)) {
                log::system(format!("monitor: escuchando en {port}"));
                for _s in l.incoming() {}
            }
        })
    };

    // --- newcamd multi-CAID ---
    let newcamd_spec = cfg
        .newcamd_ports
        .iter()
        .map(|p| format!("{}@{}", p.port, port_filters(&p)))
        .collect::<Vec<_>>()
        .join(";");
    let newcamd_handle = thread::spawn(move || {
        if newcamd_spec.is_empty() {
            log::system("newcamd: sin puertos configurados");
            return;
        }
        let server = ncam::newcamd::NewcamdServer::from_spec(&newcamd_spec);
        if let Err(e) = server.serve() {
            log::error(format!("newcamd finalizado: {e}"));
        }
    });

    log::system("daemon listo. Ctrl+C para salir.");

    // Esperar señal de apagado.
    wait_for_shutdown();

    log::system("apagado solicitado, saliendo");
    let _ = webif_handle.join();
    let _ = newcamd_handle.join();
}

/// Construye la string de filtros de un puerto newcamd (`caid:provid,...`).
fn port_filters(p: &config::NcdPort) -> String {
    p.filters
        .iter()
        .map(|f| {
            let prov = if f.nprids > 0 {
                format!(":{:06X}", f.prids[0])
            } else {
                String::new()
            };
            format!("{:04X}{}", f.caid, prov)
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// Espera a que llega SIGINT/SIGTERM.
fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use std::sync::atomic::{AtomicBool, Ordering};
        static STOP: AtomicBool = AtomicBool::new(false);
        extern "C" fn handler(_sig: i32) {
            STOP.store(true, Ordering::SeqCst);
        }
        // SIGINT = 2, SIGTERM = 15 (POSIX).
        // `libc_signal` encapsula el `unsafe`; no se necesita block aquí.
        libc_signal(2, handler as *const () as usize);
        libc_signal(15, handler as *const () as usize);
        while !STOP.load(Ordering::SeqCst) {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }
    #[cfg(not(unix))]
    {
        // Sin señales: esperar forever.
        loop {
            thread::sleep(std::time::Duration::from_secs(3600));
        }
    }
}

// Enlace mínimo a `signal` sin depender de `libc` crate.
#[cfg(unix)]
extern "C" {
    fn signal(signum: i32, handler: usize) -> usize;
}

#[cfg(unix)]
fn libc_signal(signum: i32, handler: usize) -> usize {
    unsafe { signal(signum, handler) }
}

fn print_help() {
    println!("NCam-NG (Rust) {VERSION}");
    println!("Uso: ncam -c <directorio-config> [-d <0|1|2>] [-V]");
    println!("  -c, --config-dir  directorio con ncam.conf (por defecto /etc/ncam)");
    println!("  -d, --loglevel    0=error, 1=info, 2=debug (por defecto 1)");
    println!("  -V, --version     muestra la versión");
}
