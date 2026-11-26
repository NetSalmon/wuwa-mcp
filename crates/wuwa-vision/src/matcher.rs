use serde::{Deserialize, Serialize};
use wuwa_io::{Frame, NormRect, PixelRect};

use crate::assets::DecodedTemplate;

/// Result of a template match against a [`Frame`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchResult {
    pub confidence: f32,
    pub pixel_rect: PixelRect,
    pub norm_rect: NormRect,
    pub center_norm: wuwa_io::NormPoint,
}

/// Average RGB color statistics for a sampled region.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RegionColorStats {
    pub avg_r: u8,
    pub avg_g: u8,
    pub avg_b: u8,
    pub avg_luma: u8,
    pub pixel_count: u64,
}

/// Performs fast Zero-Mean Normalized Cross-Correlation (ZNCC) template matching
/// within `search_region` (or full frame if `None`).
///
/// Uses a coarse stride-2 scan followed by local 1px refinement around top candidates
/// to keep CPU usage and latency very low even on 4K frames.
pub fn find_template(
    frame: &Frame,
    tmpl: &DecodedTemplate,
    search_region: Option<NormRect>,
    min_confidence: f32,
) -> Option<MatchResult> {
    if tmpl.width == 0
        || tmpl.height == 0
        || tmpl.width > frame.width
        || tmpl.height > frame.height
    {
        return None;
    }

    let roi = search_region
        .unwrap_or(NormRect::FULL)
        .to_pixel(frame.width, frame.height);
    if roi.width < tmpl.width || roi.height < tmpl.height {
        return None;
    }

    let max_x = roi.x + roi.width - tmpl.width;
    let max_y = roi.y + roi.height - tmpl.height;

    // Precompute template mean & standard deviation once.
    let n = tmpl.luma.len() as f64;
    let t_sum: u64 = tmpl.luma.iter().map(|&v| v as u64).sum();
    let t_mean = t_sum as f64 / n;
    let mut t_var = 0.0f64;
    for &v in &tmpl.luma {
        let d = v as f64 - t_mean;
        t_var += d * d;
    }
    if t_var <= 1e-6 {
        return None;
    }
    let t_norm = t_var.sqrt();

    let stride = if (roi.width - tmpl.width) > 64 && (roi.height - tmpl.height) > 64 {
        2u32
    } else {
        1u32
    };

    let mut best_score = f32::NEG_INFINITY;
    let mut best_xy = (0u32, 0u32);

    let mut y = roi.y;
    while y <= max_y {
        let mut x = roi.x;
        while x <= max_x {
            let score = zncc_at(frame, tmpl, x, y, t_mean, t_norm);
            if score > best_score {
                best_score = score;
                best_xy = (x, y);
            }
            x += stride;
        }
        y += stride;
    }

    // Refine +/-1 px if coarse stride was used.
    if stride > 1 {
        let rx0 = best_xy.0.saturating_sub(1).max(roi.x);
        let ry0 = best_xy.1.saturating_sub(1).max(roi.y);
        let rx1 = (best_xy.0 + 1).min(max_x);
        let ry1 = (best_xy.1 + 1).min(max_y);
        for ry in ry0..=ry1 {
            for rx in rx0..=rx1 {
                let score = zncc_at(frame, tmpl, rx, ry, t_mean, t_norm);
                if score > best_score {
                    best_score = score;
                    best_xy = (rx, ry);
                }
            }
        }
    }

    if best_score < min_confidence {
        return None;
    }

    let pixel_rect = PixelRect {
        x: best_xy.0,
        y: best_xy.1,
        width: tmpl.width,
        height: tmpl.height,
    };
    let norm_rect = pixel_rect.to_norm(frame.width, frame.height);
    let center_norm = norm_rect.center();

    Some(MatchResult {
        confidence: best_score,
        pixel_rect,
        norm_rect,
        center_norm,
    })
}

#[inline]
fn zncc_at(
    frame: &Frame,
    tmpl: &DecodedTemplate,
    ox: u32,
    oy: u32,
    t_mean: f64,
    t_norm: f64,
) -> f32 {
    let n = (tmpl.width * tmpl.height) as f64;
    let mut f_sum = 0u64;
    for ty in 0..tmpl.height {
        for tx in 0..tmpl.width {
            f_sum += frame.luma_at(ox + tx, oy + ty).unwrap_or(0) as u64;
        }
    }
    let f_mean = f_sum as f64 / n;

    let mut num = 0.0f64;
    let mut f_var = 0.0f64;
    for ty in 0..tmpl.height {
        let row_off = (ty * tmpl.width) as usize;
        for tx in 0..tmpl.width {
            let fv = frame.luma_at(ox + tx, oy + ty).unwrap_or(0) as f64 - f_mean;
            let tv = tmpl.luma[row_off + tx as usize] as f64 - t_mean;
            num += fv * tv;
            f_var += fv * fv;
        }
    }

    let denom = t_norm * f_var.sqrt();
    if denom <= 1e-6 {
        0.0
    } else {
        (num / denom) as f32
    }
}

/// Computes average RGB and luma statistics inside `region`.
pub fn sample_region_color(frame: &Frame, region: NormRect) -> RegionColorStats {
    let roi = region.to_pixel(frame.width, frame.height);
    let mut r_sum = 0u64;
    let mut g_sum = 0u64;
    let mut b_sum = 0u64;
    let mut count = 0u64;

    for y in roi.y..(roi.y + roi.height).min(frame.height) {
        for x in roi.x..(roi.x + roi.width).min(frame.width) {
            if let Some([r, g, b, _]) = frame.pixel_rgba(x, y) {
                r_sum += r as u64;
                g_sum += g as u64;
                b_sum += b as u64;
                count += 1;
            }
        }
    }

    if count == 0 {
        return RegionColorStats {
            avg_r: 0,
            avg_g: 0,
            avg_b: 0,
            avg_luma: 0,
            pixel_count: 0,
        };
    }

    let avg_r = (r_sum / count) as u8;
    let avg_g = (g_sum / count) as u8;
    let avg_b = (b_sum / count) as u8;
    let avg_luma = ((77u32 * avg_r as u32 + 150u32 * avg_g as u32 + 29u32 * avg_b as u32) >> 8) as u8;

    RegionColorStats {
        avg_r,
        avg_g,
        avg_b,
        avg_luma,
        pixel_count: count,
    }
}
