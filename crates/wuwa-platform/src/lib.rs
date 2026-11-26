//! Platform-specific and virtual `FrameSource` / `InputSink` implementations.
//!
//! - **Windows** (`cfg(windows)`): Window discovery, `PrintWindow`/`BitBlt` background capture,
//!   `PostMessageW` background input, and `SendInput` foreground input.
//! - **Linux** (`cfg(target_os = "linux")`): Foundational window/capture/input abstractions
//!   and external tool / pipe backends.
//! - **Cross-platform media & virtual**: [`ImageFileSource`], [`FrameSequenceSource`],
//!   [`VideoPipeSource`], and [`MockInputSink`].

pub mod dual;
pub mod media;

#[cfg(windows)]
pub mod windows;

#[cfg(target_os = "linux")]
pub mod linux;

use serde::{Deserialize, Serialize};
use wuwa_io::PixelRect;

/// Summary of an OS window discovered by platform backends.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: u64,
    pub title: String,
    pub class_name: String,
    pub process_name: String,
    pub pid: u32,
    pub client_rect: PixelRect,
    pub is_minimized: bool,
    pub is_foreground: bool,
}

/// Default Wuthering Waves window matching criteria.
pub const WUWA_PROCESS_NAME: &str = "Client-Win64-Shipping.exe";
pub const WUWA_WINDOW_CLASS: &str = "UnrealWindow";

/// Opt this process into per-monitor DPI awareness.
///
/// Must run before the first window/GDI call. Without it Windows virtualizes
/// `GetClientRect`, `PrintWindow`, `ClientToScreen`, and `SendInput` into
/// logical units on a scaled display (150% here), so a capture takes only the
/// top-left 1/1.5 of the window and every normalized click lands short of its
/// target. The game renders in physical pixels, so we must measure and capture
/// in physical pixels too.
#[cfg(windows)]
pub fn init_dpi_awareness() {
    // `::windows` — the sibling `windows` backend module shadows the crate name.
    use ::windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    unsafe {
        // Fails only on Windows < 10 1703, where measurement stays virtualized;
        // surface that rather than silently cropping captures.
        if let Err(err) = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
        {
            tracing::warn!(%err, "per-monitor DPI awareness unavailable; coordinates may scale");
        }
    }
}

#[cfg(not(windows))]
pub fn init_dpi_awareness() {}

/// Lists matching windows on the current OS.
pub fn list_windows(filter: Option<&str>) -> Vec<WindowInfo> {
    #[cfg(windows)]
    {
        windows::window::list_windows(filter)
    }
    #[cfg(target_os = "linux")]
    {
        linux::window::list_windows(filter)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = filter;
        Vec::new()
    }
}

/// Finds the primary Wuthering Waves game window on the current OS.
pub fn find_wuwa_window() -> Option<WindowInfo> {
    #[cfg(windows)]
    {
        windows::window::find_wuwa_window()
    }
    #[cfg(target_os = "linux")]
    {
        linux::window::find_wuwa_window()
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        None
    }
}

/// Finds an open remote desktop client window (Moonlight, Parsec, RustDesk, VNC, RDP)
/// for soft-link dual-machine control.
pub fn find_remote_desktop_window() -> Option<WindowInfo> {
    const HINTS: &[&str] = &[
        "moonlight",
        "parsec",
        "rustdesk",
        "vnc",
        "remmina",
        "xfreerdp",
        "mstsc",
        "远程桌面",
    ];
    list_windows(None).into_iter().find(|w| {
        let title = w.title.to_ascii_lowercase();
        let proc_name = w.process_name.to_ascii_lowercase();
        HINTS
            .iter()
            .any(|h| title.contains(h) || proc_name.contains(h))
    })
}
