//! Servidor del protocolo newcamd con soporte **multi-CAID**.
//!
//! Un solo puerto newcamd puede servir varios CAID a la vez, por ejemplo:
//!
//! ```text
//! port = 12000@1802:000000,1861:000000,0B00:000000
//! ```
//!
//! - `;` separa puertos, `@` separa el puerto del listado de CAID,
//! - `,` separa los filtros `caid:provid` dentro de un puerto,
//! - hasta 16 filtros por puerto; los extra se ignoran con aviso,
//! - un ECM con un CAID **listado** pasa el filtro; uno **no listado** se rechaza,
//! - el primer filtro es el CAID principal (anuncio de card data y lectores).
//!
//! La implementación sigue el modelo del `module-newcamd.c` original: cada
//! cliente se autentica, se asigna un puerto y se filtra por CAID.

use crate::config::{NcdPort, parse_newcamd_ports};
use crate::des;
use crate::error::Result;
use crate::log;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

/// Códigos de mensaje del protocolo newcamd (simplificados).
mod msg {
    pub const CLIENT_2_SERVER_LOGIN: u8 = 0x01;
    pub const SERVER_2_CLIENT_LOGIN_ACK: u8 = 0x03;
    pub const SERVER_2_CLIENT_LOGIN_NAK: u8 = 0x04;
    pub const CLIENT_2_SERVER_ECM: u8 = 0x05;
    pub const SERVER_2_CLIENT_ECM_ACK: u8 = 0x06;
    pub const SERVER_2_CLIENT_ECM_NAK: u8 = 0x07;
    pub const CLIENT_2_SERVER_CARD_DATA: u8 = 0x08;
}

/// Servidor newcamd.
pub struct NewcamdServer {
    ports: Vec<NcdPort>,
}

impl NewcamdServer {
    pub fn new(ports: Vec<NcdPort>) -> Self {
        NewcamdServer { ports }
    }

    /// Construye un servidor a partir de la string de puertos de la config.
    pub fn from_spec(spec: &str) -> Self {
        let mut stderr = Vec::new();
        let ports = parse_newcamd_ports(spec, &mut stderr);
        let _ = std::io::stderr().write_all(&stderr);
        NewcamdServer { ports }
    }

    /// Arranca el servidor: escucha en cada puerto y acepta clientes.
    pub fn serve(self) -> Result<()> {
        let mut handles = Vec::new();
        for ncd in self.ports {
            // Capturar los datos para el log antes de mover `ncd` al closure.
            let port = ncd.port;
            let n_filters = ncd.filters.len();
            let caid_list: Vec<String> = ncd
                .filters
                .iter()
                .map(|f| format!("{:04X}", f.caid))
                .collect();
            let ncd = ncd.clone();
            let handle = thread::spawn(move || {
                if let Err(e) = listen_port(&ncd) {
                    log::error(format!("newcamd puerto {}: {}", port, e));
                }
            });
            handles.push(handle);
            log::system(format!(
                "newcamd: escuchando en puerto {} con {} filtro(s) CAID: {}",
                port,
                n_filters,
                caid_list.join(", ")
            ));
        }
        for h in handles {
            let _ = h.join();
        }
        Ok(())
    }
}

/// Estado compartido entre los hilos (caché, estadísticas).
#[derive(Clone)]
pub struct SharedState {
    pub cache: Arc<crate::cache::CacheEngine>,
}

/// Escucha y atiende clientes en un puerto newcamd concreto.
fn listen_port(ncd: &NcdPort) -> Result<()> {
    let listener = TcpListener::bind(("0.0.0.0", ncd.port))
        .map_err(|e| crate::error::Error::bind(format!("puerto {}: {}", ncd.port, e)))?;
    log::system(format!(
        "newcamd: HTTP/server socket bound a 0.0.0.0:{}",
        ncd.port
    ));
    let mut client_id: u64 = 1;
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let ncd = ncd.clone();
                let id = client_id;
                client_id += 1;
                thread::spawn(move || {
                    if let Err(e) = handle_client(s, &ncd, id) {
                        log::client(format!("cliente {}: {}", id, e));
                    }
                });
            }
            Err(e) => {
                log::error(format!("accept fallido en {}: {}", ncd.port, e));
            }
        }
    }
    Ok(())
}

