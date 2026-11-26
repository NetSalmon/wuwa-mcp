use std::ffi::c_void;
use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE,
    MAPVK_VK_TO_VSC, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, MapVirtualKeyW,
    SendInput, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_F1, VK_F2, VK_F3, VK_F4,
    VK_F5, VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_F11, VK_F12, VK_LCONTROL, VK_LEFT, VK_LMENU,
    VK_LSHIFT, VK_MENU, VK_RCONTROL, VK_RETURN, VK_RIGHT, VK_RMENU, VK_RSHIFT, VK_SHIFT, VK_SPACE,
    VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, PostMessageW, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
    SM_YVIRTUALSCREEN, WM_ACTIVATE, WM_KEYDOWN, WM_KEYUP, WM_LBUTTONDOWN, WM_LBUTTONUP,
    WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONDOWN, WM_RBUTTONUP,
};
use wuwa_io::{
    InputEvent, InputSink, IoError, KeyCode, MouseButton, NormPoint, Result, SinkCapabilities,
};

use super::window::hwnd_client_rect;

fn to_vk(key: &KeyCode) -> Option<u16> {
    match key {
        KeyCode::Char(c) => {
            let up = c.to_ascii_uppercase();
            if up.is_ascii_alphanumeric() {
                Some(up as u16)
            } else {
                None
            }
        }
        KeyCode::F1 => Some(VK_F1.0),
        KeyCode::F2 => Some(VK_F2.0),
        KeyCode::F3 => Some(VK_F3.0),
        KeyCode::F4 => Some(VK_F4.0),
        KeyCode::F5 => Some(VK_F5.0),
        KeyCode::F6 => Some(VK_F6.0),
        KeyCode::F7 => Some(VK_F7.0),
        KeyCode::F8 => Some(VK_F8.0),
        KeyCode::F9 => Some(VK_F9.0),
        KeyCode::F10 => Some(VK_F10.0),
        KeyCode::F11 => Some(VK_F11.0),
        KeyCode::F12 => Some(VK_F12.0),
        KeyCode::Escape => Some(VK_ESCAPE.0),
        KeyCode::Tab => Some(VK_TAB.0),
        KeyCode::Space => Some(VK_SPACE.0),
        KeyCode::Enter => Some(VK_RETURN.0),
        KeyCode::Backspace => Some(VK_BACK.0),
        KeyCode::LShift => Some(VK_LSHIFT.0),
        KeyCode::RShift => Some(VK_RSHIFT.0),
        KeyCode::LCtrl => Some(VK_LCONTROL.0),
        KeyCode::RCtrl => Some(VK_RCONTROL.0),
        KeyCode::LAlt => Some(VK_LMENU.0),
        KeyCode::RAlt => Some(VK_RMENU.0),
        KeyCode::Up => Some(VK_UP.0),
        KeyCode::Down => Some(VK_DOWN.0),
        KeyCode::Left => Some(VK_LEFT.0),
        KeyCode::Right => Some(VK_RIGHT.0),
        KeyCode::Raw(v) => Some(*v as u16),
    }
}

#[inline]
fn pack_lparam(x: i32, y: i32) -> LPARAM {
    let val = ((y as u32 & 0xFFFF) << 16) | (x as u32 & 0xFFFF);
    LPARAM(val as isize)
}

/// Background-capable [`InputSink`] using Win32 `PostMessageW`.
pub struct PostMessageInputSink {
    hwnd_raw: usize,
}

impl PostMessageInputSink {
    pub fn new(hwnd_id: u64) -> Self {
        Self {
            hwnd_raw: hwnd_id as usize,
        }
    }

    #[inline]
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd_raw as *mut c_void)
    }

    fn client_point(&self, pos: NormPoint) -> Result<(i32, i32)> {
        let rect = hwnd_client_rect(self.hwnd())
            .ok_or_else(|| IoError::NotFound("target window invalid".into()))?;
        let pt = pos.to_pixel(rect.width, rect.height);
        Ok((pt.x, pt.y))
    }

    fn post(&self, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Result<()> {
        unsafe {
            PostMessageW(self.hwnd(), msg, wparam, lparam)
                .map_err(|e| IoError::InputFailed(format!("PostMessageW failed: {e}")))
        }
    }
}

