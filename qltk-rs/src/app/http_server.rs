//! Zero-dependency Tokio HTTP/1.1 + SSE server (`127.0.0.1:20369`) serving embedded `frontend/*` & `/api/*`.

use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

use crate::app::App;
use crate::store::layout::{lookup_frontend_asset, APP_ICON_BYTES};

const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize, Default)]
struct RpcRequest {
    #[serde(default)]
    args: Vec<Value>,
}

#[derive(Serialize)]
struct RpcResponse {
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

pub async fn start_http_server(app: Arc<App>, preferred_port: u16) -> Result<u16, String> {
    let mut listener = None;
    let mut actual_port = preferred_port;
    for p in preferred_port..=preferred_port.saturating_add(20) {
        if let Ok(ln) = TcpListener::bind(("127.0.0.1", p)).await {
            listener = Some(ln);
            actual_port = p;
            break;
        }
    }
    let ln = listener.ok_or_else(|| format!("không mở được Web QLTK quanh :{}", preferred_port))?;
    *app.active_ui_port.lock().unwrap() = actual_port as i32;

    tokio::spawn(async move {
        while let Ok((stream, _)) = ln.accept().await {
            let _ = stream.set_nodelay(true);
            let app_c = app.clone();
            tokio::spawn(async move {
                let _ = handle_http_conn(stream, app_c).await;
            });
        }
    });
    Ok(actual_port)
}

async fn handle_http_conn(stream: TcpStream, app: Arc<App>) -> std::io::Result<()> {
    let mut reader = BufReader::with_capacity(8192, stream);
    let mut req_line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut req_line))
        .await
        .unwrap_or(Ok(0))?;
    if n == 0 {
        return Ok(());
    }
    let parts: Vec<&str> = req_line.trim().split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0].to_string();
    let path = parts[1].split('?').next().unwrap_or("/").to_string();

    let mut content_len: usize = 0;
    loop {
        let mut hline = String::new();
        let hn = reader.read_line(&mut hline).await?;
        if hn == 0 || hline == "\r\n" || hline == "\n" {
            break;
        }
        if let Some((k, v)) = hline.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_len = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }

    if path == "/api/events" {
        let mut stream = reader.into_inner();
        let hdr = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: keep-alive\r\nX-Accel-Buffering: no\r\n\r\n";
        stream.write_all(hdr.as_bytes()).await?;
        if let Ok(init_json) = serde_json::to_string(&app.get_live_snapshot()) {
            stream
                .write_all(format!("event: state_update\ndata: {}\n\n", init_json).as_bytes())
                .await?;
        }
        let mut rx = app.mgr.sse_tx.subscribe();
        loop {
            match tokio::time::timeout(Duration::from_secs(15), rx.recv()).await {
                Ok(Ok(_)) | Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {
                    if let Ok(json) = serde_json::to_string(&app.get_live_snapshot()) {
                        if stream
                            .write_all(format!("event: state_update\ndata: {}\n\n", json).as_bytes())
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
                Err(_) => {
                    if stream.write_all(b": keepalive\n\n").await.is_err() {
                        break;
                    }
                }
                Ok(Err(_)) => break,
            }
        }
        return Ok(());
    }

    let mut body = Vec::new();
    if content_len > 0 && content_len <= MAX_BODY_BYTES {
        body.resize(content_len, 0);
        reader.read_exact(&mut body).await?;
    }
    let mut stream = reader.into_inner();

    if method == "OPTIONS" {
        return write_response(&mut stream, "204 No Content", "text/plain", b"").await;
    }

    if let Some(rpc_method) = path.strip_prefix("/api/") {
        if method == "GET" && rpc_method == "health" {
            return write_response(&mut stream, "200 OK", "application/json", br#"{"ok":true}"#).await;
        }
        let req: RpcRequest = if body.is_empty() {
            RpcRequest::default()
        } else {
            serde_json::from_slice(&body).unwrap_or_default()
        };
        let resp = match app.dispatch_api(rpc_method, req.args).await {
            Ok(v) => RpcResponse { result: Some(v), error: None },
            Err(e) => RpcResponse { result: None, error: Some(e) },
        };
        let bytes = serde_json::to_vec(&resp).unwrap_or_else(|_| b"{}".to_vec());
        return write_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes).await;
    }

    if path == "/favicon.ico" {
        return write_response(&mut stream, "200 OK", "image/x-icon", APP_ICON_BYTES).await;
    }

    if let Some((ct, asset)) = lookup_frontend_asset(&path) {
        return write_response(&mut stream, "200 OK", ct, asset).await;
    }

    write_response(&mut stream, "404 Not Found", "text/plain; charset=utf-8", b"Not found").await
}

async fn write_response(stream: &mut TcpStream, status: &str, ct: &str, body: &[u8]) -> std::io::Result<()> {
    let hdr = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        ct,
        body.len()
    );
    stream.write_all(hdr.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}
