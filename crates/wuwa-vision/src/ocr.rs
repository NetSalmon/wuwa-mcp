use std::io::Write;
use std::process::{Command, Stdio};

use image::{ImageBuffer, Rgba};
use serde::{Deserialize, Serialize};
use wuwa_io::{Frame, NormRect};

use crate::assets::{Result, VisionError};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrBox {
    pub text: String,
    pub confidence: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OcrResult {
    pub engine: String,
    pub full_text: String,
    pub boxes: Vec<OcrBox>,
}

/// Pluggable OCR abstraction so heavy ML runtimes stay optional.
pub trait OcrEngine: Send + Sync {
    fn name(&self) -> &str;
    fn recognize_region(&self, frame: &Frame, region: NormRect) -> Result<OcrResult>;
}

/// Default lightweight no-op OCR engine when no external OCR is configured.
pub struct NoopOcrEngine;

impl OcrEngine for NoopOcrEngine {
    fn name(&self) -> &str {
        "noop"
    }

    fn recognize_region(&self, _frame: &Frame, _region: NormRect) -> Result<OcrResult> {
        Err(VisionError::Ocr(
            "no OCR backend configured; AI agent can inspect `capture_frame` image directly or enable tesseract".into(),
        ))
    }
}

/// Optional CLI-backed OCR engine invoking `tesseract` via stdin/stdout (zero in-process RAM overhead).
pub struct TesseractCliOcr {
    pub lang: String,
}

impl TesseractCliOcr {
    pub fn new(lang: impl Into<String>) -> Self {
        Self { lang: lang.into() }
    }
}

impl OcrEngine for TesseractCliOcr {
    fn name(&self) -> &str {
        "tesseract_cli"
    }

    fn recognize_region(&self, frame: &Frame, region: NormRect) -> Result<OcrResult> {
        let roi = region.to_pixel(frame.width, frame.height);
        if roi.width == 0 || roi.height == 0 {
            return Ok(OcrResult {
                engine: self.name().into(),
                full_text: String::new(),
                boxes: Vec::new(),
            });
        }

        let rgba = frame.crop_rgba(roi.x, roi.y, roi.width, roi.height);
        let img: ImageBuffer<Rgba<u8>, Vec<u8>> =
            ImageBuffer::from_raw(roi.width, roi.height, rgba)
                .ok_or_else(|| VisionError::Ocr("failed to build image buffer".into()))?;

        let mut png_bytes = Vec::new();
        img.write_to(
            &mut std::io::Cursor::new(&mut png_bytes),
            image::ImageFormat::Png,
        )
        .map_err(|e| VisionError::Ocr(format!("PNG encode error: {e}")))?;

        let mut child = Command::new("tesseract")
            .args(["stdin", "stdout", "-l", &self.lang, "--psm", "6"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| VisionError::Ocr(format!("failed to spawn tesseract: {e}")))?;

        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(&png_bytes)?;
        }
        let out = child.wait_with_output()?;
        if !out.status.success() {
            return Err(VisionError::Ocr(
                "tesseract exited with non-zero status".into(),
            ));
        }

        let full_text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(OcrResult {
            engine: self.name().into(),
            full_text: full_text.clone(),
            boxes: if full_text.is_empty() {
                Vec::new()
            } else {
                vec![OcrBox {
                    text: full_text,
                    confidence: 1.0,
                }]
            },
        })
    }
}
