//! Parser y modelo de la configuración `ncam.conf`.
//!
//! ompatible con el formato de NCam-NG: secciones `[global]`, `[cache]`,
//! `[monitor]`, `[webif]`, `[newcamd]` con `clave = valor`.
//!
//! El parser es tolerante: ignora líneas vacías, comentarios (`#`) y espacios
//! alrededor de la clave. Los valores numéricos se interpretan en base 10,
//! los CAID/provid en hexadecimal (como en OSCam: `0x0B00` o `0B00`).

use crate::error::{Error, Result};
use std::collections::HashMap;
use std::fs;
use std::io::Write;

/// El máximo de filtros CAID por puerto newcamd (como `CS_MAX_NCD_FILTS`).
pub const MAX_NCD_FILTS: usize = 16;
/// Máximo de proveedores (provid) por filtro.
pub const MAX_PROV: usize = 128;

/// Un filtro `caid:provid` dentro de un puerto newcamd.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NcdFilter {
    pub caid: u16,
    pub prids: [u32; MAX_PROV],
    pub nprids: usize,
}

impl NcdFilter {
    pub fn new(caid: u16) -> Self {
        NcdFilter {
            caid,
            prids: [0; MAX_PROV],
            nprids: 0,
        }
    }

    pub fn add_provid(&mut self, p: u32) -> bool {
        if self.nprids >= MAX_PROV {
            return false;
        }
        self.prids[self.nprids] = p;
        self.nprids += 1;
        true
    }
}

/// Un puerto newcamd con sus filtros (un puerto, varios CAID).
#[derive(Debug, Clone)]
pub struct NcdPort {
    pub port: u16,
    pub filters: Vec<NcdFilter>,
}

impl NcdPort {
    /// `true` si el CAID está en alguno de los filtros del puerto.
    pub fn has_caid(&self, caid: u16) -> bool {
        self.filters.iter().any(|f| f.caid == caid)
    }

    /// El primer filtro (caid principal, usado para anuncios y lectores).
    pub fn primary(&self) -> Option<&NcdFilter> {
        self.filters.first()
    }
}

/// Configuración de la sección `[webif]`.
#[derive(Debug, Clone)]
pub struct WebifConfig {
    pub http_port: u16,
    pub http_user: String,
    pub http_pwd: String,
    pub http_refresh: u32,
    /// IPs permitidas (no implementado como ACL estricta en esta versión).
    pub http_allowed: String,
}

impl Default for WebifConfig {
    fn default() -> Self {
        WebifConfig {
            http_port: 8181,
            http_user: "admin".into(),
            http_pwd: "ncam".into(),
            http_refresh: 30,
            http_allowed: "127.0.0.1".into(),
        }
    }
}

/// Configuración de la sección `[cache]` (motor de caché v2).
#[derive(Debug, Clone)]
pub struct CacheConfig {
    pub delay: u32,
    pub max_time: u32,
    pub max_hit_time: u32,
    /// 0 = sin límite; >0 = LRU con este número de entradas.
    pub max_entries: usize,
}

impl Default for CacheConfig {
    fn default() -> Self {
        CacheConfig {
            delay: 0,
            max_time: 15,
            max_hit_time: 15,
            max_entries: 0,
        }
    }
}

/// Configuración de la sección `[monitor]`.
#[derive(Debug, Clone)]
pub struct MonitorConfig {
    pub port: u16,
    pub nocrypt: u8,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        MonitorConfig {
            port: 1988,
            nocrypt: 1,
        }
    }
}

/// La configuración completa del daemon.
#[derive(Debug, Clone)]
pub struct Config {
    pub logfile: String,
    pub cache: CacheConfig,
    pub monitor: MonitorConfig,
    pub webif: WebifConfig,
    /// Puertos newcamd (uno o varios, cada uno con sus filtros multi-CAID).
    pub newcamd_ports: Vec<NcdPort>,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            logfile: "/tmp/ncam-preview/ncam.log".into(),
            cache: CacheConfig::default(),
            monitor: MonitorConfig::default(),
            webif: WebifConfig::default(),
            newcamd_ports: Vec::new(),
        }
    }
}

/// Parsea un número hexadecimal o decimal (`a2i` de OSCam).
///
/// Acepta `0x...`, `0X...`, hex sin prefijo (como `0B00` o `1802`) y decimal.
fn parse_num(s: &str) -> Option<u64> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok();
    }
    // Sin prefijo: primero decimal; si falla, intentamos hex (OSCam usa hex
    // para CAID/provid sin el `0x`, p. ej. `0B00`, `0500`, `030300`).
    if let Ok(v) = t.parse::<u64>() {
        return Some(v);
    }
    u64::from_str_radix(t, 16).ok()
}

