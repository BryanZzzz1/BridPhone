//! Ventana "glass". Cerrarla no detiene el servicio, que sigue en la bandeja.

use crate::daemon::{port, sink};
use crate::platform::{self, networks, request, start_daemon};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke};
use std::fs;
use std::net::UdpSocket;
use std::time::{Duration, Instant};


fn local_ip() -> String {
    // No envía nada: solo consulta qué interfaz usaría el sistema.
    UdpSocket::bind("0.0.0.0:0")
        .and_then(|s| {
            s.connect("192.168.255.255:9").or_else(|_| s.connect("10.255.255.255:9"))?;
            s.local_addr()
        })
        .map(|a| a.ip().to_string())
        .unwrap_or_else(|_| "sin red".into())
}

struct FileRow {
    incoming: bool,
    state: u8,
    done: u64,
    total: u64,
    name: String,
    detail: String,
}

fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

#[derive(Default)]
struct Status {
    online: bool,
    code: String,
    usb: usize,
    active: Option<(String, String)>,
    devices: Vec<(String, String)>,
    fingerprint: String,
    pin: String,
    webcam: String,
    uinput: bool,
    gamepad: bool,
    outputs: Vec<String>,
    chosen: String,
    capturing: String,
    windows: bool,
    modules: Vec<(String, bool, bool)>,
    sensors: String,
    transfer: String,
    files: Vec<FileRow>,
    default_sink: String,
    ip: String,
    networks: Vec<(&'static str, String)>,
}

const ACCENT: Color32 = Color32::from_rgb(94, 234, 212);
const TEXT: Color32 = Color32::from_rgb(237, 240, 247);
const MUTED: Color32 = Color32::from_rgb(148, 156, 178);
const SIDEBAR: f32 = 212.0;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Audio,
    Mic,
    Camera,
    Touchpad,
    Gamepad,
    Sensors,
    Files,
    Notices,
    Devices,
}

/// Página, nombre, descripción, módulo con permiso y color.
const PAGES: [(Page, &str, &str, &str, Color32); 10] = [
    (Page::Home, "Panel", "Resumen de tu teléfono", "", ACCENT),
    (Page::Audio, "Audio", "El sonido del PC en tus audífonos", "", Color32::from_rgb(129, 140, 248)),
    (Page::Mic, "Micrófono", "Usa el micrófono del teléfono", "mic", Color32::from_rgb(244, 114, 182)),
    (Page::Camera, "Cámara", "El teléfono como webcam", "camera", Color32::from_rgb(56, 189, 248)),
    (Page::Touchpad, "Touchpad", "Ratón y teclado desde el móvil", "input", Color32::from_rgb(251, 191, 36)),
    (Page::Gamepad, "Mando", "Un joystick Bluetooth del teléfono", "input", Color32::from_rgb(167, 139, 250)),
    (Page::Sensors, "Sensores", "Movimiento y orientación", "sensors", Color32::from_rgb(52, 211, 153)),
    (Page::Files, "Archivos", "Enviar y recibir con el teléfono", "files", Color32::from_rgb(251, 146, 60)),
    (Page::Notices, "Avisos", "Notificaciones y vibración", "notify", Color32::from_rgb(248, 113, 113)),
    (Page::Devices, "Dispositivos", "Vinculación y ajustes", "", ACCENT),
];

struct Window {
    status: Status,
    updated: Option<Instant>,
    page: Page,
    previous_sink: Option<String>,
    error: String,
}

fn white(alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(255, 255, 255, alpha)
}

fn tint(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}

fn text(painter: &egui::Painter, pos: egui::Pos2, align: egui::Align2, value: &str, size: f32, color: Color32) {
    painter.text(pos, align, value, egui::FontId::proportional(size), color);
}

