use std::io::{Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;

use image::{ImageBuffer, ImageFormat, Rgba};
use wuwa_io::InputEvent;
use wuwa_platform::dual::{REMOTE_OP_FRAME, REMOTE_OP_INPUT, REMOTE_OP_META};

use crate::state::AppState;

/// Runs a lightweight TCP soft-link daemon so a remote controller (e.g. ARM Linux)
/// can capture frames and inject inputs over LAN.
pub fn run_daemon(bind_addr: &str, state: Arc<AppState>) -> std::io::Result<()> {
    let listener = TcpListener::bind(bind_addr)?;
    tracing::info!(addr = bind_addr, "wuwa-mcp soft-link daemon listening");

    for stream in listener.incoming() {
        match stream {
            Ok(s) => {
                let st = state.clone();
                thread::spawn(move || {
                    if let Err(e) = handle_client(s, &st) {
                        tracing::debug!(error = %e, "soft-link client disconnected");
                    }
                });
            }
            Err(e) => {
                tracing::warn!(error = %e, "daemon accept error");
            }
        }
    }
    Ok(())
}

fn handle_client(mut stream: TcpStream, state: &AppState) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    let mut op = [0u8; 1];

    loop {
        stream.read_exact(&mut op)?;
        match op[0] {
            REMOTE_OP_META => match state.current_source().metadata() {
                Ok(meta) => {
                    stream.write_all(&[0])?;
                    stream.write_all(&meta.width.to_le_bytes())?;
                    stream.write_all(&meta.height.to_le_bytes())?;
                }
                Err(_) => {
                    stream.write_all(&[1, 0, 0, 0, 0, 0, 0, 0, 0])?;
                }
            },
            REMOTE_OP_FRAME => match state.current_source().capture_frame(Some(&state.pool)) {
                Ok(frame) => {
                    let rgba = frame.crop_rgba(0, 0, frame.width, frame.height);
                    let w = frame.width;
                    let h = frame.height;
                    state.pool.release(frame.data);

                    let mut jpeg = Vec::new();
                    let ok = ImageBuffer::<Rgba<u8>, Vec<u8>>::from_raw(w, h, rgba)
                        .map(|img| image::DynamicImage::ImageRgba8(img).to_rgb8())
                        .is_some_and(|rgb| {
                            rgb.write_to(&mut Cursor::new(&mut jpeg), ImageFormat::Jpeg)
                                .is_ok()
                        });

                    if ok {
                        stream.write_all(&[0])?;
                        stream.write_all(&(jpeg.len() as u32).to_le_bytes())?;
                        stream.write_all(&jpeg)?;
                    } else {
                        stream.write_all(&[1])?;
                    }
                }
                Err(_) => {
                    stream.write_all(&[1])?;
                }
            },
            REMOTE_OP_INPUT => {
                let mut len_buf = [0u8; 4];
                stream.read_exact(&mut len_buf)?;
                let len = u32::from_le_bytes(len_buf) as usize;
                if len > 1024 * 1024 {
                    stream.write_all(&[1])?;
                    continue;
                }
                let mut payload = vec![0u8; len];
                stream.read_exact(&mut payload)?;
                let ok = serde_json::from_slice::<InputEvent>(&payload)
                    .ok()
                    .is_some_and(|ev| state.send_input(&ev).is_ok());
                stream.write_all(&[u8::from(!ok)])?;
            }
            _ => {
                stream.write_all(&[1])?;
            }
        }
        stream.flush()?;
    }
}
