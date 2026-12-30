//! Windows: WASAPI (captura de la salida), SendInput y control local por TCP con clave.
//! La webcam usa el componente softcam.dll; el micrófono, VB-CABLE si está instalado.

use crate::daemon::{port, Pad, Rumble};

#[path = "vcam.rs"]
mod vcam;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;

const NO_WINDOW: u32 = 0x0800_0000;
const DETACHED: u32 = 0x0000_0008;

pub fn config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .unwrap_or_default()
}

/// La carpeta de AppData ya es privada del usuario.
pub fn private(_path: &Path) -> io::Result<()> {
    Ok(())
}

pub fn command(program: &Path) -> Command {
    let mut c = Command::new(program);
    c.creation_flags(NO_WINDOW);
    c
}

fn key_file() -> PathBuf {
    config_dir().join("phonebridge").join(format!("control-{}", port()))
}

fn control_address() -> (Ipv4Addr, u16) {
    (Ipv4Addr::LOCALHOST, port() + 2)
}

/// Envía una orden al servicio; None si no está en marcha.
pub fn request(command: &str) -> Option<String> {
    let key = fs::read_to_string(key_file()).ok()?;
    let mut s = TcpStream::connect_timeout(&control_address().into(), Duration::from_millis(200)).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.write_all(format!("{key} {command}\n").as_bytes()).ok()?;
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
        .creation_flags(DETACHED)
        .spawn();
    if let Ok(mut c) = child {
        thread::spawn(move || c.wait());
    }
}

/// Atiende a la ventana en 127.0.0.1. La clave impide que otros usuarios o webs den órdenes.
pub fn serve(_sink: &str, handle: impl Fn(&str) -> String) -> io::Result<()> {
    let ipc = TcpListener::bind(control_address())?;
    let mut random = [0u8; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
        .map_err(|_| io::Error::other("sin generador aleatorio"))?;
    let key: String = random.iter().map(|b| format!("{b:02x}")).collect();
    fs::create_dir_all(key_file().parent().expect("ruta con carpeta"))?;
    fs::write(key_file(), &key)?;
    for stream in ipc.incoming().flatten() {
        let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
        let mut line = String::new();
        if BufReader::new((&stream).take(4096)).read_line(&mut line).is_ok() {
            if let Some((given, order)) = line.trim().split_once(' ') {
                if given == key {
                    let _ = (&stream).write_all(handle(order).as_bytes());
                }
            }
        }
    }
    Ok(())
}

pub fn quit(_sink: &str) -> ! {
    let _ = fs::remove_file(key_file());
    std::process::exit(0)
}

pub fn host_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}

/// Carpeta donde se guardan los archivos que llegan del teléfono.
pub fn downloads() -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Downloads").join("PhoneBridge")
}

/// Aviso de Windows. El texto va en variables de entorno para que nunca se interprete como código.
pub fn notify(title: &str, body: &str) {
    const SCRIPT: &str = "$m=[Windows.UI.Notifications.ToastNotificationManager,Windows.UI.Notifications,ContentType=WindowsRuntime];\
$x=$m::GetTemplateContent(1);$t=$x.GetElementsByTagName('text');\
$t.Item(0).AppendChild($x.CreateTextNode($env:PB_TITLE))>$null;\
$t.Item(1).AppendChild($x.CreateTextNode($env:PB_BODY))>$null;\
$n=[Windows.UI.Notifications.ToastNotification,Windows.UI.Notifications,ContentType=WindowsRuntime]::new($x);\
$m::CreateToastNotifier('{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\WindowsPowerShell\\v1.0\\powershell.exe').Show($n)";
    let _ = command(Path::new("powershell"))
        .args(["-NoProfile", "-NonInteractive", "-Command", SCRIPT])
        .env("PB_TITLE", title)
        .env("PB_BODY", body)
        .status();
}

pub fn pick_files() -> Vec<String> {
    const SCRIPT: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8;Add-Type -AssemblyName System.Windows.Forms;\
$d=New-Object System.Windows.Forms.OpenFileDialog;$d.Multiselect=$true;if($d.ShowDialog() -eq 'OK'){$d.FileNames}";
    command(Path::new("powershell"))
        .args(["-NoProfile", "-STA", "-Command", SCRIPT])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.is_empty()).map(String::from).collect())
        .unwrap_or_default()
}

pub fn open(path: &Path) {
    if let Ok(mut child) = Command::new("explorer").arg(path).spawn() {
        thread::spawn(move || child.wait());
    }
}

pub fn can_drop() -> bool {
    true
}

pub fn find_adb() -> PathBuf {
    if let Some(p) = std::env::var_os("PHONEBRIDGE_ADB") {
        return p.into();
    }
    let beside = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.join("adb.exe")));
    beside.filter(|p| p.is_file()).unwrap_or_else(|| "adb.exe".into())
}

