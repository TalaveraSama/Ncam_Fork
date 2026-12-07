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

# 1. Compilar si no hay binario release.
if ! command -v cargo >/dev/null 2>&1; then
    echo "ERROR: cargo no encontrado. Instala Rust primero (rustup)." >&2
    exit 1
fi

cd "$(dirname "$0")"
if [ ! -x "target/release/$BIN_NAME" ]; then
    echo ">>> Compilando (cargo build --release)..."
    cargo build --release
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

# 4. Directorio de trabajo.
mkdir -p /var/lib/ncam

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
