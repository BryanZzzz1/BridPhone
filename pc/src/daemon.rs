//! Servicio en segundo plano.
//!
//! Control, entrada, sensores y cámara viajan por TLS (TCP). Por Wi-Fi el audio y el micrófono usan
//! UDP cifrado con AES-256-GCM y una clave nueva por sesión; por USB (adb) todo va por TLS.
//!
//! Trama TLS: longitud u32 BE | tipo u8 | datos.

use ring::aead::{Aad, LessSafeKey, Nonce, UnboundKey, AES_256_GCM};
use rustls::pki_types::{pem::PemObject, CertificateDer, PrivateKeyDer};
use crate::extras::{self, Incoming, Opus};
use crate::platform::{self, config_dir, Input};
use ring::rand::{SecureRandom, SystemRandom};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, SyncSender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

const CHUNK: usize = 960;
const CONTROL: u8 = 1;
const AUDIO: u8 = 2;
const MIC: u8 = 3;
const CAMERA: u8 = 4;
const INPUT: u8 = 5;
const SENSOR: u8 = 6;
const AUDIO_OPUS: u8 = 7;
const FILE: u8 = 8;
const NOTIFY: u8 = 10;
const VIBRATE: u8 = 11;
const MODULES: [&str; 6] = ["mic", "camera", "input", "sensors", "files", "notify"];
const IDLE: Duration = Duration::from_secs(8);

/// Estado de un mando, con los botones y ejes de XInput.
/// Aviso de vibración que el juego pide al mando: motor fuerte, motor suave y milisegundos.
pub type Rumble = Arc<dyn Fn(u8, u8, u16) + Send + Sync>;

/// Una transferencia de archivo, para mostrarla en la ventana.
struct Transfer {
    id: u64,
    incoming: bool,
    state: u8, // WAITING, ACTIVE, DONE o FAILED
    done: u64,
    total: u64,
    name: String,
    /// Dónde quedó guardado, o por qué falló.
    detail: String,
}

const WAITING: u8 = 0;
const ACTIVE: u8 = 1;
const DONE: u8 = 2;
const FAILED: u8 = 3;

pub struct Pad {
    pub buttons: u16,
    /// lx ly rx ry; arriba es positivo.
    pub sticks: [i16; 4],
    pub triggers: [u8; 2],
}

impl Pad {
    /// "botones lx ly rx ry lt rt". El teléfono no es de fiar: se exige el formato exacto.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split(' ');
        let buttons = parts.next()?.parse().ok()?;
        let mut sticks = [0i16; 4];
        for s in &mut sticks {
            *s = parts.next()?.parse().ok()?;
        }
        let triggers = [parts.next()?.parse().ok()?, parts.next()?.parse().ok()?];
        parts.next().is_none().then_some(Self { buttons, sticks, triggers })
    }
}

#[cfg(test)]
mod tests {
    use super::Pad;

    #[test]
    fn pad_state() {
        let p = Pad::parse("4097 -32768 32767 0 5 255 0").expect("estado válido");
        assert_eq!((p.buttons, p.sticks, p.triggers), (4097, [-32768, 32767, 0, 5], [255, 0]));
        for bad in ["", "1 2 3", "1 40000 0 0 0 0 0", "1 0 0 0 0 256 0", "1 0 0 0 0 0 0 9"] {
            assert!(Pad::parse(bad).is_none(), "{bad}");
        }
    }
}

fn random_bytes<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).map_err(|_| io::Error::other("sin generador aleatorio"))?;
    Ok(b)
}

