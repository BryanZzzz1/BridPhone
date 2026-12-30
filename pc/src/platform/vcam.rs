//! Webcam virtual de Windows mediante softcam (MIT, github.com/tshino/softcam), un filtro
//! DirectShow que el instalador registra. Sin `softcam.dll` las imágenes se descartan.

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::sync::mpsc::{sync_channel, RecvTimeoutError, SyncSender};
use std::thread;
use std::time::Duration;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use zune_jpeg::zune_core::colorspace::ColorSpace;
use zune_jpeg::zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

type Create = unsafe extern "C" fn(i32, i32, f32) -> *mut c_void;
type Delete = unsafe extern "C" fn(*mut c_void);
type Frame = unsafe extern "C" fn(*mut c_void, *const u8);

struct Softcam {
    create: Create,
    delete: Delete,
    send: Frame,
}

fn library() -> Option<PathBuf> {
    let path = std::env::current_exe().ok()?.parent()?.join("softcam.dll");
    path.is_file().then_some(path)
}

fn load() -> Option<Softcam> {
    let wide: Vec<u16> = library()?.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: ruta terminada en cero; las firmas son las de softcam.h.
    unsafe {
        let module = LoadLibraryW(wide.as_ptr());
        if module.is_null() {
            return None;
        }
        Some(Softcam {
            create: std::mem::transmute::<_, Create>(GetProcAddress(module, c"scCreateCamera".as_ptr().cast())?),
            delete: std::mem::transmute::<_, Delete>(GetProcAddress(module, c"scDeleteCamera".as_ptr().cast())?),
            send: std::mem::transmute::<_, Frame>(GetProcAddress(module, c"scSendFrame".as_ptr().cast())?),
        })
    }
}

/// Devuelve la imagen en BGR, que es lo que espera la cámara.
fn decode(jpeg: &[u8]) -> Option<(i32, i32, Vec<u8>)> {
    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::BGR)
        .set_max_width(1920)
        .set_max_height(1920);
    let mut decoder = JpegDecoder::new_with_options(jpeg, options);
    let pixels = decoder.decode().ok()?;
    let (width, height) = decoder.dimensions()?;
    let fits = width % 4 == 0 && height % 4 == 0 && pixels.len() == width * height * 3;
    fits.then_some((width as i32, height as i32, pixels))
}

pub fn camera() -> SyncSender<Vec<u8>> {
    let (tx, rx) = sync_channel::<Vec<u8>>(2);
    thread::spawn(move || {
        let Some(api) = load() else { return };
        let mut camera: Option<(*mut c_void, i32, i32)> = None;
        loop {
            match rx.recv_timeout(Duration::from_secs(3)) {
                Ok(jpeg) => {
                    let Some((width, height, pixels)) = decode(&jpeg) else { continue };
                    if camera.is_none_or(|c| (c.1, c.2) != (width, height)) {
                        if let Some(old) = camera.take() {
                            // SAFETY: creado por `create` y todavía vivo.
                            unsafe { (api.delete)(old.0) }
                        }
                        // SAFETY: medidas múltiplo de cuatro; 0 = enviar cada imagen al llegar.
                        let handle = unsafe { (api.create)(width, height, 0.0) };
                        camera = (!handle.is_null()).then_some((handle, width, height));
                    }
                    if let Some(c) = camera {
                        // SAFETY: la imagen mide ancho x alto x 3, como la cámara.
                        unsafe { (api.send)(c.0, pixels.as_ptr()) }
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    if let Some(old) = camera.take() {
                        // SAFETY: creado por `create` y todavía vivo.
                        unsafe { (api.delete)(old.0) }
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    tx
}

pub fn camera_device() -> Option<String> {
    library().map(|_| "PhoneBridge".into())
}
