# Guía de construcción y desarrollo

Cómo compilar PhoneBridge (sobre todo en Windows), cómo está hecho y dónde tocar para añadir funciones.
Al día con la versión 0.9.0.

> Lo añadido desde la versión 0.6.0 aún no se ha probado en un Windows real.

## 1. Preparar el equipo

| Herramienta | Para qué |
|---|---|
| [Git](https://git-scm.com/download/win) | Clonar el repositorio |
| [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) con "Desarrollo para el escritorio con C++" | Enlazador y compilador de C que usa Rust |
| [rustup](https://rustup.rs) (toolchain `stable-msvc`) | Programa del PC |
| [Android Studio](https://developer.android.com/studio) | Solo si vas a modificar la app del móvil |
| [VB-CABLE](https://vb-audio.com/Cable/) | Opcional: micrófono del teléfono |

En PowerShell:

```powershell
git clone https://github.com/BryanZzzz1/BridPhone.git
cd BridPhone
```

## 2. Compilar y ejecutar

### Programa del PC

```powershell
cargo build --release --manifest-path pc/Cargo.toml
.\pc\target\release\phonebridge.exe
```

El mismo ejecutable tiene dos modos: sin argumentos abre la **ventana** (y arranca el servicio si no está);
con `daemon` es el **servicio**.

Para depurar, ejecuta el servicio en una consola con una compilación de desarrollo; así ves los errores:

```powershell
cargo run --manifest-path pc/Cargo.toml -- daemon
```

y en otra consola la ventana:

```powershell
cargo run --manifest-path pc/Cargo.toml
```

En la versión `--release` no hay consola y el servicio arrancado por la ventana no muestra mensajes.
Antes de recompilar, detén el servicio (página **Dispositivos → Detener el servicio**), o Windows no
dejará sobrescribir el `.exe`.

Al primer arranque, permite el acceso en el Firewall de Windows para **redes privadas**.

### App Android

Abre la carpeta `android` en Android Studio y pulsa *Run*. Necesita JDK 17 y SDK 35.
Sin Android Studio, con Gradle 8.11.1: `gradle -p android assembleDebug`.

Cada equipo firma con su propia clave de depuración: para instalar un APK compilado en otro equipo,
desinstala antes el anterior y vuelve a vincular.

### Instalador

Con [Inno Setup 6](https://jrsoftware.org/isinfo.php), después de compilar:

```powershell
& "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" /DVersion=0.9.0 packaging\windows\phonebridge.iss
```

Se genera en `dist\`. GitHub Actions también lo crea.

Compilar opusic-sys (audio Opus) necesita además **CMake** (incluido en las Build Tools).

### En Linux

```bash
cargo build --release --manifest-path pc/Cargo.toml
cargo test --release --manifest-path pc/Cargo.toml
sh packaging/linux/build-packages.sh pc/target/release/phonebridge   # deja los paquetes en dist/
```

`cargo test` no genera el ejecutable: compila también con `cargo build`. Desde Linux se puede comprobar que
la versión de Windows compila con `--target x86_64-pc-windows-gnu` (hace falta ese *target* y MinGW).

## 3. Estructura

```
pc/src/
  main.rs              elige ventana o servicio, y el archivo de plataforma
  daemon.rs            protocolo, vinculación, permisos, TLS y UDP (común)
  gui.rs               ventana egui (común)
  extras.rs            envío y recepción de archivos, y audio Opus (con pruebas)
  platform/windows.rs  audio, teclado y ratón, redes, arranque y control local
  platform/linux.rs    lo mismo para Linux (con media.rs e input.rs)
  platform/vcam.rs     webcam virtual de Windows

android/app/src/main/java/dev/phonebridge/
  MainActivity.kt      panel y páginas
  BridgeService.kt     conexión y módulos en segundo plano
  Modules.kt           micrófono, cámara y sensores
  Net.kt               TLS y tipos de mensaje
  Network.kt           comprobación de red
  ScanActivity.kt      lector de QR
  Discovery.kt         búsqueda del PC en la red
  Files.kt             envío, recepción e historial de archivos
  Gamepad.kt           mando Bluetooth y vibración
  Notifications.kt     reenvío de notificaciones
  Updater.kt           actualización de la propia app
  Ui.kt                estilo y touchpad
```

**Regla:** lo que dependa del sistema operativo va en `platform/`. `windows.rs` y `linux.rs` exponen las
mismas funciones; si añades una en un archivo, añádela también en el otro (aunque no haga nada) o la
compilación del otro sistema fallará.

## 4. Protocolo

El PC escucha en el puerto **8765**, TCP (TLS) y UDP.

### Trama TLS

`longitud u32 BE` · `tipo u8` · `datos` (la longitud incluye el byte de tipo)

| Tipo | Nombre | Sentido | Contenido |
|:-:|---|---|---|
| 1 | CONTROL | ambos | texto de vinculación y `PING` |
| 2 | AUDIO | PC → móvil | contador u64 + 960 bytes (48 kHz, estéreo, 16 bits, 5 ms) |
| 3 | MIC | móvil → PC | 48 kHz, mono, 16 bits, 10 ms |
| 4 | CAMERA | móvil → PC | una imagen JPEG |
| 5 | INPUT | móvil → PC | `M dx dy` · `B l\|r\|m 0\|1` · `S pasos` · `K nombre` · `T texto` · `G botones lx ly rx ry lt rt` |
| 6 | SENSOR | móvil → PC | `Nombre: valores\|Nombre: valores` |
| 9 | PING | móvil → PC | solo UDP, para que el PC conozca la dirección del móvil |
| 7 | AUDIO_OPUS | PC → móvil | contador u64 + un paquete Opus de 5 ms (si el móvil envía `CODEC opus`) |
| 8 | FILE | ambos | `0` tamaño u64 + nombre · `1` datos · `2` fin · `3` cancelado |
| 10 | NOTIFY | móvil → PC | `título\ncuerpo` |
| 11 | VIBRATE | PC → móvil | vacío: buscar el móvil · 4 bytes: fuerte, débil, duración u16 en ms (vibración del juego) |

**Archivos:** van en trozos de 32 KiB, con un máximo de 4 GB por archivo y uno cada vez en cada sentido;
los demás esperan en cola. Quien envía manda `3` al cancelar y el receptor borra lo que quedó a medias.
El PC guarda en `Descargas/PhoneBridge`, sin sobrescribir; el móvil, en la misma carpeta de su almacenamiento.

**Búsqueda:** el móvil difunde `PB?1` por UDP al puerto 8765 y cada PC responde `PB!|huella|nombre`.

### Vinculación

1. El móvil comprueba la huella SHA-256 del certificado del PC **antes** de enviar nada.
2. Envía `PAIR <código> <id> <nombre>` la primera vez, o `HELLO <credencial> <id>` después.
3. El PC responde `OK <credencial> <clave de sesión>`, `NO` o `BUSY`.

El QR contiene `PB|<ip,ip,...>|<código>|<sha256 del certificado>`.

### UDP (audio y micrófono por Wi-Fi)

`tipo u8` · `contador u64 BE` · `datos cifrados + etiqueta`. AES-256-GCM con la clave de la sesión;
el tipo es el dato autenticado y el nonce es `dirección (0 = PC, 1 = móvil)`, 3 ceros y el contador.
Por USB (adb) todo viaja por TLS.

### Otros puertos locales

| Puerto | Uso |
|---|---|
| 8766 UDP | los sensores se reenvían a `127.0.0.1` para otros programas |
| 8767 TCP | la ventana habla con el servicio (solo Windows, protegido con una clave) |

### Órdenes entre la ventana y el servicio

Una línea de texto por conexión: `status`, `send <ruta>`, `cancel` (cancela los envíos), `clear` (vacía el
historial terminado), `allow <módulo> 0|1`, `output <nombre>`, `forget <id>`, `vibrate` y `quit`.

`status` responde líneas separadas por tabuladores. Cada transferencia es una línea
`file  entrante(0|1)  estado  bytes  total  nombre  detalle`, con estado `0` en espera, `1` en curso,
`2` completada y `3` fallida; el detalle es la ruta guardada o el motivo del fallo.

## 5. Datos y variables

Los datos se guardan en `%APPDATA%\phonebridge\`: `cert.pem` y `key.pem` (identidad del PC),
`devices2` (teléfonos vinculados) y `allowed` (permisos). **No subas estos archivos al repositorio.**

| Variable | Efecto |
|---|---|
| `PHONEBRIDGE_PORT` | cambia el puerto (la app Android usa siempre 8765) |
| `XDG_CONFIG_HOME` | usa otra carpeta de datos, útil para pruebas |
| `PHONEBRIDGE_ADB` | ruta a `adb.exe` |
| `PHONEBRIDGE_SINK` | (Linux) nombre de la salida de audio virtual; las pruebas usan otro para no tocar la real |

## 6. Qué falta en Windows

Ordenado de más fácil a más difícil.

| Tarea | Dónde | Pista |
|---|---|---|
| Icono en la bandeja | `windows.rs`, `serve()` | crate `tray-icon`; necesita un bucle de mensajes en su hilo |
| Entrada en el menú Inicio | `windows.rs`, `ENTRIES` y `set_entry` | acceso directo en `%APPDATA%\Microsoft\Windows\Start Menu\Programs` |
| Crear el altavoz virtual sin programas de terceros | controlador nuevo | requiere firma de Microsoft |
| Micrófono sin VB-CABLE o con otros cables | `windows.rs`, `open_cable` | hoy busca "CABLE Input" y solo admite muestras `f32` |

### Problemas conocidos o probables

- El micrófono no usa el cable que se está capturando (habría eco): para altavoz y micrófono a la vez hacen
  falta dos cables virtuales.
- El ejecutable no está firmado, así que SmartScreen puede avisar.

## 7. Añadir una función nueva

1. **Protocolo:** el siguiente tipo libre es `12`; decláralo en `daemon.rs` y en `Net.kt`.
2. **Servicio:** si necesita permiso, añade el módulo a `MODULES` (y ajusta el tamaño del array) y trata
   el tipo en `Server::media`. Los mensajes ya autenticados pueden medir hasta 2 MB.
3. **Plataforma:** si toca el sistema, función en `windows.rs` **y** en `linux.rs`.
4. **Ventana:** nueva variante en `Page`, entrada en `PAGES` (ajusta su tamaño), icono en `icon()` y la
   página. El panel muestra `PAGES[1..9]`: amplía ese rango.
5. **Android:** variante en `Page` (`MainActivity.kt`), icono en `res/drawable`, su página, y el envío
   desde `BridgeService` a través de la cola `outgoing`.

Si el PC tiene que **enviar** datos al móvil, trata el tipo en el bucle de recepción de
`BridgeService.converse` (hoy atiende audio, archivos y vibración). El móvil rechaza mensajes de más de
100 000 bytes (`Net.kt`).

Trata todo lo que llega del móvil como no fiable: valida tamaños, y en archivos nunca uses el nombre
recibido como ruta.

## 8. Publicar cambios

Para que la app se actualice sola, los APK publicados deben firmarse siempre con la misma clave: GitHub Actions
la lee de los secretos `PHONEBRIDGE_KEYSTORE_B64` y `PHONEBRIDGE_KEYSTORE_PASSWORD` (alias `phonebridge`).
Guarda una copia de la clave y no la subas al repositorio.

```powershell
git checkout -b mi-funcion
git add .
git commit -m "Describe el cambio"
git push -u origin mi-funcion
```

Abre un *pull request*: GitHub compila Linux, Windows y Android. Para publicar una versión, sube la
versión en `pc/Cargo.toml` y en `android/app/build.gradle.kts` (`versionName` y `versionCode`), ejecuta `cargo build` para actualizar
`Cargo.lock` y, ya en `main`:

```powershell
git tag vX.Y.Z
git push origin vX.Y.Z
```