pub fn port() -> u16 {
    std::env::var("PHONEBRIDGE_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(8765)
}

pub fn sink() -> String {
    std::env::var("PHONEBRIDGE_SINK").unwrap_or_else(|_| "phonebridge".into())
}

#[derive(Clone)]
struct Device {
    id: String,
    token: String,
    name: String,
}

struct Session {
    device: String,
    connection: u64,
    usb: bool,
    /// El teléfono pidió audio comprimido.
    opus: bool,
    out: SyncSender<Vec<u8>>,
    key: Arc<LessSafeKey>,
    /// Dirección UDP del teléfono, aprendida de su primer paquete autenticado.
    udp: Option<SocketAddr>,
}

struct State {
    code: String,
    failures: u32,
    locked_until: Instant,
    devices: Vec<Device>,
    session: Option<Session>,
    usb_devices: usize,
    allowed: HashMap<&'static str, bool>,
    last_use: HashMap<&'static str, Instant>,
    sensors: String,
    /// Última transferencia de archivos, para mostrarla en la ventana.
    transfer: String,
    files: Vec<Transfer>,
    next_file: u64,
    fingerprint: String,
    pin: String,
}

struct Server {
    state: Mutex<State>,
    mic: SyncSender<Vec<u8>>,
    camera: SyncSender<Vec<u8>>,
    input: Mutex<Option<Input>>,
    feed: UdpSocket,
    incoming: Mutex<Option<(u64, Incoming)>>,
    notices: SyncSender<(String, String)>,
    queue: Sender<(u64, u64, PathBuf)>,
    cancel: AtomicBool,
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn new_code() -> String {
    let n = u32::from_be_bytes(random_bytes().expect("generador aleatorio"));
    format!("{:06}", n % 1_000_000)
}

fn data_dir() -> PathBuf {
    config_dir().join("phonebridge")
}

fn write_private(name: &str, text: &str) -> io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    fs::write(dir.join(name), text)?;
    platform::private(&dir.join(name))
}

fn load_devices() -> Vec<Device> {
    fs::read_to_string(data_dir().join("devices2"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| {
            let mut p = l.split('\t');
            Some(Device { id: p.next()?.into(), token: p.next()?.into(), name: p.next()?.into() })
        })
        .collect()
}

fn save_devices(devices: &[Device]) {
    let text: String = devices.iter().map(|d| format!("{}\t{}\t{}\n", d.id, d.token, d.name)).collect();
    if let Err(e) = write_private("devices2", &text) {
        eprintln!("No se pudo guardar la vinculación: {e}");
    }
}

/// Permisos por módulo. El control del teclado y ratón empieza desactivado.
fn load_allowed() -> HashMap<&'static str, bool> {
    let text = fs::read_to_string(data_dir().join("allowed")).unwrap_or_default();
    MODULES
        .iter()
        .map(|&m| {
            let saved = text.lines().find_map(|l| l.strip_prefix(m)?.strip_prefix(' '));
            (m, saved.map_or(m != "input", |v| v == "1"))
        })
        .collect()
}

/// Certificado propio del PC y configuración TLS. Devuelve también su huella.
fn tls() -> io::Result<(Arc<rustls::ServerConfig>, String, String)> {
    let cert_path = data_dir().join("cert.pem");
    let key_path = data_dir().join("key.pem");
    if !cert_path.is_file() || !key_path.is_file() {
        let made = rcgen::generate_simple_self_signed(vec!["phonebridge".to_string()]).map_err(io::Error::other)?;
        write_private("key.pem", &made.signing_key.serialize_pem())?;
        write_private("cert.pem", &made.cert.pem())?;
    }
    let cert = CertificateDer::from_pem_file(&cert_path).map_err(io::Error::other)?;
    let key = PrivateKeyDer::from_pem_file(&key_path).map_err(io::Error::other)?;
    let digest = ring::digest::digest(&ring::digest::SHA256, &cert);
    let fingerprint = digest.as_ref()[..8]
        .chunks(2)
        .map(|c| hex(c).to_uppercase())
        .collect::<Vec<_>>()
        .join("-");
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .map_err(io::Error::other)?;
    Ok((Arc::new(config), fingerprint, hex(digest.as_ref())))
}

fn frame(kind: u8, data: &[u8]) -> Vec<u8> {
    let mut out = ((data.len() + 1) as u32).to_be_bytes().to_vec();
    out.push(kind);
    out.extend_from_slice(data);
    out
}

/// Nonce único: dirección (0 = PC, 1 = teléfono) y contador; la clave cambia en cada sesión.
fn nonce(direction: u8, counter: u64) -> Nonce {
    let mut n = [0u8; 12];
    n[0] = direction;
    n[4..].copy_from_slice(&counter.to_be_bytes());
    Nonce::assume_unique_for_key(n)
}

impl Server {
    /// Procesa PAIR o HELLO. Devuelve la respuesta y, si se acepta, el identificador.
    fn login(&self, text: &str, connection: u64, usb: bool, out: &SyncSender<Vec<u8>>) -> (String, bool) {
        let refused = |r: &str| (r.to_string(), false);
        let mut parts = text.splitn(4, ' ');
        let (Some(kind), Some(secret), Some(id)) = (parts.next(), parts.next(), parts.next()) else {
            return refused("NO");
        };
        let mut s = self.state.lock().unwrap();
        let token = match kind {
            "PAIR" => {
                if Instant::now() < s.locked_until {
                    return refused("NO");
                }
                if secret != s.code {
                    s.failures += 1;
                    if s.failures >= 5 {
                        s.failures = 0;
                        s.code = new_code();
                        s.locked_until = Instant::now() + Duration::from_secs(30);
                    }
                    return refused("NO");
                }
                let name: String =
                    parts.next().unwrap_or("Teléfono").chars().filter(|c| !c.is_control()).take(40).collect();
                let Ok(bytes) = random_bytes::<16>() else { return refused("NO") };
                let token = hex(&bytes);
                s.devices.retain(|d| d.id != id);
                s.devices.push(Device { id: id.into(), token: token.clone(), name });
                save_devices(&s.devices);
                s.code = new_code();
                s.failures = 0;
                token
            }
            "HELLO" if s.devices.iter().any(|d| d.id == id && d.token == secret) => secret.to_string(),
            _ => return refused("NO"),
        };
        // El mismo teléfono puede reemplazar su conexión anterior.
        if s.session.as_ref().is_some_and(|c| c.device != id) {
            return refused("BUSY");
        }
        let Ok(key) = random_bytes::<32>() else { return refused("NO") };
        let Ok(unbound) = UnboundKey::new(&AES_256_GCM, &key) else { return refused("NO") };
        s.session = Some(Session {
            opus: false,
            device: id.into(),
            connection,
            usb,
            out: out.clone(),
            key: Arc::new(LessSafeKey::new(unbound)),
            udp: None,
        });
        (format!("OK {token} {}", hex(&key)), true)
    }

    fn allowed(&self, module: &'static str) -> bool {
        let mut s = self.state.lock().unwrap();
        let ok = s.allowed[module];
        if ok {
            s.last_use.insert(module, Instant::now());
        }
        ok
    }

    /// Añade una transferencia a la lista y devuelve su número.
    fn track(&self, incoming: bool, state: u8, name: &str, total: u64) -> u64 {
        let mut s = self.state.lock().unwrap();
        s.next_file += 1;
        let id = s.next_file;
        let name = name.replace(['\n', '\t'], " ");
        s.files.push(Transfer { id, incoming, state, done: 0, total, name, detail: String::new() });
        // Se conservan las últimas 12 terminadas.
        while s.files.len() > 12 {
            let Some(old) = s.files.iter().position(|f| f.state >= DONE) else { break };
            s.files.remove(old);
        }
        id
    }

    fn update_file(&self, id: u64, change: impl FnOnce(&mut Transfer)) {
        if let Some(f) = self.state.lock().unwrap().files.iter_mut().find(|f| f.id == id) {
            change(f);
        }
    }

    fn receive_file(&self, data: &[u8]) {
        let Some((&step, rest)) = data.split_first() else { return };
        let mut incoming = self.incoming.lock().unwrap();
        match step {
            extras::BEGIN => match Incoming::begin(&platform::downloads(), rest) {
                Ok(file) => {
                    let (name, _, total) = file.progress();
                    let id = self.track(true, ACTIVE, name, total);
                    *incoming = Some((id, file));
                }
                Err(e) => self.state.lock().unwrap().transfer = format!("No se pudo recibir: {e}"),
            },
            extras::DATA => {
                let Some((id, file)) = incoming.as_mut() else { return };
                let (id, result) = (*id, file.write(rest));
                let done = file.progress().1;
                match result {
                    Ok(()) => self.update_file(id, |f| f.done = done),
                    Err(e) => {
                        *incoming = None;
                        self.update_file(id, |f| (f.state, f.detail) = (FAILED, e.to_string()));
                    }
                }
            }
            extras::END => {
                let Some((id, file)) = incoming.take() else { return };
                match file.finish() {
                    Ok(path) => {
                        let path = path.display().to_string();
                        let _ = self.notices.try_send(("Archivo recibido".into(), path.clone()));
                        self.update_file(id, |f| (f.state, f.done, f.detail) = (DONE, f.total, path));
                    }
                    Err(e) => self.update_file(id, |f| (f.state, f.detail) = (FAILED, e.to_string())),
                }
            }
            extras::ABORT => {
                if let Some((id, _)) = incoming.take() {
                    self.update_file(id, |f| (f.state, f.detail) = (FAILED, "cancelado en el teléfono".into()));
                }
            }
            _ => {}
        }
    }

    fn media(&self, kind: u8, data: &[u8]) {
        match kind {
            CONTROL if data.starts_with(b"CODEC ") => {
                if let Some(c) = self.state.lock().unwrap().session.as_mut() {
                    c.opus = data == b"CODEC opus";
                }
            }
            FILE if self.allowed("files") => self.receive_file(data),
            NOTIFY if self.allowed("notify") => {
                let text = String::from_utf8_lossy(data);
                let (title, body) = text.split_once('\n').unwrap_or((&text, ""));
                let clean = |s: &str| s.chars().filter(|c| !c.is_control() && !"<>&".contains(*c)).take(200).collect::<String>();
                // Cola llena: se descartan avisos antes que acumularlos.
                let _ = self.notices.try_send((clean(title), clean(body)));
            }
            MIC if self.allowed("mic") => {
                let _ = self.mic.try_send(data.to_vec());
            }
            CAMERA if self.allowed("camera") => {
                let _ = self.camera.try_send(data.to_vec());
            }
            INPUT if self.allowed("input") => {
                if let (Some(input), Ok(text)) = (self.input.lock().unwrap().as_mut(), std::str::from_utf8(data)) {
                    input.apply(text);
                }
            }
            SENSOR if self.allowed("sensors") => {
                if let Ok(text) = std::str::from_utf8(data) {
                    self.state.lock().unwrap().sensors = text.chars().take(200).collect();
                    // Para otros programas: UDP local en el puerto siguiente.
                    let _ = self.feed.send_to(data, ("127.0.0.1", port() + 1));
                }
            }
            _ => {}
        }
    }

    fn serve(&self, config: Arc<rustls::ServerConfig>, socket: TcpStream, connection: u64) -> io::Result<()> {
        let usb = socket.peer_addr()?.ip().is_loopback();
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(Duration::from_millis(4)))?;
        socket.set_write_timeout(Some(Duration::from_secs(3)))?;
        let tls = rustls::ServerConnection::new(config).map_err(io::Error::other)?;
        let mut stream = rustls::StreamOwned::new(tls, socket);
        let (tx, rx) = sync_channel::<Vec<u8>>(40);
        let mut pending = Vec::new();
        let mut buffer = vec![0u8; 16 * 1024];
        let mut logged_in = false;
        let mut closing = false;
        let mut last = Instant::now();
        loop {
            match stream.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => {
                    pending.extend_from_slice(&buffer[..n]);
                    last = Instant::now();
                }
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {}
                Err(e) => return Err(e),
            }
            while pending.len() >= 5 {
                let len = u32::from_be_bytes(pending[..4].try_into().expect("4 bytes")) as usize;
                // Antes de autenticarse solo se admiten mensajes pequeños.
                if len == 0 || len > if logged_in { 2_000_000 } else { 256 } {
                    return Ok(());
                }
                if pending.len() < 4 + len {
                    break;
                }
                let (kind, data) = (pending[4], pending[5..4 + len].to_vec());
                pending.drain(..4 + len);
                if logged_in {
                    self.media(kind, &data);
                } else if kind == CONTROL {
                    let (reply, ok) = self.login(&String::from_utf8_lossy(&data), connection, usb, &tx);
                    logged_in = ok;
                    closing = !ok;
                    stream.write_all(&frame(CONTROL, reply.as_bytes()))?;
                }
            }
            // Con un límite, para que enviar un archivo no impida seguir leyendo.
            for _ in 0..16 {
                match rx.try_recv() {
                    Ok(message) => stream.write_all(&message)?,
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                }
            }
            // Durante el saludo TLS, flush() intentaría leer y un retraso normal de Wi-Fi
            // (más que el tiempo de espera) se tomaría como error.
            if !stream.conn.is_handshaking() {
                stream.flush()?;
            }
            // Si se olvidó el teléfono o lo reemplazó otra conexión, se cierra.
            let current = self.state.lock().unwrap().session.as_ref().is_some_and(|c| c.connection == connection);
            if closing || (logged_in && !current) || last.elapsed() > IDLE {
                break;
            }
        }
        stream.conn.send_close_notify();
        let _ = stream.flush();
        Ok(())
    }

    fn disconnected(&self, connection: u64) {
        let mut s = self.state.lock().unwrap();
        if s.session.as_ref().is_some_and(|c| c.connection == connection) {
            s.session = None;
            s.sensors.clear();
            drop(s);
            if let Some((id, _)) = self.incoming.lock().unwrap().take() {
                self.update_file(id, |f| (f.state, f.detail) = (FAILED, "se perdió la conexión".into()));
            }
            if let Some(input) = self.input.lock().unwrap().as_mut() {
                input.release();
            }
        }
    }
}

