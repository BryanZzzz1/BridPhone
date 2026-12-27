# PhoneBridge

Usa tu teléfono Android como extensión de hardware del PC, por tu red local o por USB.
El caso principal: **escuchar el audio de un PC sin Bluetooth en tus audífonos Bluetooth**, a través del móvil.

## Funciones

| Función | Linux | Windows (experimental) |
|---|---|---|
| Audio del PC al teléfono | ✔ | ✔ |
| Micrófono del teléfono | ✔ | con VB-CABLE |
| Cámara como webcam | ✔ (v4l2loopback) | — |
| Touchpad y teclado | ✔ (teclado `es`) | ✔ |
| Sensores | ✔ | ✔ |
| Vinculación por QR o código | ✔ | ✔ |

## Instalación

Descarga los archivos desde la sección *Releases*.

**CachyOS / Arch**

    sudo pacman -U phonebridge-*-x86_64.pkg.tar.zst

**Debian 12+ / Ubuntu 22.04+**

    sudo apt install ./phonebridge_*_amd64.deb

**Otras distribuciones** (glibc 2.35 o superior, x86_64)

    tar xzf phonebridge-*-linux-x86_64.tar.gz
    sudo ./phonebridge-*/install.sh

**Windows 10/11:** descomprime `phonebridge-windows-x86_64.zip` y ejecuta `phonebridge.exe`. Lee `LEEME.txt`.

**Android 10+:** instala `PhoneBridge.apk`.

## Primer uso

1. Abre PhoneBridge en el PC. El servicio arranca solo y sigue en segundo plano al cerrar la ventana.
2. En el móvil: **Conexión → Escanear QR**, y apunta a la página **Dispositivos** del PC.
3. Conecta tus audífonos al móvil.
4. Linux: en la página **Audio** activa "Enviar el sonido del PC al teléfono".

El teléfono y el PC deben estar en el mismo router (el PC puede usar cable y el móvil Wi-Fi).

### Linux: ajustes que se hacen una sola vez

- Webcam virtual: `sudo /usr/share/phonebridge/setup-camera.sh`
  (en Debian/Ubuntu instala antes `v4l2loopback-dkms`; con `install.sh` la ruta es `/usr/local/share/phonebridge/`).
- Firewall, si usas ufw (ajusta tu subred):

      sudo ufw allow from 192.168.1.0/24 to any port 8765 proto tcp
      sudo ufw allow from 192.168.1.0/24 to any port 8765 proto udp

- Teclado y ratón: hace falta acceso de escritura a `/dev/uinput`.

El control de teclado y ratón está **desactivado** hasta que lo permitas en la página Touchpad.

### USB

Activa la depuración USB, conecta el cable y elige "USB" en la app. El PC necesita `adb`.

## Seguridad

TLS con certificado propio fijado por huella; audio y micrófono por Wi-Fi con AES-256-GCM.
Es un protocolo propio **sin auditoría externa**: úsalo en redes de confianza y no expongas el puerto a Internet.

## Compilar

    cargo build --release --manifest-path pc/Cargo.toml   # PC
    gradle -p android assembleDebug                       # Android (JDK 17, SDK 35, Gradle 8.11.1)
    sh packaging/linux/build-packages.sh pc/target/release/phonebridge

Un binario compilado en una distribución reciente puede no arrancar en otra más antigua; los
paquetes publicados se compilan contra glibc 2.35.

GitHub Actions genera todos los instaladores al subir una etiqueta:

    git tag v0.5.0 && git push origin v0.5.0

## Estructura

    pc/         servicio y ventana (Rust); pc/src/platform/ separa Linux y Windows
    android/    aplicación (Kotlin)
    packaging/  instaladores

## Pendiente

Descubrimiento automático, compresión Opus, compartir archivos, notificaciones, vibración
y webcam virtual en Windows.