// ---- audio ----

/// Convierte a estéreo de 16 bits a 48 kHz con interpolación lineal.
struct Resampler {
    step: f64,
    position: f64,
    previous: [f32; 2],
}

impl Resampler {
    fn push(&mut self, data: &[f32], channels: usize, out: &mut VecDeque<u8>) {
        for frame in data.chunks_exact(channels) {
            let current = [frame[0], frame[if channels > 1 { 1 } else { 0 }]];
            while self.position < 1.0 {
                for side in 0..2 {
                    let t = self.position as f32;
                    let v = self.previous[side] + (current[side] - self.previous[side]) * t;
                    out.extend(((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
                }
                self.position += self.step;
            }
            self.position -= 1.0;
            self.previous = current;
        }
    }
}

/// Salida que se está capturando; el micrófono no puede escribir en ella (habría eco).
static CAPTURING: Mutex<String> = Mutex::new(String::new());

fn choice_file() -> PathBuf {
    config_dir().join("phonebridge").join("audio_device")
}

/// Salidas de sonido disponibles en Windows.
pub fn outputs() -> Vec<String> {
    let Ok(devices) = cpal::default_host().output_devices() else { return Vec::new() };
    devices.filter_map(|d| d.name().ok()).collect()
}

/// Salida elegida por el usuario; vacío = la predeterminada de Windows.
pub fn chosen_output() -> String {
    fs::read_to_string(choice_file()).unwrap_or_default().trim().to_string()
}

pub fn choose_output(name: &str) -> io::Result<()> {
    fs::create_dir_all(choice_file().parent().expect("ruta con carpeta"))?;
    fs::write(choice_file(), name)
}

pub fn capturing() -> String {
    CAPTURING.lock().unwrap().clone()
}

/// La salida elegida si sigue conectada; si no, la predeterminada.
fn wanted_device() -> Option<cpal::Device> {
    let host = cpal::default_host();
    let chosen = chosen_output();
    if !chosen.is_empty() {
        if let Some(d) = host.output_devices().ok()?.find(|d| d.name().is_ok_and(|n| n == chosen)) {
            return Some(d);
        }
    }
    host.default_output_device()
}

fn open_loopback(device: cpal::Device, blocks: SyncSender<Vec<u8>>) -> Option<cpal::Stream> {
    // En WASAPI, abrir una entrada sobre un dispositivo de salida captura lo que suena.
    let supported = device.default_output_config().ok()?;
    let channels = supported.channels() as usize;
    let format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();
    let mut resampler =
        Resampler { step: config.sample_rate.0 as f64 / 48000.0, position: 0.0, previous: [0.0; 2] };
    let mut push = move |data: &[f32]| {
        let mut out = VecDeque::new();
        resampler.push(data, channels, &mut out);
        // Cola llena: es mejor descartar que acumular retraso.
        let _ = blocks.try_send(out.into());
    };
    let error = |e| eprintln!("Audio: {e}");
    let stream = match format {
        cpal::SampleFormat::F32 => {
            device.build_input_stream(&config, move |d: &[f32], _: &_| push(d), error, None)
        }
        cpal::SampleFormat::I16 => device.build_input_stream(
            &config,
            move |d: &[i16], _: &_| push(&d.iter().map(|&v| v as f32 / 32768.0).collect::<Vec<_>>()),
            error,
            None,
        ),
        _ => return None,
    }
    .ok()?;
    stream.play().ok()?;
    Some(stream)
}

/// Entrega cada bloque de 5 ms en cuanto WASAPI lo produce. En silencio no produce nada,
/// así que entonces se envían ceros al mismo ritmo.
pub fn capture<const N: usize>(_name: &str, mut send: impl FnMut(&[u8; N])) {
    let (tx, rx) = sync_channel::<Vec<u8>>(4);
    let mut stream: Option<cpal::Stream> = None;
    let mut pending = VecDeque::new();
    let mut checked: Option<Instant> = None;
    let mut heard = Instant::now();
    loop {
        if checked.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            checked = Some(Instant::now());
            // Sigue los cambios de salida hechos en Windows o en la ventana.
            let device = wanted_device();
            let name = device.as_ref().and_then(|d| d.name().ok()).unwrap_or_default();
            if stream.is_none() || *CAPTURING.lock().unwrap() != name {
                stream = device.and_then(|d| open_loopback(d, tx.clone()));
                *CAPTURING.lock().unwrap() = name;
            }
        }
        // Tras 30 ms sin datos se considera silencio.
        let silent = heard.elapsed() > Duration::from_millis(30);
        match rx.recv_timeout(Duration::from_millis(5)) {
            Ok(block) => {
                heard = Instant::now();
                pending.extend(block);
            }
            Err(_) if silent => pending.extend([0u8; N]),
            Err(_) => {}
        }
        while pending.len() >= N {
            let mut pcm = [0u8; N];
            for (slot, byte) in pcm.iter_mut().zip(pending.drain(..N)) {
                *slot = byte;
            }
            send(&pcm);
        }
    }
}

/// Reproduce el micrófono del teléfono en "CABLE Input"; las apps lo leen de "CABLE Output".
pub fn microphone() -> SyncSender<Vec<u8>> {
    let (tx, rx) = sync_channel::<Vec<u8>>(8);
    thread::spawn(move || {
        let queue = Arc::new(Mutex::new(VecDeque::<i16>::new()));
        let mut stream: Option<cpal::Stream> = None;
        loop {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(data) => {
                    if stream.is_none() {
                        stream = open_cable(queue.clone());
                    }
                    let mut q = queue.lock().unwrap();
                    q.extend(data.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])));
                    let excess = q.len().saturating_sub(2880); // como mucho 60 ms
                    q.drain(..excess);
                }
                Err(RecvTimeoutError::Timeout) => stream = None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}

fn open_cable(queue: Arc<Mutex<VecDeque<i16>>>) -> Option<cpal::Stream> {
    let device = cpal::default_host()
        .output_devices()
        .ok()?
        .find(|d| {
            // "CABLE Input", "CABLE-A Input"... salvo el que se esté capturando.
            d.name().is_ok_and(|n| n.starts_with("CABLE") && n.contains("Input") && n != capturing())
        })?;
    let supported = device.default_output_config().ok()?;
    if supported.sample_format() != cpal::SampleFormat::F32 {
        return None;
    }
    let channels = supported.channels() as usize;
    let config: cpal::StreamConfig = supported.into();
    let step = 48000.0 / config.sample_rate.0 as f64;
    let (mut position, mut sample) = (0.0f64, 0.0f32);
    let stream = device
        .build_output_stream(
            &config,
            move |out: &mut [f32], _: &_| {
                let mut q = queue.lock().unwrap();
                for frame in out.chunks_mut(channels) {
                    position += step;
                    while position >= 1.0 {
                        sample = q.pop_front().map_or(0.0, |v| v as f32 / 32768.0);
                        position -= 1.0;
                    }
                    frame.fill(sample);
                }
            },
            |e| eprintln!("Micrófono: {e}"),
            None,
        )
        .ok()?;
    stream.play().ok()?;
    Some(stream)
}

pub use vcam::{camera, camera_device};

pub fn camera_script() -> Option<PathBuf> {
    None
}

// ---- teclado y ratón ----

/// El mando virtual lo crea el controlador ViGEmBus, que se instala aparte.
pub fn gamepad_available() -> bool {
    vigem_client::Client::connect().is_ok()
}

fn new_pad(rumble: Rumble) -> Result<vigem_client::Xbox360Wired<vigem_client::Client>, vigem_client::Error> {
    let client = vigem_client::Client::connect()?;
    let mut pad = vigem_client::Xbox360Wired::new(client, vigem_client::TargetId::XBOX360_WIRED);
    pad.plugin()?;
    pad.wait_ready()?;
    // La vibración que pide el juego; el hilo termina al retirar el mando.
    pad.request_notification()?.spawn_thread(move |_, n| rumble(n.large_motor, n.small_motor, 10_000));
    Ok(pad)
}

pub struct Input {
    held: Vec<char>,
    pad: Option<vigem_client::Xbox360Wired<vigem_client::Client>>,
    rumble: Rumble,
}

fn mouse(flags: MOUSE_EVENT_FLAGS, dx: i32, dy: i32, data: i32) {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT { dx, dy, mouseData: data as _, dwFlags: flags, time: 0, dwExtraInfo: 0 },
        },
    };
    unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
}

