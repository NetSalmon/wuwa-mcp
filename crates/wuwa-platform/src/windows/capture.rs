use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::IsIconic;
use wuwa_io::{
    Frame, FramePool, FrameSource, IoError, PixelFormat, Result, SourceCapabilities, SourceKind,
    SourceMetadata,
};

use super::window::hwnd_client_rect;

const PW_CLIENTONLY: u32 = 0x0000_0001;
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;

/// Capture strategy for Windows live windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMethod {
    /// Uses `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` (works in background/occluded).
    PrintWindowRenderFull,
    /// Uses `BitBlt` from window DC (fastest, requires non-occluded window).
    BitBlt,
}

/// Windows `FrameSource` capturing the client area of a target `HWND` in native `Bgra8`.
pub struct WindowsCaptureSource {
    hwnd_raw: usize,
    title: String,
    method: CaptureMethod,
    seq: AtomicU64,
}

impl WindowsCaptureSource {
    pub fn new(hwnd_id: u64, title: impl Into<String>, method: CaptureMethod) -> Self {
        Self {
            hwnd_raw: hwnd_id as usize,
            title: title.into(),
            method,
            seq: AtomicU64::new(0),
        }
    }

    #[inline]
    fn hwnd(&self) -> HWND {
        HWND(self.hwnd_raw as *mut c_void)
    }
}

impl FrameSource for WindowsCaptureSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        let hwnd = self.hwnd();
        let rect = hwnd_client_rect(hwnd)
            .ok_or_else(|| IoError::NotFound("target window handle invalid".into()))?;
        Ok(SourceMetadata {
            backend_name: match self.method {
                CaptureMethod::PrintWindowRenderFull => "win32_print_window".into(),
                CaptureMethod::BitBlt => "win32_bitblt".into(),
            },
            description: self.title.clone(),
            width: rect.width,
            height: rect.height,
            capabilities: SourceCapabilities {
                kind: SourceKind::Window,
                supports_background: matches!(self.method, CaptureMethod::PrintWindowRenderFull),
                supports_seek: false,
                live_stream: true,
            },
        })
    }

    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame> {
        let hwnd = self.hwnd();
        unsafe {
            if IsIconic(hwnd).as_bool() {
                return Err(IoError::NotReady("target window is minimized".into()));
            }
            let rect = hwnd_client_rect(hwnd)
                .ok_or_else(|| IoError::NotFound("target window closed or invalid".into()))?;
            if rect.width == 0 || rect.height == 0 {
                return Err(IoError::NotReady("target window has zero client area".into()));
            }

            let w = rect.width;
            let h = rect.height;
            let hdc_win = GetDC(hwnd);
            if hdc_win.is_invalid() {
                return Err(IoError::CaptureFailed("GetDC failed".into()));
            }

            let hdc_mem = CreateCompatibleDC(hdc_win);
            if hdc_mem.is_invalid() {
                ReleaseDC(hwnd, hdc_win);
                return Err(IoError::CaptureFailed("CreateCompatibleDC failed".into()));
            }

            let hbm = CreateCompatibleBitmap(hdc_win, w as i32, h as i32);
            if hbm.is_invalid() {
                let _ = DeleteDC(hdc_mem);
                ReleaseDC(hwnd, hdc_win);
                return Err(IoError::CaptureFailed("CreateCompatibleBitmap failed".into()));
            }

            let old_obj = SelectObject(hdc_mem, hbm);

            let ok = match self.method {
                CaptureMethod::PrintWindowRenderFull => PrintWindow(
                    hwnd,
                    hdc_mem,
                    PRINT_WINDOW_FLAGS(PW_CLIENTONLY | PW_RENDERFULLCONTENT),
                )
                .as_bool(),
                CaptureMethod::BitBlt => BitBlt(
                    hdc_mem,
                    0,
                    0,
                    w as i32,
                    h as i32,
                    hdc_win,
                    0,
                    0,
                    SRCCOPY,
                )
                .is_ok(),
            };

            let byte_len = (w * h * 4) as usize;
            let mut data = match pool {
                Some(p) => p.acquire(byte_len),
                None => vec![0u8; byte_len],
            };
            if data.len() != byte_len {
                data.resize(byte_len, 0);
            }

            let mut bmi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w as i32,
                    // Negative height requests top-down DIB directly, avoiding a vertical flip copy.
                    biHeight: -(h as i32),
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };

            let lines = if ok {
                GetDIBits(
                    hdc_mem,
                    hbm,
                    0,
                    h,
                    Some(data.as_mut_ptr() as *mut c_void),
                    &mut bmi,
                    DIB_RGB_COLORS,
                )
            } else {
                0
            };

            SelectObject(hdc_mem, old_obj);
            let _ = DeleteObject(hbm);
            let _ = DeleteDC(hdc_mem);
            ReleaseDC(hwnd, hdc_win);

            if !ok || lines == 0 {
                if let Some(p) = pool {
                    p.release(data);
                }
                return Err(IoError::CaptureFailed(
                    "PrintWindow/BitBlt or GetDIBits failed".into(),
                ));
            }

            Ok(Frame {
                width: w,
                height: h,
                stride: w * 4,
                format: PixelFormat::Bgra8,
                timestamp: SystemTime::now(),
                sequence: self.seq.fetch_add(1, Ordering::Relaxed),
                data,
            })
        }
    }
}
