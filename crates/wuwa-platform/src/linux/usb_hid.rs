use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use wuwa_io::{
    InputEvent, InputSink, IoError, KeyCode, MouseButton, NormPoint, Result, SinkCapabilities,
};

/// Linux USB HID Gadget [`InputSink`] for ARM Linux / OTG SBCs (e.g. Raspberry Pi, Orange Pi).
///
/// Writes standard 8-byte USB HID Boot Keyboard reports to `kbd_device` (default `/dev/hidg0`)
/// and 6-byte absolute/relative mouse HID reports to `mouse_device` (default `/dev/hidg1`).
pub struct UsbHidGadgetSink {
    kbd_path: PathBuf,
    mouse_path: PathBuf,
    kbd_file: Mutex<Option<File>>,
    mouse_file: Mutex<Option<File>>,
    absolute_mouse: bool,
    pressed_keys: Mutex<[u8; 6]>,
    modifiers: Mutex<u8>,
    buttons: Mutex<u8>,
}

impl UsbHidGadgetSink {
    pub fn new(
        kbd_path: impl Into<PathBuf>,
        mouse_path: impl Into<PathBuf>,
        absolute_mouse: bool,
    ) -> Self {
        Self {
            kbd_path: kbd_path.into(),
            mouse_path: mouse_path.into(),
            kbd_file: Mutex::new(None),
            mouse_file: Mutex::new(None),
            absolute_mouse,
            pressed_keys: Mutex::new([0u8; 6]),
            modifiers: Mutex::new(0),
            buttons: Mutex::new(0),
        }
    }

    fn write_kbd_report(&self, mods: u8, keys: &[u8; 6]) -> Result<()> {
        let mut guard = self.kbd_file.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let f = OpenOptions::new()
                .write(true)
                .open(&self.kbd_path)
                .map_err(|e| {
                    IoError::InputFailed(format!(
                        "failed to open USB HID keyboard gadget {}: {e}",
                        self.kbd_path.display()
                    ))
                })?;
            *guard = Some(f);
        }
        let report = [
            mods, 0u8, keys[0], keys[1], keys[2], keys[3], keys[4], keys[5],
        ];
        if let Some(f) = guard.as_mut() {
            f.write_all(&report)?;
            f.flush()?;
        }
        Ok(())
    }

    fn write_mouse_report(&self, buttons: u8, pos: NormPoint, wheel: i8) -> Result<()> {
        let mut guard = self.mouse_file.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let f = OpenOptions::new()
                .write(true)
                .open(&self.mouse_path)
                .map_err(|e| {
                    IoError::InputFailed(format!(
                        "failed to open USB HID mouse gadget {}: {e}",
                        self.mouse_path.display()
                    ))
                })?;
            *guard = Some(f);
        }
        if let Some(f) = guard.as_mut() {
            if self.absolute_mouse {
                // Standard 6-byte absolute HID mouse/digitizer report: [buttons, x_lo, x_hi, y_lo, y_hi, wheel]
                let p = pos.clamped();
                let x = (p.x * 32767.0).round() as u16;
                let y = (p.y * 32767.0).round() as u16;
                let [x_lo, x_hi] = x.to_le_bytes();
                let [y_lo, y_hi] = y.to_le_bytes();
                f.write_all(&[buttons, x_lo, x_hi, y_lo, y_hi, wheel as u8])?;
            } else {
                // Standard 4-byte boot relative HID mouse report: [buttons, dx, dy, wheel]
                let dx = ((pos.x - 0.5) * 127.0).clamp(-127.0, 127.0) as i8;
                let dy = ((pos.y - 0.5) * 127.0).clamp(-127.0, 127.0) as i8;
                f.write_all(&[buttons, dx as u8, dy as u8, wheel as u8])?;
            }
            f.flush()?;
        }
        Ok(())
    }
}

impl InputSink for UsbHidGadgetSink {
    fn backend_name(&self) -> &str {
        "linux_usb_hid_gadget"
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities {
            supports_background: true,
            requires_focus: false,
            is_virtual: false,
        }
    }

