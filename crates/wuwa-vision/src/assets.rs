use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use wuwa_io::NormPoint;

#[derive(Debug, Error)]
pub enum VisionError {
    #[error("template not found: {0}")]
    TemplateNotFound(String),

    #[error("failed to load template image: {0}")]
    ImageLoad(String),

    #[error("OCR error: {0}")]
    Ocr(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, VisionError>;

/// Metadata parsed from an `ok-ww` template filename (`<name>_<W>x<H>_<x>_<y>.png`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TemplateEntry {
    pub name: String,
    pub path: PathBuf,
    pub ref_width: u32,
    pub ref_height: u32,
    pub ref_x: u32,
    pub ref_y: u32,
}

impl TemplateEntry {
    /// Expected normalized center/anchor position based on reference coordinates.
    pub fn expected_norm_pos(&self) -> NormPoint {
        NormPoint::new(
            self.ref_x as f32 / self.ref_width.max(1) as f32,
            self.ref_y as f32 / self.ref_height.max(1) as f32,
        )
    }
}

/// Decoded luma template cached in memory.
#[derive(Debug, Clone)]
pub struct DecodedTemplate {
    pub width: u32,
    pub height: u32,
    pub luma: Vec<u8>,
}

/// Lazy, bounded-cache registry for template assets.
///
/// Only file paths and parsed coordinates are kept permanently in memory;
/// decoded luma buffers are cached in a small bounded FIFO/LRU cache.
pub struct TemplateRegistry {
    entries: HashMap<String, Vec<TemplateEntry>>,
    cache: Mutex<TemplateCache>,
}

struct TemplateCache {
    max_items: usize,
    order: VecDeque<(String, u32, u32)>,
    items: HashMap<(String, u32, u32), DecodedTemplate>,
}

impl TemplateCache {
    fn new(max_items: usize) -> Self {
        Self {
            max_items,
            order: VecDeque::with_capacity(max_items),
            items: HashMap::with_capacity(max_items),
        }
    }

    fn get(&self, key: &(String, u32, u32)) -> Option<DecodedTemplate> {
        self.items.get(key).cloned()
    }

    fn insert(&mut self, key: (String, u32, u32), val: DecodedTemplate) {
        if self.items.contains_key(&key) {
            return;
        }
        if self.order.len() >= self.max_items
            && let Some(oldest) = self.order.pop_front()
        {
            self.items.remove(&oldest);
        }
        self.order.push_back(key.clone());
        self.items.insert(key, val);
    }
}

impl TemplateRegistry {
    /// Scans `dir` for `.png` templates without decoding image payloads.
    pub fn from_dir(dir: impl AsRef<Path>, max_cached: usize) -> Result<Self> {
        let mut entries: HashMap<String, Vec<TemplateEntry>> = HashMap::new();
        let dir_path = dir.as_ref();
        if dir_path.is_dir() {
            for entry in fs::read_dir(dir_path)? {
                let Ok(entry) = entry else { continue };
                let path = entry.path();
                if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("png"))
                    && let Some(parsed) = parse_template_filename(&path)
                {
                    entries.entry(parsed.name.clone()).or_default().push(parsed);
                }
            }
        }
        tracing::info!(
            template_names = entries.len(),
            dir = %dir_path.display(),
            "indexed template assets"
        );
        Ok(Self {
            entries,
            cache: Mutex::new(TemplateCache::new(max_cached.max(4))),
        })
    }

    pub fn empty() -> Self {
        Self {
            entries: HashMap::new(),
            cache: Mutex::new(TemplateCache::new(16)),
        }
    }

    /// Searches template names by optional substring.
    pub fn list_names(&self, query: Option<&str>, limit: usize) -> Vec<String> {
        let q = query.map(|s| s.to_ascii_lowercase());
        let mut names: Vec<String> = self
            .entries
            .keys()
            .filter(|name| match &q {
                Some(pat) => name.to_ascii_lowercase().contains(pat),
                None => true,
            })
            .cloned()
            .collect();
        names.sort();
        names.truncate(limit);
        names
    }

    pub fn get_entries(&self, name: &str) -> Option<&[TemplateEntry]> {
        self.entries.get(name).map(Vec::as_slice)
    }

    /// Loads (or retrieves from bounded cache) a luma template scaled to `(target_w, target_h)`.
    pub fn load_scaled_luma(
        &self,
        entry: &TemplateEntry,
        target_w: u32,
        target_h: u32,
    ) -> Result<DecodedTemplate> {
        let key = (
            entry.path.to_string_lossy().into_owned(),
            target_w,
            target_h,
        );
        if let Some(hit) = self
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return Ok(hit);
        }

        let img = image::open(&entry.path)
            .map_err(|e| VisionError::ImageLoad(format!("{}: {e}", entry.path.display())))?;
        let luma_img = img.to_luma8();
        let (orig_w, orig_h) = luma_img.dimensions();

        let scale_x = target_w as f32 / entry.ref_width.max(1) as f32;
        let scale_y = target_h as f32 / entry.ref_height.max(1) as f32;
        let new_w = ((orig_w as f32 * scale_x).round() as u32).max(1);
        let new_h = ((orig_h as f32 * scale_y).round() as u32).max(1);

        let final_img = if new_w == orig_w && new_h == orig_h {
            luma_img
        } else {
            image::imageops::resize(&luma_img, new_w, new_h, FilterType::Triangle)
        };

        let decoded = DecodedTemplate {
            width: final_img.width(),
            height: final_img.height(),
            luma: final_img.into_raw(),
        };

        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, decoded.clone());

        Ok(decoded)
    }
}

/// Parses `<name>_<W>x<H>_<x>_<y>.png` (and falls back to stem if unannotated).
fn parse_template_filename(path: &Path) -> Option<TemplateEntry> {
    let stem = path.file_stem()?.to_str()?;
    let parts: Vec<&str> = stem.rsplitn(4, '_').collect();
    if parts.len() == 4
        && let (Ok(ref_y), Ok(ref_x), Some((w_s, h_s))) = (
            parts[0].parse::<u32>(),
            parts[1].parse::<u32>(),
            parts[2].split_once('x'),
        )
        && let (Ok(ref_w), Ok(ref_h)) = (w_s.parse::<u32>(), h_s.parse::<u32>())
    {
        return Some(TemplateEntry {
            name: parts[3].to_string(),
            path: path.to_path_buf(),
            ref_width: ref_w,
            ref_height: ref_h,
            ref_x,
            ref_y,
        });
    }

    Some(TemplateEntry {
        name: stem.to_string(),
        path: path.to_path_buf(),
        ref_width: 1920,
        ref_height: 1080,
        ref_x: 960,
        ref_y: 540,
    })
}
