use std::collections::VecDeque;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use wuwa_io::{
    Frame, FramePool, FrameSource, InputEvent, InputSink, IoError, PixelFormat, Result,
    SinkCapabilities, SourceCapabilities, SourceKind, SourceMetadata,
};

/// Static image file [`FrameSource`] (PNG/JPEG). Useful for offline analysis and replay.
pub struct ImageFileSource {
    path: PathBuf,
    cached: Mutex<Option<Frame>>,
    seq: AtomicU64,
}

impl ImageFileSource {
    pub fn new(path: impl Into<PathBuf>) -> Result<Self> {
        let src = Self {
            path: path.into(),
            cached: Mutex::new(None),
            seq: AtomicU64::new(0),
        };
        src.refresh()?;
        Ok(src)
    }
}

impl FrameSource for ImageFileSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        let guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        let frame = guard
            .as_ref()
            .ok_or_else(|| IoError::NotReady("image not loaded".into()))?;
        Ok(SourceMetadata {
            backend_name: "image_file".into(),
            description: self.path.display().to_string(),
            width: frame.width,
            height: frame.height,
            capabilities: SourceCapabilities {
                kind: SourceKind::ImageFile,
                supports_background: true,
                supports_seek: false,
                live_stream: false,
            },
        })
    }

    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame> {
        let guard = self.cached.lock().unwrap_or_else(|e| e.into_inner());
        let src = guard
            .as_ref()
            .ok_or_else(|| IoError::NotReady("image not loaded".into()))?;
        let mut data = match pool {
            Some(p) => p.acquire(src.data.len()),
            None => Vec::with_capacity(src.data.len()),
        };
        if data.len() != src.data.len() {
            data.resize(src.data.len(), 0);
        }
        data.copy_from_slice(&src.data);
        Ok(Frame {
            width: src.width,
            height: src.height,
            stride: src.stride,
            format: src.format,
            timestamp: SystemTime::now(),
            sequence: self.seq.fetch_add(1, Ordering::Relaxed),
            data,
        })
    }

    fn refresh(&self) -> Result<()> {
        let img = image::open(&self.path).map_err(|e| {
            IoError::CaptureFailed(format!("failed to open {}: {e}", self.path.display()))
        })?;
        let rgba = img.to_rgba8();
        let (width, height) = rgba.dimensions();
        let frame = Frame {
            width,
            height,
            stride: width * 4,
            format: PixelFormat::Rgba8,
            timestamp: SystemTime::now(),
            sequence: 0,
            data: rgba.into_raw(),
        };
        *self.cached.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
        Ok(())
    }
}

/// Directory-backed frame sequence [`FrameSource`] (loops or stops at end).
pub struct FrameSequenceSource {
    dir: PathBuf,
    files: Vec<PathBuf>,
    index: AtomicUsize,
    seq: AtomicU64,
    loop_playback: bool,
    dims: (u32, u32),
}

impl FrameSequenceSource {
    pub fn new(dir: impl AsRef<Path>, loop_playback: bool) -> Result<Self> {
        let dir_path = dir.as_ref().to_path_buf();
        let mut files: Vec<PathBuf> = fs::read_dir(&dir_path)?
            .filter_map(|e| e.ok().map(|x| x.path()))
            .filter(|p| {
                p.extension().and_then(|e| e.to_str()).is_some_and(|ext| {
                    matches!(ext.to_ascii_lowercase().as_str(), "png" | "jpg" | "jpeg")
                })
            })
            .collect();
        files.sort();
        if files.is_empty() {
            return Err(IoError::NotFound(format!(
                "no image frames found in {}",
                dir_path.display()
            )));
        }
        let first = image::image_dimensions(&files[0])
            .map_err(|e| IoError::CaptureFailed(format!("failed to read frame dimensions: {e}")))?;
        Ok(Self {
            dir: dir_path,
            files,
            index: AtomicUsize::new(0),
            seq: AtomicU64::new(0),
            loop_playback,
            dims: first,
        })
    }
}

impl FrameSource for FrameSequenceSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        Ok(SourceMetadata {
            backend_name: "frame_sequence".into(),
            description: format!("{} ({} frames)", self.dir.display(), self.files.len()),
            width: self.dims.0,
            height: self.dims.1,
            capabilities: SourceCapabilities {
                kind: SourceKind::VideoStream,
                supports_background: true,
                supports_seek: true,
                live_stream: false,
            },
        })
    }

    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame> {
        let idx = self.index.fetch_add(1, Ordering::Relaxed);
        let actual_idx = if self.loop_playback {
            idx % self.files.len()
        } else if idx >= self.files.len() {
            return Err(IoError::EndOfStream);
        } else {
            idx
        };

        let path = &self.files[actual_idx];
        let img = image::open(path).map_err(|e| {
            IoError::CaptureFailed(format!("failed to decode {}: {e}", path.display()))
        })?;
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

    fn refresh(&self) -> Result<()> {
        self.index.store(0, Ordering::Relaxed);
        Ok(())
    }
}

/// Video stream [`FrameSource`] backed by an external `ffmpeg` process outputting raw RGBA frames.
pub struct VideoPipeSource {
    path: PathBuf,
    width: u32,
    height: u32,
    child: Mutex<Option<Child>>,
    seq: AtomicU64,
}

impl VideoPipeSource {
    pub fn new(path: impl Into<PathBuf>, width: u32, height: u32) -> Result<Self> {
        let src = Self {
            path: path.into(),
            width,
            height,
            child: Mutex::new(None),
            seq: AtomicU64::new(0),
        };
        src.refresh()?;
        Ok(src)
    }
}

impl Drop for VideoPipeSource {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl FrameSource for VideoPipeSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        Ok(SourceMetadata {
            backend_name: "video_pipe".into(),
            description: self.path.display().to_string(),
            width: self.width,
            height: self.height,
            capabilities: SourceCapabilities {
                kind: SourceKind::VideoStream,
                supports_background: true,
                supports_seek: false,
                live_stream: false,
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
            .ok_or_else(|| IoError::NotReady("ffmpeg process not running".into()))?;
        let stdout = child
            .stdout
            .as_mut()
            .ok_or_else(|| IoError::CaptureFailed("ffmpeg stdout unavailable".into()))?;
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
        let scale = format!("scale={}:{}", self.width, self.height);
        let child = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-i",
                &self.path.to_string_lossy(),
                "-vf",
                &scale,
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| IoError::CaptureFailed(format!("failed to spawn ffmpeg: {e}")))?;
        *guard = Some(child);
        Ok(())
    }
}

/// Virtual recording [`InputSink`] that stores emitted events in a bounded ring buffer.
pub struct MockInputSink {
    history: Arc<Mutex<VecDeque<InputEvent>>>,
    max_history: usize,
}

impl MockInputSink {
    pub fn new(max_history: usize) -> Self {
        Self {
            history: Arc::new(Mutex::new(VecDeque::with_capacity(max_history))),
            max_history,
        }
    }

    pub fn recent_events(&self) -> Vec<InputEvent> {
        self.history
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .cloned()
            .collect()
    }
}

impl InputSink for MockInputSink {
    fn backend_name(&self) -> &str {
        "mock"
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities {
            supports_background: true,
            requires_focus: false,
            is_virtual: true,
        }
    }

    fn send_event(&self, event: &InputEvent) -> Result<()> {
        tracing::debug!(?event, "mock input event");
        let mut guard = self.history.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() >= self.max_history {
            guard.pop_front();
        }
        guard.push_back(event.clone());
        Ok(())
    }
}
