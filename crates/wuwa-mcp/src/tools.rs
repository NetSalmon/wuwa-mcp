use std::io::Cursor;
use std::sync::Arc;

use base64::Engine;
use image::imageops::FilterType;
use image::{ImageBuffer, ImageFormat, Rgba};
use serde_json::{Value, json};
use wuwa_combat::CombatProfile;
use wuwa_io::{FrameSource, InputEvent, InputSink, KeyCode, MouseButton, NormPoint, NormRect};
use wuwa_platform::dual::{NetworkStreamSource, RemoteSoftLinkSink, RemoteSoftLinkSource};
use wuwa_platform::media::{FrameSequenceSource, ImageFileSource, VideoPipeSource};
use wuwa_vision::{find_template, sample_region_color};

use crate::protocol::ToolDefinition;
use crate::state::AppState;

pub fn list_tools() -> Vec<ToolDefinition> {
    vec![
        ToolDefinition {
            name: "get_status",
            description: "Get current FrameSource, InputSink, OS platform, and hotkey configuration.",
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "list_windows",
            description: "List visible OS windows, optionally filtered by title/class/process.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "filter": { "type": "string", "description": "Optional substring filter" }
                }
            }),
        },
        ToolDefinition {
            name: "configure_io",
            description: "Switch active FrameSource (window/image/video/frames) or InputSink (post_message/send_input/linux_xdotool/mock). `auto_window` leaves the source unattached when no game window exists instead of failing.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "source": {
                        "type": "string",
                        "enum": [
                            "auto_window", "remote_desktop_window",
                            "win32_print_window", "win32_bitblt", "win32_screen",
                            "linux_x11", "linux_v4l2",
                            "network_stream", "remote_soft_link",
                            "image_file", "frame_sequence", "video_pipe"
                        ]
                    },
                    "sink": {
                        "type": "string",
                        "enum": [
                            "auto_window", "remote_desktop_window",
                            "win32_post_message", "win32_send_input",
                            "linux_xdotool", "linux_usb_hid_gadget",
                            "remote_soft_link", "mock"
                        ]
                    },
                    "window_id": { "type": "integer", "description": "Optional target window ID from list_windows" },
                    "path": { "type": "string", "description": "File/dir/device/URL for image_file / frame_sequence / video_pipe / linux_v4l2 / network_stream" },
                    "addr": { "type": "string", "description": "Host:port for remote_soft_link (e.g. 192.168.1.50:9800)" },
                    "kbd_device": { "type": "string", "description": "USB HID keyboard gadget path (default /dev/hidg0)" },
                    "mouse_device": { "type": "string", "description": "USB HID mouse gadget path (default /dev/hidg1)" },
                    "absolute_mouse": { "type": "boolean", "default": true, "description": "Use absolute HID mouse reports for linux_usb_hid_gadget" },
                    "fps": { "type": "integer", "default": 60, "description": "Capture FPS for linux_v4l2" },
                    "width": { "type": "integer", "description": "Video width (default 1920)" },
                    "height": { "type": "integer", "description": "Video height (default 1080)" }
                }
            }),
        },
        ToolDefinition {
            name: "capture_frame",
            description: "Capture a frame from the active FrameSource, optionally cropped and downscaled, returning a base64 image + metadata.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "region": {
                        "type": "object",
                        "description": "Optional normalized crop region [0..1]",
                        "properties": {
                            "x": { "type": "number" },
                            "y": { "type": "number" },
                            "width": { "type": "number" },
                            "height": { "type": "number" }
                        },
                        "required": ["x", "y", "width", "height"]
                    },
                    "max_width": { "type": "integer", "description": "Optional max output width (e.g. 1280) to reduce token/bandwidth usage" },
                    "format": { "type": "string", "enum": ["png", "jpeg"], "description": "Image encoding (default jpeg)" }
                }
            }),
        },
        ToolDefinition {
            name: "list_templates",
            description: "Search indexed ok-ww template assets by name substring.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "default": 30 }
                }
            }),
        },
        ToolDefinition {
            name: "find_template",
            description: "Find a named template from ok-ww assets in the current frame.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "Template name from list_templates" },
                    "min_confidence": { "type": "number", "default": 0.8 },
                    "region": {
                        "type": "object",
                        "description": "Optional normalized search region [0..1]",
                        "properties": {
                            "x": { "type": "number" },
                            "y": { "type": "number" },
                            "width": { "type": "number" },
                            "height": { "type": "number" }
                        },
                        "required": ["x", "y", "width", "height"]
                    },
                    "use_reference_roi": { "type": "boolean", "default": true, "description": "If region is omitted, restrict search around the template's reference position for speed" }
                },
                "required": ["name"]
            }),
        },
        ToolDefinition {
            name: "sample_region",
            description: "Sample average RGB color and luminance in a normalized region [0..1].",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "number" },
                    "height": { "type": "number" }
                },
                "required": ["x", "y", "width", "height"]
            }),
        },
        ToolDefinition {
            name: "ocr_region",
            description: "Run configured OCR engine on a normalized screen region [0..1].",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "width": { "type": "number" },
                    "height": { "type": "number" }
                },
                "required": ["x", "y", "width", "height"]
            }),
        },
        ToolDefinition {
            name: "mouse_move",
            description: "Move cursor to normalized position [0..1] via active InputSink.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" }
                },
                "required": ["x", "y"]
            }),
        },
        ToolDefinition {
            name: "mouse_click",
            description: "Click mouse button at normalized position [0..1] via active InputSink.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number" },
                    "y": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"], "default": "left" },
                    "hold_ms": { "type": "integer", "default": 40 }
                },
                "required": ["x", "y"]
            }),
        },
        ToolDefinition {
            name: "mouse_drag",
            description: "Drag mouse between two normalized positions [0..1] via active InputSink.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "from_x": { "type": "number" },
                    "from_y": { "type": "number" },
                    "to_x": { "type": "number" },
                    "to_y": { "type": "number" },
                    "button": { "type": "string", "enum": ["left", "right", "middle"], "default": "left" },
                    "duration_ms": { "type": "integer", "default": 250 }
                },
                "required": ["from_x", "from_y", "to_x", "to_y"]
            }),
        },
        ToolDefinition {
            name: "mouse_wheel",
            description: "Scroll mouse wheel at normalized position [0..1]. Positive delta scrolls up.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "x": { "type": "number", "default": 0.5 },
                    "y": { "type": "number", "default": 0.5 },
                    "delta": { "type": "integer" }
                },
                "required": ["delta"]
            }),
        },
        ToolDefinition {
            name: "key_press",
            description: "Press and release a keyboard key (e.g. 'f', 'f2', 'space', 'escape', 'lshift').",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "key": { "type": "string" },
                    "hold_ms": { "type": "integer", "default": 40 }
                },
                "required": ["key"]
            }),
        },
        ToolDefinition {
            name: "key_down",
            description: "Hold down a keyboard key.",
            input_schema: json!({
                "type": "object",
                "properties": { "key": { "type": "string" } },
                "required": ["key"]
            }),
        },
        ToolDefinition {
            name: "key_up",
            description: "Release a keyboard key.",
            input_schema: json!({
                "type": "object",
                "properties": { "key": { "type": "string" } },
                "required": ["key"]
            }),
        },
        ToolDefinition {
            name: "game_action",
            description: "Trigger a semantic non-combat game action (interact, open_guidebook, open_bag, open_map, open_wheel, use_tool, jump, dodge, escape, skip_dialog).",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["interact", "open_guidebook", "open_bag", "open_map", "open_wheel", "use_tool", "jump", "dodge", "escape", "skip_dialog"]
                    }
                },
                "required": ["action"]
            }),
        },
        ToolDefinition {
            name: "get_mock_events",
            description: "Return recent recorded input events when using the mock InputSink.",
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "combat_start",
            description: "Start background auto-combat rotation using active FrameSource and InputSink.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "profile": {
                        "type": "string",
                        "enum": ["balanced", "quick_swap", "hypercarry"],
                        "default": "balanced"
                    },
                    "duration_secs": { "type": "integer", "description": "Optional max duration in seconds" },
                    "stop_when_out_of_combat": { "type": "boolean", "default": false }
                }
            }),
        },
        ToolDefinition {
            name: "combat_stop",
            description: "Stop the running auto-combat loop immediately.",
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "combat_status",
            description: "Get live status and telemetry from the auto-combat engine.",
            input_schema: json!({ "type": "object", "properties": {} }),
        },
        ToolDefinition {
            name: "combat_step",
            description: "Execute a single auto-combat decision tick.",
            input_schema: json!({
                "type": "object",
                "properties": {
                    "profile": {
                        "type": "string",
                        "enum": ["balanced", "quick_swap", "hypercarry"],
                        "default": "balanced"
                    }
                }
            }),
        },
    ]
}

