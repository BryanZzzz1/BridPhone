//! Salida virtual, micrófono virtual y webcam virtual (v4l2loopback).

use std::fs;
use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;

pub const MIC_SINK: &str = "pb_mic";
pub const MIC_SOURCE: &str = "phonebridge_mic";

fn pactl_list(kind: &str) -> String {
    Command::new("pactl")
        .args(["list", "short", kind])
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default()
}

fn exists(kind: &str, name: &str) -> bool {
    pactl_list(kind).lines().any(|l| l.split('\t').nth(1) == Some(name))
}

fn load(module: &str, args: &[String]) {
    let _ = Command::new("pactl").arg("load-module").arg(module).args(args).stdout(Stdio::null()).status();
}

pub fn ensure_sink(name: &str, description: &str) {
    if !exists("sinks", name) {
        load(
            "module-null-sink",
            &[format!("sink_name={name}"), format!("sink_properties=device.description={description}")],
        );
    }
}

/// Las aplicaciones no suelen listar monitores, así que se expone uno como micrófono.
pub fn ensure_mic(sink: &str, source: &str) {
    ensure_sink(sink, "PhoneBridge-mic-interno");
    if !exists("sources", source) {
        load(
            "module-remap-source",
            &[
                format!("source_name={source}"),
                format!("master={sink}.monitor"),
                "source_properties=device.description=PhoneBridge-Microfono".into(),
            ],
        );
    }
}

/// Descarga únicamente los módulos creados con estos nombres.
pub fn unload(names: &[&str]) {
    let modules = pactl_list("modules");
    // En orden inverso: el micrófono depende de su salida interna.
    for line in modules.lines().rev() {
        let ours = line.split_whitespace().any(|w| {
            names.iter().any(|n| w == format!("sink_name={n}") || w == format!("source_name={n}"))
        });
        if ours {
            if let Some(id) = line.split('\t').next() {
                let _ = Command::new("pactl").args(["unload-module", id]).status();
            }
        }
    }
}

pub fn camera_device() -> Option<String> {
    fs::read_dir("/sys/class/video4linux").ok()?.flatten().find_map(|e| {
        let name = fs::read_to_string(e.path().join("name")).ok()?;
        (name.trim() == "PhoneBridge").then(|| format!("/dev/{}", e.file_name().to_string_lossy()))
    })
}

/// Canal hacia la entrada de un proceso que solo vive mientras llegan datos.
fn pipe(spawn: impl Fn() -> Option<Child> + Send + 'static) -> SyncSender<Vec<u8>> {
    let (tx, rx) = sync_channel::<Vec<u8>>(8);
    thread::spawn(move || {
        let mut child: Option<Child> = None;
        loop {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(data) => {
                    if child.is_none() {
                        child = spawn();
                    }
                    let failed = child
                        .as_mut()
                        .and_then(|c| c.stdin.as_mut())
                        .is_some_and(|i| i.write_all(&data).is_err());
                    if failed {
                        stop(&mut child);
                    }
                }
                Err(RecvTimeoutError::Timeout) => stop(&mut child),
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        stop(&mut child);
    });
    tx
}

fn stop(child: &mut Option<Child>) {
    if let Some(mut c) = child.take() {
        let _ = c.kill();
        let _ = c.wait();
    }
}

pub fn microphone(sink: String) -> SyncSender<Vec<u8>> {
    pipe(move || {
        Command::new("pacat")
            .arg(format!("--device={sink}"))
            .args(["--format=s16le", "--rate=48000", "--channels=1", "--latency-msec=30", "--raw"])
            .stdin(Stdio::piped())
            .spawn()
            .ok()
    })
}

pub fn camera() -> SyncSender<Vec<u8>> {
    pipe(|| {
        let device = camera_device()?;
        Command::new("ffmpeg")
            .args(["-loglevel", "quiet", "-fflags", "nobuffer", "-use_wallclock_as_timestamps", "1"])
            .args(["-f", "mjpeg", "-i", "pipe:0", "-pix_fmt", "yuv420p", "-f", "v4l2"])
            .arg(device)
            .stdin(Stdio::piped())
            .spawn()
            .ok()
    })
}