/// Iconos de línea dibujados en una cuadrícula de 24x24.
fn icon(painter: &egui::Painter, page: Page, center: egui::Pos2, size: f32, color: Color32) {
    let unit = size / 24.0;
    let p = |x: f32, y: f32| center + egui::vec2(x - 12.0, y - 12.0) * unit;
    let stroke = Stroke::new(1.8 * unit.max(0.8), color);
    let line = |points: &[(f32, f32)]| {
        painter.add(egui::Shape::line(points.iter().map(|&(x, y)| p(x, y)).collect(), stroke));
    };
    let boxed = |x0: f32, y0: f32, x1: f32, y1: f32, r: f32| {
        let rect = egui::Rect::from_min_max(p(x0, y0), p(x1, y1));
        painter.rect_stroke(rect, CornerRadius::same((r * unit) as u8), stroke, egui::StrokeKind::Middle);
    };
    let arc = |cx: f32, cy: f32, r: f32, from: f32, to: f32| {
        let points: Vec<_> = (0..=20)
            .map(|i| {
                let a = (from + (to - from) * i as f32 / 20.0).to_radians();
                p(cx + r * a.cos(), cy + r * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(points, stroke));
    };
    match page {
        Page::Home => {
            for (x, y) in [(3.0, 3.0), (14.0, 3.0), (3.0, 14.0), (14.0, 14.0)] {
                boxed(x, y, x + 7.0, y + 7.0, 2.0);
            }
        }
        Page::Audio => {
            arc(12.0, 13.0, 8.0, 180.0, 360.0);
            boxed(3.0, 13.0, 7.5, 20.0, 2.0);
            boxed(16.5, 13.0, 21.0, 20.0, 2.0);
        }
        Page::Mic => {
            boxed(9.0, 3.0, 15.0, 14.0, 3.0);
            arc(12.0, 11.0, 6.5, 0.0, 180.0);
            line(&[(12.0, 17.5), (12.0, 21.0)]);
            line(&[(8.5, 21.0), (15.5, 21.0)]);
        }
        Page::Camera => {
            boxed(3.0, 7.0, 21.0, 19.0, 3.0);
            line(&[(8.0, 7.0), (9.5, 4.5), (14.5, 4.5), (16.0, 7.0)]);
            arc(12.0, 13.0, 3.5, 0.0, 360.0);
        }
        Page::Touchpad => {
            boxed(6.0, 3.0, 18.0, 21.0, 6.0);
            line(&[(12.0, 7.0), (12.0, 10.5)]);
        }
        Page::Gamepad => {
            boxed(2.0, 7.0, 22.0, 17.5, 5.0);
            line(&[(7.5, 10.0), (7.5, 14.5)]);
            line(&[(5.25, 12.25), (9.75, 12.25)]);
            arc(15.5, 13.0, 0.8, 0.0, 360.0);
            arc(18.0, 11.0, 0.8, 0.0, 360.0);
        }
        Page::Sensors => {
            arc(12.0, 12.0, 9.0, 0.0, 360.0);
            line(&[(15.5, 8.5), (13.5, 13.5), (8.5, 15.5), (10.5, 10.5), (15.5, 8.5)]);
        }
        Page::Files => {
            line(&[(6.0, 3.0), (14.0, 3.0), (19.0, 8.0), (19.0, 21.0), (6.0, 21.0), (6.0, 3.0)]);
            line(&[(14.0, 3.0), (14.0, 8.0), (19.0, 8.0)]);
        }
        Page::Notices => {
            arc(12.0, 11.0, 6.0, 180.0, 360.0);
            line(&[(6.0, 11.0), (6.0, 15.0), (4.0, 18.0), (20.0, 18.0), (18.0, 15.0), (18.0, 11.0)]);
            arc(12.0, 19.0, 2.2, 0.0, 180.0);
        }
        Page::Devices => {
            boxed(7.0, 2.5, 17.0, 21.5, 2.5);
            line(&[(10.5, 18.5), (13.5, 18.5)]);
        }
    }
}

/// Icono sobre un cuadro redondeado del color de la función.
fn badge(painter: &egui::Painter, page: Page, color: Color32, rect: egui::Rect) {
    painter.rect_filled(rect, CornerRadius::same(12), tint(color, 34));
    icon(painter, page, rect.center(), rect.width() * 0.56, color);
}

fn frosted() -> egui::Frame {
    egui::Frame::new()
        .fill(white(10))
        .stroke(Stroke::new(1.0, white(22)))
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin::same(20))
}

fn glass(ui: &mut egui::Ui, title: &str, add: impl FnOnce(&mut egui::Ui)) {
    frosted().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(title).size(15.0).color(TEXT));
        ui.add_space(8.0);
        add(ui);
    });
    ui.add_space(14.0);
}

fn note(ui: &mut egui::Ui, value: &str) {
    ui.label(RichText::new(value).color(MUTED));
}

fn warning(ui: &mut egui::Ui, value: &str) {
    ui.colored_label(Color32::from_rgb(252, 211, 77), value);
}