fn keyboard(key: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) {
    for extra in [0, KEYEVENTF_KEYUP] {
        let input = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT { wVk: key, wScan: scan, dwFlags: flags | extra, time: 0, dwExtraInfo: 0 },
            },
        };
        unsafe { SendInput(1, &input, std::mem::size_of::<INPUT>() as i32) };
    }
}

fn button(name: char, down: bool) {
    let flags = match (name, down) {
        ('l', true) => MOUSEEVENTF_LEFTDOWN,
        ('l', false) => MOUSEEVENTF_LEFTUP,
        ('r', true) => MOUSEEVENTF_RIGHTDOWN,
        ('r', false) => MOUSEEVENTF_RIGHTUP,
        (_, true) => MOUSEEVENTF_MIDDLEDOWN,
        (_, false) => MOUSEEVENTF_MIDDLEUP,
    };
    mouse(flags, 0, 0, 0);
}

impl Input {
    pub fn new(rumble: Rumble) -> io::Result<Self> {
        Ok(Self { held: Vec::new(), pad: None, rumble })
    }

    /// "M dx dy" | "B l|r|m 0|1" | "S pasos" | "K nombre" | "T texto"
    pub fn apply(&mut self, event: &str) {
        let Some((kind, rest)) = event.split_once(' ') else { return };
        let number = |s: &str| s.parse::<i32>().unwrap_or(0).clamp(-500, 500);
        match kind {
            "M" => {
                if let Some((x, y)) = rest.split_once(' ') {
                    mouse(MOUSEEVENTF_MOVE, number(x), number(y), 0);
                }
            }
            "S" => mouse(MOUSEEVENTF_WHEEL, 0, 0, number(rest) * 120),
            "B" => {
                let Some((name, state)) = rest.split_once(' ') else { return };
                let name = name.chars().next().unwrap_or('l');
                self.held.retain(|b| *b != name);
                if state == "1" {
                    self.held.push(name);
                }
                button(name, state == "1");
            }
            "K" => {
                let key = match rest {
                    "enter" => VK_RETURN,
                    "backspace" => VK_BACK,
                    "tab" => VK_TAB,
                    "esc" => VK_ESCAPE,
                    "up" => VK_UP,
                    "down" => VK_DOWN,
                    "left" => VK_LEFT,
                    "right" => VK_RIGHT,
                    "playpause" => VK_MEDIA_PLAY_PAUSE,
                    "next" => VK_MEDIA_NEXT_TRACK,
                    "previous" => VK_MEDIA_PREV_TRACK,
                    "volup" => VK_VOLUME_UP,
                    "voldown" => VK_VOLUME_DOWN,
                    _ => return,
                };
                keyboard(key, 0, 0);
            }
            "G" => {
                if let Some(state) = Pad::parse(rest) {
                    self.gamepad(&state);
                }
            }
            // Unicode directo: no depende de la distribución del teclado.
            "T" => {
                for unit in rest.chars().take(200).collect::<String>().encode_utf16() {
                    keyboard(0, unit, KEYEVENTF_UNICODE);
                }
            }
            _ => {}
        }
    }

