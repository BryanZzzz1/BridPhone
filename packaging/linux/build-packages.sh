#!/bin/sh
# Crea dist/*.tar.gz, dist/*.deb y, si existe makepkg, el paquete de Arch/CachyOS.
# Uso: packaging/linux/build-packages.sh <binario compilado>
set -e
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
BIN=$(readlink -f "$1")
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT/pc/Cargo.toml" | head -1)
P="$ROOT/packaging/linux"
DIST="$ROOT/dist"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p "$DIST"

# tar.gz para cualquier distribución
T="$WORK/phonebridge-$VERSION"
mkdir -p "$T"
cp "$BIN" "$T/phonebridge"
cp "$P/install.sh" "$P/phonebridge.desktop" "$P/setup-camera.sh" "$T/"
chmod 755 "$T/phonebridge" "$T/install.sh" "$T/setup-camera.sh"
tar -C "$WORK" --owner=0 --group=0 -czf "$DIST/phonebridge-$VERSION-linux-x86_64.tar.gz" "phonebridge-$VERSION"

# .deb (se monta con ar y tar, sin depender de dpkg)
D="$WORK/deb"
install -Dm755 "$BIN" "$D/usr/bin/phonebridge"
install -Dm644 "$P/phonebridge.desktop" "$D/usr/share/applications/phonebridge.desktop"
install -Dm755 "$P/setup-camera.sh" "$D/usr/share/phonebridge/setup-camera.sh"
mkdir -p "$WORK/control"
cat > "$WORK/control/control" <<END
Package: phonebridge
Version: $VERSION
Section: sound
Priority: optional
Architecture: amd64
Depends: libc6 (>= 2.35), pulseaudio-utils, ffmpeg, iproute2
Recommends: v4l2loopback-dkms, adb
Maintainer: PhoneBridge <noreply@example.invalid>
Description: El teléfono Android como extensión de hardware del PC
 Audio, micrófono, cámara, touchpad y sensores por red local o USB.
END
echo 2.0 > "$WORK/debian-binary"
tar -C "$WORK/control" --owner=0 --group=0 -czf "$WORK/control.tar.gz" ./control
tar -C "$D" --owner=0 --group=0 -czf "$WORK/data.tar.gz" ./usr
rm -f "$DIST/phonebridge_${VERSION}_amd64.deb"
(cd "$WORK" && ar rc "$DIST/phonebridge_${VERSION}_amd64.deb" debian-binary control.tar.gz data.tar.gz)

# Arch / CachyOS
if command -v makepkg >/dev/null; then
    A="$WORK/arch"
    mkdir -p "$A"
    cp "$BIN" "$A/phonebridge"
    cp "$P/phonebridge.desktop" "$P/setup-camera.sh" "$A/"
    cat > "$A/PKGBUILD" <<END
pkgname=phonebridge
pkgver=$VERSION
pkgrel=1
pkgdesc="El teléfono Android como extensión de hardware del PC"
arch=('x86_64')
url="https://github.com/BryanZzzz1/BridPhone"
license=('custom')
depends=('libpulse' 'ffmpeg' 'iproute2')
optdepends=('v4l2loopback-dkms: webcam virtual (CachyOS ya trae el módulo)' 'android-tools: conexión USB')
options=('!strip' '!debug')
source=('phonebridge' 'phonebridge.desktop' 'setup-camera.sh')
sha256sums=('SKIP' 'SKIP' 'SKIP')
package() {
    install -Dm755 "\$srcdir/phonebridge" "\$pkgdir/usr/bin/phonebridge"
    install -Dm644 "\$srcdir/phonebridge.desktop" "\$pkgdir/usr/share/applications/phonebridge.desktop"
    install -Dm755 "\$srcdir/setup-camera.sh" "\$pkgdir/usr/share/phonebridge/setup-camera.sh"
}
END
    (cd "$A" && PKGDEST="$DIST" BUILDDIR="$WORK/build" makepkg --nodeps --force >/dev/null)
fi
ls -l "$DIST"
