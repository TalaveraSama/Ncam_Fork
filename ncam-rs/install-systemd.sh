#!/usr/bin/env bash
# Instala el binario Rust de NCam-NG y el servicio systemd.
#
# Uso:
#   sudo ./install-systemd.sh
#
# Lo que hace:
#   1. Compila (cargo build --release) si el binario no existe.
#   2. Copia el binario a /usr/local/bin/ncam.
#   3. Crea /etc/ncam y copia ncam.conf si no existe.
#   4. Instala el unit systemd a /etc/systemd/system/ncam-rs.service.
#   5. Recarga systemd y activa/arranca el servicio.

set -euo pipefail

BIN_DIR="/usr/local/bin"
BIN_NAME="ncam"
CONF_DIR="/etc/ncam"
SERVICE="/etc/systemd/system/ncam-rs.service"
SERVICE_SRC="$(dirname "$0")/packaging/ncam-rs.service"

cd "$(dirname "$0")"

# 1. Compilar si no hay binario release.
# Nota: bajo `sudo` el PATH se limpia, así que `cargo` (en ~/.cargo/bin)
# no aparece. Primero buscamos un `cargo` válido; si el binario ya existe,
# no hace falta.
find_cargo() {
    if command -v cargo >/dev/null 2>&1; then
        command -v cargo
        return 0
    fi
    # Bajo sudo, HOME suele ser /root, pero el usuario real tiene cargo en
    # su ~/.cargo/bin. Buscamos en los usuarios del sistema.
    for home in /home/* /root; do
        if [ -x "$home/.cargo/bin/cargo" ]; then
            echo "$home/.cargo/bin/cargo"
            return 0
        fi
    done
    return 1
}

if [ ! -x "target/release/$BIN_NAME" ]; then
    CARGO_BIN="$(find_cargo || true)"
    if [ -z "$CARGO_BIN" ]; then
        echo "ERROR: no se encontró 'cargo' y no hay binario previo." >&2
        echo "       Instala Rust (rustup) o compila primero como usuario normal:" >&2
        echo "       cargo build --release" >&2
        exit 1
    fi
    echo ">>> Compilando con $CARGO_BIN (cargo build --release)..."
    # Aseguramos el PATH de cargo para que el compilador enlazador funcione.
    CARGO_BIN_DIR="$(dirname "$CARGO_BIN")"
    PATH="$CARGO_BIN_DIR:$PATH" "$CARGO_BIN" build --release
fi

if [ ! -x "target/release/$BIN_NAME" ]; then
    echo "ERROR: no se generó target/release/$BIN_NAME" >&2
    exit 1
fi

# 2. Instalar el binario.
echo ">>> Instalando $BIN_NAME a $BIN_DIR/$BIN_NAME..."
install -m 0755 "target/release/$BIN_NAME" "$BIN_DIR/$BIN_NAME"

# 3. Directorio y config de ejemplo.
echo ">>> Preparando $CONF_DIR..."
mkdir -p "$CONF_DIR"
if [ ! -f "$CONF_DIR/ncam.conf" ]; then
    install -m 0644 "$(dirname "$0")/examples/ncam.conf" "$CONF_DIR/ncam.conf"
    echo "    Config de ejemplo instalada en $CONF_DIR/ncam.conf"
    echo "    ¡Edita user/password del [webif] si es necesario!"
else
    echo "    $CONF_DIR/ncam.conf ya existe (no se sobreescribe)."
fi

# 4. Directorio de trabajo y directorio del logfile (la config usa /tmp/ncam-rs/ncam.log).
mkdir -p /var/lib/ncam /tmp/ncam-rs
chmod 1777 /tmp/ncam-rs 2>/dev/null || true

# 5. Instalar el unit systemd.
echo ">>> Instalando servicio systemd: $SERVICE"
install -m 0644 "$SERVICE_SRC" "$SERVICE"

# 6. Recargar systemd y activar.
echo ">>> Recargando systemd..."
systemctl daemon-reload

echo ">>> Habilitando y arrancando ncam-rs..."
systemctl enable ncam-rs.service
systemctl restart ncam-rs.service

# 7. Estado.
echo
echo ">>> Estado del servicio:"
systemctl --no-pager --full status ncam-rs.service || true

echo
echo ">>> Listo. Panel WebIf: http://<tu-ip>:8181"
echo "    (usuario admin / contraseña ncam, por defecto)"
echo "    Ver logs:  journalctl -u ncam-rs -f"
