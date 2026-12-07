//! WebIf moderno (HTTP server) con autenticación Digest.
//!
//! Sirve una interfaz web limpia y moderna:
//! - `/`            dashboard de estado
//! - `/cacheengine.html`  página del motor de caché v2
//! - `/cacheengine.html?action=reset`  reinicia los contadores
//!
//! La autenticación es Digest MD5 (como NCam-NG original). Sin dependencias
//! externas: el HTTP server es un loop de accept por hilo.

use crate::error::Result;
use crate::log;
use crate::md5;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

/// Estado compartido por el WebIf.
pub struct WebifState {
    pub cache: Arc<crate::cache::CacheEngine>,
    pub user: String,
    pub pwd: String,
}

/// Arranca el servidor WebIf.
pub fn serve(listener: TcpListener, state: Arc<WebifState>) -> Result<()> {
    log::system(format!(
        "WebIf: escuchando en http://0.0.0.0:{}",
        listener.local_addr()?.port()
    ));
    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let state = state.clone();
                thread::spawn(move || {
                    if let Err(e) = handle(s, &state) {
                        log::http(format!("error manejando petición: {e}"));
                    }
                });
            }
            Err(e) => log::error(format!("WebIf accept fallido: {e}")),
        }
    }
    Ok(())
}

fn handle(mut stream: TcpStream, state: &WebifState) -> Result<()> {
    let _ = stream.set_nodelay(true);
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line)? == 0 {
        return Ok(());
    }
    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("GET").to_string();
    let path = parts.next().unwrap_or("/").to_string();

    // Leer cabeceras (Authorization Digest).
    let mut auth = String::new();
    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            break;
        }
        let trimmed = line.trim_end();
        if trimmed.is_empty() {
            break;
        }
        // Comparar el prefijo sin distinguir mayúsculas, pero conservar el
        // valor original (no lowercasearlo): el header Authorization contiene
        // "Digest" con mayúscula, y check_digest depende de esa cascidad.
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("authorization:") {
            let v = &trimmed["authorization:".len()..];
            auth = v.trim().to_string();
        } else if lower.starts_with("content-length:") {
            let v = &trimmed["content-length:".len()..];
            content_length = v.trim().parse().unwrap_or(0);
        }
    }
    let _ = content_length;

    let authed = check_digest(&auth, state);
    let (status, body, extra) = route(&method, &path, authed, state);

    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(response.as_bytes())?;
    Ok(())
}

/// Routing del WebIf.
fn route(method: &str, path: &str, authed: bool, state: &WebifState) -> (&'static str, String, String) {
    let reset = path.contains("action=reset");
    let page = if path.starts_with("/cacheengine.html") {
        "cache"
    } else {
        "index"
    };

    if !authed {
        return (
            "401 Unauthorized",
            "<h1>401 - Acceso no autorizado</h1><p>Usa la autenticación Digest.</p>".to_string(),
            digest_challenge(state),
        );
    }

    if method == "GET" || method == "POST" {
        if page == "cache" {
            if reset {
                state.cache.reset_stats();
            }
            let stats = state.cache.stats();
            (
                "200 OK",
                render_cache(&stats),
                String::new(),
            )
        } else {
            let stats = state.cache.stats();
            (
                "200 OK",
                render_index(&stats, &state.cache),
                String::new(),
            )
        }
    } else {
        ("405 Method Not Allowed", "<h1>405</h1>".to_string(), String::new())
    }
}

/// Verifica la autenticación Digest.
fn check_digest(auth: &str, state: &WebifState) -> bool {
    if !auth.contains("Digest") {
        return false;
    }
    // Extrae los campos username, uri, nc, cnonce, response.
    // Algunos campos (p. ej. `nc`) no llevan comillas en el header Digest,
    // así que manejamos ambos formatos: `k="val"` y `k=val`.
    let get = |k: &str| -> String {
        let needle = format!("{k}=");
        let start = match auth.find(&needle) {
            Some(s) => s + needle.len(),
            None => return String::new(),
        };
        let rest = &auth[start..];
        // Si el valor empieza con comilla, leer hasta la próxima comilla.
        if let Some(rest_q) = rest.strip_prefix('"') {
            if let Some(end) = rest_q.find('"') {
                return rest_q[..end].to_string();
            }
            return rest_q.to_string();
        }
        // Sin comillas: leer hasta la próxima coma o fin.
        let end = rest.find(',').unwrap_or(rest.len());
        rest[..end].trim().to_string()
    };
    let username = get("username");
    if username != state.user {
        return false;
    }
    let uri = get("uri");
    let nonce = get("nonce");
    let nc = get("nc");
    let cnonce = get("cnonce");
    let response = get("response");
    if uri.is_empty() || nonce.is_empty() || nc.is_empty() || cnonce.is_empty() || response.is_empty() {
        return false;
    }
    let ha1 = md5::md5_hex(format!("{}:{}", state.user, state.pwd).as_bytes());
    let ha2 = md5::md5_hex(format!("GET:{uri}").as_bytes());
    let expected = md5::md5_hex(format!("{ha1}:{nonce}:{nc}:{cnonce}:auth:{ha2}").as_bytes());
    expected == response
}