fn text_ok(val: Value) -> Value {
    json!({
        "content": [{
            "type": "text",
            "text": serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string())
        }]
    })
}

fn tool_err(msg: impl Into<String>) -> Value {
    json!({
        "isError": true,
        "content": [{
            "type": "text",
            "text": msg.into()
        }]
    })
}

fn parse_rect(v: &Value) -> Option<NormRect> {
    Some(NormRect::new(
        v.get("x")?.as_f64()? as f32,
        v.get("y")?.as_f64()? as f32,
        v.get("width")?.as_f64()? as f32,
        v.get("height")?.as_f64()? as f32,
    ))
}

fn parse_button(s: Option<&str>) -> MouseButton {
    match s.unwrap_or("left") {
        "right" => MouseButton::Right,
        "middle" => MouseButton::Middle,
        _ => MouseButton::Left,
    }
}

pub fn call_tool(state: &AppState, name: &str, args: &Value) -> Value {
    match name {
        "get_status" => {
            let src_meta = state.current_source().metadata().ok();
            let (sink_name, sink_caps) = state.sink_info();
            text_ok(json!({
                "os": std::env::consts::OS,
                "source": src_meta,
                "sink": {
                    "backend": sink_name,
                    "capabilities": sink_caps,
                },
                "ocr_engine": state.ocr.name(),
                "indexed_templates": state.templates.list_names(None, usize::MAX).len(),
                "hotkeys": state.hotkeys.as_map(),
            }))
        }
        "list_windows" => {
            let filter = args.get("filter").and_then(Value::as_str);
            let windows = wuwa_platform::list_windows(filter);
            text_ok(json!({ "windows": windows }))
        }
        "configure_io" => handle_configure_io(state, args),
        "capture_frame" => handle_capture_frame(state, args),
        "list_templates" => {
            let query = args.get("query").and_then(Value::as_str);
            let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(30) as usize;
            let names = state.templates.list_names(query, limit);
            text_ok(json!({ "count": names.len(), "templates": names }))
        }
        "find_template" => handle_find_template(state, args),
        "sample_region" => {
            let Some(rect) = parse_rect(args) else {
                return tool_err("invalid region");
            };
            let src = state.current_source();
            match src.capture_frame(Some(&state.pool)) {
                Ok(frame) => {
                    let stats = sample_region_color(&frame, rect);
                    state.pool.release(frame.data);
                    text_ok(json!(stats))
                }
                Err(e) => tool_err(e.to_string()),
            }
        }
        "ocr_region" => {
            let Some(rect) = parse_rect(args) else {
                return tool_err("invalid region");
            };
            let src = state.current_source();
            match src.capture_frame(Some(&state.pool)) {
                Ok(frame) => {
                    let res = state.ocr.recognize_region(&frame, rect);
                    state.pool.release(frame.data);
                    match res {
                        Ok(r) => text_ok(json!(r)),
                        Err(e) => tool_err(e.to_string()),
                    }
                }
                Err(e) => tool_err(e.to_string()),
            }
        }
        "mouse_move" => {
            let (Some(x), Some(y)) = (
                args.get("x").and_then(Value::as_f64),
                args.get("y").and_then(Value::as_f64),
            ) else {
                return tool_err("missing x/y");
            };
            match state.send_input(&InputEvent::MouseMove {
                pos: NormPoint::new(x as f32, y as f32),
            }) {
                Ok(()) => text_ok(json!({ "ok": true })),
                Err(e) => tool_err(e.to_string()),
            }
        }
        "mouse_click" => {
            let (Some(x), Some(y)) = (
                args.get("x").and_then(Value::as_f64),
                args.get("y").and_then(Value::as_f64),
            ) else {
                return tool_err("missing x/y");
            };
            let button = parse_button(args.get("button").and_then(Value::as_str));
            let hold_ms = args.get("hold_ms").and_then(Value::as_u64).unwrap_or(40);
            match state.send_input(&InputEvent::MouseClick {
                pos: NormPoint::new(x as f32, y as f32),
                button,
                hold_ms,
            }) {
                Ok(()) => text_ok(json!({ "ok": true })),
                Err(e) => tool_err(e.to_string()),
            }
        }
        "mouse_drag" => {
            let (Some(fx), Some(fy), Some(tx), Some(ty)) = (
                args.get("from_x").and_then(Value::as_f64),
                args.get("from_y").and_then(Value::as_f64),
                args.get("to_x").and_then(Value::as_f64),
                args.get("to_y").and_then(Value::as_f64),
            ) else {
                return tool_err("missing from_x/from_y/to_x/to_y");
            };
            let button = parse_button(args.get("button").and_then(Value::as_str));
            let duration_ms = args
                .get("duration_ms")
                .and_then(Value::as_u64)
                .unwrap_or(250);
            match state.send_input(&InputEvent::MouseDrag {
                from: NormPoint::new(fx as f32, fy as f32),
                to: NormPoint::new(tx as f32, ty as f32),
                button,
                duration_ms,
            }) {
                Ok(()) => text_ok(json!({ "ok": true })),
                Err(e) => tool_err(e.to_string()),
            }
        }
        "mouse_wheel" => {
            let Some(delta) = args.get("delta").and_then(Value::as_i64) else {
                return tool_err("missing delta");
            };
            let x = args.get("x").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            let y = args.get("y").and_then(Value::as_f64).unwrap_or(0.5) as f32;
            match state.send_input(&InputEvent::MouseWheel {
                pos: NormPoint::new(x, y),
                delta: delta as i32,
            }) {
                Ok(()) => text_ok(json!({ "ok": true })),
                Err(e) => tool_err(e.to_string()),
            }
        }
        "key_press" | "key_down" | "key_up" => {
            let Some(key_str) = args.get("key").and_then(Value::as_str) else {
                return tool_err("missing key");
            };
            let Some(key) = KeyCode::parse(key_str) else {
                return tool_err(format!("unknown key: {key_str}"));
            };
            let ev = match name {
                "key_down" => InputEvent::KeyDown { key },
                "key_up" => InputEvent::KeyUp { key },
                _ => InputEvent::KeyPress {
                    key,
                    hold_ms: args.get("hold_ms").and_then(Value::as_u64).unwrap_or(40),
                },
            };
            match state.send_input(&ev) {
                Ok(()) => text_ok(json!({ "ok": true })),
                Err(e) => tool_err(e.to_string()),
            }
        }
        "game_action" => handle_game_action(state, args),
        "get_mock_events" => {
            let events = state.mock_sink.recent_events();
            text_ok(json!({ "count": events.len(), "events": events }))
        }
        "combat_start" => {
            let profile_name = args
                .get("profile")
                .and_then(Value::as_str)
                .unwrap_or("balanced");
            let Some(mut profile) = CombatProfile::from_name(profile_name) else {
                return tool_err(format!("unknown combat profile: {profile_name}"));
            };
            profile.skill_key = "e".into();
            profile.dodge_key = state.hotkeys.dodge.clone();
            if let Some(stop_ooc) = args.get("stop_when_out_of_combat").and_then(Value::as_bool) {
                profile.stop_when_out_of_combat = stop_ooc;
            }
            let max_dur = args.get("duration_secs").and_then(Value::as_u64);
            state.combat.start(
                state.current_source(),
                state.current_sink(),
                state.pool.clone(),
                state.templates.clone(),
                profile,
                max_dur,
            );
            text_ok(json!({ "status": state.combat.status() }))
        }
        "combat_stop" => {
            state.combat.stop();
            text_ok(json!({ "status": state.combat.status() }))
        }
        "combat_status" => text_ok(json!({ "status": state.combat.status() })),
        "combat_step" => {
            let profile_name = args
                .get("profile")
                .and_then(Value::as_str)
                .unwrap_or("balanced");
            let Some(mut profile) = CombatProfile::from_name(profile_name) else {
                return tool_err(format!("unknown combat profile: {profile_name}"));
            };
            profile.dodge_key = state.hotkeys.dodge.clone();
            let res = state.combat.step_once(
                state.current_source().as_ref(),
                state.current_sink().as_ref(),
                &state.pool,
                &state.templates,
                &profile,
            );
            text_ok(json!(res))
        }
        _ => tool_err(format!("unknown tool: {name}")),
    }
}

