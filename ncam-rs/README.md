# NCam-NG en Rust

Port del daemon **NCam-NG** a **Rust**, con mejoras y diseño moderno.
Compilado con **solo `std`** (sin dependencias externas), para que buildee
offline y de forma portable en **Ubuntu 22.04 / 24.04**.

> Estado: scaffold completo de la arquitectura Rust. El núcleo está
> implementado y estructurado para compilar con `cargo build`; corrígeno y
> verificá en tu máquina con Rust (ver [Verificación](#verificación)).

## Qué incluye

| Módulo | Descripción |
|---|---|
| `config.rs` | Parser de `ncam.conf` compatible (secciones `[global]`, `[cache]`, `[monitor]`, `[webif]`, `[newcamd]`). |
| `cache.rs` | Motor de caché **v2** con LRU, `delay`, `max_time`, `max_hit_time` y contadores. |
| `newcamd.rs` | Protocolo **newcamd con soporte multi-CAID** (un puerto, varios CAID). |
| `webif.rs` | WebIf **moderno** (HTML/CSS limpio) con autenticación **Digest**. |
| `des.rs` | DES puro (login newcamd). |
| `md5.rs` | MD5 puro (digest auth, nonces). |

## Soporte multi-CAID (newcamd)

Un puerto newcamd sirve varios CAID a la vez:

```ini
[newcamd]
port = 12000@1802:000000,1861:000000,0B00:000000
```

- **Comas** separan los filtros `caid:provid` dentro de un puerto (máx **16**).
- **`;`** separa puertos.
- Cada filtro lleva su `caid:provid` explícito.
- Un ECM con un CAID **listado** pasa el filtro; uno **no listado** se rechaza.
- El **primer filtro** es el CAID principal (anuncio de card data y lectores).

## Compilar

Requiere Rust **1.70+** (edition 2021). Sin dependencias externas, así que
funciona offline:

```bash
cd ncam-rs
cargo build --release        # o: cargo build --offline
```

El binario queda en `target/release/ncam`.

## Ejecutar

```bash
# Con la config de ejemplo
target/release/ncam -c examples -d 2

# WebIf: http://localhost:8181  (usuario admin / contraseña ncam, Digest auth)
# newcamd: puertos de la config (p. ej. 12000)
```

Opciones:

```text
ncam -c <directorio-config> [-d <0|1|2>] [-V]
  -c, --config-dir   directorio con ncam.conf (por defecto /etc/ncam)
  -d, --loglevel     0=error, 1=info, 2=debug
  -V, --version      muestra la versión
```

## Instalar como servicio systemd

Para que el daemon corra como servicio (sin terminal), usa el script:

```bash
sudo ./install-systemd.sh
```

Hace: compila si falta, copia el binario a `/usr/local/bin/ncam`, crea
`/etc/ncam/ncam.conf` (de ejemplo), instala el unit `ncam-rs.service` y lo
activa/arranca.

**Control del servicio:**

```bash
systemctl status ncam-rs        # estado
systemctl restart ncam-rs      # reiniciar
systemctl stop ncam-rs         # detener
journalctl -u ncam-rs -f        # logs en vivo
```

**Editar la config:** `/etc/ncam/ncam.conf` (cambia `httpuser`/`httppwd` del
`[webif]` y los puertos newcamd). Recarga con `systemctl restart ncam-rs`.

> Si usas otro usuario que `nobody`, crea un usuario dedicado:
> `sudo useradd -r -s /usr/sbin/nologin ncam` y cambia `User`/`Group` en
> `/etc/systemd/system/ncam-rs.service`.

## Páginas del WebIf

- `/` — dashboard de estado (entradas caché, aciertos, estado).
- `/cacheengine.html` — motor de caché v2 (contadores y configuración).
- `/cacheengine.html?action=reset` — reinicia los contadores.

## Verificación

Esta implementación está escrita para compilar con solo `std`. Para verificar
en tu máquina:

```bash
cd ncam-rs
cargo test            # pruebas de cache, des y md5
cargo build --release
target/release/ncam -c examples -d 2
curl --digest -u admin:ncam http://localhost:8181/
```

## Comparación con el C original

| Aspecto | NCam-NG (C) | NCam-NG (Rust) |
|---|---|---|
| Dependencias | gcc, openssl (opcional), libdvbcsa | **solo std** |
| WebIf | HTML tradicional | diseño moderno, dark, responsivo |
| Multi-CAID | sí | sí (misma sintaxis) |
| Caché v2 | sí | sí (LRU) |
| Compilación | `make` | `cargo build` |

## Licencia

GPL-2.0-or-later (igual que NCam-NG original).
