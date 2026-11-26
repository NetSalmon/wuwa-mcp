use std::process::Command;

use wuwa_io::{
    InputEvent, InputSink, IoError, KeyCode, MouseButton, Result, SinkCapabilities,
};

use super::window::list_windows;

/// Linux [`InputSink`] using `xdotool` when running under X11/XWayland.
///
/// Native `uinput`/`evdev` support can be added behind this same [`InputSink`] trait.
pub struct LinuxInputSink {
    window_id: u64,
}

impl LinuxInputSink {
    pub fn new(window_id: u64) -> Self {
        Self { window_id }
    }

    fn key_name(key: &KeyCode) -> Option<String> {
        Some(match key {
            KeyCode::Char(c) => c.to_string(),
            KeyCode::F1 => "F1".into(),
            KeyCode::F2 => "F2".into(),
            KeyCode::F3 => "F3".into(),
            KeyCode::F4 => "F4".into(),
            KeyCode::F5 => "F5".into(),
            KeyCode::F6 => "F6".into(),
            KeyCode::F7 => "F7".into(),
            KeyCode::F8 => "F8".into(),
            KeyCode::F9 => "F9".into(),
            KeyCode::F10 => "F10".into(),
            KeyCode::F11 => "F11".into(),
            KeyCode::F12 => "F12".into(),
            KeyCode::Escape => "Escape".into(),
            KeyCode::Tab => "Tab".into(),
            KeyCode::Space => "space".into(),
            KeyCode::Enter => "Return".into(),
            KeyCode::Backspace => "BackSpace".into(),
            KeyCode::LShift => "Shift_L".into(),
            KeyCode::RShift => "Shift_R".into(),
            KeyCode::LCtrl => "Control_L".into(),
            KeyCode::RCtrl => "Control_R".into(),
            KeyCode::LAlt => "Alt_L".into(),
            KeyCode::RAlt => "Alt_R".into(),
            KeyCode::Up => "Up".into(),
            KeyCode::Down => "Down".into(),
            KeyCode::Left => "Left".into(),
            KeyCode::Right => "Right".into(),
            KeyCode::Raw(_) => return None,
        })
    }

    fn run_xdotool(&self, args: &[&str]) -> Result<()> {
        let out = Command::new("xdotool").args(args).output().map_err(|_| {
            IoError::Unsupported(
                "Linux input requires `xdotool` (X11) or future `uinput` backend".into(),
            )
        })?;
        if !out.status.success() {
            return Err(IoError::InputFailed(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(())
    }

    fn window_dims(&self) -> Result<(u32, u32)> {
        let win = list_windows(None)
            .into_iter()
            .find(|w| w.id == self.window_id)
            .ok_or_else(|| IoError::NotFound(format!("window 0x{:x} not found", self.window_id)))?;
        Ok((win.client_rect.width, win.client_rect.height))
    }
}

impl InputSink for LinuxInputSink {
    fn backend_name(&self) -> &str {
        "linux_xdotool"
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities {
            supports_background: true,
            requires_focus: false,
            is_virtual: false,
        }
    }

    fn send_event(&self, event: &InputEvent) -> Result<()> {
        let wid = self.window_id.to_string();
        match event {
            InputEvent::MouseMove { pos } => {
                let (w, h) = self.window_dims()?;
                let pt = pos.to_pixel(w, h);
                self.run_xdotool(&[
                    "mousemove",
                    "--window",
                    &wid,
                    &pt.x.to_string(),
                    &pt.y.to_string(),
                ])
            }
            InputEvent::MouseClick { pos, button, .. } => {
                let (w, h) = self.window_dims()?;
                let pt = pos.to_pixel(w, h);
                let btn = match button {
                    MouseButton::Left => "1",
                    MouseButton::Middle => "2",
                    MouseButton::Right => "3",
                    MouseButton::X1 => "8",
                    MouseButton::X2 => "9",
                };
                self.run_xdotool(&[
                    "mousemove",
                    "--window",
                    &wid,
                    &pt.x.to_string(),
                    &pt.y.to_string(),
                    "click",
                    "--window",
                    &wid,
                    btn,
                ])
            }
            InputEvent::KeyDown { key } => {
                let name = Self::key_name(key)
                    .ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                self.run_xdotool(&["keydown", "--window", &wid, &name])
            }
            InputEvent::KeyUp { key } => {
                let name = Self::key_name(key)
                    .ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                self.run_xdotool(&["keyup", "--window", &wid, &name])
            }
            InputEvent::KeyPress { key, .. } => {
                let name = Self::key_name(key)
                    .ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                self.run_xdotool(&["key", "--window", &wid, &name])
            }
            _ => Err(IoError::Unsupported(
                "event type not supported by linux_xdotool backend".into(),
            )),
        }
    }
}
