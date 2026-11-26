use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;

use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetClientRect, GetForegroundWindow, GetWindowTextW,
    GetWindowThreadProcessId, IsIconic, IsWindowVisible,
};
use wuwa_io::PixelRect;

use crate::{WUWA_PROCESS_NAME, WUWA_WINDOW_CLASS, WindowInfo};

fn utf16_to_string(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..len])
        .to_string_lossy()
        .into_owned()
}

fn process_name_for_pid(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return String::new();
        };
        let mut buf = [0u16; 512];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buf.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(handle);
        if !ok {
            return String::new();
        }
        let full = OsString::from_wide(&buf[..size as usize])
            .to_string_lossy()
            .into_owned();
        full.rsplit('\\').next().unwrap_or(&full).to_string()
    }
}

pub fn hwnd_client_rect(hwnd: HWND) -> Option<PixelRect> {
    unsafe {
        let mut rect = RECT::default();
        if GetClientRect(hwnd, &mut rect).is_err() {
            return None;
        }
        let mut top_left = POINT {
            x: rect.left,
            y: rect.top,
        };
        let _ = ClientToScreen(hwnd, &mut top_left);
        Some(PixelRect {
            x: top_left.x.max(0) as u32,
            y: top_left.y.max(0) as u32,
            width: (rect.right - rect.left).max(0) as u32,
            height: (rect.bottom - rect.top).max(0) as u32,
        })
    }
}

struct EnumCtx {
    filter: Option<String>,
    fg: HWND,
    results: Vec<WindowInfo>,
}

unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ctx = &mut *(lparam.0 as *mut EnumCtx);

        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let title = if title_len > 0 {
            utf16_to_string(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(hwnd, &mut class_buf);
        let class_name = if class_len > 0 {
            utf16_to_string(&class_buf[..class_len as usize])
        } else {
            String::new()
        };

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let process_name = process_name_for_pid(pid);

        if let Some(ref f) = ctx.filter {
            let f_low = f.to_ascii_lowercase();
            let matched = title.to_ascii_lowercase().contains(&f_low)
                || class_name.to_ascii_lowercase().contains(&f_low)
                || process_name.to_ascii_lowercase().contains(&f_low);
            if !matched {
                return BOOL(1);
            }
        }

        let client_rect = hwnd_client_rect(hwnd).unwrap_or(PixelRect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        });

        ctx.results.push(WindowInfo {
            id: hwnd.0 as usize as u64,
            title,
            class_name,
            process_name,
            pid,
            client_rect,
            is_minimized: IsIconic(hwnd).as_bool(),
            is_foreground: hwnd == ctx.fg,
        });

        BOOL(1)
    }
}

pub fn list_windows(filter: Option<&str>) -> Vec<WindowInfo> {
    unsafe {
        let mut ctx = EnumCtx {
            filter: filter.map(|s| s.to_string()),
            fg: GetForegroundWindow(),
            results: Vec::new(),
        };
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut ctx as *mut EnumCtx as isize));
        ctx.results
    }
}

pub fn find_wuwa_window() -> Option<WindowInfo> {
    let windows = list_windows(None);
    windows.into_iter().find(|w| {
        w.process_name.eq_ignore_ascii_case(WUWA_PROCESS_NAME)
            || (w.class_name == WUWA_WINDOW_CLASS
                && (w.title.contains("Wuthering Waves") || w.title.contains("鸣潮")))
    })
}