/// Recibe micrófono y avisos de presencia cifrados.
fn udp_loop(socket: UdpSocket, server: Arc<Server>) {
    let mut buf = [0u8; 4096];
    let (mut connection, mut highest) = (u64::MAX, 0u64);
    loop {
        let Ok((n, from)) = socket.recv_from(&mut buf) else { continue };
        if &buf[..n] == b"PB?1" {
            if extras::local_source(from.ip()) {
                let pin = server.state.lock().unwrap().pin.clone();
                let _ = socket.send_to(format!("PB!|{pin}|{}", platform::host_name()).as_bytes(), from);
            }
            continue;
        }
        if n < 9 + 16 {
            continue;
        }
        let Some((key, current)) =
            server.state.lock().unwrap().session.as_ref().map(|c| (c.key.clone(), c.connection))
        else {
            continue;
        };
        let kind = buf[0];
        let counter = u64::from_be_bytes(buf[1..9].try_into().expect("8 bytes"));
        let Ok(plain) = key.open_in_place(nonce(1, counter), Aad::from([kind]), &mut buf[9..n]) else {
            continue;
        };
        // Rechaza repeticiones de paquetes capturados.
        if current != connection {
            (connection, highest) = (current, 0);
        }
        if counter <= highest {
            continue;
        }
        highest = counter;
        if let Some(c) = server.state.lock().unwrap().session.as_mut() {
            c.udp = Some(from);
        }
        if kind == MIC {
            server.media(MIC, plain);
        }
    }
}