/// Convierte una cadena de puertos newcamd en una lista de `NcdPort`.
///
/// Sintaxis: `12000@1802:000000,1861:000000,0B00:000000;12333@0500:030300`
/// - `;` separa puertos
/// - `@` separa el puerto del listado de CAID
/// - `,` separa filtros `caid:provid` dentro de un puerto
/// - hasta `MAX_NCD_FILTS` (16) filtros por puerto; los extra se ignoran con aviso
pub fn parse_newcamd_ports(spec: &str, stderr: &mut impl std::io::Write) -> Vec<NcdPort> {
    let mut ports: Vec<NcdPort> = Vec::new();
    for raw_port in spec.split(';') {
        let chunk = raw_port.trim();
        if chunk.is_empty() {
            continue;
        }
        let (port_str, caid_str) = match chunk.split_once('@') {
            Some((p, c)) => (p.trim(), c.trim()),
            None => (chunk, ""),
        };
        let port: u16 = match port_str.parse::<u16>() {
            Ok(p) => p,
            Err(_) => continue,
        };
        let mut ncd = NcdPort {
            port,
            filters: Vec::new(),
        };
        if !caid_str.is_empty() {
            for token in caid_str.split(',') {
                let token = token.trim();
                if token.is_empty() {
                    continue;
                }
                if ncd.filters.len() >= MAX_NCD_FILTS {
                    let _ = write!(
                        stderr,
                        "newcamd: too many CAIDs for port {}, '{}' and the rest ignored (max {})\n",
                        port, token, MAX_NCD_FILTS
                    );
                    break;
                }
                // `caid:provid` o solo `caid`
                let (caid_s, provid_s) = match token.split_once(':') {
                    Some((c, p)) => (c.trim(), Some(p.trim())),
                    None => (token, None),
                };
                let caid = match parse_num(caid_s) {
                    Some(v) if v <= 0xFFFF => v as u16,
                    _ => continue,
                };
                let mut f = NcdFilter::new(caid);
                if let Some(p) = provid_s {
                    if let Some(provid) = parse_num(p) {
                        f.add_provid(provid as u32);
                    }
                }
                ncd.filters.push(f);
            }
        }
        ports.push(ncd);
    }
    ports
}

/// Parsea el contenido de un `ncam.conf`.
pub fn parse(content: &str) -> Result<Config> {
    let mut cfg = Config::default();
    // Mapa de seccion actual -> valores crudos; se procesa al final por sección.
    let mut sections: HashMap<String, Vec<(String, String)>> = HashMap::new();
    let mut current: Option<String> = None;

    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(body) = line.strip_prefix('[').and_then(|b| b.strip_suffix(']')) {
            current = Some(body.trim().to_string());
            if let Some(sec) = current.as_ref() {
                sections.entry(sec.clone()).or_default();
            }
            continue;
        }
        if let Some((key, val)) = line.split_once('=') {
            let key = key.trim().to_string();
            let val = val.trim().to_string();
            if let Some(sec) = current.as_ref() {
                sections.entry(sec.clone()).or_default().push((key, val));
            }
        }
    }

    // [global]
    if let Some(g) = sections.get("global") {
        for (k, v) in g {
            match k.as_str() {
                "logfile" => cfg.logfile = v.clone(),
                _ => {}
            }
        }
    }

    // [cache]
    if let Some(c) = sections.get("cache") {
        for (k, v) in c {
            match k.as_str() {
                "delay" => cfg.cache.delay = v.parse().unwrap_or(0),
                "max_time" => cfg.cache.max_time = v.parse().unwrap_or(15),
                "max_hit_time" => cfg.cache.max_hit_time = v.parse().unwrap_or(15),
                "max_entries" => cfg.cache.max_entries = v.parse().unwrap_or(0),
                _ => {}
            }
        }
    }

    // [monitor]
    if let Some(m) = sections.get("monitor") {
        for (k, v) in m {
            match k.as_str() {
                "port" => cfg.monitor.port = v.parse().unwrap_or(1988),
                "nocrypt" => cfg.monitor.nocrypt = v.parse().unwrap_or(1),
                _ => {}
            }
        }
    }

    // [webif]
    if let Some(w) = sections.get("webif") {
        for (k, v) in w {
            match k.as_str() {
                "httpport" => cfg.webif.http_port = v.parse().unwrap_or(8181),
                "httpuser" => cfg.webif.http_user = v.clone(),
                "httppwd" => cfg.webif.http_pwd = v.clone(),
                "httprefresh" => cfg.webif.http_refresh = v.parse().unwrap_or(30),
                "httpallowed" => cfg.webif.http_allowed = v.clone(),
                _ => {}
            }
        }
    }

    // [newcamd]
    if let Some(n) = sections.get("newcamd") {
        let mut stderr = Vec::new();
        for (k, v) in n {
            if k == "port" {
                let ports = parse_newcamd_ports(v, &mut stderr);
                cfg.newcamd_ports.extend(ports);
            }
        }
        let _ = std::io::stderr().write_all(&stderr);
    }

    Ok(cfg)
}

/// Carga la configuración desde un directorio (busca `ncam.conf`).
pub fn load_dir(dir: &str) -> Result<Config> {
    let path = format!("{dir}/ncam.conf");
    let content = fs::read_to_string(&path)
        .map_err(|e| Error::config(format!("no puedo leer {path}: {e}")))?;
    parse(&content)
}