    fn send_event(&self, event: &InputEvent) -> Result<()> {
        match event {
            InputEvent::MouseMove { pos } => {
                let btns = *self.buttons.lock().unwrap_or_else(|e| e.into_inner());
                self.write_mouse_report(btns, *pos, 0)
            }
            InputEvent::MouseDown { pos, button } => {
                let mut btns = self.buttons.lock().unwrap_or_else(|e| e.into_inner());
                *btns |= mouse_button_mask(*button);
                self.write_mouse_report(*btns, *pos, 0)
            }
            InputEvent::MouseUp { pos, button } => {
                let mut btns = self.buttons.lock().unwrap_or_else(|e| e.into_inner());
                *btns &= !mouse_button_mask(*button);
                self.write_mouse_report(*btns, *pos, 0)
            }
            InputEvent::MouseClick {
                pos,
                button,
                hold_ms,
            } => {
                self.send_event(&InputEvent::MouseDown {
                    pos: *pos,
                    button: *button,
                })?;
                if *hold_ms > 0 {
                    thread::sleep(Duration::from_millis(*hold_ms));
                }
                self.send_event(&InputEvent::MouseUp {
                    pos: *pos,
                    button: *button,
                })
            }
            InputEvent::MouseDrag {
                from,
                to,
                button,
                duration_ms,
            } => {
                self.send_event(&InputEvent::MouseDown {
                    pos: *from,
                    button: *button,
                })?;
                let steps = (*duration_ms / 16).clamp(4, 30);
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let p =
                        NormPoint::new(from.x + (to.x - from.x) * t, from.y + (to.y - from.y) * t);
                    self.send_event(&InputEvent::MouseMove { pos: p })?;
                    thread::sleep(Duration::from_millis((*duration_ms / steps).max(1)));
                }
                self.send_event(&InputEvent::MouseUp {
                    pos: *to,
                    button: *button,
                })
            }
            InputEvent::MouseWheel { pos, delta } => {
                let btns = *self.buttons.lock().unwrap_or_else(|e| e.into_inner());
                self.write_mouse_report(btns, *pos, (*delta).clamp(-127, 127) as i8)
            }
            InputEvent::KeyDown { key } => {
                if let Some(mod_bit) = hid_modifier_bit(key) {
                    let mut mods = self.modifiers.lock().unwrap_or_else(|e| e.into_inner());
                    *mods |= mod_bit;
                    let keys = *self.pressed_keys.lock().unwrap_or_else(|e| e.into_inner());
                    return self.write_kbd_report(*mods, &keys);
                }
                let usage = hid_usage_id(key)
                    .ok_or_else(|| IoError::InvalidArgument("unmapped HID key".into()))?;
                let mut keys = self.pressed_keys.lock().unwrap_or_else(|e| e.into_inner());
                if !keys.contains(&usage)
                    && let Some(slot) = keys.iter_mut().find(|k| **k == 0)
                {
                    *slot = usage;
                }
                let mods = *self.modifiers.lock().unwrap_or_else(|e| e.into_inner());
                self.write_kbd_report(mods, &keys)
            }
            InputEvent::KeyUp { key } => {
                if let Some(mod_bit) = hid_modifier_bit(key) {
                    let mut mods = self.modifiers.lock().unwrap_or_else(|e| e.into_inner());
                    *mods &= !mod_bit;
                    let keys = *self.pressed_keys.lock().unwrap_or_else(|e| e.into_inner());
                    return self.write_kbd_report(*mods, &keys);
                }
                let usage = hid_usage_id(key)
                    .ok_or_else(|| IoError::InvalidArgument("unmapped HID key".into()))?;
                let mut keys = self.pressed_keys.lock().unwrap_or_else(|e| e.into_inner());
                for slot in keys.iter_mut() {
                    if *slot == usage {
                        *slot = 0;
                    }
                }
                let mods = *self.modifiers.lock().unwrap_or_else(|e| e.into_inner());
                self.write_kbd_report(mods, &keys)
            }
            InputEvent::KeyPress { key, hold_ms } => {
                self.send_event(&InputEvent::KeyDown { key: key.clone() })?;
                if *hold_ms > 0 {
                    thread::sleep(Duration::from_millis(*hold_ms));
                }
                self.send_event(&InputEvent::KeyUp { key: key.clone() })
            }
        }
    }
}

fn mouse_button_mask(btn: MouseButton) -> u8 {
    match btn {
        MouseButton::Left => 0x01,
        MouseButton::Right => 0x02,
        MouseButton::Middle => 0x04,
        MouseButton::X1 => 0x08,
        MouseButton::X2 => 0x10,
    }
}

fn hid_modifier_bit(key: &KeyCode) -> Option<u8> {
    match key {
        KeyCode::LCtrl => Some(0x01),
        KeyCode::LShift => Some(0x02),
        KeyCode::LAlt => Some(0x04),
        KeyCode::RCtrl => Some(0x10),
        KeyCode::RShift => Some(0x20),
        KeyCode::RAlt => Some(0x40),
        _ => None,
    }
}

/// Maps [`KeyCode`] to USB HID Usage Page 0x07 (Keyboard/Keypad) IDs.
pub fn hid_usage_id(key: &KeyCode) -> Option<u8> {
    match key {
        KeyCode::Char(c) => match c.to_ascii_lowercase() {
            'a'..='z' => Some(0x04 + (c.to_ascii_lowercase() as u8 - b'a')),
            '1'..='9' => Some(0x1E + (*c as u8 - b'1')),
            '0' => Some(0x27),
            _ => None,
        },
        KeyCode::Enter => Some(0x28),
        KeyCode::Escape => Some(0x29),
        KeyCode::Backspace => Some(0x2A),
        KeyCode::Tab => Some(0x2B),
        KeyCode::Space => Some(0x2C),
        KeyCode::F1 => Some(0x3A),
        KeyCode::F2 => Some(0x3B),
        KeyCode::F3 => Some(0x3C),
        KeyCode::F4 => Some(0x3D),
        KeyCode::F5 => Some(0x3E),
        KeyCode::F6 => Some(0x3F),
        KeyCode::F7 => Some(0x40),
        KeyCode::F8 => Some(0x41),
        KeyCode::F9 => Some(0x42),
        KeyCode::F10 => Some(0x43),
        KeyCode::F11 => Some(0x44),
        KeyCode::F12 => Some(0x45),
        KeyCode::Right => Some(0x4F),
        KeyCode::Left => Some(0x50),
        KeyCode::Down => Some(0x51),
        KeyCode::Up => Some(0x52),
        KeyCode::Raw(v) => u8::try_from(*v).ok(),
        _ => None,
    }
}