fn status(server: &Server) -> String {
    let uinput = server.input.lock().unwrap().is_some();
    let s = server.state.lock().unwrap();
    let mut out = format!("code\t{}\nfingerprint\t{}\nusb\t{}\n", s.code, s.fingerprint, s.usb_devices);
    out += &format!("pin\t{}\nuinput\t{}\n", s.pin, uinput as u8);
    out += &format!("os\t{}\n", std::env::consts::OS);
    out += &format!("webcam\t{}\n", platform::camera_device().unwrap_or_default());
    out += &format!("gamepad\t{}\n", platform::gamepad_available() as u8);
    for name in platform::outputs() {
        out += &format!("output\t{name}\n");
    }
    out += &format!("chosen\t{}\n", platform::chosen_output());
    out += &format!("capturing\t{}\n", platform::capturing());
    if let Some(c) = &s.session {
        out += &format!("active\t{}\t{}\n", c.device, if c.usb { "USB" } else { "Wi-Fi / LAN" });
    }
    for m in MODULES {
        let in_use = s.last_use.get(m).is_some_and(|t| t.elapsed() < Duration::from_secs(2));
        out += &format!("module\t{m}\t{}\t{}\n", s.allowed[m] as u8, in_use as u8);
    }
    if !s.transfer.is_empty() {
        out += &format!("transfer\t{}\n", s.transfer.replace(['\n', '\t'], " "));
    }
    for f in &s.files {
        let detail = f.detail.replace(['\n', '\t'], " ");
        out += &format!(
            "file\t{}\t{}\t{}\t{}\t{}\t{}\n",
            f.incoming as u8, f.state, f.done, f.total, f.name, detail
        );
    }
    if !s.sensors.is_empty() {
        out += &format!("sensors\t{}\n", s.sensors.replace(['\n', '\t'], " "));
    }
    for d in &s.devices {
        out += &format!("device\t{}\t{}\n", d.id, d.name);
    }
    out
}