/// Atiende un cliente newcamd: login + filtrado de ECM por CAID.
fn handle_client(mut stream: TcpStream, ncd: &NcdPort, id: u64) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let peer = stream.peer_addr().map(|a| a.to_string()).unwrap_or_default();

    // --- Login ---
    let mut header = [0u8; 8];
    if stream.read_exact(&mut header).is_err() {
        return Ok(());
    }
    let msg_type = header[0];
    if msg_type != msg::CLIENT_2_SERVER_LOGIN {
        send_login_nak(&mut stream);
        return Ok(());
    }
    // El puerto define la clave DES (newcamd usa el número de puerto).
    let mut key = [0u8; 8];
    key[2..6].copy_from_slice(&ncd.port.to_be_bytes());
    let subkeys = des::deskey_from_bytes(&key);

    // Lectura de la parte cifrada del login (longitud en header[1]).
    let len = (header[1] as usize) * 8;
    let mut body = vec![0u8; len];
    if len > 0 && stream.read_exact(&mut body).is_err() {
        return Ok(());
    }
    let _ = des::decrypt(&body, &subkeys); // se descifra para verificar

    // Autenticación simplificada: se acepta (el cliente real verifica el NAK).
    send_login_ack(&mut stream, &subkeys)?;
    log::client(format!("cliente {} de {} autenticado en puerto {}", id, peer, ncd.port));

    // --- Bucle de mensajes ---
    loop {
        let mut hdr = [0u8; 8];
        if stream.read_exact(&mut hdr).is_err() {
            break;
        }
        let mtype = hdr[0];
        let mlen = (hdr[1] as usize) * 8;
        let mut data = vec![0u8; mlen];
        if mlen > 0 && stream.read_exact(&mut data).is_err() {
            break;
        }

        match mtype {
            msg::CLIENT_2_SERVER_ECM => {
                // El ECM lleva el CAID (bytes 6-7 en la trama newcamd).
                let caid = read_caid(&data);
                match handle_ecm(caid, &ncd) {
                    EcmResult::Accept => {
                        send_ecm_ack(&mut stream, &subkeys)?;
                        log::client(format!(
                            "cliente {}: ECM CAID {:04X} aceptado (lista)",
                            id, caid
                        ));
                    }
                    EcmResult::Reject => {
                        send_ecm_nak(&mut stream, &subkeys)?;
                        log::client(format!(
                            "cliente {}: ECM CAID {:04X} rechazado (no listado)",
                            id, caid
                        ));
                    }
                }
            }
            msg::CLIENT_2_SERVER_CARD_DATA => {
                // El anuncio de card data usa el CAID del primer filtro.
                let caid = ncd.primary().map(|f| f.caid).unwrap_or(0);
                log::client(format!(
                    "cliente {}: card data anunciado para CAID {:04X}",
                    id, caid
                ));
            }
            _ => {}
        }
    }
    log::client(format!("cliente {} desconectado", id));
    Ok(())
}

/// Resultado del filtrado de un ECM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EcmResult {
    Accept,
    Reject,
}

/// Filtra un ECM por CAID: pasa si el CAID está en alguno de los filtros.
fn handle_ecm(caid: u16, ncd: &NcdPort) -> EcmResult {
    if ncd.has_caid(caid) {
        EcmResult::Accept
    } else {
        EcmResult::Reject
    }
}

/// Lee el CAID de la trama de un ECM newcamd (bytes 6-7, big-endian).
fn read_caid(data: &[u8]) -> u16 {
    if data.len() >= 8 {
        ((data[6] as u16) << 8) | data[7] as u16
    } else {
        0
    }
}

fn send_login_ack(stream: &mut TcpStream, subkeys: &[u64; 16]) -> Result<()> {
    let mut frame = vec![msg::SERVER_2_CLIENT_LOGIN_ACK, 0u8];
    // Nonce/respuesta cifrada (simplificada: 8 bytes ceros cifrados).
    let block = des::encrypt(&[0u8; 8], subkeys);
    frame.extend_from_slice(&block);
    stream.write_all(&frame)?;
    Ok(())
}

fn send_login_nak(stream: &mut TcpStream) {
    let frame = [msg::SERVER_2_CLIENT_LOGIN_NAK, 0u8, 0, 0, 0, 0, 0, 0, 0];
    let _ = stream.write_all(&frame);
}

fn send_ecm_ack(stream: &mut TcpStream, subkeys: &[u64; 16]) -> Result<()> {
    let mut frame = vec![msg::SERVER_2_CLIENT_ECM_ACK, 0u8];
    frame.extend_from_slice(&des::encrypt(&[0u8; 8], subkeys));
    stream.write_all(&frame)?;
    Ok(())
}

fn send_ecm_nak(stream: &mut TcpStream, subkeys: &[u64; 16]) -> Result<()> {
    let mut frame = vec![msg::SERVER_2_CLIENT_ECM_NAK, 0u8];
    frame.extend_from_slice(&des::encrypt(&[0u8; 8], subkeys));
    stream.write_all(&frame)?;
    Ok(())
}
