use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Non-combat game hotkey configuration (mirrors `ok-ww` default bindings).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub interact: String,
    pub guidebook: String,
    pub bag: String,
    pub map: String,
    pub wheel: String,
    pub tool: String,
    pub jump: String,
    pub dodge: String,
    pub escape: String,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            interact: "f".into(),
            guidebook: "f2".into(),
            bag: "b".into(),
            map: "m".into(),
            wheel: "tab".into(),
            tool: "t".into(),
            jump: "space".into(),
            dodge: "lshift".into(),
            escape: "escape".into(),
        }
    }
}

impl HotkeyConfig {
    pub fn resolve_action(&self, action: &str) -> Option<&str> {
        match action {
            "interact" => Some(&self.interact),
            "open_guidebook" | "guidebook" => Some(&self.guidebook),
            "open_bag" | "bag" => Some(&self.bag),
            "open_map" | "map" => Some(&self.map),
            "open_wheel" | "wheel" => Some(&self.wheel),
            "use_tool" | "tool" => Some(&self.tool),
            "jump" => Some(&self.jump),
            "dodge" => Some(&self.dodge),
            "escape" | "esc" => Some(&self.escape),
            _ => None,
        }
    }

    pub fn as_map(&self) -> HashMap<&'static str, &str> {
        HashMap::from([
            ("interact", self.interact.as_str()),
            ("guidebook", self.guidebook.as_str()),
            ("bag", self.bag.as_str()),
            ("map", self.map.as_str()),
            ("wheel", self.wheel.as_str()),
            ("tool", self.tool.as_str()),
            ("jump", self.jump.as_str()),
            ("dodge", self.dodge.as_str()),
            ("escape", self.escape.as_str()),
        ])
    }
}

/// Startup configuration parsed from CLI args / environment.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub assets_dir: PathBuf,
    pub image_path: Option<PathBuf>,
    pub frames_dir: Option<PathBuf>,
    pub video_path: Option<PathBuf>,
    pub tesseract_lang: Option<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub prefer_bitblt: bool,
    #[cfg_attr(not(windows), allow(dead_code))]
    pub prefer_send_input: bool,
    pub hotkeys: HotkeyConfig,
}

impl ServerConfig {
    pub fn from_args() -> Self {
        let mut assets_dir = std::env::var_os("WUWA_ASSETS_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(default_assets_dir);
        let mut image_path = None;
        let mut frames_dir = None;
        let mut video_path = None;
        let mut tesseract_lang = std::env::var("WUWA_TESSERACT_LANG").ok();
        let mut prefer_bitblt = false;
        let mut prefer_send_input = false;

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--assets-dir" => {
                    if let Some(v) = args.next() {
                        assets_dir = PathBuf::from(v);
                    }
                }
                "--image" => {
                    image_path = args.next().map(PathBuf::from);
                }
                "--frames-dir" => {
                    frames_dir = args.next().map(PathBuf::from);
                }
                "--video" => {
                    video_path = args.next().map(PathBuf::from);
                }
                "--tesseract-lang" => {
                    tesseract_lang = args.next();
                }
                "--bitblt" => {
                    prefer_bitblt = true;
                }
                "--send-input" => {
                    prefer_send_input = true;
                }
                _ => {}
            }
        }

        Self {
            assets_dir,
            image_path,
            frames_dir,
            video_path,
            tesseract_lang,
            prefer_bitblt,
            prefer_send_input,
            hotkeys: HotkeyConfig::default(),
        }
    }
}

fn default_assets_dir() -> PathBuf {
    let candidates = [
        PathBuf::from("assets/templates"),
        PathBuf::from("ok-ww/assets/templates"),
    ];
    for c in candidates {
        if c.is_dir() {
            return c;
        }
    }
    PathBuf::from("ok-ww/assets/templates")
}