fn handle_capture_frame(state: &AppState, args: &Value) -> Value {
    let src = state.current_source();
    let frame = match src.capture_frame(Some(&state.pool)) {
        Ok(f) => f,
        Err(e) => return tool_err(e.to_string()),
    };

    let roi = args
        .get("region")
        .and_then(parse_rect)
        .unwrap_or(NormRect::FULL)
        .to_pixel(frame.width, frame.height);

    let crop_w = roi.width.max(1);
    let crop_h = roi.height.max(1);
    let rgba = frame.crop_rgba(roi.x, roi.y, crop_w, crop_h);
    let frame_w = frame.width;
    let frame_h = frame.height;
    let seq = frame.sequence;
    state.pool.release(frame.data);

    let mut img: ImageBuffer<Rgba<u8>, Vec<u8>> = match ImageBuffer::from_raw(crop_w, crop_h, rgba)
    {
        Some(i) => i,
        None => return tool_err("failed to construct image buffer"),
    };

    if let Some(max_w) = args.get("max_width").and_then(Value::as_u64) {
        let max_w = max_w as u32;
        if max_w > 0 && img.width() > max_w {
            let new_h = ((img.height() as f32 * max_w as f32) / img.width() as f32).round() as u32;
            img = image::imageops::resize(&img, max_w, new_h.max(1), FilterType::Triangle);
        }
    }

    let fmt_str = args.get("format").and_then(Value::as_str).unwrap_or("jpeg");
    let mut encoded = Vec::new();
    let mime = if fmt_str == "png" {
        if let Err(e) = img.write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png) {
            return tool_err(format!("PNG encode error: {e}"));
        }
        "image/png"
    } else {
        let rgb = image::DynamicImage::ImageRgba8(img).to_rgb8();
        if let Err(e) = rgb.write_to(&mut Cursor::new(&mut encoded), ImageFormat::Jpeg) {
            return tool_err(format!("JPEG encode error: {e}"));
        }
        "image/jpeg"
    };

    let b64 = base64::engine::general_purpose::STANDARD.encode(&encoded);
    json!({
        "content": [
            {
                "type": "image",
                "data": b64,
                "mimeType": mime
            },
            {
                "type": "text",
                "text": serde_json::to_string(&json!({
                    "frame_width": frame_w,
                    "frame_height": frame_h,
                    "sequence": seq,
                    "cropped_pixel_rect": roi,
                })).unwrap_or_default()
            }
        ]
    })
}

