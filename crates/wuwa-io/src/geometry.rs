use serde::{Deserialize, Serialize};

/// Normalized 2D point in `[0.0, 1.0]` relative to the target frame's client area.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormPoint {
    pub x: f32,
    pub y: f32,
}

impl NormPoint {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn clamped(self) -> Self {
        Self {
            x: self.x.clamp(0.0, 1.0),
            y: self.y.clamp(0.0, 1.0),
        }
    }

    pub fn to_pixel(self, width: u32, height: u32) -> PixelPoint {
        let p = self.clamped();
        PixelPoint {
            x: (p.x * width as f32).round() as i32,
            y: (p.y * height as f32).round() as i32,
        }
    }
}

/// Normalized rectangle in `[0.0, 1.0]` relative to the target frame's client area.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NormRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormRect {
    pub const FULL: Self = Self {
        x: 0.0,
        y: 0.0,
        width: 1.0,
        height: 1.0,
    };

    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn center(self) -> NormPoint {
        NormPoint::new(self.x + self.width * 0.5, self.y + self.height * 0.5)
    }

    pub fn to_pixel(self, frame_w: u32, frame_h: u32) -> PixelRect {
        let x0 = (self.x.clamp(0.0, 1.0) * frame_w as f32).floor() as u32;
        let y0 = (self.y.clamp(0.0, 1.0) * frame_h as f32).floor() as u32;
        let x1 = ((self.x + self.width).clamp(0.0, 1.0) * frame_w as f32).ceil() as u32;
        let y1 = ((self.y + self.height).clamp(0.0, 1.0) * frame_h as f32).ceil() as u32;
        PixelRect {
            x: x0,
            y: y0,
            width: x1.saturating_sub(x0),
            height: y1.saturating_sub(y0),
        }
    }
}

/// Pixel-space 2D point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelPoint {
    pub x: i32,
    pub y: i32,
}

impl PixelPoint {
    pub fn to_norm(self, width: u32, height: u32) -> NormPoint {
        NormPoint {
            x: if width > 0 {
                self.x as f32 / width as f32
            } else {
                0.0
            },
            y: if height > 0 {
                self.y as f32 / height as f32
            } else {
                0.0
            },
        }
    }
}

/// Pixel-space rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

impl PixelRect {
    pub fn center(self) -> PixelPoint {
        PixelPoint {
            x: (self.x + self.width / 2) as i32,
            y: (self.y + self.height / 2) as i32,
        }
    }

    pub fn to_norm(self, frame_w: u32, frame_h: u32) -> NormRect {
        let fw = frame_w.max(1) as f32;
        let fh = frame_h.max(1) as f32;
        NormRect {
            x: self.x as f32 / fw,
            y: self.y as f32 / fh,
            width: self.width as f32 / fw,
            height: self.height as f32 / fh,
        }
    }
}
