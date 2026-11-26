use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::geometry::NormPoint;

/// Mouse buttons supported across platforms and backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    X1,
    X2,
}

/// Platform-independent virtual key codes tailored for desktop & game input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyCode {
    Char(char),
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Escape,
    Tab,
    Space,
    Enter,
    Backspace,
    LShift,
    RShift,
    LCtrl,
    RCtrl,
    LAlt,
    RAlt,
    Up,
    Down,
    Left,
    Right,
    /// Raw platform virtual-key / scancode fallback.
    Raw(u32),
}

impl KeyCode {
    /// Parses common human-readable key names (matching `ok-ww` hotkey conventions).
    pub fn parse(s: &str) -> Option<Self> {
        let lower = s.trim().to_ascii_lowercase();
        match lower.as_str() {
            "esc" | "escape" => Some(Self::Escape),
            "tab" => Some(Self::Tab),
            "space" => Some(Self::Space),
            "enter" | "return" => Some(Self::Enter),
            "backspace" => Some(Self::Backspace),
            "lshift" | "shift" => Some(Self::LShift),
            "rshift" => Some(Self::RShift),
            "lctrl" | "ctrl" | "control" => Some(Self::LCtrl),
            "rctrl" => Some(Self::RCtrl),
            "lalt" | "alt" => Some(Self::LAlt),
            "ralt" => Some(Self::RAlt),
            "up" => Some(Self::Up),
            "down" => Some(Self::Down),
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            "f1" => Some(Self::F1),
            "f2" => Some(Self::F2),
            "f3" => Some(Self::F3),
            "f4" => Some(Self::F4),
            "f5" => Some(Self::F5),
            "f6" => Some(Self::F6),
            "f7" => Some(Self::F7),
            "f8" => Some(Self::F8),
            "f9" => Some(Self::F9),
            "f10" => Some(Self::F10),
            "f11" => Some(Self::F11),
            "f12" => Some(Self::F12),
            _ => {
                let mut chars = lower.chars();
                let ch = chars.next()?;
                if chars.next().is_none() && ch.is_ascii_alphanumeric() {
                    Some(Self::Char(ch))
                } else {
                    None
                }
            }
        }
    }
}

/// Abstract keyboard / mouse event emitted to an [`InputSink`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InputEvent {
    MouseMove {
        pos: NormPoint,
    },
    MouseDown {
        pos: NormPoint,
        button: MouseButton,
    },
    MouseUp {
        pos: NormPoint,
        button: MouseButton,
    },
    MouseClick {
        pos: NormPoint,
        button: MouseButton,
        hold_ms: u64,
    },
    MouseDrag {
        from: NormPoint,
        to: NormPoint,
        button: MouseButton,
        duration_ms: u64,
    },
    MouseWheel {
        pos: NormPoint,
        delta: i32,
    },
    KeyDown {
        key: KeyCode,
    },
    KeyUp {
        key: KeyCode,
    },
    KeyPress {
        key: KeyCode,
        hold_ms: u64,
    },
}

/// Capabilities advertised by an [`InputSink`] backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SinkCapabilities {
    pub supports_background: bool,
    pub requires_focus: bool,
    pub is_virtual: bool,
}

/// Abstract output sink for keyboard and mouse events.
///
/// Backends may target a background window (`PostMessageW`), foreground OS input
/// (`SendInput` / `uinput` / `xdotool`), or a virtual recording/mock sink.
pub trait InputSink: Send + Sync {
    fn backend_name(&self) -> &str;
    fn capabilities(&self) -> SinkCapabilities;
    fn send_event(&self, event: &InputEvent) -> Result<()>;

    fn send_events(&self, events: &[InputEvent]) -> Result<()> {
        for ev in events {
            self.send_event(ev)?;
        }
        Ok(())
    }
}
