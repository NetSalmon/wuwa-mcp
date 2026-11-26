# wuwa-mcp

A lightweight, high-performance **Model Context Protocol (MCP)** server written in Rust for connecting *Wuthering Waves* (鸣潮) to AI agents.

- **Clean-room Rust implementation**: Built from scratch without using `ok-ww` / `ok-script` source code or Python/Qt frameworks.
- **Asset & License compliance**: Licensed under **AGPL-3.0-or-later**, compatible with referencing image template assets from `ok-ww/assets/templates`.
- **Cross-platform I/O abstraction**: Targets both **Windows** (prioritized) and **Linux** behind unified `FrameSource` and `InputSink` traits.
- **Low memory & high performance**: Uses a bounded `FramePool`, native `Bgra8` capture without unnecessary swizzling, lazy template indexing with a bounded decoded cache, and region-scoped ZNCC template matching.
- **No auto-combat**: Exposes screen/vision inspection and non-combat input/UI primitives to the agent; combat automation is intentionally excluded.

## Workspace Architecture

| Crate | Purpose |
| --- | --- |
| [`crates/wuwa-io`](crates/wuwa-io/src/lib.rs) | Core abstractions: `FrameSource` (window/image/video/frame-sequence), `InputSink` (keyboard/mouse), `FramePool`, and normalized `[0..1]` geometry. |
| [`crates/wuwa-platform`](crates/wuwa-platform/src/lib.rs) | Platform backends: Windows (`PrintWindow`/`BitBlt`, `PostMessageW`, `SendInput`, `UnrealWindow` / `Client-Win64-Shipping.exe` discovery), Linux (`wmctrl`/X11/xdotool foundations), plus cross-platform `ImageFileSource`, `FrameSequenceSource`, `VideoPipeSource` (`ffmpeg`), and `MockInputSink`. |
| [`crates/wuwa-vision`](crates/wuwa-vision/src/lib.rs) | Lazy template asset registry (`<name>_<W>x<H>_<x>_<y>.png`), ZNCC template matcher with reference-ROI scoping, color sampler, and pluggable `OcrEngine` (`NoopOcrEngine` / `TesseractCliOcr`). |
| [`crates/wuwa-mcp`](crates/wuwa-mcp/src/main.rs) | Stdio JSON-RPC 2.0 MCP server exposing vision, I/O configuration, and non-combat input/action tools. |

## MCP Tools

- **I/O & Window Management**: `get_status`, `list_windows`, `configure_io`, `get_mock_events`
- **Vision & Assets**: `capture_frame`, `list_templates`, `find_template`, `sample_region`, `ocr_region`
- **Input Control**: `mouse_move`, `mouse_click`, `mouse_drag`, `mouse_wheel`, `key_press`, `key_down`, `key_up`
- **Non-Combat Game Actions**: `game_action` (`interact`, `open_guidebook`, `open_bag`, `open_map`, `open_wheel`, `use_tool`, `jump`, `dodge`, `escape`, `skip_dialog`)

## Building

```bash
# Windows (prioritized live capture & background/foreground input)
cargo build --release --bin wuwa-mcp

# Linux
cargo build --release --bin wuwa-mcp
```

### CLI Options

```bash
wuwa-mcp \
  --assets-dir ok-ww/assets/templates \
  [--bitblt] \
  [--send-input] \
  [--image path/to/frame.png] \
  [--frames-dir path/to/frames] \
  [--video path/to/video.mp4] \
  [--tesseract-lang chi_sim+eng]
```