/// Fila con texto a la izquierda e interruptor a la derecha. Devuelve true si se pulsó.
fn switch(ui: &mut egui::Ui, label: &str, on: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 34.0), egui::Sense::click());
    let painter = ui.painter();
    text(painter, rect.left_center(), egui::Align2::LEFT_CENTER, label, 14.0, TEXT);
    let track = egui::Rect::from_center_size(rect.right_center() - egui::vec2(22.0, 0.0), egui::vec2(42.0, 24.0));
    painter.rect_filled(track, CornerRadius::same(12), if on { ACCENT } else { white(34) });
    let x = if on { track.right() - 12.0 } else { track.left() + 12.0 };
    painter.circle_filled(egui::pos2(x, track.center().y), 9.0, if on { Color32::from_rgb(10, 24, 30) } else { TEXT });
    response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Código QR negro sobre blanco, con su margen de silencio.
fn qr(ui: &mut egui::Ui, value: &str) {
    // Corrección baja: menos cuadritos y más grandes, más fáciles de enfocar en pantalla.
    let Ok(code) = qrcode::QrCode::with_error_correction_level(value, qrcode::EcLevel::L) else { return };
    let width = code.width();
    let cell = (330.0 / (width + 8) as f32).floor().max(3.0);
    let side = cell * (width + 8) as f32;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(12), Color32::WHITE);
    for (i, color) in code.to_colors().into_iter().enumerate() {
        if color == qrcode::Color::Dark {
            let at = egui::vec2((i % width + 4) as f32, (i / width + 4) as f32) * cell;
            let module = egui::Rect::from_min_size(rect.min + at, egui::vec2(cell, cell));
            ui.painter().rect_filled(module, CornerRadius::ZERO, Color32::BLACK);
        }
    }
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.updated.is_none_or(|t| t.elapsed() > Duration::from_millis(500)) {
            self.refresh();
        }
        ui.ctx().request_repaint_after(Duration::from_millis(500));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.page = Page::Home;
        }
        let full = ui.max_rect();
        background(ui.painter(), full);

        let (side, main) = full.split_left_right_at_x(full.left() + SIDEBAR);
        self.sidebar(ui, side);
        let mut content = ui.new_child(egui::UiBuilder::new().max_rect(main));
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(&mut content, |ui| {
            egui::Frame::new().inner_margin(Margin::symmetric(30, 26)).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(760.0));
                let found = PAGES.iter().find(|p| p.0 == self.page).expect("página");
                ui.label(RichText::new(found.1).size(27.0).color(TEXT));
                ui.label(RichText::new(found.2).color(MUTED));
                ui.add_space(20.0);
                if !self.status.online {
                    glass(ui, "El servicio no está en marcha", |ui| {
                        note(ui, &format!("Comprueba que el puerto {} esté libre.", port()));
                        if ui.button("Iniciar servicio").clicked() {
                            start_daemon();
                        }
                    });
                    return;
                }
                match self.page {
                    Page::Home => self.home(ui),
                    Page::Audio => self.audio(ui),
                    Page::Mic => self.mic(ui),
                    Page::Camera => self.camera(ui),
                    Page::Touchpad => self.touchpad(ui),
                    Page::Gamepad => self.gamepad(ui),
                    Page::Sensors => self.sensors(ui),
                    Page::Files => self.files(ui),
                    Page::Notices => self.notices(ui),
                    Page::Devices => self.devices(ui),
                }
                if !self.error.is_empty() {
                    ui.colored_label(Color32::LIGHT_RED, &self.error);
                }
            });
        });
    }
}

