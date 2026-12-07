//! NCam-NG en Rust: biblioteca principal.
//!
//! Módulos:
//! - `config`: parser de `ncam.conf`
//! - `cache`: motor de caché v2
//! - `newcamd`: protocolo newcamd con multi-CAID
//! - `webif`: WebIf moderno con autenticación Digest
//! - `des` / `md5`: primitivas criptográficas (std puro)

pub mod cache;
pub mod config;
pub mod des;
pub mod error;
pub mod log;
pub mod md5;
pub mod newcamd;
pub mod webif;

pub use error::{Error, Result};
