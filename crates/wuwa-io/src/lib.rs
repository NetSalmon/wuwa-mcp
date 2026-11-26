//! Core Input/Output abstractions for `wuwa-mcp`.
//!
//! This crate defines platform-independent traits and data types for:
//! - **Input sources** ([`FrameSource`]): windows, images, video streams, frame sequences.
//! - **Output sinks** ([`InputSink`]): keyboard and mouse events (background or foreground).
//! - **Memory-efficient frame representation** ([`Frame`], [`FramePool`]).
//! - **Resolution-independent geometry** ([`NormRect`], [`NormPoint`], [`PixelRect`]).

pub mod error;
pub mod frame;
pub mod geometry;
pub mod input;
pub mod source;

pub use error::{IoError, Result};
pub use frame::{Frame, FramePool, PixelFormat};
pub use geometry::{NormPoint, NormRect, PixelPoint, PixelRect};
pub use input::{InputEvent, InputSink, KeyCode, MouseButton, SinkCapabilities};
pub use source::{FrameSource, SourceCapabilities, SourceKind, SourceMetadata};