impl Window {
    fn phone(&self) -> Option<(String, &str)> {
        let (id, transport) = self.status.active.as_ref()?;
        let name = self.status.devices.iter().find(|d| &d.0 == id).map_or("Teléfono", |d| &d.1);
        Some((name.to_string(), transport))
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, rect: egui::Rect) {
        let painter = ui.painter().clone();
        painter.rect_filled(rect, CornerRadius::ZERO, white(7));
        painter.vline(rect.right(), rect.y_range(), Stroke::new(1.0, white(18)));
        let logo = egui::Rect::from_min_size(rect.min + egui::vec2(18.0, 24.0), egui::vec2(34.0, 34.0));
        badge(&painter, Page::Audio, ACCENT, logo);
        text(&painter, logo.right_center() + egui::vec2(12.0, 0.0), egui::Align2::LEFT_CENTER, "PhoneBridge", 17.0, TEXT);

        for (i, &(page, name, _, _, color)) in PAGES.iter().enumerate() {
            let row = egui::Rect::from_min_size(
                rect.min + egui::vec2(12.0, 80.0 + i as f32 * 40.0),
                egui::vec2(rect.width() - 24.0, 36.0),
            );
            let response = ui
                .interact(row, egui::Id::new(("nav", i)), egui::Sense::click())
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            let selected = self.page == page;
            if selected || response.hovered() {
                painter.rect_filled(row, CornerRadius::same(10), white(if selected { 24 } else { 12 }));
            }
            let tone = if selected { color } else { MUTED };
            icon(&painter, page, row.left_center() + egui::vec2(20.0, 0.0), 19.0, tone);
            let label = if selected { TEXT } else { MUTED };
            text(&painter, row.left_center() + egui::vec2(40.0, 0.0), egui::Align2::LEFT_CENTER, name, 14.0, label);
            if response.clicked() {
                self.page = page;
            }
        }

        let dot = rect.left_bottom() + egui::vec2(22.0, -40.0);
        let (color, title, detail) = match self.phone() {
            Some((name, transport)) => (ACCENT, name, transport.to_string()),
            None => (MUTED, "Sin teléfono".into(), self.status.ip.clone()),
        };
        painter.circle_filled(dot, 4.0, color);
        text(&painter, dot + egui::vec2(14.0, -8.0), egui::Align2::LEFT_CENTER, &title, 13.0, TEXT);
        text(&painter, dot + egui::vec2(14.0, 10.0), egui::Align2::LEFT_CENTER, &detail, 11.5, MUTED);
    }

    fn module(&self, name: &str) -> (bool, bool) {
        self.status.modules.iter().find(|m| m.0 == name).map_or((false, false), |m| (m.1, m.2))
    }

    fn summary(&self, page: Page, module: &str) -> (&'static str, bool) {
        if page == Page::Audio {
            let on = self.status.default_sink == sink();
            return (if on { "Sonando en el teléfono" } else { "Sonando en este PC" }, on);
        }
        match self.module(module) {
            (false, _) => ("Sin permiso", false),
            (true, true) => ("En uso", true),
            (true, false) => ("Listo", false),
        }
    }

