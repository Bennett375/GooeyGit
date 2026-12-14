//! Embedded MCP (Model Context Protocol) server.
//!
//! GooeyGit can serve its git tools over Streamable HTTP on localhost so
//! MCP-capable clients (Claude Desktop, Cursor, Ollama via a host that
//! supports MCP, etc.) can inspect and operate on repositories. It is a
//! stateless JSON-RPC subset: `initialize`, `ping`, `tools/list`,
//! `tools/call` (notifications get no response, per spec). GET/DELETE on
//! the endpoint return 405 — there is no server-initiated SSE stream.
//!
//! Binding is loopback-only (127.0.0.1): the server never listens on a
//! network interface. Tools are the same read/write-safe set the in-app
//! agent uses — no push/pull/delete-branch/discard over MCP.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use crate::agent;
use crate::models::McpStatus;

type McpResult<T> = Result<T, String>;

const PROTOCOL_VERSION: &str = "2025-03-26";
const MAX_REQUEST_BYTES: usize = 5 * 1024 * 1024;

struct ServerHandle {
    running: Arc<AtomicBool>,
    port: u16,
}

static SERVER: Mutex<Option<ServerHandle>> = Mutex::new(None);

fn url_for(port: u16) -> String {
    format!("http://127.0.0.1:{port}/mcp")
}

pub fn status() -> McpStatus {
    let guard = SERVER.lock().unwrap();
    match &*guard {
        Some(handle) if handle.running.load(Ordering::SeqCst) => McpStatus {
            running: true,
            port: handle.port,
            url: url_for(handle.port),
        },
        _ => McpStatus {
            running: false,
            port: 7337,
            url: url_for(7337),
        },
    }
}

pub async fn start(port: u16) -> McpResult<McpStatus> {
    if port == 0 {
        return Err("Choose a port for the MCP server (1–65535).".to_string());
    }
    {
        let guard = SERVER.lock().unwrap();
        if guard
            .as_ref()
            .map(|h| h.running.load(Ordering::SeqCst))
            .unwrap_or(false)
        {
            return Ok(status());
        }
    }
    let listener = TcpListener::bind(("127.0.0.1", port))
        .await
        .map_err(|e| {
            format!("Could not start the MCP server on port {port} ({e}). Is something else using that port?")
        })?;

    let running = Arc::new(AtomicBool::new(true));
    let flag = running.clone();
    tokio::spawn(async move {
        loop {
            match tokio::time::timeout(std::time::Duration::from_millis(300), listener.accept()).await {
                Ok(Ok((stream, _))) => {
                    tokio::spawn(async move {
                        let _ = handle_connection(stream).await;
                    });
                }
                Ok(Err(_)) => break,
                Err(_) => {
                    if !flag.load(Ordering::SeqCst) {
                        break;
                    }
                }
            }
        }
    });

    *SERVER.lock().unwrap() = Some(ServerHandle {
        running,
        port,
    });
    Ok(status())
}

pub fn stop() -> McpResult<McpStatus> {
    let mut guard = SERVER.lock().unwrap();
    let port = guard.as_ref().map(|h| h.port).unwrap_or(7337);
    if let Some(handle) = guard.take() {
        handle.running.store(false, Ordering::SeqCst);
    }
    Ok(McpStatus {
        running: false,
        port,
        url: url_for(port),
    })
}

/* ---------------- HTTP plumbing (one request per connection) ---------------- */

async fn read_request(
    stream: &mut tokio::net::TcpStream,
) -> Option<(String, String, Vec<u8>)> {
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        // Stop once headers + declared body have fully arrived.
        if let Some(pos) = find_subsequence(&buf, b"\r\n\r\n") {
            let headers = String::from_utf8_lossy(&buf[..pos]).to_string();
            let wanted = parse_content_length(&headers);
            if buf.len() >= pos + 4 + wanted {
                break;
            }
        }
        if buf.len() > MAX_REQUEST_BYTES {
            return None;
        }
        match stream.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(_) => return None,
        }
    }
    let pos = find_subsequence(&buf, b"\r\n\r\n")?;
    let header_text = String::from_utf8_lossy(&buf[..pos]).to_string();
    let mut lines = header_text.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.to_string();
    let body = buf[pos + 4..].to_vec();
    Some((method, path, body))
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || haystack.len() < needle.len() {
        return None;
    }
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

/// Pure header parsing, unit-tested below.
fn parse_content_length(headers: &str) -> usize {
    for line in headers.lines() {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                return value.trim().parse().unwrap_or(0);
            }
        }
    }
    0
}

