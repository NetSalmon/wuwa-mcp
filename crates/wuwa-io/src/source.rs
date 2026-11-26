use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::frame::{Frame, FramePool};

/// Kind of visual input source.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// Live OS window capture (e.g. Windows WGC / BitBlt, Linux PipeWire / X11).
    Window,
    /// Single static image file (PNG/JPEG).
    ImageFile,
    /// Video stream or frame sequence (e.g. directory of frames or ffmpeg pipe).
    VideoStream,
}

/// Capabilities advertised by a [`FrameSource`] backend.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceCapabilities {
    pub kind: SourceKind,
    pub supports_background: bool,
    pub supports_seek: bool,
    pub live_stream: bool,
}

/// Metadata describing the currently attached source.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceMetadata {
    pub backend_name: String,
    pub description: String,
    pub width: u32,
    pub height: u32,
    pub capabilities: SourceCapabilities,
}

/// Abstract visual input source (window, image, video stream, frame sequence).
///
/// Implementations must be thread-safe (`Send + Sync`) and should reuse buffers
/// via [`FramePool`] when possible to minimize memory churn.
pub trait FrameSource: Send + Sync {
    /// Returns metadata about this source.
    fn metadata(&self) -> Result<SourceMetadata>;

    /// Captures the next available frame, optionally reusing a buffer from `pool`.
    fn capture_frame(&self, pool: Option<&FramePool>) -> Result<Frame>;

    /// Resets/reopens the source if needed (e.g. re-acquiring a lost window handle or rewinding).
    fn refresh(&self) -> Result<()> {
        Ok(())
    }
}
