//! PhoneBridge: `phonebridge` abre la ventana; `phonebridge daemon` es el servicio en segundo plano.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod daemon;
mod extras;
mod gui;
#[cfg_attr(windows, path = "platform/windows.rs")]
#[cfg_attr(unix, path = "platform/linux.rs")]
mod platform;

fn main() {
    let result = match std::env::args().nth(1).as_deref() {
        Some("daemon") => daemon::run().map_err(|e| e.to_string()),
        _ => gui::run().map_err(|e| e.to_string()),
    };
    if let Err(e) = result {
        eprintln!("PhoneBridge: {e}");
        std::process::exit(1);
    }
}