fn handle_find_template(state: &AppState, args: &Value) -> Value {
    let Some(name) = args.get("name").and_then(Value::as_str) else {
        return tool_err("missing template name");
    };
    let Some(entries) = state.templates.get_entries(name) else {
        return tool_err(format!("template '{name}' not found in registry"));
    };
    let min_conf = args
        .get("min_confidence")
        .and_then(Value::as_f64)
        .unwrap_or(0.8) as f32;
    let explicit_region = args.get("region").and_then(parse_rect);
    let use_ref_roi = args
        .get("use_reference_roi")
        .and_then(Value::as_bool)
        .unwrap_or(true);

    let frame = match state.current_source().capture_frame(Some(&state.pool)) {
        Ok(f) => f,
        Err(e) => return tool_err(e.to_string()),
    };

    let mut best = None;
    for entry in entries {
        let Ok(tmpl) = state
            .templates
            .load_scaled_luma(entry, frame.width, frame.height)
        else {
            continue;
        };

        let search_roi = explicit_region.or_else(|| {
            if use_ref_roi {
                let c = entry.expected_norm_pos();
                let tw = tmpl.width as f32 / frame.width.max(1) as f32;
                let th = tmpl.height as f32 / frame.height.max(1) as f32;
                let pad_x = (tw * 1.5).max(0.08);
                let pad_y = (th * 1.5).max(0.08);
                Some(NormRect::new(
                    (c.x - pad_x).max(0.0),
                    (c.y - pad_y).max(0.0),
                    (pad_x * 2.0).min(1.0),
                    (pad_y * 2.0).min(1.0),
                ))
            } else {
                None
            }
        });

        if let Some(m) = find_template(&frame, &tmpl, search_roi, min_conf) {
            let replace = best
                .as_ref()
                .is_none_or(|b: &wuwa_vision::MatchResult| m.confidence > b.confidence);
            if replace {
                best = Some(m);
            }
        }
    }

    state.pool.release(frame.data);
    match best {
        Some(m) => text_ok(json!({ "found": true, "match": m })),
        None => text_ok(json!({ "found": false })),
    }
}