/// El micrófono recibido va a un dispositivo virtual; las pruebas usan nombres aparte.
fn audio_loop(udp: UdpSocket, server: Arc<Server>) {
    let mut counter = 0u64;
    let mut encoder = Opus::new();
    platform::capture(&sink(), |pcm: &[u8; CHUNK]| {
        let s = server.state.lock().unwrap();
        let Some(c) = s.session.as_ref() else { return };
        counter += 1;
        let packed = if c.opus { encoder.as_mut().and_then(|e| e.encode(pcm)) } else { None };
        let (kind, sound) = match &packed {
            Some(p) => (AUDIO_OPUS, p.as_slice()),
            None => (AUDIO, &pcm[..]),
        };
        if c.usb {
            let mut data = counter.to_be_bytes().to_vec();
            data.extend_from_slice(sound);
            // Cola llena: es mejor descartar que acumular retraso.
            let _ = c.out.try_send(frame(kind, &data));
        } else if let Some(addr) = c.udp {
            let mut body = sound.to_vec();
            if c.key.seal_in_place_append_tag(nonce(0, counter), Aad::from([kind]), &mut body).is_ok() {
                let mut packet = vec![kind];
                packet.extend_from_slice(&counter.to_be_bytes());
                packet.append(&mut body);
                let _ = udp.send_to(&packet, addr);
            }
        }
    });
}