    fn home(&mut self, ui: &mut egui::Ui) {
        let phone = self.phone().map(|(n, t)| (n, t.to_string()));
        frosted().show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 52.0), egui::Sense::hover());
            let chip = egui::Rect::from_min_size(rect.min, egui::vec2(52.0, 52.0));
            let (title, detail, color) = match &phone {
                Some((name, t)) => (name.clone(), format!("Conectado por {t} · cifrado"), ACCENT),
                None => ("Esperando tu teléfono".into(), "Vincúlalo con un código QR".into(), MUTED),
            };
            badge(ui.painter(), Page::Devices, color, chip);
            let at = chip.right_center() + egui::vec2(16.0, 0.0);
            text(ui.painter(), at - egui::vec2(0.0, 11.0), egui::Align2::LEFT_CENTER, &title, 17.0, TEXT);
            text(ui.painter(), at + egui::vec2(0.0, 12.0), egui::Align2::LEFT_CENTER, &detail, 13.0, MUTED);
            if phone.is_none() {
                let area = egui::Rect::from_min_size(rect.right_center() - egui::vec2(112.0, 17.0), egui::vec2(112.0, 34.0));
                let button = egui::Button::new(RichText::new("Vincular").color(Color32::from_rgb(10, 24, 30))).fill(ACCENT);
                if ui.put(area, button).clicked() {
                    self.page = Page::Devices;
                }
            }
        });
        ui.add_space(16.0);

        let gap = 14.0;
        let columns = if ui.available_width() > 560.0 { 3 } else { 2 };
        ui.spacing_mut().item_spacing = egui::vec2(gap, gap);
        let width = (ui.available_width() - gap * (columns as f32 - 1.0)) / columns as f32;
        for row in PAGES[1..9].chunks(columns) {
            ui.horizontal(|ui| {
                for &(page, name, _, module, color) in row {
                    let (state, live) = self.summary(page, module);
                    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 128.0), egui::Sense::click());
                    let hover = response.hovered();
                    ui.painter().rect(
                        rect,
                        CornerRadius::same(16),
                        white(if hover { 20 } else { 10 }),
                        Stroke::new(1.0, if live { tint(color, 150) } else { white(if hover { 55 } else { 22 }) }),
                        egui::StrokeKind::Inside,
                    );
                    let chip = egui::Rect::from_min_size(rect.min + egui::vec2(16.0, 16.0), egui::vec2(40.0, 40.0));
                    badge(ui.painter(), page, color, chip);
                    let at = |dy: f32| rect.left_top() + egui::vec2(16.0, dy);
                    text(ui.painter(), at(82.0), egui::Align2::LEFT_CENTER, name, 15.5, TEXT);
                    text(ui.painter(), at(105.0), egui::Align2::LEFT_CENTER, state, 12.0, if live { color } else { MUTED });
                    if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        self.page = page;
                    }
                }
            });
        }
    }

    fn permission(&mut self, ui: &mut egui::Ui, module: &str, label: &str) {
        let (allowed, in_use) = self.module(module);
        glass(ui, "Permiso", |ui| {
            if switch(ui, label, allowed) {
                request(&format!("allow {module} {}", !allowed as u8));
                self.updated = None;
            }
            if in_use && allowed {
                ui.label(RichText::new("En uso ahora").color(Color32::from_rgb(251, 113, 133)));
            }
        });
    }

    fn audio(&mut self, ui: &mut egui::Ui) {
        if self.status.windows {
            self.windows_output(ui);
        } else {
            let sink = sink();
            let routed = self.status.default_sink == sink;
            glass(ui, "Salida de sonido", |ui| {
                if switch(ui, "Enviar el sonido del PC al teléfono", routed) {
                    if let Err(e) = platform::route(!routed, &sink, &mut self.previous_sink) {
                        self.error = e;
                    }
                    self.updated = None;
                }
                note(ui, "También puedes elegir «PhoneBridge» en el control de volumen.");
            });
        }
        glass(ui, "En el teléfono", |ui| {
            note(ui, "Conecta allí tus audífonos Bluetooth y elige la calidad en la página Audio de la app.");
        });
    }

    fn windows_output(&mut self, ui: &mut egui::Ui) {
        let (outputs, chosen) = (self.status.outputs.clone(), self.status.chosen.clone());
        let capturing = self.status.capturing.clone();
        glass(ui, "Salida que se envía al teléfono", |ui| {
            let label = if chosen.is_empty() { "La predeterminada de Windows" } else { &chosen };
            egui::ComboBox::from_id_salt("output").selected_text(label).width(360.0).show_ui(ui, |ui| {
                let options = std::iter::once((String::new(), "La predeterminada de Windows".to_string()))
                    .chain(outputs.iter().map(|o| (o.clone(), o.clone())));
                for (value, name) in options {
                    if ui.selectable_label(chosen == value, name).clicked() {
                        request(&format!("output {value}"));
                        self.updated = None;
                    }
                }
            });
            if !capturing.is_empty() {
                note(ui, &format!("Enviando ahora: {capturing}"));
            }
            if ui.button("Abrir los ajustes de sonido de Windows").clicked() {
                let _ = platform::command(std::path::Path::new("explorer")).arg("ms-settings:sound").spawn();
            }
        });
        glass(ui, "Un altavoz propio para PhoneBridge", |ui| {
            note(ui, "Para no depender de la salida de audífonos, instala un altavoz virtual (una sola vez),");
            note(ui, "elígelo como salida en Windows y el sonido irá solo al teléfono.");
            ui.hyperlink_to("Descargar VB-CABLE", "https://vb-audio.com/Cable/");
        });
    }

    fn mic(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "mic", "Permitir usar el micrófono del teléfono");
        let source = if self.status.windows { "CABLE Output (requiere VB-CABLE)" } else { "PhoneBridge-Microfono" };
        glass(ui, "Cómo usarlo", |ui| {
            note(ui, "1. En la app abre Micrófono y pulsa Activar.");
            note(ui, &format!("2. En tu programa elige «{source}»."));
        });
    }

    fn camera(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "camera", "Permitir usar la cámara del teléfono");
        let device = self.status.webcam.clone();
        let windows = self.status.windows;
        glass(ui, "Webcam virtual", |ui| {
            if windows && device.is_empty() {
                warning(ui, "Se instala con el instalador de PhoneBridge; la versión portable no la incluye.");
            } else if windows {
                note(ui, "Elige «PhoneBridge» como cámara y activa la cámara en la app.");
            } else if device.is_empty() {
                warning(ui, "Falta prepararla (una sola vez). En una terminal:");
                if let Some(path) = platform::camera_script() {
                    let command = format!("sudo \"{}\"", path.display());
                    ui.label(RichText::new(&command).monospace().size(12.0));
                    if ui.button("Copiar comando").clicked() {
                        ui.ctx().copy_text(command);
                    }
                }
            } else {
                note(ui, &format!("Lista en {device}. Elige «PhoneBridge» como cámara."));
            }
        });
    }

    fn touchpad(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "input", "Permitir que el teléfono controle teclado y ratón");
        let ready = self.status.uinput;
        glass(ui, "Gestos", |ui| {
            if !ready {
                warning(ui, "No hay acceso para simular teclado y ratón (en Linux: /dev/uinput).");
            }
            note(ui, "Un dedo mueve el cursor y un toque hace clic.");
            note(ui, "Dos dedos: clic derecho o desplazamiento.");
            note(ui, "En Linux el texto se escribe según la distribución de teclado español.");
        });
    }

    fn gamepad(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "input", "Permitir teclado, ratón y mando desde el teléfono");
        let (ready, windows) = (self.status.gamepad && self.status.uinput, self.status.windows);
        glass(ui, "Mando virtual", |ui| {
            if ready {
                note(ui, "Listo. Los juegos lo verán como un mando Xbox 360.");
            } else if windows {
                warning(ui, "Falta el controlador ViGEmBus (una sola vez).");
                ui.hyperlink_to("Descargar ViGEmBus", "https://github.com/nefarius/ViGEmBus/releases/latest");
            } else {
                warning(ui, "No hay acceso a /dev/uinput.");
            }
        });
        glass(ui, "Cómo usarlo", |ui| {
            note(ui, "1. Empareja el mando con el teléfono por Bluetooth.");
            note(ui, "2. En la app abre Mando y déjala en pantalla mientras juegas.");
        });
    }

    fn sensors(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "sensors", "Recibir los sensores del teléfono");
        let values = self.status.sensors.clone();
        glass(ui, "Lecturas en vivo", |ui| {
            if values.is_empty() {
                note(ui, "Activa el envío en la página Sensores de la app.");
            }
            for part in values.split('|').filter(|p| !p.is_empty()) {
                ui.label(RichText::new(part.trim()).monospace().size(15.0));
            }
        });
        glass(ui, "Para otros programas", |ui| {
            note(ui, &format!("Las lecturas se reenvían por UDP a 127.0.0.1:{}", port() + 1));
        });
    }

    fn files(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "files", "Permitir el intercambio de archivos");
        // Soltar archivos sobre la ventana los envía.
        for file in ui.input(|i| i.raw.dropped_files.clone()) {
            request(&format!("send {}", file.path().display()));
            self.updated = None;
        }
        self.drop_zone(ui);
        ui.add_space(14.0);
        if !self.status.transfer.is_empty() {
            warning(ui, &self.status.transfer);
            ui.add_space(10.0);
        }
        self.transfers(ui);
        let folder = platform::downloads();
        glass(ui, "Recibidos del teléfono", |ui| {
            note(ui, &format!("Se guardan en {}", folder.display()));
            if ui.button("Abrir la carpeta").clicked() {
                let _ = fs::create_dir_all(&folder);
                platform::open(&folder);
            }
        });
    }

    /// Zona grande para elegir (o soltar) lo que se envía al teléfono.
    fn drop_zone(&mut self, ui: &mut egui::Ui) {
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 150.0), egui::Sense::click());
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        let color = Color32::from_rgb(251, 146, 60);
        let hovering = response.hovered() || ui.input(|i| !i.raw.hovered_files.is_empty());
        let connected = self.status.active.is_some();
        let painter = ui.painter();
        painter.rect(
            rect,
            CornerRadius::same(18),
            tint(color, if hovering { 34 } else { 16 }),
            Stroke::new(1.5, tint(color, if hovering { 200 } else { 90 })),
            egui::StrokeKind::Inside,
        );
        let middle = rect.center();
        badge(painter, Page::Files, color, egui::Rect::from_center_size(middle - egui::vec2(0.0, 30.0), egui::vec2(46.0, 46.0)));
        let title = if platform::can_drop() {
            "Arrastra archivos aquí o haz clic para elegirlos"
        } else {
            "Haz clic para elegir archivos"
        };
        let detail = if connected { "Se envían al teléfono conectado" } else { "Conecta el teléfono para enviar" };
        text(painter, middle + egui::vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, title, 15.5, TEXT);
        text(painter, middle + egui::vec2(0.0, 40.0), egui::Align2::CENTER_CENTER, detail, 12.5, MUTED);
        if response.clicked() {
            // El diálogo se abre en otro hilo para no congelar la ventana.
            std::thread::spawn(|| {
                for path in platform::pick_files() {
                    request(&format!("send {path}"));
                }
            });
        }
    }

    fn transfers(&mut self, ui: &mut egui::Ui) {
        if self.status.files.is_empty() {
            return;
        }
        if self.status.files.iter().any(|f| f.state < 2) {
            ui.ctx().request_repaint_after(Duration::from_millis(150));
            self.updated = None;
        }
        let mut order = "";
        glass(ui, "Transferencias", |ui| {
            for f in self.status.files.iter().rev() {
                let way = if f.incoming { "Del teléfono" } else { "Al teléfono" };
                let (state, color) = match f.state {
                    0 => ("En espera".to_string(), MUTED),
                    1 => (format!("{} de {}", size(f.done), size(f.total)), ACCENT),
                    2 => (format!("Completado · {}", size(f.total)), Color32::from_rgb(52, 211, 153)),
                    _ => (format!("No se completó: {}", f.detail), Color32::from_rgb(251, 113, 133)),
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&f.name).color(TEXT));
                    if f.incoming && f.state == 2 {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Abrir").clicked() {
                                platform::open(std::path::Path::new(&f.detail));
                            }
                        });
                    }
                });
                ui.label(RichText::new(format!("{way} · {state}")).size(12.0).color(color));
                if f.state == 1 {
                    let part = f.done as f32 / f.total.max(1) as f32;
                    ui.add(egui::ProgressBar::new(part).fill(ACCENT).desired_height(8.0));
                }
                ui.add_space(10.0);
            }
            ui.horizontal(|ui| {
                if self.status.files.iter().any(|f| !f.incoming && f.state < 2) && ui.button("Cancelar envíos").clicked() {
                    order = "cancel";
                }
                if self.status.files.iter().any(|f| f.state >= 2) && ui.button("Limpiar lista").clicked() {
                    order = "clear";
                }
            });
        });
        if !order.is_empty() {
            request(order);
            self.updated = None;
        }
    }

    fn notices(&mut self, ui: &mut egui::Ui) {
        self.permission(ui, "notify", "Mostrar aquí las notificaciones del teléfono");
        glass(ui, "Activarlas en el teléfono", |ui| {
            note(ui, "En la app abre Avisos y concede el acceso a las notificaciones.");
        });
        let connected = self.status.active.is_some();
        glass(ui, "Vibración", |ui| {
            if ui.add_enabled(connected, egui::Button::new("Hacer vibrar el teléfono")).clicked() {
                request("vibrate");
            }
        });
    }

    fn devices(&mut self, ui: &mut egui::Ui) {
        let (code, fingerprint) = (self.status.code.clone(), self.status.fingerprint.clone());
        let networks = self.status.networks.clone();
        // La red principal primero; el teléfono prueba cada una.
        let mut addresses = vec![self.status.ip.clone()];
        for (_, address) in &networks {
            let ip = address.split('/').next().unwrap_or_default().to_string();
            if !addresses.contains(&ip) {
                addresses.push(ip);
            }
        }
        let link = format!("PB|{}|{}|{}", addresses.join(","), code, self.status.pin);
        glass(ui, "Vincular un teléfono", |ui| {
            ui.horizontal_wrapped(|ui| {
                qr(ui, &link);
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    note(ui, "En la app: Conexión → Escanear QR");
                    ui.add_space(14.0);
                    note(ui, "O escribe este código");
                    ui.label(RichText::new(&code).size(36.0).monospace().color(TEXT));
                    ui.add_space(10.0);
                    note(ui, "Huella de este PC");
                    ui.label(RichText::new(&fingerprint).monospace().size(13.0).color(ACCENT));
                });
            });
        });
        glass(ui, "Red", |ui| {
            if networks.is_empty() {
                warning(ui, "No hay ninguna red Wi-Fi ni cable activo. Puedes usar USB.");
            }
            for (kind, address) in &networks {
                ui.label(format!("{kind}  ·  {address}"));
            }
            note(ui, "El teléfono debe estar en el mismo router, aunque use Wi-Fi y el PC cable.");
        });
        let devices = self.status.devices.clone();
        glass(ui, "Teléfonos vinculados", |ui| {
            if devices.is_empty() {
                note(ui, "Ninguno todavía.");
            }
            for (id, name) in &devices {
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Olvidar").clicked() {
                            request(&format!("forget {id}"));
                            self.updated = None;
                        }
                    });
                });
            }
        });
        glass(ui, "Segundo plano", |ui| {
            for (entry, label) in platform::ENTRIES {
                let on = platform::entry_enabled(entry);
                if switch(ui, label, on) {
                    if let Err(e) = platform::set_entry(entry, !on) {
                        self.error = e.to_string();
                    }
                }
            }
            note(ui, "Al cerrar la ventana el servicio sigue en segundo plano.");
            if ui.button("Detener el servicio").clicked() {
                request("quit");
            }
        });
    }
}

