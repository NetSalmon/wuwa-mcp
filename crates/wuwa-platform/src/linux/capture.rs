use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use wuwa_io::{
    Frame, FramePool, FrameSource, IoError, PixelFormat, Result, SourceCapabilities, SourceKind,
    SourceMetadata,
};

use super::window::list_windows;

/// Linux window [`FrameSource`] placeholder/adapter.
///
/// Prioritizes Windows first; on Linux this provides an X11 (`import` / ImageMagick)
/// fallback when available and returns a clear `Unsupported` error otherwise so
/// callers can fall back to `ImageFileSource` / `VideoPipeSource` / `FrameSequenceSource`.
pub struct LinuxCaptureSource {
    window_id: u64,
    title: String,
    seq: AtomicU64,
}

impl LinuxCaptureSource {
    pub fn new(window_id: u64, title: impl Into<String>) -> Self {
        Self {
            window_id,
            title: title.into(),
            seq: AtomicU64::new(0),
        }
    }
}

impl FrameSource for LinuxCaptureSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        let win = list_windows(None)
            .into_iter()
            .find(|w| w.id == self.window_id)
            .ok_or_else(|| {
                IoError::NotFound(format!("X11 window 0x{:x} not found", self.window_id))
            })?;
        Ok(SourceMetadata {
            backend_name: "linux_x11_import".into(),
            description: self.title.clone(),
            width: win.client_rect.width,
            height: win.client_rect.height,
            capabilities: SourceCapabilities {
                kind: SourceKind::Window,
                supports_background: false,
                supports_seek: false,
                live_stream: true,
            },
        })
    }

    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame> {
        let id_hex = format!("0x{:x}", self.window_id);
        let out = Command::new("import")
            .args(["-window", &id_hex, "png:-"])
            .output()
            .map_err(|_| {
                IoError::Unsupported(
                    "Linux native PipeWire/X11 capture not yet enabled; install ImageMagick `import` or use ImageFileSource/VideoPipeSource".into(),
                )
            })?;
        if !out.status.success() {
            return Err(IoError::CaptureFailed(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        let img = image::load_from_memory_with_format(&out.stdout, image::ImageFormat::Png)
            .map_err(|e| IoError::CaptureFailed(format!("PNG decode failed: {e}")))?;
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let raw = rgba.into_raw();
        let mut data = match pool {
            Some(p) => p.acquire(raw.len()),
            None => Vec::with_capacity(raw.len()),
        };
        if data.len() != raw.len() {
            data.resize(raw.len(), 0);
        }
        data.copy_from_slice(&raw);
        Ok(Frame {
            width,
            height,
            stride: width * 4,
            format: PixelFormat::Rgba8,
            timestamp: SystemTime::now(),
            sequence: self.seq.fetch_add(1, Ordering::Relaxed),
            data,
        })
    }
}
