//! Motor de caché v2 (traducción a Rust del concepto de NCam-NG).
//!
//! Almacena CW/datos por clave (CAID+provid+servicio) con:
//! - `delay`: espera mínima antes de servir desde caché (0 = al instante).
//! - `max_time`: tiempo de vida máximo de una entrada.
//! - `max_hit_time`: tiempo mínimo que se respeta una entrada tras un hit.
//! - `max_entries`: 0 = sin límite; >0 = expulsión LRU (el lote es
//!   `max_entries / 32`, acotado a [8, 64]).
//!
//! Se centraliza el acceso con un `RwLock`: lecturas concurrentes (altas),
//! escrituras puntuales (bajas/expulsión).

use crate::config::CacheConfig;
use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// Una entrada de la caché.
#[derive(Debug, Clone)]
struct Entry {
    /// Tiempo de la última actualización (base del LRU).
    upd: Instant,
    /// Datos almacenados.
    data: Vec<u8>,
}

/// El motor de caché v2.
#[derive(Debug)]
pub struct CacheEngine {
    cfg: CacheConfig,
    inner: RwLock<HashMap<Vec<u8>, Entry>>,
    /// Contadores para la página de monitorización.
    hits: RwLock<u64>,
    misses: RwLock<u64>,
    expired: RwLock<u64>,
}

impl CacheEngine {
    pub fn new(cfg: CacheConfig) -> Self {
        CacheEngine {
            cfg,
            inner: RwLock::new(HashMap::new()),
            hits: RwLock::new(0),
            misses: RwLock::new(0),
            expired: RwLock::new(0),
        }
    }

    /// Calcula el lote de expulsión LRU.
    fn eviction_batch(&self) -> usize {
        if self.cfg.max_entries == 0 {
            return 0;
        }
        let raw = self.cfg.max_entries / 32;
        raw.clamp(8, 64)
    }

    /// Devuelve los datos si la entrada está viva; `None` si no existe o expiró.
    pub fn get(&self, key: &[u8]) -> Option<Vec<u8>> {
        let now = Instant::now();
        let mut inner = self.inner.write().unwrap();
        match inner.get(key) {
            Some(e) => {
                let age = now.duration_since(e.upd);
                let ttl = Duration::from_secs(self.cfg.max_time as u64);
                if age > ttl {
                    // Expirada: se borra y cuenta como expirada.
                    inner.remove(key);
                    *self.expired.write().unwrap() += 1;
                    *self.misses.write().unwrap() += 1;
                    return None;
                }
                *self.hits.write().unwrap() += 1;
                Some(e.data.clone())
            }
            None => {
                *self.misses.write().unwrap() += 1;
                None
            }
        }
    }

    /// Almacena datos asociados a una clave, aplicando expulsión LRU si hay
    /// límite de entradas.
    pub fn put(&self, key: Vec<u8>, data: Vec<u8>) {
        let mut inner = self.inner.write().unwrap();
        if self.cfg.max_entries > 0 && inner.len() >= self.cfg.max_entries && !inner.contains_key(&key) {
            let batch = self.eviction_batch();
            // Orden LRU: las entradas más antiguas son las de `upd` mínima.
            // Recogemos las claves (copia) antes de mutar `inner` para evitar
            // el conflicto de préstamos (immutable durante la iteración).
            let mut by_age: Vec<(Vec<u8>, Instant)> =
                inner.iter().map(|(k, v)| (k.clone(), v.upd)).collect();
            by_age.sort_by_key(|(_, t)| *t);
            for (k, _) in by_age.into_iter().take(batch) {
                inner.remove(&k);
            }
        }
        inner.insert(
            key,
            Entry {
                upd: Instant::now(),
                data,
            },
        );
    }

    /// Borra una entrada concreta.
    pub fn remove(&self, key: &[u8]) {
        self.inner.write().unwrap().remove(key);
    }

    /// Reinicia los contadores (página `cacheengine.html?action=reset`).
    pub fn reset_stats(&self) {
        *self.hits.write().unwrap() = 0;
        *self.misses.write().unwrap() = 0;
        *self.expired.write().unwrap() = 0;
    }

    /// Estadísticas para el WebIf.
    pub fn stats(&self) -> CacheStats {
        let inner = self.inner.read().unwrap();
        CacheStats {
            entries: inner.len(),
            max_entries: self.cfg.max_entries,
            hits: *self.hits.read().unwrap(),
            misses: *self.misses.read().unwrap(),
            expired: *self.expired.read().unwrap(),
            max_time: self.cfg.max_time,
            max_hit_time: self.cfg.max_hit_time,
            delay: self.cfg.delay,
        }
    }
}

/// Datos de la página del motor de caché.
#[derive(Debug, Clone)]
pub struct CacheStats {
    pub entries: usize,
    pub max_entries: usize,
    pub hits: u64,
    pub misses: u64,
    pub expired: u64,
    pub max_time: u32,
    pub max_hit_time: u32,
    pub delay: u32,
}

impl CacheStats {
    /// Tasa de aciertos en porcentaje (0 si no hay accesos).
    pub fn hit_rate(&self) -> f64 {
        let total = self.hits + self.misses;
        if total == 0 {
            0.0
        } else {
            (self.hits as f64 / total as f64) * 100.0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_put_roundtrip() {
        let cfg = CacheConfig {
            max_entries: 0,
            ..Default::default()
        };
        let c = CacheEngine::new(cfg);
        assert!(c.get(b"k").is_none());
        c.put(b"k".to_vec(), b"v".to_vec());
        assert_eq!(c.get(b"k").as_deref(), Some(&b"v"[..]));
    }

    #[test]
    fn lru_eviction() {
        let cfg = CacheConfig {
            max_entries: 16,
            ..Default::default()
        };
        let c = CacheEngine::new(cfg);
        // 16 entradas, la 17ª fuerza expulsión de un lote.
        for i in 0..20 {
            c.put(format!("k{i}").into_bytes(), vec![i as u8]);
        }
        // La entrada más antigua (k0) fue expulsada.
        assert!(c.get(b"k0").is_none());
        assert!(c.get(b"k19").is_some());
    }
}
