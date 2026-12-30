//! Ratón y teclado virtuales (uinput). El texto se traduce según la distribución "es".

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode as A, AttributeSet, BusType, EventType, InputEvent, InputId, KeyCode as K,
    RelativeAxisCode as R, UinputAbsSetup,
};
use std::io;

use super::super::daemon::Pad;

pub struct Input {
    device: VirtualDevice,
    held: Vec<K>,
    /// Mando virtual; se crea al recibir el primer estado.
    pad: Option<VirtualDevice>,
}

const LETTERS: [K; 26] = [
    K::KEY_A, K::KEY_B, K::KEY_C, K::KEY_D, K::KEY_E, K::KEY_F, K::KEY_G, K::KEY_H, K::KEY_I,
    K::KEY_J, K::KEY_K, K::KEY_L, K::KEY_M, K::KEY_N, K::KEY_O, K::KEY_P, K::KEY_Q, K::KEY_R,
    K::KEY_S, K::KEY_T, K::KEY_U, K::KEY_V, K::KEY_W, K::KEY_X, K::KEY_Y, K::KEY_Z,
];
const DIGITS: [K; 10] = [
    K::KEY_0, K::KEY_1, K::KEY_2, K::KEY_3, K::KEY_4, K::KEY_5, K::KEY_6, K::KEY_7, K::KEY_8, K::KEY_9,
];

fn named(name: &str) -> Option<K> {
    Some(match name {
        "enter" => K::KEY_ENTER,
        "backspace" => K::KEY_BACKSPACE,
        "tab" => K::KEY_TAB,
        "esc" => K::KEY_ESC,
        "up" => K::KEY_UP,
        "down" => K::KEY_DOWN,
        "left" => K::KEY_LEFT,
        "right" => K::KEY_RIGHT,
        "playpause" => K::KEY_PLAYPAUSE,
        "next" => K::KEY_NEXTSONG,
        "previous" => K::KEY_PREVIOUSSONG,
        "volup" => K::KEY_VOLUMEUP,
        "voldown" => K::KEY_VOLUMEDOWN,
        _ => return None,
    })
}

/// Teclas (modificadores primero) que producen un carácter en un teclado español.
fn keys_for(c: char) -> Vec<Vec<K>> {
    let shift = K::KEY_LEFTSHIFT;
    let altgr = K::KEY_RIGHTALT;
    if c.is_ascii_alphabetic() {
        let key = LETTERS[(c.to_ascii_lowercase() as u8 - b'a') as usize];
        return vec![if c.is_ascii_uppercase() { vec![shift, key] } else { vec![key] }];
    }
    if let Some(d) = c.to_digit(10) {
        return vec![vec![DIGITS[d as usize]]];
    }
    // Vocales acentuadas: tecla muerta y luego la vocal.
    for (accented, plain) in "áéíóúÁÉÍÓÚ".chars().zip("aeiouAEIOU".chars()) {
        if c == accented {
            let mut keys = vec![vec![K::KEY_APOSTROPHE]];
            keys.extend(keys_for(plain));
            return keys;
        }
    }
    let combo = match c {
        ' ' => vec![K::KEY_SPACE],
        '\n' => vec![K::KEY_ENTER],
        'ñ' => vec![K::KEY_SEMICOLON],
        'Ñ' => vec![shift, K::KEY_SEMICOLON],
        ',' => vec![K::KEY_COMMA],
        ';' => vec![shift, K::KEY_COMMA],
        '.' => vec![K::KEY_DOT],
        ':' => vec![shift, K::KEY_DOT],
        '-' => vec![K::KEY_SLASH],
        '_' => vec![shift, K::KEY_SLASH],
        '!' => vec![shift, K::KEY_1],
        '|' => vec![altgr, K::KEY_1],
        '"' => vec![shift, K::KEY_2],
        '@' => vec![altgr, K::KEY_2],
        '#' => vec![altgr, K::KEY_3],
        '$' => vec![shift, K::KEY_4],
        '%' => vec![shift, K::KEY_5],
        '&' => vec![shift, K::KEY_6],
        '/' => vec![shift, K::KEY_7],
        '(' => vec![shift, K::KEY_8],
        ')' => vec![shift, K::KEY_9],
        '=' => vec![shift, K::KEY_0],
        '\'' => vec![K::KEY_MINUS],
        '?' => vec![shift, K::KEY_MINUS],
        '¡' => vec![K::KEY_EQUAL],
        '¿' => vec![shift, K::KEY_EQUAL],
        '+' => vec![K::KEY_RIGHTBRACE],
        '*' => vec![shift, K::KEY_RIGHTBRACE],
        '[' => vec![altgr, K::KEY_LEFTBRACE],
        ']' => vec![altgr, K::KEY_RIGHTBRACE],
        '{' => vec![altgr, K::KEY_APOSTROPHE],
        '}' => vec![altgr, K::KEY_BACKSLASH],
        '\\' => vec![altgr, K::KEY_GRAVE],
        '<' => vec![K::KEY_102ND],
        '>' => vec![shift, K::KEY_102ND],
        _ => return Vec::new(),
    };
    vec![combo]
}

/// Botones con la misma asignación que el controlador xpad de un mando Xbox 360.
const PAD_BUTTONS: [(u16, K); 11] = [
    (0x1000, K::BTN_SOUTH),
    (0x2000, K::BTN_EAST),
    (0x4000, K::BTN_NORTH),
    (0x8000, K::BTN_WEST),
    (0x0100, K::BTN_TL),
    (0x0200, K::BTN_TR),
    (0x0020, K::BTN_SELECT),
    (0x0010, K::BTN_START),
    (0x0400, K::BTN_MODE),
    (0x0040, K::BTN_THUMBL),
    (0x0080, K::BTN_THUMBR),
];

