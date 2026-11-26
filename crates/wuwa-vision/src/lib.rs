//! Low-memory, high-performance vision & asset engine for `wuwa-mcp`.
//!
//! - Lazily indexes `ok-ww`-compatible template assets (`<name>_<W>x<H>_<x>_<y>.png`)
//!   without preloading all PNGs into RAM.
//! - Performs fast region-scoped Normalized Cross-Correlation (ZNCC) template matching
//!   with automatic resolution scaling.
//! - Provides an [`OcrEngine`] abstraction for text extraction.

pub mod assets;
pub mod matcher;
pub mod ocr;

pub use assets::{TemplateEntry, TemplateRegistry};
pub use matcher::{MatchResult, RegionColorStats, find_template, sample_region_color};
pub use ocr::{NoopOcrEngine, OcrBox, OcrEngine, OcrResult, TesseractCliOcr};