/// Cabecera de desafío Digest.
fn digest_challenge(_state: &WebifState) -> String {
    let nonce = format!("{:x}", now_millis());
    format!("WWW-Authenticate: Digest algorithm=\"MD5\", realm=\"ncam\", qop=\"auth\", nonce=\"{nonce}\", opaque=\"\"\r\n")
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// HTML del dashboard principal (diseño moderno).
fn render_index(stats: &crate::cache::CacheStats, _cache: &crate::cache::CacheEngine) -> String {
    let entries = stats.entries;
    let hit = stats.hit_rate();
    let body = format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>NCam-NG · Dashboard</title>
<style>{CSS}</style>
</head>
<body>
<div class="wrap">
  <header><h1>🟢 NCam-NG</h1><nav><a href="/cacheengine.html">Motor de caché</a></nav></header>
  <section class="cards">
    <div class="card"><div class="k">Estado</div><div class="v ok">En ejecución</div></div>
    <div class="card"><div class="k">Entradas caché</div><div class="v">{entries}</div></div>
    <div class="card"><div class="k">Aciertos</div><div class="v">{hit:.1}%</div></div>
    <div class="card"><div class="k">Acceso</div><div class="v small">Digest auth</div></div>
  </section>
  <section class="panel">
    <h2>Soporte multi-CAID (newcamd)</h2>
    <p>Un puerto newcamd sirve varios CAID a la vez. Ejemplo:</p>
    <pre>port = 12000@1802:000000,1861:000000,0B00:000000</pre>
    <p>Comas entre filtros del mismo puerto (hasta 16); <code>;</code> separa puertos.</p>
  </section>
  <footer>NCam-NG · Rust edition · Ubuntu 22.04 / 24.04</footer>
</div>
</body>
</html>"#
    );
    body
}

/// HTML de la página del motor de caché.
fn render_cache(stats: &crate::cache::CacheStats) -> String {
    let body = format!(
        r#"<!DOCTYPE html>
<html lang="es">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>NCam-NG · Motor de caché</title>
<style>{CSS}</style>
</head>
<body>
<div class="wrap">
  <header><h1>🧠 Motor de caché v2</h1><nav><a href="/">Dashboard</a></nav></header>
  <section class="cards">
    <div class="card"><div class="k">Entradas</div><div class="v">{entries}</div></div>
    <div class="card"><div class="k">Max entries</div><div class="v">{max}</div></div>
    <div class="card"><div class="k">Aciertos</div><div class="v">{hit:.1}%</div></div>
    <div class="card"><div class="k">Fallos</div><div class="v">{misses}</div></div>
    <div class="card"><div class="k">Expiradas</div><div class="v">{expired}</div></div>
  </section>
  <section class="panel">
    <h2>Configuración</h2>
    <table>
      <tr><td>delay (ms)</td><td>{delay}</td></tr>
      <tr><td>max_time (s)</td><td>{max_time}</td></tr>
      <tr><td>max_hit_time (s)</td><td>{max_hit_time}</td></tr>
    </table>
    <p><a class="btn" href="/cacheengine.html?action=reset">Reiniciar contadores</a></p>
  </section>
  <footer>NCam-NG · Rust edition · Ubuntu 22.04 / 24.04</footer>
</div>
</body>
</html>"#,
        entries = stats.entries,
        max = stats.max_entries,
        hit = stats.hit_rate(),
        misses = stats.misses,
        expired = stats.expired,
        delay = stats.delay,
        max_time = stats.max_time,
        max_hit_time = stats.max_hit_time,
    );
    body
}

/// CSS moderno compartido.
const CSS: &str = r#"
* { box-sizing: border-box; margin: 0; padding: 0; }
body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif;
       background: #0f172a; color: #e2e8f0; min-height: 100vh; }
.wrap { max-width: 960px; margin: 0 auto; padding: 24px; }
header { display: flex; justify-content: space-between; align-items: center;
         padding: 16px 0; border-bottom: 1px solid #1e293b; margin-bottom: 24px; }
h1 { font-size: 1.5rem; font-weight: 700; }
nav a { color: #38bdf8; text-decoration: none; margin-left: 16px; }
nav a:hover { text-decoration: underline; }
.cards { display: grid; grid-template-columns: repeat(auto-fit, minmax(180px, 1fr)); gap: 16px; }
.card { background: #1e293b; border: 1px solid #334155; border-radius: 12px; padding: 18px; }
.card .k { font-size: .8rem; color: #94a3b8; text-transform: uppercase; letter-spacing: .04em; }
.card .v { font-size: 1.6rem; font-weight: 700; margin-top: 6px; }
.card .v.ok { color: #4ade80; }
.card .v.small { font-size: 1rem; color: #94a3b8; }
.panel { background: #1e293b; border: 1px solid #334155; border-radius: 12px; padding: 20px; margin-top: 24px; }
.panel h2 { font-size: 1.1rem; margin-bottom: 12px; }
.panel pre { background: #0f172a; border: 1px solid #334155; border-radius: 8px;
             padding: 12px; overflow-x: auto; font-size: .9rem; color: #7dd3fc; }
.panel code { background: #0f172a; padding: 2px 6px; border-radius: 4px; color: #7dd3fc; }
.panel table { width: 100%; border-collapse: collapse; margin-top: 12px; }
.panel td { padding: 8px; border-bottom: 1px solid #334155; }
.panel td:first-child { color: #94a3b8; }
.btn { display: inline-block; background: #0ea5e9; color: #fff; padding: 10px 18px;
       border-radius: 8px; text-decoration: none; margin-top: 14px; font-weight: 600; }
.btn:hover { background: #0284c7; }
footer { margin-top: 32px; color: #64748b; font-size: .8rem; text-align: center; }
"#;