fn new_pad() -> io::Result<VirtualDevice> {
    let mut keys = AttributeSet::<K>::new();
    for (_, key) in PAD_BUTTONS {
        keys.insert(key);
    }
    let mut builder = VirtualDevice::builder()?
        .name("PhoneBridge Gamepad")
        // Identificador de un mando Xbox 360: los juegos lo reconocen sin configurar.
        .input_id(InputId::new(BusType::BUS_USB, 0x045e, 0x028e, 0x0110))
        .with_keys(&keys)?;
    for (axis, min, max) in [
        (A::ABS_X, -32768, 32767),
        (A::ABS_Y, -32768, 32767),
        (A::ABS_RX, -32768, 32767),
        (A::ABS_RY, -32768, 32767),
        (A::ABS_Z, 0, 255),
        (A::ABS_RZ, 0, 255),
        (A::ABS_HAT0X, -1, 1),
        (A::ABS_HAT0Y, -1, 1),
    ] {
        builder = builder.with_absolute_axis(&UinputAbsSetup::new(axis, AbsInfo::new(0, min, max, 0, 0, 0)))?;
    }
    builder.build()
}

impl Input {
    pub fn new() -> io::Result<Self> {
        let mut keys = AttributeSet::<K>::new();
        for code in 1..=248 {
            keys.insert(K::new(code));
        }
        for button in [K::BTN_LEFT, K::BTN_RIGHT, K::BTN_MIDDLE] {
            keys.insert(button);
        }
        let mut axes = AttributeSet::<R>::new();
        for axis in [R::REL_X, R::REL_Y, R::REL_WHEEL] {
            axes.insert(axis);
        }
        let device = VirtualDevice::builder()?
            .name("PhoneBridge")
            .with_keys(&keys)?
            .with_relative_axes(&axes)?
            .build()?;
        Ok(Self { device, held: Vec::new(), pad: None })
    }

    fn key(&mut self, key: K, down: bool) {
        let _ = self.device.emit(&[InputEvent::new(EventType::KEY.0, key.0, down as i32)]);
    }

    fn tap(&mut self, combo: &[K]) {
        for &k in combo {
            self.key(k, true);
        }
        for &k in combo.iter().rev() {
            self.key(k, false);
        }
    }

    /// "M dx dy" | "B l|r|m 0|1" | "S pasos" | "K nombre" | "T texto"
    pub fn apply(&mut self, event: &str) {
        let Some((kind, rest)) = event.split_once(' ') else { return };
        let number = |s: &str| s.parse::<i32>().unwrap_or(0).clamp(-500, 500);
        let rel = |axis: R, v: i32| InputEvent::new(EventType::RELATIVE.0, axis.0, v);
        match kind {
            "M" => {
                if let Some((x, y)) = rest.split_once(' ') {
                    let _ = self.device.emit(&[rel(R::REL_X, number(x)), rel(R::REL_Y, number(y))]);
                }
            }
            "S" => {
                let _ = self.device.emit(&[rel(R::REL_WHEEL, number(rest))]);
            }
            "B" => {
                let Some((button, state)) = rest.split_once(' ') else { return };
                let key = match button {
                    "l" => K::BTN_LEFT,
                    "r" => K::BTN_RIGHT,
                    _ => K::BTN_MIDDLE,
                };
                self.held.retain(|k| *k != key);
                if state == "1" {
                    self.held.push(key);
                }
                self.key(key, state == "1");
            }
            "K" => {
                if let Some(k) = named(rest) {
                    self.tap(&[k]);
                }
            }
            "G" => {
                if let Some(state) = Pad::parse(rest) {
                    self.gamepad(&state);
                }
            }
            "T" => {
                for combo in rest.chars().take(200).flat_map(keys_for) {
                    self.tap(&combo);
                }
            }
            _ => {}
        }
    }

    fn gamepad(&mut self, state: &Pad) {
        if self.pad.is_none() {
            self.pad = new_pad().map_err(|e| eprintln!("Sin mando virtual: {e}")).ok();
        }
        let Some(pad) = self.pad.as_mut() else { return };
        let bit = |mask: u16| (state.buttons & mask != 0) as i32;
        let mut events: Vec<_> = PAD_BUTTONS
            .iter()
            .map(|&(mask, key)| InputEvent::new(EventType::KEY.0, key.0, bit(mask)))
            .collect();
        let [lx, ly, rx, ry] = state.sticks.map(i32::from);
        // En Linux el eje vertical crece hacia abajo.
        for (axis, value) in [
            (A::ABS_X, lx),
            (A::ABS_Y, (-ly).min(32767)),
            (A::ABS_RX, rx),
            (A::ABS_RY, (-ry).min(32767)),
            (A::ABS_Z, state.triggers[0] as i32),
            (A::ABS_RZ, state.triggers[1] as i32),
            (A::ABS_HAT0X, bit(0x8) - bit(0x4)),
            (A::ABS_HAT0Y, bit(0x2) - bit(0x1)),
        ] {
            events.push(InputEvent::new(EventType::ABSOLUTE.0, axis.0, value));
        }
        let _ = pad.emit(&events);
    }

    /// Suelta los botones que quedaran pulsados al perderse la conexión.
    pub fn release(&mut self) {
        for key in std::mem::take(&mut self.held) {
            self.key(key, false);
        }
        // Al destruirlo, el sistema da por desconectado el mando.
        self.pad = None;
    }
}