/// Ejecuta una orden de la ventana y devuelve la respuesta.
/// Muestra los avisos de uno en uno, sin frenar la conexión.
fn notifier() -> SyncSender<(String, String)> {
    let (tx, rx) = sync_channel::<(String, String)>(8);
    thread::spawn(move || {
        for (title, body) in rx {
            platform::notify(&title, &body);
        }
    });
    tx
}

/// Pone un archivo en la cola de envío al teléfono conectado.
fn send_to_phone(server: &Arc<Server>, path: &str) {
    let set = |text: &str| server.state.lock().unwrap().transfer = text.into();
    let connection = server.state.lock().unwrap().session.as_ref().map(|c| c.connection);
    let Some(connection) = connection else { return set("No hay ningún teléfono conectado") };
    if !server.allowed("files") {
        return set("El intercambio de archivos está desactivado");
    }
    let path = PathBuf::from(path);
    let Ok(meta) = std::fs::metadata(&path) else { return set("No se encuentra ese archivo") };
    set("");
    let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let id = server.track(false, WAITING, &name, meta.len());
    let _ = server.queue.send((id, connection, path));
}

/// Envía los archivos de la cola de uno en uno.
fn sender_loop(server: Arc<Server>, queue: Receiver<(u64, u64, PathBuf)>) {
    for (id, connection, path) in queue {
        let waiting = server.state.lock().unwrap().files.iter().any(|f| f.id == id && f.state == WAITING);
        let out = server
            .state
            .lock()
            .unwrap()
            .session
            .as_ref()
            .filter(|c| c.connection == connection)
            .map(|c| c.out.clone());
        if !waiting {
            continue; // cancelado antes de empezar
        }
        let Some(out) = out else {
            server.update_file(id, |f| (f.state, f.detail) = (FAILED, "se perdió la conexión".into()));
            continue;
        };
        server.cancel.store(false, Ordering::SeqCst);
        server.update_file(id, |f| f.state = ACTIVE);
        let result = extras::send_file(&path, |message| {
            let alive = server.state.lock().unwrap().session.as_ref().is_some_and(|c| c.connection == connection);
            if !alive || !server.allowed("files") || server.cancel.load(Ordering::SeqCst) {
                return false;
            }
            let size = if message[0] == extras::DATA { message.len() as u64 - 1 } else { 0 };
            let sent = out.send(frame(FILE, &message)).is_ok();
            if sent {
                server.update_file(id, |f| f.done += size);
            }
            sent
        });
        let cancelled = server.cancel.load(Ordering::SeqCst);
        if result.is_err() {
            let _ = out.send(frame(FILE, &[extras::ABORT]));
        }
        server.update_file(id, |f| match result {
            Ok(()) => f.state = DONE,
            Err(_) if cancelled => (f.state, f.detail) = (FAILED, "cancelado".into()),
            Err(e) => (f.state, f.detail) = (FAILED, e.to_string()),
        });
    }
}

