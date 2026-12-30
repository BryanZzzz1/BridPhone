//! Linux: PipeWire/PulseAudio, uinput, v4l2loopback, bandeja y socket Unix.

#[path = "input.rs"]
mod input;
#[path = "media.rs"]
mod media;

pub use input::Input;
pub use media::{camera, camera_device};

use crate::daemon::port;
use ksni::blocking::TrayMethods;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::SyncSender;
use std::thread;
use std::time::Duration;

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config"))
}

pub fn private(path: &Path) -> io::Result<()> {
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

pub fn command(program: &Path) -> Command {
    Command::new(program)
}

fn control_path() -> PathBuf {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    dir.join(format!("phonebridge-{}.sock", port()))
}

/// Envía una orden al servicio; None si no está en marcha.
pub fn request(command: &str) -> Option<String> {
    let mut s = UnixStream::connect(control_path()).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.write_all(format!("{command}\n").as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

pub fn start_daemon() {
    let Ok(exe) = std::env::current_exe() else { return };
    let child = Command::new(exe)
        .arg("daemon")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0) // no muere con Ctrl+C en la terminal que abrió la ventana
        .spawn();
    if let Ok(mut c) = child {
        thread::spawn(move || c.wait());
    }
}

/// Las pruebas usan otra salida y no deben tocar el micrófono real.
fn mic_names() -> (String, String) {
    match std::env::var("PHONEBRIDGE_SINK") {
        Ok(s) => (format!("{s}_mic"), format!("{s}_source")),
        Err(_) => (media::MIC_SINK.into(), media::MIC_SOURCE.into()),
    }
}

pub fn microphone() -> SyncSender<Vec<u8>> {
    let (sink, source) = mic_names();
    media::ensure_mic(&sink, &source);
    media::microphone(sink)
}

/// Entrega bloques de 5 ms (48 kHz estéreo) de lo que suena en la salida virtual.
pub fn capture<const N: usize>(name: &str, mut send: impl FnMut(&[u8; N])) {
    loop {
        media::ensure_sink(name, "PhoneBridge");
        let capture = Command::new("parec")
            .arg(format!("--device={name}.monitor"))
            .args(["--format=s16le", "--rate=48000", "--channels=2", "--latency-msec=5", "--process-time-msec=5", "--raw"])
            .stdout(Stdio::piped())
            .spawn();
        if let Ok(mut child) = capture {
            let mut audio = child.stdout.take().expect("stdout de parec");
            let mut pcm = [0u8; N];
            while audio.read_exact(&mut pcm).is_ok() {
                send(&pcm);
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        thread::sleep(Duration::from_secs(1));
    }
}

/// En Linux la salida propia ya existe (PhoneBridge), así que no hay nada que elegir.
pub fn outputs() -> Vec<String> {
    Vec::new()
}

pub fn chosen_output() -> String {
    String::new()
}

pub fn choose_output(_name: &str) -> io::Result<()> {
    Ok(())
}

pub fn capturing() -> String {
    String::new()
}

/// Va por uinput, igual que el teclado y el ratón.
pub fn gamepad_available() -> bool {
    true
}

pub fn host_name() -> String {
    fs::read_to_string("/etc/hostname").map(|n| n.trim().to_string()).unwrap_or_else(|_| "PC".into())
}

/// Carpeta donde se guardan los archivos que llegan del teléfono.
pub fn downloads() -> PathBuf {
    let xdg = Command::new("xdg-user-dir")
        .arg("DOWNLOAD")
        .output()
        .ok()
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .filter(|p| p.is_absolute());
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    // Sin carpeta de descargas configurada, xdg-user-dir devuelve la carpeta personal.
    xdg.filter(|p| *p != home).unwrap_or_else(|| home.join("Downloads")).join("PhoneBridge")
}

pub fn notify(title: &str, body: &str) {
    let _ = Command::new("notify-send").args(["-a", "PhoneBridge", "-i", "phone", "--", title, body]).status();
}

/// Diálogo del escritorio para elegir archivos (KDE o GTK).
pub fn pick_files() -> Vec<String> {
    let dialogs: [(&str, &[&str]); 2] = [
        ("kdialog", &["--multiple", "--separate-output", "--getopenfilename"]),
        ("zenity", &["--file-selection", "--multiple", "--separator=\n"]),
    ];
    let out = dialogs.iter().find_map(|(program, args)| Command::new(program).args(*args).output().ok());
    out.filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

/// Abre una carpeta o un archivo con el programa del sistema.
pub fn open(path: &Path) {
    if let Ok(mut child) = Command::new("xdg-open").arg(path).spawn() {
        thread::spawn(move || child.wait());
    }
}

/// En Wayland la ventana no recibe archivos arrastrados.
pub fn can_drop() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_none()
}

pub fn quit(sink: &str) -> ! {
    let _ = fs::remove_file(control_path());
    let (mic, source) = mic_names();
    media::unload(&[sink, &mic, &source]);
    std::process::exit(0)
}

struct Tray {
    sink: String,
}

fn open_window() {
    if let Ok(exe) = std::env::current_exe() {
        if let Ok(mut child) = Command::new(exe).spawn() {
            thread::spawn(move || child.wait());
        }
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "phonebridge".into()
    }
    fn title(&self) -> String {
        "PhoneBridge".into()
    }
    fn icon_name(&self) -> String {
        "audio-headphones".into()
    }
    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        open_window();
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "Abrir PhoneBridge".into(),
                activate: Box::new(|_, _| open_window()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Salir".into(),
                activate: Box::new(|t: &mut Self, _| quit(&t.sink)),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Atiende a la ventana por un socket Unix privado y muestra el icono de bandeja.
pub fn serve(sink: &str, handle: impl Fn(&str) -> String) -> io::Result<()> {
    let path = control_path();
    let _ = fs::remove_file(&path);
    let ipc = UnixListener::bind(&path)?;
    private(&path)?;
    let _tray = Tray { sink: sink.into() }.spawn().map_err(|e| eprintln!("Sin icono de bandeja: {e}")).ok();
    for stream in ipc.incoming().flatten() {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_ok() {
            let _ = (&stream).write_all(handle(line.trim()).as_bytes());
        }
    }
    Ok(())
}

pub fn find_adb() -> PathBuf {
    if let Some(p) = std::env::var_os("PHONEBRIDGE_ADB") {
        return p.into();
    }
    // Carpeta de herramientas junto al proyecto: <base>/PhoneBridge-tools
    let local = std::env::current_exe().ok().and_then(|exe| {
        exe.ancestors().map(|a| a.join("PhoneBridge-tools/sdk/platform-tools/adb")).find(|p| p.is_file())
    });
    local.unwrap_or_else(|| "adb".into())
}

/// Redes activas: (tipo, IP/prefijo). Omite puentes y redes virtuales.
pub fn networks() -> Vec<(&'static str, String)> {
    let Ok(out) = Command::new("ip").args(["-4", "-br", "addr", "show", "up"]).output() else {
        return Vec::new();
    };
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let (name, _, address) = (parts.next()?, parts.next()?, parts.next()?);
            let device = PathBuf::from("/sys/class/net").join(name);
            device.join("device").exists().then(|| {
                let kind = if device.join("wireless").exists() { "Wi-Fi" } else { "Cable (LAN)" };
                (kind, address.to_string())
            })
        })
        .collect()
}

fn pactl(args: &[&str]) -> Option<String> {
    let o = Command::new("pactl").args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn default_output() -> String {
    pactl(&["get-default-sink"]).unwrap_or_default()
}

/// Cambia la salida predeterminada a la virtual, o la devuelve a la anterior.
pub fn route(on: bool, sink: &str, previous: &mut Option<String>) -> Result<(), String> {
    let target = if on {
        *previous = Some(default_output());
        Some(sink.to_string())
    } else {
        previous.take().or_else(|| {
            pactl(&["list", "short", "sinks"])?
                .lines()
                .filter_map(|l| l.split('\t').nth(1))
                .find(|n| *n != sink && *n != media::MIC_SINK)
                .map(str::to_string)
        })
    };
    match target {
        Some(t) if pactl(&["set-default-sink", &t]).is_none() => Err("No se pudo cambiar la salida de audio".into()),
        _ => Ok(()),
    }
}

pub fn camera_script() -> Option<PathBuf> {
    // Instalado desde un paquete o ejecutado desde el código fuente (pc/target/release).
    let packaged = PathBuf::from("/usr/share/phonebridge/setup-camera.sh");
    let exe = std::env::current_exe().ok()?;
    let beside = exe.parent()?.parent()?.join("share/phonebridge/setup-camera.sh");
    [beside, packaged, exe.ancestors().nth(3)?.join("setup-camera.sh")].into_iter().find(|p| p.is_file())
}

pub const ENTRIES: [(&str, &str); 2] =
    [("autostart", "Iniciar al encender el equipo"), ("menu", "Mostrar en el menú de aplicaciones")];

fn entry_file(entry: &str) -> PathBuf {
    if entry == "autostart" {
        config_dir().join("autostart/phonebridge.desktop")
    } else {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        home.join(".local/share/applications/phonebridge.desktop")
    }
}

pub fn entry_enabled(entry: &str) -> bool {
    entry_file(entry).exists()
}

pub fn set_entry(entry: &str, enabled: bool) -> io::Result<()> {
    let path = entry_file(entry);
    if !enabled {
        return fs::remove_file(path);
    }
    let exe = std::env::current_exe()?;
    let args = if entry == "autostart" { " daemon" } else { "" };
    fs::create_dir_all(path.parent().expect("ruta con carpeta"))?;
    fs::write(
        path,
        format!(
            "[Desktop Entry]\nType=Application\nName=PhoneBridge\nIcon=audio-headphones\nExec=\"{}\"{args}\nCategories=AudioVideo;\n",
            exe.display()
        ),
    )
}