impl InputSink for PostMessageInputSink {
    fn backend_name(&self) -> &str {
        "win32_post_message"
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
                let (x, y) = self.client_point(*pos)?;
                self.post(WM_MOUSEMOVE, WPARAM(0), pack_lparam(x, y))
            }
            InputEvent::MouseDown { pos, button } => {
                let (x, y) = self.client_point(*pos)?;
                let _ = self.post(WM_ACTIVATE, WPARAM(1), LPARAM(0));
                let (msg, wp) = match button {
                    MouseButton::Left => (WM_LBUTTONDOWN, 0x0001),
                    MouseButton::Right => (WM_RBUTTONDOWN, 0x0002),
                    MouseButton::Middle => (WM_MBUTTONDOWN, 0x0010),
                    MouseButton::X1 | MouseButton::X2 => {
                        return Err(IoError::Unsupported(
                            "X1/X2 not supported in PostMessage".into(),
                        ));
                    }
                };
                self.post(WM_MOUSEMOVE, WPARAM(0), pack_lparam(x, y))?;
                self.post(msg, WPARAM(wp), pack_lparam(x, y))
            }
            InputEvent::MouseUp { pos, button } => {
                let (x, y) = self.client_point(*pos)?;
                let msg = match button {
                    MouseButton::Left => WM_LBUTTONUP,
                    MouseButton::Right => WM_RBUTTONUP,
                    MouseButton::Middle => WM_MBUTTONUP,
                    MouseButton::X1 | MouseButton::X2 => {
                        return Err(IoError::Unsupported(
                            "X1/X2 not supported in PostMessage".into(),
                        ));
                    }
                };
                self.post(msg, WPARAM(0), pack_lparam(x, y))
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
                let (x, y) = self.client_point(*pos)?;
                let wp = ((*delta * 120) as i16 as u16 as usize) << 16;
                // WM_MOUSEWHEEL carries screen coordinates, unlike the other mouse messages.
                let mut screen_pt = POINT { x, y };
                unsafe {
                    let _ = ClientToScreen(self.hwnd(), &mut screen_pt);
                }
                self.post(
                    WM_MOUSEWHEEL,
                    WPARAM(wp),
                    pack_lparam(screen_pt.x, screen_pt.y),
                )
            }
            InputEvent::KeyDown { key } => {
                let vk =
                    to_vk(key).ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) };
                let lp = (1usize) | ((scan as usize) << 16);
                self.post(WM_KEYDOWN, WPARAM(vk as usize), LPARAM(lp as isize))
            }
            InputEvent::KeyUp { key } => {
                let vk =
                    to_vk(key).ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) };
                let lp = (1usize) | ((scan as usize) << 16) | (1usize << 30) | (1usize << 31);
                self.post(WM_KEYUP, WPARAM(vk as usize), LPARAM(lp as isize))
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

/// Foreground [`InputSink`] using Win32 `SendInput` with hardware scancodes and virtual desktop coordinates.
pub struct SendInputSink {
    hwnd_raw: usize,
}

impl SendInputSink {
    pub fn new(hwnd_id: u64) -> Self {
        Self {
            hwnd_raw: hwnd_id as usize,
        }
    }