fn command(server: &Arc<Server>, line: &str) -> String {
    match line.split_once(' ').unwrap_or((line, "")) {
        ("status", _) => return status(server),
        ("forget", id) => {
            let mut s = server.state.lock().unwrap();
            s.devices.retain(|d| d.id != id);
            save_devices(&s.devices);
            if s.session.as_ref().is_some_and(|c| c.device == id) {
                s.session = None;
            }
        }
        ("allow", rest) => {
            let mut s = server.state.lock().unwrap();
            if let Some((name, value)) = rest.split_once(' ') {
                if let Some(m) = MODULES.into_iter().find(|m| *m == name) {
                    s.allowed.insert(m, value == "1");
                    let text: String = s.allowed.iter().map(|(m, v)| format!("{m} {}\n", *v as u8)).collect();
                    let _ = write_private("allowed", &text);
                }
            }
        }
        ("output", name) => {
            if let Err(e) = platform::choose_output(name) {
                eprintln!("No se pudo guardar la salida: {e}");
            }
        }
        ("send", path) => send_to_phone(server, path),
        ("cancel", _) => {
            server.cancel.store(true, Ordering::SeqCst);
            for f in &mut server.state.lock().unwrap().files {
                if !f.incoming && f.state == WAITING {
                    (f.state, f.detail) = (FAILED, "cancelado".into());
                }
            }
        }
        ("clear", _) => {
            let mut s = server.state.lock().unwrap();
            s.files.retain(|f| f.state < DONE);
            s.transfer.clear();
        }
        ("vibrate", _) => {
            if let Some(c) = server.state.lock().unwrap().session.as_ref() {
                let _ = c.out.try_send(frame(VIBRATE, &[]));
            }
        }
        ("quit", _) => platform::quit(&sink()),
        _ => {}
    }
    String::new()
}