fn handle_game_action(state: &AppState, args: &Value) -> Value {
    let Some(action) = args.get("action").and_then(Value::as_str) else {
        return tool_err("missing action");
    };

    if action == "skip_dialog" {
        let mut clicked = Vec::new();
        for tmpl_name in [
            "skip_dialog_check",
            "skip_quest_confirm_new",
            "skip_quest_confirm",
        ] {
            let res =
                handle_find_template(state, &json!({ "name": tmpl_name, "min_confidence": 0.78 }));
            if let Some(text) = res
                .get("content")
                .and_then(|c| c.get(0))
                .and_then(|i| i.get("text"))
                .and_then(Value::as_str)
                && let Ok(parsed) = serde_json::from_str::<Value>(text)
                && parsed.get("found").and_then(Value::as_bool) == Some(true)
                && let Some(center) = parsed.get("match").and_then(|m| m.get("center_norm"))
                && let (Some(cx), Some(cy)) = (
                    center.get("x").and_then(Value::as_f64),
                    center.get("y").and_then(Value::as_f64),
                )
            {
                let _ = state.send_input(&InputEvent::MouseClick {
                    pos: NormPoint::new(cx as f32, cy as f32),
                    button: MouseButton::Left,
                    hold_ms: 40,
                });
                clicked.push(tmpl_name);
            }
        }
        return text_ok(json!({ "action": "skip_dialog", "clicked_templates": clicked }));
    }

    let Some(key_str) = state.hotkeys.resolve_action(action) else {
        return tool_err(format!("unknown game action: {action}"));
    };
    let Some(key) = KeyCode::parse(key_str) else {
        return tool_err(format!("invalid configured key '{key_str}'"));
    };
    match state.send_input(&InputEvent::KeyPress { key, hold_ms: 40 }) {
        Ok(()) => text_ok(json!({ "ok": true, "action": action, "key": key_str })),
        Err(e) => tool_err(e.to_string()),
    }
}