impl Window {
    fn refresh(&mut self) {
        let mut st = Status {
            default_sink: platform::default_output(),
            ip: local_ip(),
            networks: networks(),
            ..Status::default()
        };
        if let Some(text) = request("status") {
            st.online = true;
            for line in text.lines() {
                match line.split('\t').collect::<Vec<_>>()[..] {
                    ["code", c] => st.code = c.into(),
                    ["fingerprint", f] => st.fingerprint = f.into(),
                    ["pin", p] => st.pin = p.into(),
                    ["webcam", w] => st.webcam = w.into(),
                    ["uinput", v] => st.uinput = v == "1",
                    ["gamepad", v] => st.gamepad = v == "1",
                    ["output", name] => st.outputs.push(name.into()),
                    ["chosen", name] => st.chosen = name.into(),
                    ["capturing", name] => st.capturing = name.into(),
                    ["os", v] => st.windows = v == "windows",
                    ["module", m, a, u] => st.modules.push((m.into(), a == "1", u == "1")),
                    ["sensors", v] => st.sensors = v.into(),
                    ["transfer", v] => st.transfer = v.into(),
                    ["file", incoming, state, done, total, name, detail] => st.files.push(FileRow {
                        incoming: incoming == "1",
                        state: state.parse().unwrap_or(3),
                        done: done.parse().unwrap_or(0),
                        total: total.parse().unwrap_or(0),
                        name: name.into(),
                        detail: detail.into(),
                    }),
                    ["usb", n] => st.usb = n.parse().unwrap_or(0),
                    ["active", id, t] => st.active = Some((id.into(), t.into())),
                    ["device", id, name] => st.devices.push((id.into(), name.into())),
                    _ => {}
                }
            }
        }
        self.status = st;
        self.updated = Some(Instant::now());
    }
}