async fn write_response(
    stream: &mut tokio::net::TcpStream,
    code: u16,
    reason: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let head = format!(
        "HTTP/1.1 {code} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

async fn handle_connection(mut stream: tokio::net::TcpStream) -> std::io::Result<()> {
    let Some((method, path, body)) = read_request(&mut stream).await else {
        return Ok(());
    };
    let is_mcp_path = path == "/mcp" || path.starts_with("/mcp?");
    if !is_mcp_path {
        let _ = write_response(&mut stream, 404, "Not Found", "text/plain", b"Not found").await;
        return Ok(());
    }
    if method != "POST" {
        let body = br#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"This MCP server is stateless and does not offer a GET stream. POST JSON-RPC to /mcp."},"id":null}"#;
        let _ = write_response(&mut stream, 405, "Method Not Allowed", "application/json", body).await;
        return Ok(());
    }
    let request: Value = match serde_json::from_slice(&body) {
        Ok(value) => value,
        Err(_) => {
            let body = br#"{"jsonrpc":"2.0","error":{"code":-32700,"message":"Parse error"},"id":null}"#;
            let _ = write_response(&mut stream, 200, "OK", "application/json", body).await;
            return Ok(());
        }
    };
    match dispatch_rpc(&request) {
        Some(response) => {
            let text = response.to_string();
            let _ = write_response(
                &mut stream,
                200,
                "OK",
                "application/json",
                text.as_bytes(),
            )
            .await;
        }
        None => {
            // Notification: accepted, no body (per MCP/JSON-RPC rules).
            let _ = write_response(&mut stream, 202, "Accepted", "application/json", b"").await;
        }
    }
    Ok(())
}

/* ---------------- JSON-RPC dispatch ---------------- */

/// The shared tool definitions are in OpenAI function-calling shape
/// (for the in-app agent); MCP `tools/list` wants the flat
/// `{name, description, inputSchema}` shape. Translate here.
fn mcp_tool_definitions() -> Vec<Value> {
    agent::tool_definitions()
        .iter()
        .map(|definition| {
            json!({
                "name": definition.pointer("/function/name").cloned().unwrap_or(Value::Null),
                "description": definition.pointer("/function/description").cloned().unwrap_or(Value::Null),
                "inputSchema": definition.pointer("/function/parameters").cloned().unwrap_or_else(|| json!({"type": "object", "properties": {}})),
            })
        })
        .collect()
}

fn success(id: &Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

/// Handle one JSON-RPC message. Returns `None` for notifications
/// (requests without an `id`), which must not be answered.
/// Pure (no I/O) so it can be unit-tested; `tools/call` executes real
/// git operations through the shared agent tool dispatch.
pub fn dispatch_rpc(request: &Value) -> Option<Value> {
    let method = request.get("method").and_then(Value::as_str)?;
    let Some(id) = request.get("id").cloned() else {
        return None; // notification
    };
    let params = request.get("params").cloned().unwrap_or_else(|| json!({}));

    let response = match method {
        "initialize" => success(
            &id,
            json!({
                "protocolVersion": params.get("protocolVersion").and_then(Value::as_str).unwrap_or(PROTOCOL_VERSION),
                "capabilities": {"tools": {}},
                "serverInfo": {
                    "name": "gooeygit",
                    "title": "GooeyGit",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "instructions": "Tools operate on local git repositories by absolute path. Read status/conflicts/diffs before writing. There are deliberately no push/pull/delete tools here — publishing stays a human action in GooeyGit.",
            }),
        ),
        "ping" => success(&id, json!({})),
        "tools/list" => success(&id, json!({"tools": mcp_tool_definitions()})),
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
            let arguments = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match agent::dispatch_tool(&name, &arguments, None) {
                Ok(text) => success(
                    &id,
                    json!({
                        "content": [{"type": "text", "text": text}],
                        "isError": false,
                    }),
                ),
                Err(e) => success(
                    &id,
                    json!({
                        "content": [{"type": "text", "text": e}],
                        "isError": true,
                    }),
                ),
            }
        }
        _ => error(&id, -32601, &format!("Method not found: {method}")),
    };
    Some(response)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_content_length_header() {
        let headers = "POST /mcp HTTP/1.1\r\nContent-Length: 42\r\nContent-Type: application/json";
        assert_eq!(parse_content_length(headers), 42);
        assert_eq!(parse_content_length("GET / HTTP/1.1"), 0);
        assert_eq!(parse_content_length("x: y\r\ncontent-length: 7"), 7);
    }

    #[test]
    fn answers_initialize_and_tools_list() {
        let init = dispatch_rpc(&json!({
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-03-26", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}
        }))
        .unwrap();
        assert_eq!(init["result"]["serverInfo"]["name"], "gooeygit");
        assert!(init["result"]["capabilities"]["tools"].is_object());

        let list = dispatch_rpc(&json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})).unwrap();
        let tools = list["result"]["tools"].as_array().unwrap();
        assert!(tools.len() >= 10);
        assert!(tools.iter().any(|t| t["name"] == "get_repo_status"));
        assert!(tools.iter().any(|t| t["name"] == "resolve_conflict_content"));
    }

    #[test]
    fn notifications_get_no_response_and_unknown_methods_error() {
        assert!(dispatch_rpc(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"})).is_none());
        let unknown = dispatch_rpc(&json!({"jsonrpc": "2.0", "id": 9, "method": "bogus/method"})).unwrap();
        assert_eq!(unknown["error"]["code"], -32601);
    }

    #[test]
    fn http_server_answers_initialize_over_a_socket() {
        use std::io::{Read, Write};
        // Find a free port, then hand it to the MCP server.
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);

        let runtime = tokio::runtime::Runtime::new().unwrap();
        let response = runtime.block_on(async {
            let started = start(port).await.unwrap();
            assert!(started.running);
            let exchange = tokio::task::spawn_blocking(move || {
                let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
                stream
                    .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                    .unwrap();
                let body = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
                write!(
                    stream,
                    "POST /mcp HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                )
                .unwrap();
                let mut out = String::new();
                stream.read_to_string(&mut out).unwrap();
                out
            })
            .await
            .unwrap();
            let _ = stop();
            exchange
        });
        assert!(response.contains("200 OK"), "response was: {response}");
        assert!(response.contains("gooeygit"), "response was: {response}");
    }

    #[test]
    fn tools_call_surfaces_tool_errors_as_is_error() {
        // No path argument -> dispatch error, reported (not thrown) per MCP.
        let resp = dispatch_rpc(&json!({
            "jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "get_repo_status", "arguments": {}}
        }))
        .unwrap();
        assert_eq!(resp["result"]["isError"], true);
        assert!(resp["result"]["content"][0]["text"].as_str().unwrap().contains("path"));
    }
}