    #[inline]
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd_raw as *mut c_void)
    }

    fn abs_screen_coords(&self, pos: NormPoint) -> Result<(i32, i32)> {
        let rect = hwnd_client_rect(self.hwnd())
            .ok_or_else(|| IoError::NotFound("target window invalid".into()))?;
        let pt = pos.to_pixel(rect.width, rect.height);
        let mut screen_pt = POINT { x: pt.x, y: pt.y };
        unsafe {
            let _ = ClientToScreen(self.hwnd(), &mut screen_pt);
            let vx = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let vy = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let vw = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1);
            let vh = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1);
            let norm_x = ((screen_pt.x - vx) as f64 * 65535.0 / vw as f64).round() as i32;
            let norm_y = ((screen_pt.y - vy) as f64 * 65535.0 / vh as f64).round() as i32;
            Ok((norm_x, norm_y))
        }
    }

    fn send_one(&self, input: INPUT) -> Result<()> {
        let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
        if sent == 0 {
            Err(IoError::InputFailed("SendInput returned 0".into()))
        } else {
            Ok(())
        }
    }
}

impl InputSink for SendInputSink {
    fn backend_name(&self) -> &str {
        "win32_send_input"
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities {
            supports_background: false,
            requires_focus: true,
            is_virtual: false,
        }
    }

    fn send_event(&self, event: &InputEvent) -> Result<()> {
        match event {
            InputEvent::MouseMove { pos } => {
                let (dx, dy) = self.abs_screen_coords(*pos)?;
                let input = INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE
                                | MOUSEEVENTF_ABSOLUTE
                                | MOUSEEVENTF_VIRTUALDESK,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                };
                self.send_one(input)
            }
            InputEvent::MouseDown { pos, button } => {
                let (dx, dy) = self.abs_screen_coords(*pos)?;
                let flag = match button {
                    MouseButton::Left => MOUSEEVENTF_LEFTDOWN,
                    MouseButton::Right => MOUSEEVENTF_RIGHTDOWN,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEDOWN,
                    MouseButton::X1 | MouseButton::X2 => {
                        return Err(IoError::Unsupported("X1/X2 not mapped".into()));
                    }
                };
                self.send_one(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE
                                | MOUSEEVENTF_ABSOLUTE
                                | MOUSEEVENTF_VIRTUALDESK
                                | flag,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
            }
            InputEvent::MouseUp { pos, button } => {
                let (dx, dy) = self.abs_screen_coords(*pos)?;
                let flag = match button {
                    MouseButton::Left => MOUSEEVENTF_LEFTUP,
                    MouseButton::Right => MOUSEEVENTF_RIGHTUP,
                    MouseButton::Middle => MOUSEEVENTF_MIDDLEUP,
                    MouseButton::X1 | MouseButton::X2 => {
                        return Err(IoError::Unsupported("X1/X2 not mapped".into()));
                    }
                };
                self.send_one(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: 0,
                            dwFlags: MOUSEEVENTF_MOVE
                                | MOUSEEVENTF_ABSOLUTE
                                | MOUSEEVENTF_VIRTUALDESK
                                | flag,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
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
                let (dx, dy) = self.abs_screen_coords(*pos)?;
                self.send_one(INPUT {
                    r#type: INPUT_MOUSE,
                    Anonymous: INPUT_0 {
                        mi: MOUSEINPUT {
                            dx,
                            dy,
                            mouseData: (*delta * 120) as u32,
                            dwFlags: MOUSEEVENTF_MOVE
                                | MOUSEEVENTF_ABSOLUTE
                                | MOUSEEVENTF_VIRTUALDESK
                                | MOUSEEVENTF_WHEEL,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
            }
            InputEvent::KeyDown { key } => {
                let vk =
                    to_vk(key).ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
                self.send_one(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(vk),
                            wScan: scan,
                            dwFlags: KEYEVENTF_SCANCODE,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
            }
            InputEvent::KeyUp { key } => {
                let vk =
                    to_vk(key).ok_or_else(|| IoError::InvalidArgument("unsupported key".into()))?;
                let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as u16;
                self.send_one(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(vk),
                            wScan: scan,
                            dwFlags: KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                })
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

#[allow(dead_code)]
fn _keep_unused_vk_imports() -> VIRTUAL_KEY {
    let _ = (VK_SHIFT, VK_CONTROL, VK_MENU);
    VIRTUAL_KEY(0)
}