/// Fondo oscuro con dos luces tenues.
fn background(painter: &egui::Painter, rect: egui::Rect) {
    painter.rect_filled(rect, CornerRadius::ZERO, Color32::from_rgb(12, 14, 23));
    let glow = |center: egui::Pos2, radius: f32, color: Color32| {
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(center, color);
        const N: u32 = 64;
        for i in 0..=N {
            let a = i as f32 / N as f32 * std::f32::consts::TAU;
            mesh.colored_vertex(center + radius * egui::vec2(a.cos(), a.sin()), Color32::TRANSPARENT);
        }
        for i in 1..=N {
            mesh.add_triangle(0, i, i + 1);
        }
        painter.add(mesh);
    };
    glow(rect.right_top() + egui::vec2(-80.0, -40.0), 520.0, Color32::from_rgba_unmultiplied(79, 70, 229, 70));
    glow(rect.left_bottom() + egui::vec2(260.0, 80.0), 460.0, Color32::from_rgba_unmultiplied(13, 148, 136, 55));
}

/// Usa Noto Sans del sistema si está instalada.
fn fonts(ctx: &egui::Context) {
    let Some(data) = [
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/TTF/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "C:\\Windows\\Fonts\\segoeui.ttf",
    ]
        .iter()
        .find_map(|p| fs::read(p).ok())
    else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("noto".into(), egui::FontData::from_owned(data).into());
    fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "noto".into());
    ctx.set_fonts(fonts);
}

pub fn run() -> eframe::Result {
    if request("status").is_none() {
        start_daemon();
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([940.0, 660.0])
            .with_min_inner_size([680.0, 580.0])
            .with_app_id("phonebridge"),
        ..Default::default()
    };
    eframe::run_native(
        "PhoneBridge",
        options,
        Box::new(|cc| {
            fonts(&cc.egui_ctx);
            let mut visuals = egui::Visuals::dark();
            visuals.override_text_color = Some(TEXT);
            for w in [&mut visuals.widgets.inactive, &mut visuals.widgets.hovered, &mut visuals.widgets.active] {
                w.corner_radius = CornerRadius::same(9);
                w.bg_stroke = Stroke::NONE;
            }
            visuals.widgets.inactive.weak_bg_fill = white(22);
            visuals.widgets.hovered.weak_bg_fill = white(40);
            cc.egui_ctx.set_visuals(visuals);
            cc.egui_ctx.all_styles_mut(|style| style.spacing.button_padding = egui::vec2(14.0, 7.0));
            Ok(Box::new(Window { status: Status::default(), updated: None, page: Page::Home, previous_sink: None, error: String::new() }))
        }),
    )
}