/// Redirige el puerto del teléfono al PC en cada dispositivo con depuración USB autorizada.
fn adb_loop(server: Arc<Server>) {
    let adb = platform::find_adb();
    let spec = format!("tcp:{}", port());
    loop {
        let serials: Vec<String> = platform::command(&adb)
            .arg("devices")
            .output()
            .map(|o| {
                String::from_utf8_lossy(&o.stdout)
                    .lines()
                    .filter_map(|l| l.trim_end().strip_suffix("\tdevice").map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for serial in &serials {
            let _ = platform::command(&adb).args(["-s", serial, "reverse", &spec, &spec]).output();
        }
        server.state.lock().unwrap().usb_devices = serials.len();
        thread::sleep(Duration::from_secs(3));
    }
}

pub fn run() -> io::Result<()> {
    if platform::request("status").is_some() {
        return Ok(()); // ya hay un servicio en marcha
    }
    let busy = |e: io::Error| io::Error::other(format!("puerto {} ocupado ({e})", port()));
    let udp = UdpSocket::bind(("0.0.0.0", port())).map_err(busy)?;
    let tcp = TcpListener::bind(("0.0.0.0", port())).map_err(busy)?;
    let (config, fingerprint, pin) = tls()?;
    let (rumble_tx, rumble_rx) = sync_channel::<[u8; 4]>(8);
    let rumble: Rumble = Arc::new(move |strong, weak, ms| {
        let [a, b] = ms.to_be_bytes();
        // Cola llena: se pierde una vibración antes que frenar al juego.
        let _ = rumble_tx.try_send([strong, weak, a, b]);
    });
    let (queue_tx, queue_rx) = channel();
    let server = Arc::new(Server {
        state: Mutex::new(State {
            code: new_code(),
            failures: 0,
            locked_until: Instant::now(),
            devices: load_devices(),
            session: None,
            usb_devices: 0,
            allowed: load_allowed(),
            last_use: HashMap::new(),
            sensors: String::new(),
            transfer: String::new(),
            files: Vec::new(),
            next_file: 0,
            fingerprint,
            pin,
        }),
        mic: platform::microphone(),
        camera: platform::camera(),
        input: Mutex::new(Input::new(rumble.clone()).map_err(|e| eprintln!("Sin teclado/ratón virtual: {e}")).ok()),
        feed: UdpSocket::bind("127.0.0.1:0")?,
        incoming: Mutex::new(None),
        notices: notifier(),
        queue: queue_tx,
        cancel: AtomicBool::new(false),
    });

    let s = server.clone();
    thread::spawn(move || {
        for effect in rumble_rx {
            if let Some(c) = s.state.lock().unwrap().session.as_ref() {
                let _ = c.out.try_send(frame(VIBRATE, &effect));
            }
        }
    });
    let s = server.clone();
    thread::spawn(move || sender_loop(s, queue_rx));
    let (s, u) = (server.clone(), udp.try_clone()?);
    thread::spawn(move || udp_loop(u, s));
    let s = server.clone();
    thread::spawn(move || audio_loop(udp, s));
    let s = server.clone();
    thread::spawn(move || adb_loop(s));
    let s = server.clone();
    thread::spawn(move || {
        let open = Arc::new(());
        for (id, socket) in tcp.incoming().flatten().enumerate() {
            // Límite de conexiones simultáneas.
            if Arc::strong_count(&open) > 16 {
                continue;
            }
            let (s, config, open) = (s.clone(), config.clone(), open.clone());
            thread::spawn(move || {
                let _open = open;
                let _ = s.serve(config, socket, id as u64);
                s.disconnected(id as u64);
            });
        }
    });
    platform::serve(&sink(), move |line| command(&server, line))?;
    Ok(())
}
