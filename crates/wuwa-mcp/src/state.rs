use std::sync::{Arc, RwLock};

use wuwa_combat::CombatEngine;
use wuwa_io::{
    Frame, FramePool, FrameSource, InputEvent, InputSink, IoError, Result, SinkCapabilities,
    SourceCapabilities, SourceKind, SourceMetadata,
};
use wuwa_platform::media::MockInputSink;
use wuwa_vision::{NoopOcrEngine, OcrEngine, TemplateRegistry, TesseractCliOcr};

use crate::config::{HotkeyConfig, ServerConfig};

/// Placeholder source used when no window/image/video is attached yet.
#[derive(Default)]
pub struct UnattachedSource;

impl FrameSource for UnattachedSource {
    fn metadata(&self) -> Result<SourceMetadata> {
        Ok(SourceMetadata {
            backend_name: "unattached".into(),
            description: "no frame source attached; call configure_io or launch Wuthering Waves"
                .into(),
            width: 0,
            height: 0,
            capabilities: SourceCapabilities {
                kind: SourceKind::ImageFile,
                supports_background: true,
                supports_seek: false,
                live_stream: false,
            },
        })
    }

    fn capture_frame(&self, _pool: Option<&FramePool>) -> Result<Frame> {
        Err(IoError::NotReady(
            "no frame source attached; call `configure_io` or start Wuthering Waves".into(),
        ))
    }
}

pub struct AppState {
    pub pool: FramePool,
    pub source: RwLock<Arc<dyn FrameSource>>,
    pub sink: RwLock<Arc<dyn InputSink>>,
    pub mock_sink: Arc<MockInputSink>,
    pub templates: Arc<TemplateRegistry>,
    pub ocr: Arc<dyn OcrEngine>,
    pub hotkeys: HotkeyConfig,
    pub combat: CombatEngine,
}

impl AppState {
    pub fn from_config(cfg: &ServerConfig) -> Self {
        let pool = FramePool::new(4);
        let mock_sink = Arc::new(MockInputSink::new(128));

        let templates = Arc::new(
            TemplateRegistry::from_dir(&cfg.assets_dir, 32).unwrap_or_else(|e| {
                tracing::warn!(error = %e, "failed to index templates; using empty registry");
                TemplateRegistry::empty()
            }),
        );

        let ocr: Arc<dyn OcrEngine> = match &cfg.tesseract_lang {
            Some(lang) => Arc::new(TesseractCliOcr::new(lang.clone())),
            None => Arc::new(NoopOcrEngine),
        };

        let (initial_source, initial_sink) = select_initial_io(cfg, mock_sink.clone());

        Self {
            pool,
            source: RwLock::new(initial_source),
            sink: RwLock::new(initial_sink),
            mock_sink,
            templates,
            ocr,
            hotkeys: cfg.hotkeys.clone(),
            combat: CombatEngine::new(),
        }
    }

    pub fn current_source(&self) -> Arc<dyn FrameSource> {
        self.source
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn current_sink(&self) -> Arc<dyn InputSink> {
        self.sink.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn set_source(&self, src: Arc<dyn FrameSource>) {
        *self.source.write().unwrap_or_else(|e| e.into_inner()) = src;
    }

    pub fn set_sink(&self, sink: Arc<dyn InputSink>) {
        *self.sink.write().unwrap_or_else(|e| e.into_inner()) = sink;
    }

    pub fn sink_info(&self) -> (&'static str, SinkCapabilities) {
        let s = self.current_sink();
        let caps = s.capabilities();
        let name = match s.backend_name() {
            "win32_post_message" => "win32_post_message",
            "win32_send_input" => "win32_send_input",
            "linux_xdotool" => "linux_xdotool",
            "linux_usb_hid_gadget" => "linux_usb_hid_gadget",
            "remote_soft_link" => "remote_soft_link",
            "mock" => "mock",
            _ => "custom",
        };
        (name, caps)
    }

    pub fn send_input(&self, event: &InputEvent) -> Result<()> {
        self.current_sink().send_event(event)
    }
}

fn select_initial_io(
    cfg: &ServerConfig,
    mock_sink: Arc<MockInputSink>,
) -> (Arc<dyn FrameSource>, Arc<dyn InputSink>) {
    use wuwa_platform::dual::{NetworkStreamSource, RemoteSoftLinkSink, RemoteSoftLinkSource};
    use wuwa_platform::media::{FrameSequenceSource, ImageFileSource, VideoPipeSource};

    if let Some(ref addr) = cfg.remote_addr
        && let Ok(src) = RemoteSoftLinkSource::connect(addr)
        && let Ok(sink) = RemoteSoftLinkSink::connect(addr)
    {
        return (Arc::new(src), Arc::new(sink));
    }

    let mut chosen_sink: Option<Arc<dyn InputSink>> = None;
    #[cfg(target_os = "linux")]
    if cfg.usb_hid {
        chosen_sink = Some(Arc::new(wuwa_platform::linux::UsbHidGadgetSink::new(
            &cfg.hid_kbd_path,
            &cfg.hid_mouse_path,
            true,
        )));
    }

    #[cfg(target_os = "linux")]
    if let Some(ref dev) = cfg.v4l2_device
        && let Ok(src) = wuwa_platform::linux::V4l2CaptureSource::new(dev, 1920, 1080, 60)
    {
        return (Arc::new(src), chosen_sink.unwrap_or(mock_sink));
    }

    if let Some(ref url) = cfg.stream_url
        && let Ok(src) = NetworkStreamSource::new(url, 1920, 1080)
    {
        return (Arc::new(src), chosen_sink.unwrap_or(mock_sink));
    }

    if let Some(ref img) = cfg.image_path
        && let Ok(src) = ImageFileSource::new(img)
    {
        return (Arc::new(src), chosen_sink.unwrap_or(mock_sink));
    }

    if let Some(ref dir) = cfg.frames_dir
        && let Ok(src) = FrameSequenceSource::new(dir, true)
    {
        return (Arc::new(src), chosen_sink.unwrap_or(mock_sink));
    }

    if let Some(ref vid) = cfg.video_path
        && let Ok(src) = VideoPipeSource::new(vid, 1920, 1080)
    {
        return (Arc::new(src), chosen_sink.unwrap_or(mock_sink));
    }

    #[cfg(windows)]
    {
        if let Some(win) = wuwa_platform::find_wuwa_window() {
            use wuwa_platform::windows::{
                PostMessageInputSink, SendInputSink, WindowsCaptureSource, capture::CaptureMethod,
            };
            let method = if cfg.prefer_bitblt {
                CaptureMethod::BitBlt
            } else {
                CaptureMethod::Auto
            };
            let src: Arc<dyn FrameSource> =
                Arc::new(WindowsCaptureSource::new(win.id, &win.title, method));
            let sink: Arc<dyn InputSink> = if cfg.prefer_send_input {
                Arc::new(SendInputSink::new(win.id))
            } else {
                Arc::new(PostMessageInputSink::new(win.id))
            };
            return (src, sink);
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Some(win) = wuwa_platform::find_wuwa_window() {
            use wuwa_platform::linux::{LinuxCaptureSource, LinuxInputSink};
            let src: Arc<dyn FrameSource> = Arc::new(LinuxCaptureSource::new(win.id, &win.title));
            let sink: Arc<dyn InputSink> = Arc::new(LinuxInputSink::new(win.id));
            return (src, sink);
        }
    }

    (Arc::new(UnattachedSource), chosen_sink.unwrap_or(mock_sink))
}
