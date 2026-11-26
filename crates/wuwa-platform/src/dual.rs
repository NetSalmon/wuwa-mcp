use std::io::{Cursor, Read, Write};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use image::ImageFormat;
use wuwa_io::{
    Frame, FramePool, FrameSource, InputEvent, InputSink, IoError, PixelFormat, Result,
    SinkCapabilities, SourceCapabilities, SourceKind, SourceMetadata,
};

/// Network video stream [`FrameSource`] for dual-machine hard-link / Ethernet capture
/// (e.g. `udp://0.0.0.0:5000`, `rtsp://...`, `tcp://...`, `http://.../mjpeg`).
pub struct NetworkStreamSource {
    url: String,
    width: u32,
    height: u32,
    child: Mutex<Option<Child>>,
    seq: AtomicU64,
}

impl NetworkStreamSource {
    pub fn new(url: impl Into<String>, width: u32, height: u32) -> Result<Self> {
        let src = Self {
            url: url.into(),
            width,
            height,
            child: Mutex::new(None),
            seq: AtomicU64::new(0),
        };
        src.refresh()?;
        Ok(src)
    }
}

impl Drop for NetworkStreamSource {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.child.lock()
            && let Some(mut child) = guard.take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl FrameSource for NetworkStreamSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        Ok(SourceMetadata {
            backend_name: "network_stream".into(),
            description: self.url.clone(),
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
            .ok_or_else(|| IoError::NotReady("network stream ffmpeg not running".into()))?;
        let stdout = child
            .stdout
            .as_mut()
            .ok_or_else(|| IoError::CaptureFailed("network stream stdout unavailable".into()))?;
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
                "-fflags",
                "nobuffer",
                "-flags",
                "low_delay",
                "-i",
                &self.url,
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
            .map_err(|e| {
                IoError::CaptureFailed(format!("failed to spawn ffmpeg for stream: {e}"))
            })?;
        *guard = Some(child);
        Ok(())
    }
}

pub const REMOTE_OP_META: u8 = 0x01;
pub const REMOTE_OP_FRAME: u8 = 0x02;
pub const REMOTE_OP_INPUT: u8 = 0x03;

/// Soft-link TCP [`FrameSource`] connecting to a remote `wuwa-mcp --daemon` instance.
pub struct RemoteSoftLinkSource {
    addr: String,
    stream: Mutex<Option<TcpStream>>,
    seq: AtomicU64,
}

impl RemoteSoftLinkSource {
    pub fn connect(addr: impl Into<String>) -> Result<Self> {
        let addr_str = addr.into();
        let stream = TcpStream::connect(&addr_str)
            .map_err(|e| IoError::CaptureFailed(format!("failed to connect to {addr_str}: {e}")))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_nodelay(true);
        Ok(Self {
            addr: addr_str,
            stream: Mutex::new(Some(stream)),
            seq: AtomicU64::new(0),
        })
    }

    fn ensure_stream<'a>(&self, guard: &'a mut Option<TcpStream>) -> Result<&'a mut TcpStream> {
        if guard.is_none() {
            let s = TcpStream::connect(&self.addr).map_err(|e| {
                IoError::CaptureFailed(format!("reconnect to {} failed: {e}", self.addr))
            })?;
            let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
            let _ = s.set_nodelay(true);
            *guard = Some(s);
        }
        Ok(guard.as_mut().expect("stream initialized"))
    }
}

impl FrameSource for RemoteSoftLinkSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        let mut guard = self.stream.lock().unwrap_or_else(|e| e.into_inner());
        let s = self.ensure_stream(&mut guard)?;
        s.write_all(&[REMOTE_OP_META])?;
        let mut hdr = [0u8; 9];
        s.read_exact(&mut hdr)?;
        if hdr[0] != 0 {
            return Err(IoError::NotReady("remote source not ready".into()));
        }
        let width = u32::from_le_bytes([hdr[1], hdr[2], hdr[3], hdr[4]]);
        let height = u32::from_le_bytes([hdr[5], hdr[6], hdr[7], hdr[8]]);
        Ok(SourceMetadata {
            backend_name: "remote_soft_link".into(),
            description: format!("soft-link {}", self.addr),
            width,
            height,
            capabilities: SourceCapabilities {
                kind: SourceKind::VideoStream,
                supports_background: true,
                supports_seek: false,
                live_stream: true,
            },
        })
    }

    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame> {
        let mut guard = self.stream.lock().unwrap_or_else(|e| e.into_inner());
        let s = self.ensure_stream(&mut guard)?;
        s.write_all(&[REMOTE_OP_FRAME])?;
        let mut status = [0u8; 1];
        s.read_exact(&mut status)?;
        if status[0] != 0 {
            return Err(IoError::CaptureFailed("remote frame capture failed".into()));
        }
        let mut len_buf = [0u8; 4];
        s.read_exact(&mut len_buf)?;
        let jpeg_len = u32::from_le_bytes(len_buf) as usize;
        let mut jpeg_bytes = vec![0u8; jpeg_len];
        s.read_exact(&mut jpeg_bytes)?;

        let img = image::load(Cursor::new(&jpeg_bytes), ImageFormat::Jpeg)
            .map_err(|e| IoError::CaptureFailed(format!("remote JPEG decode failed: {e}")))?;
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
        *self.stream.lock().unwrap_or_else(|e| e.into_inner()) = None;
        Ok(())
    }
}

/// Soft-link TCP [`InputSink`] forwarding events to a remote `wuwa-mcp --daemon` instance.
pub struct RemoteSoftLinkSink {
    addr: String,
    stream: Mutex<Option<TcpStream>>,
}

impl RemoteSoftLinkSink {
    pub fn connect(addr: impl Into<String>) -> Result<Self> {
        let addr_str = addr.into();
        let stream = TcpStream::connect(&addr_str)
            .map_err(|e| IoError::InputFailed(format!("failed to connect to {addr_str}: {e}")))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = stream.set_nodelay(true);
        Ok(Self {
            addr: addr_str,
            stream: Mutex::new(Some(stream)),
        })
    }
}

impl InputSink for RemoteSoftLinkSink {
    fn backend_name(&self) -> &str {
        "remote_soft_link"
    }

    fn capabilities(&self) -> SinkCapabilities {
        SinkCapabilities {
            supports_background: true,
            requires_focus: false,
            is_virtual: false,
        }
    }

    fn send_event(&self, event: &InputEvent) -> Result<()> {
        let json = serde_json::to_vec(event)
            .map_err(|e| IoError::InputFailed(format!("serialize error: {e}")))?;
        let mut guard = self.stream.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            let s = TcpStream::connect(&self.addr)
                .map_err(|e| IoError::InputFailed(format!("reconnect failed: {e}")))?;
            let _ = s.set_nodelay(true);
            *guard = Some(s);
        }
        let s = guard.as_mut().expect("stream initialized");
        s.write_all(&[REMOTE_OP_INPUT])?;
        s.write_all(&(json.len() as u32).to_le_bytes())?;
        s.write_all(&json)?;
        let mut ack = [0u8; 1];
        s.read_exact(&mut ack)?;
        if ack[0] != 0 {
            return Err(IoError::InputFailed("remote sink rejected input".into()));
        }
        Ok(())
    }
}
