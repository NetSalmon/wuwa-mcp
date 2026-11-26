use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Native pixel layout of a captured [`Frame`].
///
/// Keeping native `Bgra8` avoids per-frame channel swizzling on Windows (WGC / BitBlt)
/// when only a sub-region or grayscale template match is needed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba8,
    Bgra8,
    Rgb8,
    Luma8,
}

impl PixelFormat {
    #[inline]
    pub const fn bytes_per_pixel(self) -> usize {
        match self {
            Self::Rgba8 | Self::Bgra8 => 4,
            Self::Rgb8 => 3,
            Self::Luma8 => 1,
        }
    }
}

/// A captured video/image frame backed by a reusable byte buffer.
#[derive(Debug, Clone)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
    pub timestamp: SystemTime,
    pub sequence: u64,
    pub data: Vec<u8>,
}

impl Frame {
    pub fn new(width: u32, height: u32, format: PixelFormat) -> Self {
        let stride = width * format.bytes_per_pixel() as u32;
        let data = vec![0u8; (stride * height) as usize];
        Self {
            width,
            height,
            stride,
            format,
            timestamp: SystemTime::now(),
            sequence: 0,
            data,
        }
    }

    /// Reads the `[r, g, b, a]` pixel at `(x, y)`, normalizing `Bgra8` / `Rgb8` / `Luma8`.
    #[inline]
    pub fn pixel_rgba(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let bpp = self.format.bytes_per_pixel();
        let idx = y as usize * self.stride as usize + x as usize * bpp;
        match self.format {
            PixelFormat::Rgba8 => Some([
                self.data[idx],
                self.data[idx + 1],
                self.data[idx + 2],
                self.data[idx + 3],
            ]),
            PixelFormat::Bgra8 => Some([
                self.data[idx + 2],
                self.data[idx + 1],
                self.data[idx],
                self.data[idx + 3],
            ]),
            PixelFormat::Rgb8 => {
                Some([self.data[idx], self.data[idx + 1], self.data[idx + 2], 255])
            }
            PixelFormat::Luma8 => {
                let v = self.data[idx];
                Some([v, v, v, 255])
            }
        }
    }

    /// Converts `(x, y)` to BT.601 luminance `[0..=255]` without allocating.
    #[inline]
    pub fn luma_at(&self, x: u32, y: u32) -> Option<u8> {
        let [r, g, b, _] = self.pixel_rgba(x, y)?;
        Some(((77u32 * r as u32 + 150u32 * g as u32 + 29u32 * b as u32) >> 8) as u8)
    }

    /// Converts a cropped region into tightly-packed `Rgba8` bytes.
    pub fn crop_rgba(&self, x: u32, y: u32, w: u32, h: u32) -> Vec<u8> {
        let w = w.min(self.width.saturating_sub(x));
        let h = h.min(self.height.saturating_sub(y));
        let mut out = Vec::with_capacity((w * h * 4) as usize);
        for row in y..(y + h) {
            for col in x..(x + w) {
                let px = self.pixel_rgba(col, row).unwrap_or([0, 0, 0, 255]);
                out.extend_from_slice(&px);
            }
        }
        out
    }
}

/// Bounded buffer pool to keep heap allocations near zero during continuous capture.
#[derive(Debug, Clone)]
pub struct FramePool {
    buffers: Arc<Mutex<Vec<Vec<u8>>>>,
    max_cached: usize,
}

impl FramePool {
    pub fn new(max_cached: usize) -> Self {
        Self {
            buffers: Arc::new(Mutex::new(Vec::with_capacity(max_cached))),
            max_cached,
        }
    }

    /// Acquires a buffer resized to `required_len`, reusing a pooled allocation if available.
    pub fn acquire(&self, required_len: usize) -> Vec<u8> {
        let mut guard = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
        let mut buf = guard.pop().unwrap_or_default();
        if buf.len() != required_len {
            buf.resize(required_len, 0);
        }
        buf
    }

    /// Returns a buffer to the pool for reuse.
    pub fn release(&self, buf: Vec<u8>) {
        let mut guard = self.buffers.lock().unwrap_or_else(|e| e.into_inner());
        if guard.len() < self.max_cached {
            guard.push(buf);
        }
    }
}