fn handle_configure_io(state: &AppState, args: &Value) -> Value {
    if let Some(src_kind) = args.get("source").and_then(Value::as_str) {
        let new_src: Result<Arc<dyn FrameSource>, String> = match src_kind {
            "image_file" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing path".to_string());
                path.and_then(|p| {
                    ImageFileSource::new(p)
                        .map(|s| Arc::new(s) as Arc<dyn FrameSource>)
                        .map_err(|e| e.to_string())
                })
            }
            "frame_sequence" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing path".to_string());
                path.and_then(|p| {
                    FrameSequenceSource::new(p, true)
                        .map(|s| Arc::new(s) as Arc<dyn FrameSource>)
                        .map_err(|e| e.to_string())
                })
            }
            "video_pipe" => {
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing path".to_string());
                let w = args.get("width").and_then(Value::as_u64).unwrap_or(1920) as u32;
                let h = args.get("height").and_then(Value::as_u64).unwrap_or(1080) as u32;
                path.and_then(|p| {
                    VideoPipeSource::new(p, w, h)
                        .map(|s| Arc::new(s) as Arc<dyn FrameSource>)
                        .map_err(|e| e.to_string())
                })
            }
            "network_stream" => {
                let url = args
                    .get("path")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing path (stream URL)".to_string());
                let w = args.get("width").and_then(Value::as_u64).unwrap_or(1920) as u32;
                let h = args.get("height").and_then(Value::as_u64).unwrap_or(1080) as u32;
                url.and_then(|u| {
                    NetworkStreamSource::new(u, w, h)
                        .map(|s| Arc::new(s) as Arc<dyn FrameSource>)
                        .map_err(|e| e.to_string())
                })
            }
            "remote_soft_link" => {
                let addr = args
                    .get("addr")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing addr (host:port)".to_string());
                addr.and_then(|a| {
                    RemoteSoftLinkSource::connect(a)
                        .map(|s| Arc::new(s) as Arc<dyn FrameSource>)
                        .map_err(|e| e.to_string())
                })
            }
            #[cfg(target_os = "linux")]
            "linux_v4l2" => {
                let dev = args
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("/dev/video0");
                let w = args.get("width").and_then(Value::as_u64).unwrap_or(1920) as u32;
                let h = args.get("height").and_then(Value::as_u64).unwrap_or(1080) as u32;
                let fps = args.get("fps").and_then(Value::as_u64).unwrap_or(60) as u32;
                wuwa_platform::linux::V4l2CaptureSource::new(dev, w, h, fps)
                    .map(|s| Arc::new(s) as Arc<dyn FrameSource>)
                    .map_err(|e| e.to_string())
            }
            #[cfg(windows)]
            "auto_window"
            | "remote_desktop_window"
            | "win32_print_window"
            | "win32_bitblt"
            | "win32_screen" => {
                use wuwa_platform::windows::{WindowsCaptureSource, capture::CaptureMethod};
                let win = if let Some(id) = args.get("window_id").and_then(Value::as_u64) {
                    wuwa_platform::list_windows(None)
                        .into_iter()
                        .find(|w| w.id == id)
                } else if src_kind == "remote_desktop_window" {
                    wuwa_platform::find_remote_desktop_window()
                } else {
                    wuwa_platform::find_wuwa_window()
                };
                match win {
                    Some(w) => {
                        let method = match src_kind {
                            "win32_bitblt" => CaptureMethod::BitBlt,
                            "win32_screen" => CaptureMethod::ScreenRegion,
                            "win32_print_window" => CaptureMethod::PrintWindowRenderFull,
                            // auto_window / remote_desktop_window picks the best backend per frame.
                            _ => CaptureMethod::Auto,
                        };
                        Ok(Arc::new(WindowsCaptureSource::new(w.id, w.title, method)))
                    }
                    // `auto_window` states an intent, not a requirement: the game may simply
                    // be closed yet, so fall back to the unattached source and report it
                    // through get_status instead of failing the call.
                    None if src_kind == "auto_window" => {
                        Ok(Arc::new(crate::state::UnattachedSource))
                    }
                    None => Err("target window not found".into()),
                }
            }
            #[cfg(target_os = "linux")]
            "auto_window" | "remote_desktop_window" | "linux_x11" => {
                use wuwa_platform::linux::LinuxCaptureSource;
                let win = if let Some(id) = args.get("window_id").and_then(Value::as_u64) {
                    wuwa_platform::list_windows(None)
                        .into_iter()
                        .find(|w| w.id == id)
                } else if src_kind == "remote_desktop_window" {
                    wuwa_platform::find_remote_desktop_window()
                } else {
                    wuwa_platform::find_wuwa_window()
                };
                match win {
                    Some(w) => Ok(Arc::new(LinuxCaptureSource::new(w.id, w.title))),
                    None if src_kind == "auto_window" => {
                        Ok(Arc::new(crate::state::UnattachedSource))
                    }
                    None => Err("target window not found".into()),
                }
            }
            other => Err(format!("source '{other}' not supported on this OS")),
        };

        match new_src {
            Ok(s) => state.set_source(s),
            Err(e) => return tool_err(e),
        }
    }

    if let Some(sink_kind) = args.get("sink").and_then(Value::as_str) {
        let new_sink: Result<Arc<dyn InputSink>, String> = match sink_kind {
            "mock" => Ok(state.mock_sink.clone()),
            "remote_soft_link" => {
                let addr = args
                    .get("addr")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "missing addr (host:port)".to_string());
                addr.and_then(|a| {
                    RemoteSoftLinkSink::connect(a)
                        .map(|s| Arc::new(s) as Arc<dyn InputSink>)
                        .map_err(|e| e.to_string())
                })
            }
            #[cfg(target_os = "linux")]
            "linux_usb_hid_gadget" => {
                let kbd = args
                    .get("kbd_device")
                    .and_then(Value::as_str)
                    .unwrap_or("/dev/hidg0");
                let mouse = args
                    .get("mouse_device")
                    .and_then(Value::as_str)
                    .unwrap_or("/dev/hidg1");
                let abs = args
                    .get("absolute_mouse")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);
                Ok(Arc::new(wuwa_platform::linux::UsbHidGadgetSink::new(
                    kbd, mouse, abs,
                )))
            }
            #[cfg(windows)]
            "auto_window" | "remote_desktop_window" | "win32_post_message" | "win32_send_input" => {
                use wuwa_platform::windows::{PostMessageInputSink, SendInputSink};
                let wid = args.get("window_id").and_then(Value::as_u64).or_else(|| {
                    if sink_kind == "remote_desktop_window" {
                        wuwa_platform::find_remote_desktop_window().map(|w| w.id)
                    } else {
                        wuwa_platform::find_wuwa_window().map(|w| w.id)
                    }
                });
                match wid {
                    Some(id)
                        if sink_kind == "win32_send_input"
                            || sink_kind == "remote_desktop_window" =>
                    {
                        Ok(Arc::new(SendInputSink::new(id)))
                    }
                    Some(id) => Ok(Arc::new(PostMessageInputSink::new(id))),
                    None => Err("target window not found".into()),
                }
            }
            #[cfg(target_os = "linux")]
            "auto_window" | "remote_desktop_window" | "linux_xdotool" => {
                use wuwa_platform::linux::LinuxInputSink;
                let wid = args.get("window_id").and_then(Value::as_u64).or_else(|| {
                    if sink_kind == "remote_desktop_window" {
                        wuwa_platform::find_remote_desktop_window().map(|w| w.id)
                    } else {
                        wuwa_platform::find_wuwa_window().map(|w| w.id)
                    }
                });
                match wid {
                    Some(id) => Ok(Arc::new(LinuxInputSink::new(id))),
                    None => Err("target window not found".into()),
                }
            }
            other => Err(format!("sink '{other}' not supported on this OS")),
        };

        match new_sink {
            Ok(s) => state.set_sink(s),
            Err(e) => return tool_err(e),
        }
    }

    call_tool(state, "get_status", &json!({}))
}
