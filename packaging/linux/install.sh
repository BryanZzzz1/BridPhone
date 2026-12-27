#!/bin/sh
# Instalador genérico. Uso: sudo ./install.sh      |  sudo ./install.sh --uninstall
set -e
PREFIX=${PREFIX:-/usr/local}
HERE=$(dirname "$(readlink -f "$0")")
if [ "$1" = "--uninstall" ]; then
    rm -rf "$PREFIX/share/phonebridge"
    rm -f "$PREFIX/bin/phonebridge" "$PREFIX/share/applications/phonebridge.desktop"
    echo "PhoneBridge desinstalado."
    exit 0
fi
install -Dm755 "$HERE/phonebridge" "$PREFIX/bin/phonebridge"
install -Dm644 "$HERE/phonebridge.desktop" "$PREFIX/share/applications/phonebridge.desktop"
install -Dm755 "$HERE/setup-camera.sh" "$PREFIX/share/phonebridge/setup-camera.sh"
echo "Instalado. Requiere: pactl y parec (pulseaudio-utils / libpulse), ffmpeg e iproute2."
for tool in pactl parec ffmpeg ip; do
    command -v "$tool" >/dev/null || echo "  Falta: $tool"
done
