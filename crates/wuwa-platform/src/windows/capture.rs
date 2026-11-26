//! Live window capture backends.
//!
//! `PrintWindow(PW_RENDERFULLCONTENT)` asks the game to re-render into our DC, so it
//! keeps working while the window is occluded — but some titles answer it only in
//! some states, and a few return `TRUE` with an all-black bitmap. `ScreenRegion`
//! copies the composed desktop pixels instead: it always reflects what the user
//! sees, at the cost of needing a visible, unobscured window.
//!
//! [`CaptureMethod::Auto`] tries `PrintWindow` first and falls back to the screen
//! copy when the window is in the foreground, so a single configured source keeps
//! working across both situations.

use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ROP_CODE, ReleaseDC, SRCCOPY,
    SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, IsIconic};
use wuwa_io::{
    Frame, FramePool, FrameSource, IoError, PixelFormat, Result, SourceCapabilities, SourceKind,
    SourceMetadata,
};

use super::window::hwnd_client_rect;

const PW_CLIENTONLY: u32 = 0x0000_0001;
const PW_RENDERFULLCONTENT: u32 = 0x0000_0002;
/// Ask BitBlt to include layered/composited content (DWM surfaces).
const CAPTUREBLT: u32 = 0x4000_0000;

/// Capture strategy for Windows live windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMethod {
    /// Prefer `PrintWindow`, fall back to the screen copy when it fails or comes
    /// back blank and the window is in the foreground.
    Auto,
    /// Uses `PrintWindow(PW_CLIENTONLY | PW_RENDERFULLCONTENT)` (works in background/occluded).
    PrintWindowRenderFull,
    /// Uses `BitBlt` from window DC (fastest, requires non-occluded window).
    BitBlt,
    /// Copies the composed desktop pixels over the client area. Sees UI layers
    /// that `PrintWindow` omits, but the window must be on screen and unobscured.
    ScreenRegion,
}

impl CaptureMethod {
    fn backend_name(self) -> &'static str {
        match self {
            CaptureMethod::Auto => "win32_auto",
            CaptureMethod::PrintWindowRenderFull => "win32_print_window",
            CaptureMethod::BitBlt => "win32_bitblt",
            CaptureMethod::ScreenRegion => "win32_screen",
        }
    }

    /// Label used in diagnostics.
    fn label(self) -> &'static str {
        match self {
            CaptureMethod::Auto => "auto",
            CaptureMethod::PrintWindowRenderFull => "PrintWindow",
            CaptureMethod::BitBlt => "BitBlt(window)",
            CaptureMethod::ScreenRegion => "BitBlt(screen)",
        }
    }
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

    /// Methods to try, in order. Falling back to a screen copy while the window is
    /// not in the foreground would silently capture whatever covers it.
    fn attempts(&self, hwnd: HWND) -> Vec<CaptureMethod> {
        match self.method {
            CaptureMethod::Auto => {
                let mut list = vec![CaptureMethod::PrintWindowRenderFull];
                if unsafe { GetForegroundWindow() } == hwnd {
                    list.push(CaptureMethod::ScreenRegion);
                }
                list
            }
            method => vec![method],
        }
    }
}

impl FrameSource for WindowsCaptureSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        let hwnd = self.hwnd();
        let rect = hwnd_client_rect(hwnd)
            .ok_or_else(|| IoError::NotFound("target window handle invalid".into()))?;
        Ok(SourceMetadata {
            backend_name: self.method.backend_name().into(),
            description: self.title.clone(),
            width: rect.width,
            height: rect.height,
            capabilities: SourceCapabilities {
                kind: SourceKind::Window,
                // Auto can serve occluded windows through PrintWindow.
                supports_background: matches!(
                    self.method,
                    CaptureMethod::Auto | CaptureMethod::PrintWindowRenderFull
                ),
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
                return Err(IoError::NotReady(
                    "target window has zero client area".into(),
                ));
            }

            let mut last_error: Option<IoError> = None;
            for method in self.attempts(hwnd) {
                match capture_once(hwnd, method, &rect, pool) {
                    Ok(Some(mut frame)) => {
                        frame.sequence = self.seq.fetch_add(1, Ordering::Relaxed);
                        return Ok(frame);
                    }
                    Ok(None) => {
                        last_error = Some(IoError::CaptureFailed(format!(
                            "{} returned an all-black frame (the game may still be rendering)",
                            method.label()
                        )));
                    }
                    Err(err) => last_error = Some(err),
                }
            }

            Err(last_error
                .unwrap_or_else(|| IoError::CaptureFailed("no capture backend available".into())))
        }
    }
}

/// Performs one capture attempt. `Ok(None)` means the backend reported success but
/// produced no usable pixels, which some games do while their swapchain is reset.
unsafe fn capture_once(
    hwnd: HWND,
    method: CaptureMethod,
    rect: &wuwa_io::PixelRect,
    pool: Option<&FramePool>,
) -> Result<Option<Frame>> {
    let w = rect.width;
    let h = rect.height;
    unsafe {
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
            return Err(IoError::CaptureFailed(
                "CreateCompatibleBitmap failed".into(),
            ));
        }

        let old_obj = SelectObject(hdc_mem, hbm);

        let ok = match method {
            CaptureMethod::Auto => false,
            CaptureMethod::PrintWindowRenderFull => PrintWindow(
                hwnd,
                hdc_mem,
                PRINT_WINDOW_FLAGS(PW_CLIENTONLY | PW_RENDERFULLCONTENT),
            )
            .as_bool(),
            CaptureMethod::BitBlt => {
                BitBlt(hdc_mem, 0, 0, w as i32, h as i32, hdc_win, 0, 0, SRCCOPY).is_ok()
            }
            CaptureMethod::ScreenRegion => {
                // Composed desktop pixels at the client's screen position.
                let null = HWND(std::ptr::null_mut());
                let hdc_screen = GetDC(null);
                if hdc_screen.is_invalid() {
                    false
                } else {
                    let copied = BitBlt(
                        hdc_mem,
                        0,
                        0,
                        w as i32,
                        h as i32,
                        hdc_screen,
                        rect.x as i32,
                        rect.y as i32,
                        ROP_CODE(SRCCOPY.0 | CAPTUREBLT),
                    )
                    .is_ok();
                    let _ = ReleaseDC(null, hdc_screen);
                    copied
                }
            }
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

        // Deselect before GetDIBits: the API requires that the bitmap is not
        // selected into a device context, and violating that fails
        // intermittently depending on bitmap size and driver.
        SelectObject(hdc_mem, old_obj);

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

        let _ = DeleteObject(hbm);
        let _ = DeleteDC(hdc_mem);
        ReleaseDC(hwnd, hdc_win);

        if !ok || lines == 0 {
            if let Some(p) = pool {
                p.release(data);
            }
            return Err(IoError::CaptureFailed(format!(
                "{} capture failed (ok={ok}, scanlines={lines})",
                method.label()
            )));
        }

        // A fully black result from a live game means the frame is not usable.
        // Sampling is cheaper than scanning megabytes per capture.
        let blank = data.iter().step_by(8192).all(|&byte| byte == 0);

        if blank {
            if let Some(p) = pool {
                p.release(data);
            }
            return Ok(None);
        }

        Ok(Some(Frame {
            width: w,
            height: h,
            stride: w * 4,
            format: PixelFormat::Bgra8,
            timestamp: SystemTime::now(),
            sequence: 0, // filled by the caller-facing source
            data,
        }))
    }
}
