use std::process::Command;

use wuwa_io::PixelRect;

use crate::{WUWA_PROCESS_NAME, WindowInfo};

/// Lists visible windows on Linux using `wmctrl -lpG` when running under X11/XWayland.
pub fn list_windows(filter: Option<&str>) -> Vec<WindowInfo> {
    let Ok(out) = Command::new("wmctrl").args(["-lpG"]).output() else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut results = Vec::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 8 {
            continue;
        }
        let Ok(id) = u64::from_str_radix(parts[0].trim_start_matches("0x"), 16) else {
            continue;
        };
        let pid: u32 = parts[2].parse().unwrap_or(0);
        let x: u32 = parts[3].parse().unwrap_or(0);
        let y: u32 = parts[4].parse().unwrap_or(0);
        let width: u32 = parts[5].parse().unwrap_or(0);
        let height: u32 = parts[6].parse().unwrap_or(0);
        let title = parts[8..].join(" ");
        let process_name = read_proc_comm(pid);

        if let Some(f) = filter {
            let f_low = f.to_ascii_lowercase();
            if !title.to_ascii_lowercase().contains(&f_low)
                && !process_name.to_ascii_lowercase().contains(&f_low)
            {
                continue;
            }
        }

        results.push(WindowInfo {
            id,
            title,
            class_name: String::new(),
            process_name,
            pid,
            client_rect: PixelRect {
                x,
                y,
                width,
                height,
            },
            is_minimized: false,
            is_foreground: false,
        });
    }
    results
}

fn read_proc_comm(pid: u32) -> String {
    if pid == 0 {
        return String::new();
    }
    std::fs::read_to_string(format!("/proc/{pid}/comm"))
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}

pub fn find_wuwa_window() -> Option<WindowInfo> {
    list_windows(None).into_iter().find(|w| {
        w.process_name.eq_ignore_ascii_case(WUWA_PROCESS_NAME)
            || w.title.contains("Wuthering Waves")
            || w.title.contains("鸣潮")
    })
}