    fn gamepad(&mut self, state: &Pad) {
        if self.pad.is_none() {
            self.pad = new_pad(self.rumble.clone()).map_err(|e| eprintln!("Sin mando virtual (¿ViGEmBus?): {e}")).ok();
        }
        let Some(pad) = self.pad.as_mut() else { return };
        let [thumb_lx, thumb_ly, thumb_rx, thumb_ry] = state.sticks;
        let report = vigem_client::XGamepad {
            buttons: vigem_client::XButtons { raw: state.buttons },
            left_trigger: state.triggers[0],
            right_trigger: state.triggers[1],
            thumb_lx,
            thumb_ly,
            thumb_rx,
            thumb_ry,
        };
        if pad.update(&report).is_err() {
            self.pad = None;
        }
    }

    pub fn release(&mut self) {
        // Al soltarlo, el controlador desconecta el mando virtual.
        self.pad = None;
        (self.rumble)(0, 0, 0);
        for name in std::mem::take(&mut self.held) {
            button(name, false);
        }
    }
}

// ---- ventana ----

pub fn networks() -> Vec<(&'static str, String)> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(a) if !a.ip.is_loopback() && !a.ip.is_link_local() => {
                let name = i.name.to_lowercase();
                if ["virtual", "vethernet", "vmware", "loopback"].iter().any(|v| name.contains(v)) {
                    return None;
                }
                let kind = if name.contains("wi-fi") || name.contains("wlan") { "Wi-Fi" } else { "Red" };
                Some((kind, format!("{}/{}", a.ip, u32::from(a.netmask).count_ones())))
            }
            _ => None,
        })
        .collect()
}

pub fn default_output() -> String {
    String::new()
}

pub fn route(_on: bool, _sink: &str, _previous: &mut Option<String>) -> Result<(), String> {
    Ok(())
}

pub const ENTRIES: [(&str, &str); 1] = [("autostart", "Iniciar al encender el equipo")];

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";

pub fn entry_enabled(_entry: &str) -> bool {
    command(Path::new("reg"))
        .args(["query", RUN_KEY, "/v", "PhoneBridge"])
        .output()
        .is_ok_and(|o| o.status.success())
}

pub fn set_entry(_entry: &str, enabled: bool) -> io::Result<()> {
    let mut c = command(Path::new("reg"));
    if enabled {
        let value = format!("\"{}\" daemon", std::env::current_exe()?.display());
        c.args(["add", RUN_KEY, "/v", "PhoneBridge", "/d", &value, "/f"]);
    } else {
        c.args(["delete", RUN_KEY, "/v", "PhoneBridge", "/f"]);
    }
    c.output().map(|_| ())
}
