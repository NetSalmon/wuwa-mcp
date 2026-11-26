use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use wuwa_io::{
    Frame, FramePool, FrameSource, IoError, PixelFormat, Result, SourceCapabilities, SourceKind,
    SourceMetadata,
};

/// V4L2 HDMI / USB capture card [`FrameSource`] for Linux (x86_64 and ARM Linux).
///
/// Streams raw RGBA frames from `/dev/videoN` via `ffmpeg -f v4l2` with low memory overhead.
pub struct V4l2CaptureSource {
    device: String,
    width: u32,
    height: u32,
    fps: u32,
    child: Mutex<Option<Child>>,
    seq: AtomicU64,
}

impl V4l2CaptureSource {
    pub fn new(device: impl Into<String>, width: u32, height: u32, fps: u32) -> Result<Self> {
        let src = Self {
            device: device.into(),
            width,
            height,
            fps: fps.max(1),
            child: Mutex::new(None),
            seq: AtomicU64::new(0),
        };
        src.refresh()?;
        Ok(src)
    }
}

impl Drop for V4l2CaptureSource {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl FrameSource for V4l2CaptureSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        Ok(SourceMetadata {
            backend_name: "linux_v4l2".into(),
            description: format!(
                "{} ({}x{}@{}fps)",
                self.device, self.width, self.height, self.fps
            ),
            width: self.width,
            height: self.height,
            capabilities: SourceCapabilities {
                kind: SourceKind::VideoStream,
                supports_background: true,
                supports_seek: false,
                live_stream: true,
            },
        })
    }

    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame> {
        let frame_bytes = (self.width * self.height * 4) as usize;
        let mut data = match pool {
            Some(p) => p.acquire(frame_bytes),
            None => vec![0u8; frame_bytes],
        };
        let mut guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
        let child = guard
            .as_mut()
            .ok_or_else(|| IoError::NotReady("v4l2 ffmpeg capture not running".into()))?;
        let stdout = child
            .stdout
            .as_mut()
            .ok_or_else(|| IoError::CaptureFailed("v4l2 ffmpeg stdout unavailable".into()))?;
        stdout.read_exact(&mut data).map_err(|e| {
            if e.kind() == std::io::ErrorKind::UnexpectedEof {
                IoError::EndOfStream
            } else {
                IoError::Io(e)
            }
        })?;
        Ok(Frame {
            width: self.width,
            height: self.height,
            stride: self.width * 4,
            format: PixelFormat::Rgba8,
            timestamp: SystemTime::now(),
            sequence: self.seq.fetch_add(1, Ordering::Relaxed),
            data,
        })
    }

    fn refresh(&self) -> Result<()> {
        let mut guard = self.child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut old) = guard.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
        let size = format!("{}x{}", self.width, self.height);
        let rate = self.fps.to_string();
        let child = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "v4l2",
                "-framerate",
                &rate,
                "-video_size",
                &size,
                "-i",
                &self.device,
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| IoError::CaptureFailed(format!("failed to spawn ffmpeg for v4l2: {e}")))?;
        *guard = Some(child);
        Ok(())
    }
}
