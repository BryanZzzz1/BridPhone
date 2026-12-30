<div align="center">

# 📱 ⇄ 🖥️ PhoneBridge

**Tu teléfono Android como extensión de hardware del PC**

Escucha el audio de un PC sin Bluetooth en tus audífonos Bluetooth, y usa además
el micrófono, la cámara, la pantalla táctil y los sensores del móvil.

[![build](https://github.com/BryanZzzz1/BridPhone/actions/workflows/build.yml/badge.svg)](https://github.com/BryanZzzz1/BridPhone/actions/workflows/build.yml)
![Linux](https://img.shields.io/badge/Linux-x86__64-FCC624?logo=linux&logoColor=black)
![Windows](https://img.shields.io/badge/Windows-10%2F11-0078D4)
![Android](https://img.shields.io/badge/Android-10%2B-3DDC84?logo=android&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-PC-000000?logo=rust)
![Kotlin](https://img.shields.io/badge/Kotlin-app-7F52FF?logo=kotlin&logoColor=white)

[Instalación](#-instalación) · [Primer uso](#-primer-uso) · [Funciones](#-funciones) · [Seguridad](#-seguridad) · [Compilar](#️-compilar)

<img src="docs/escritorio.png" alt="Panel de PhoneBridge en el escritorio" width="760">

</div>

---

## 🔗 Cómo funciona

```mermaid
flowchart LR
    subgraph PC["🖥️ PC (sin Bluetooth)"]
        A[Audio del sistema]
        V[Micrófono y webcam virtuales]
        I[Teclado y ratón]
    end
    subgraph TEL["📱 Teléfono Android"]
        P[PhoneBridge]
    end
    H[🎧 Audífonos]

    A -- "Wi-Fi / LAN / USB · cifrado" --> P
    P -- Bluetooth --> H
    P -- "micrófono y cámara" --> V
    P -- "touchpad y teclado" --> I
```

El PC puede estar conectado por **cable** y el teléfono por **Wi-Fi**: basta con que estén en el mismo router.

## ✨ Funciones

| | Función | Linux | Windows |
|:-:|---|:-:|:-:|
| 🎧 | Audio del PC al teléfono | ✅ | ✅ |
| 🎤 | Micrófono del teléfono | ✅ | ⚠️ con VB-CABLE |
| 📷 | Cámara como webcam (frontal o trasera) | ✅ | ✅ con el instalador |
| 🖱️ | Touchpad, teclado y puntero aéreo | ✅ | ✅ |
| 🧭 | Sensores | ✅ | ✅ |
| 🎮 | Mando Bluetooth del móvil como mando del PC | ✅ | ⚠️ con ViGEmBus |
| 🔳 | Vinculación por QR o código | ✅ | ✅ |
| 🔌 | Conexión por USB | ✅ | ✅ |
| 🔎 | Búsqueda automática del PC en la red | ✅ | ✅ |
| 🗜️ | Audio comprimido con Opus (opcional) | ✅ | ✅ |
| 📁 | Enviar y recibir archivos, con progreso, cola e historial | ✅ | ✅ |
| 📳 | Vibración del mando según el juego | ✅ | ✅ |
| 🔔 | Notificaciones del teléfono en el PC y vibración | ✅ | ✅ |

> En Windows la webcam virtual usa [softcam](https://github.com/tshino/softcam) (MIT).

## 📦 Instalación

Los instaladores están en [**Releases**](https://github.com/BryanZzzz1/BridPhone/releases).
Si aún no hay ninguno, descárgalos desde la última ejecución en
[**Actions**](https://github.com/BryanZzzz1/BridPhone/actions) (apartado *Artifacts*, requiere sesión en GitHub).

<details open>
<summary><b>Debian 12+ / Ubuntu 22.04+</b></summary>

```bash
sudo apt install ./phonebridge_*_amd64.deb
```
</details>

<details>
<summary><b>CachyOS / Arch</b></summary>

Usa el `.tar.gz` (abajo), o crea el paquete nativo compilando en tu equipo (ver [Compilar](#️-compilar)):

```bash
sudo pacman -U dist/phonebridge-*-x86_64.pkg.tar.zst
```
</details>

<details>
<summary><b>Otras distribuciones</b> (x86_64, glibc 2.35 o superior)</summary>

```bash
tar xzf phonebridge-*-linux-x86_64.tar.gz
sudo ./phonebridge-*/install.sh
```
</details>

<details>
<summary><b>Windows 10 / 11</b></summary>

Ejecuta `PhoneBridge-<versión>-setup.exe`, o descomprime el `.zip` si prefieres la versión portable.

**Altavoz propio:** instala [VB-CABLE](https://vb-audio.com/Cable/) y elige `CABLE Input` como salida en Windows.
**Altavoz propio experimental:** GitHub Actions (flujo `driver`) genera un controlador "PhoneBridge" con firma de prueba;
lee su [LEEME](packaging/windows/driver/LEEME.txt) antes: obliga a desactivar Secure Boot.
**Mandos:** instala [ViGEmBus](https://github.com/nefarius/ViGEmBus/releases/latest).
</details>

<details>
<summary><b>Android 10+</b></summary>

Instala `PhoneBridge.apk` y permite la instalación desde esa fuente. Desde la 0.6.0 la app avisa de las
versiones nuevas y las instala ella misma.
</details>

## 🚀 Primer uso

1. Abre **PhoneBridge** en el PC. El servicio arranca solo y sigue en segundo plano al cerrar la ventana.
2. En el móvil entra en **Conexión → Escanear QR** y apunta a la página **Dispositivos** del PC.
3. Conecta tus audífonos Bluetooth al móvil.
4. En Linux, activa **Audio → Enviar el sonido del PC al teléfono**.

<details>
<summary><b>Ajustes de Linux que se hacen una sola vez</b></summary>

**Webcam virtual** (en Debian/Ubuntu instala antes `v4l2loopback-dkms`):

```bash
sudo /usr/share/phonebridge/setup-camera.sh
```

Con `install.sh` la ruta es `/usr/local/share/phonebridge/`.

**Firewall** con ufw (ajusta tu subred):

```bash
sudo ufw allow from 192.168.1.0/24 to any port 8765 proto tcp
sudo ufw allow from 192.168.1.0/24 to any port 8765 proto udp
```

**Teclado y ratón:** hace falta acceso de escritura a `/dev/uinput`. El texto se escribe según la distribución `es`.
</details>

<details>
<summary><b>Conexión por USB</b></summary>

Activa la depuración USB en el teléfono, conecta el cable y elige **USB** en la app. El PC necesita `adb`.
</details>

## 🔒 Seguridad

- TLS con certificado propio, fijado por su huella.
- Audio y micrófono por Wi-Fi cifrados con AES-256-GCM.
- El control de teclado y ratón está **desactivado** hasta que lo permitas.
- Micrófono y cámara nunca se reactivan solos tras una reconexión.

> ⚠️ Es un protocolo propio **sin auditoría externa**. Úsalo en redes de confianza y no expongas el puerto a Internet.

## 🛠️ Compilar

📘 **[Guía de construcción y desarrollo](DESARROLLO.md)**: entorno, protocolo y cómo añadir funciones.

```bash
cargo build --release --manifest-path pc/Cargo.toml   # PC
gradle -p android assembleDebug                       # Android: JDK 17, SDK 35, Gradle 8.11.1
sh packaging/linux/build-packages.sh pc/target/release/phonebridge
```

Un binario compilado en una distribución reciente puede no arrancar en una más antigua.
GitHub Actions compila contra glibc 2.35 y publica una versión al subir una etiqueta:

```bash
git tag vX.Y.Z && git push origin vX.Y.Z
```

| Carpeta | Contenido |
|---|---|
| `pc/` | Servicio y ventana en Rust; `pc/src/platform/` separa Linux y Windows |
| `android/` | Aplicación en Kotlin |
| `packaging/` | Instaladores |

## 🗺️ Pendiente

- [ ] Firma de Microsoft para el altavoz virtual propio (hoy es de prueba)
- [ ] Escritorio del móvil en el PC por Wi-Fi (o USB) con [scrcpy](https://github.com/Genymobile/scrcpy): botón en la ventana, emparejamiento de la depuración inalámbrica y pantalla virtual
