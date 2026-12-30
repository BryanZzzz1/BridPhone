//! Compresión Opus, intercambio de archivos y descubrimiento en la red.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// Primer byte de un mensaje de archivo.
pub const BEGIN: u8 = 0; // u64 tamaño + nombre
pub const DATA: u8 = 1;
pub const END: u8 = 2;
/// El envío se canceló: descartar lo recibido.
pub const ABORT: u8 = 3;
const MAX_FILE: u64 = 4 << 30;
const PIECE: usize = 32 * 1024;

/// Codificador Opus de bloques de 5 ms (240 muestras estéreo a 48 kHz).
pub struct Opus(*mut opusic_sys::OpusEncoder);

// Solo lo usa el hilo de audio.
unsafe impl Send for Opus {}

impl Opus {
    pub fn new() -> Option<Self> {
        let mut error = 0;
        // SAFETY: parámetros válidos; se comprueba el puntero devuelto.
        unsafe {
            let encoder = opusic_sys::opus_encoder_create(
                48000,
                2,
                opusic_sys::OPUS_APPLICATION_RESTRICTED_LOWDELAY,
                &mut error,
            );
            if encoder.is_null() {
                return None;
            }
            opusic_sys::opus_encoder_ctl(encoder, opusic_sys::OPUS_SET_BITRATE_REQUEST, 160_000 as std::ffi::c_int);
            Some(Self(encoder))
        }
    }

    pub fn encode(&mut self, pcm: &[u8]) -> Option<Vec<u8>> {
        let samples: Vec<i16> = pcm.chunks_exact(2).map(|b| i16::from_le_bytes([b[0], b[1]])).collect();
        let mut out = vec![0u8; 1024];
        // SAFETY: `samples` tiene 2 canales por muestra y `out` su tamaño declarado.
        let n = unsafe {
            opusic_sys::opus_encode(self.0, samples.as_ptr(), (samples.len() / 2) as _, out.as_mut_ptr(), out.len() as _)
        };
        out.truncate(usize::try_from(n).ok()?);
        Some(out)
    }
}

impl Drop for Opus {
    fn drop(&mut self) {
        // SAFETY: creado en `new` y destruido una sola vez.
        unsafe { opusic_sys::opus_encoder_destroy(self.0) }
    }
}

/// El nombre recibido nunca se usa como ruta: solo su última parte, sin caracteres problemáticos.
fn safe_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = last
        .chars()
        .filter(|c| !c.is_control() && !"<>:\"|?*".contains(*c))
        .take(120)
        .collect();
    let clean = clean.trim_matches([' ', '.']);
    let stem = clean.split('.').next().unwrap_or_default().to_ascii_uppercase();
    // Nombres de dispositivo reservados en Windows.
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")));
    match clean {
        "" => "archivo".into(),
        _ if reserved => format!("_{clean}"),
        _ => clean.into(),
    }
}

/// Primer nombre libre: "foto.jpg", "foto (2).jpg"... Nunca sobrescribe.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
        _ => (name, String::new()),
    };
    (1..)
        .map(|i| dir.join(if i == 1 { name.to_string() } else { format!("{stem} ({i}){ext}") }))
        .find(|p| !p.exists())
        .expect("hay algún nombre libre")
}

/// Archivo que está llegando del teléfono.
pub struct Incoming {
    file: File,
    part: PathBuf,
    dir: PathBuf,
    name: String,
    size: u64,
    left: u64,
}

impl Incoming {
    pub fn begin(dir: &Path, data: &[u8]) -> io::Result<Self> {
        let bad = || io::Error::other("cabecera de archivo no válida");
        let size = u64::from_be_bytes(data.get(..8).ok_or_else(bad)?.try_into().map_err(|_| bad())?);
        if size > MAX_FILE {
            return Err(io::Error::other("archivo de más de 4 GB"));
        }
        let name = safe_name(&String::from_utf8_lossy(&data[8..]));
        fs::create_dir_all(dir)?;
        let part = free_path(dir, &format!("{name}.part"));
        let file = File::options().write(true).create_new(true).open(&part)?;
        Ok(Self { file, part, dir: dir.into(), name, size, left: size })
    }

    /// Nombre, bytes recibidos y total.
    pub fn progress(&self) -> (&str, u64, u64) {
        (&self.name, self.size - self.left, self.size)
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.left = self.left.checked_sub(data.len() as u64).ok_or_else(|| io::Error::other("sobran datos"))?;
        self.file.write_all(data)
    }

    pub fn finish(self) -> io::Result<PathBuf> {
        if self.left != 0 {
            return Err(io::Error::other("archivo incompleto"));
        }
        let target = free_path(&self.dir, &self.name);
        fs::rename(&self.part, &target)?;
        Ok(target)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        // Tras `finish` ya no existe; si la transferencia se cortó, se borra el resto.
        let _ = fs::remove_file(&self.part);
    }
}

/// Lee un archivo y entrega los mensajes para enviarlo. `send` devuelve false si se cortó.
pub fn send_file(path: &Path, mut send: impl FnMut(Vec<u8>) -> bool) -> io::Result<()> {
    let mut file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(io::Error::other("elige un archivo de hasta 4 GB"));
    }
    let lost = || io::Error::other("el teléfono se desconectó");
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let mut begin = vec![BEGIN];
    begin.extend_from_slice(&meta.len().to_be_bytes());
    begin.extend_from_slice(name.as_bytes());
    send(begin).then_some(()).ok_or_else(lost)?;
    let mut buffer = vec![0u8; PIECE + 1];
    loop {
        buffer[0] = DATA;
        let n = file.read(&mut buffer[1..])?;
        if n == 0 {
            break;
        }
        send(buffer[..n + 1].to_vec()).then_some(()).ok_or_else(lost)?;
    }
    send(vec![END]).then_some(()).ok_or_else(lost)
}

/// Solo se responde a la búsqueda de equipos de redes privadas.
pub fn local_source(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(a) if a.is_private() || a.is_link_local() || a.is_loopback())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_never_escape_the_folder() {
        assert_eq!(safe_name("../../.bashrc"), "bashrc");
        assert_eq!(safe_name("C:\\Windows\\x.dll"), "x.dll");
        assert_eq!(safe_name("con.txt"), "_con.txt");
        assert_eq!(safe_name(".."), "archivo");
    }

    #[test]
    fn file_round_trip_without_overwriting() {
        let dir = std::env::temp_dir().join(format!("pb-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a.bin"), vec![7u8; 100_000]).unwrap();
        let mut messages = Vec::new();
        send_file(&dir.join("a.bin"), |m| {
            messages.push(m);
            true
        })
        .unwrap();
        let mut incoming = Incoming::begin(&dir, &messages[0][1..]).unwrap();
        for m in &messages[1..messages.len() - 1] {
            incoming.write(&m[1..]).unwrap();
        }
        let saved = incoming.finish().unwrap();
        assert_eq!(saved, dir.join("a (2).bin"));
        assert_eq!(fs::read(saved).unwrap(), vec![7u8; 100_000]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn opus_compresses() {
        let packet = Opus::new().unwrap().encode(&[0u8; 960]).unwrap();
        assert!(!packet.is_empty() && packet.len() < 200);
    }
}
