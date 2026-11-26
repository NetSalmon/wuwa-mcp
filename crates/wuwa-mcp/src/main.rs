mod config;
mod daemon;
mod protocol;
mod state;
mod tools;

use std::sync::Arc;

use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tracing_subscriber::EnvFilter;

use crate::config::ServerConfig;
use crate::protocol::{JsonRpcRequest, JsonRpcResponse, MCP_PROTOCOL_VERSION};
use crate::state::AppState;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    // Must precede any window/GDI/send-input call so measurements stay in
    // physical pixels on DPI-scaled displays.
    wuwa_platform::init_dpi_awareness();

    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::from_default_env())
        .with_writer(std::io::stderr)
        .init();

    let cfg = ServerConfig::from_args();
    let state = Arc::new(AppState::from_config(&cfg));

    if let Some(ref bind_addr) = cfg.daemon_addr {
        if let Err(e) = daemon::run_daemon(bind_addr, state) {
            tracing::error!(error = %e, "daemon exited with error");
            std::process::exit(1);
        }
        return;
    }

    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Ok(Some(line)) = lines.next_line().await {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let resp = JsonRpcResponse::err(Value::Null, -32700, format!("parse error: {e}"));
                write_response(&mut stdout, &resp).await;
                continue;
            }
        };

        let Some(id) = req.id.clone() else {
            // JSON-RPC notification (e.g. `notifications/initialized`); no response expected.
            continue;
        };

        let resp = dispatch(&state, id, &req.method, &req.params).await;
        write_response(&mut stdout, &resp).await;
    }
}

async fn dispatch(
    state: &Arc<AppState>,
    id: Value,
    method: &str,
    params: &Value,
) -> JsonRpcResponse {
    match method {
        "initialize" => JsonRpcResponse::ok(
            id,
            json!({
                "protocolVersion": MCP_PROTOCOL_VERSION,
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "wuwa-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }),
        ),
        "ping" => JsonRpcResponse::ok(id, json!({})),
        "tools/list" => JsonRpcResponse::ok(
            id,
            json!({
                "tools": tools::list_tools()
            }),
        ),
        "tools/call" => {
            let Some(tool_name) = params
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
            else {
                return JsonRpcResponse::err(id, -32602, "missing tool name");
            };
            let args = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let st = state.clone();
            let result =
                tokio::task::spawn_blocking(move || tools::call_tool(&st, &tool_name, &args))
                    .await
                    .unwrap_or_else(|e| {
                        json!({
                            "isError": true,
                            "content": [{ "type": "text", "text": format!("worker panic: {e}") }]
                        })
                    });
            JsonRpcResponse::ok(id, result)
        }
        _ => JsonRpcResponse::err(id, -32601, format!("method not found: {method}")),
    }
}

async fn write_response(stdout: &mut tokio::io::Stdout, resp: &JsonRpcResponse) {
    if let Ok(mut bytes) = serde_json::to_vec(resp) {
        bytes.push(b'\n');
        let _ = stdout.write_all(&bytes).await;
        let _ = stdout.flush().await;
    }
}
