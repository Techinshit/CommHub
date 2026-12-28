use crate::sessions::SessionManager;
use crate::SourceSite;
use base64::Engine;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::Mutex;

/// `<video>`/`<source>`는 쿠키·Referer가 필요한 원본 사이트에 직접 요청할 수 없어서
/// 로컬(127.0.0.1) HTTP 프록시를 통해 Range 요청을 그대로 중계한다.
#[derive(Clone)]
pub struct MediaProxy {
    pub port: u16,
    pub token: String,
}

impl MediaProxy {
    pub fn start(sessions: Arc<Mutex<SessionManager>>) -> Self {
        let token = make_token();
        let listener = match std::net::TcpListener::bind(("127.0.0.1", 0)) {
            Ok(listener) => listener,
            Err(_) => return Self { port: 0, token },
        };
        let port = listener.local_addr().map(|addr| addr.port()).unwrap_or(0);
        if listener.set_nonblocking(true).is_err() {
            return Self { port: 0, token };
        }
        let token_for_server = token.clone();
        tauri::async_runtime::spawn(async move {
            // Tauri setup 단계에서는 아직 Tokio 컨텍스트가 없을 수 있으므로
            // 비동기 런타임 내부에서 Tokio 리스너로 변환한다.
            let listener = match tokio::net::TcpListener::from_std(listener) {
                Ok(listener) => listener,
                Err(_) => return,
            };
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let sessions = sessions.clone();
                        let token = token_for_server.clone();
                        tokio::spawn(async move {
                            let _ = handle_connection(stream, sessions, token).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                }
            }
        });
        Self { port, token }
    }

    pub fn url_for(&self, source: &SourceSite, media_url: &str) -> Result<String, String> {
        if self.port == 0 {
            return Err("로컬 미디어 프록시를 시작하지 못했습니다.".to_string());
        }
        let source_part = match source {
            SourceSite::Dcinside => "dc",
            SourceSite::Arcalive => "arca",
            SourceSite::Bluesky | SourceSite::Mastodon | SourceSite::X => {
                return Err("SNS 미디어는 로컬 미디어 프록시를 사용하지 않습니다.".to_string());
            }
        };
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(media_url.as_bytes());
        Ok(format!(
            "http://127.0.0.1:{}/m/{}/{}/{}",
            self.port, self.token, source_part, encoded
        ))
    }
}

fn make_token() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    format!("{:x}{:x}", now, std::process::id())
}

struct ParsedRequest {
    method: String,
    target: String,
    range: Option<String>,
}

async fn read_request(stream: &mut TcpStream) -> Option<ParsedRequest> {
    let mut buffer = Vec::with_capacity(4096);
    let mut chunk = [0u8; 2048];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if buffer.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        if buffer.len() > 32 * 1024 {
            return None;
        }
    }

    let text = String::from_utf8_lossy(&buffer);
    let mut lines = text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("range") {
                range = Some(value.trim().to_string());
            }
        }
    }
    Some(ParsedRequest {
        method,
        target,
        range,
    })
}

async fn write_simple_error(stream: &mut TcpStream, status: &str, body: &str) {
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn handle_connection(
    mut stream: TcpStream,
    sessions: Arc<Mutex<SessionManager>>,
    expected_token: String,
) -> Result<(), String> {
    let request = tokio::time::timeout(Duration::from_secs(10), read_request(&mut stream))
        .await
        .map_err(|_| "요청 시간 초과".to_string())?
        .ok_or_else(|| "요청을 읽지 못했습니다.".to_string())?;

    if request.method != "GET" && request.method != "HEAD" {
        write_simple_error(&mut stream, "405 Method Not Allowed", "method not allowed").await;
        return Ok(());
    }

    let parts: Vec<&str> = request.target.split('/').collect();
    // ["", "m", token, source, base64url]
    if parts.len() < 5 || parts[1] != "m" || parts[2] != expected_token {
        write_simple_error(&mut stream, "403 Forbidden", "forbidden").await;
        return Ok(());
    }

    let source = match parts[3] {
        "dc" => SourceSite::Dcinside,
        "arca" => SourceSite::Arcalive,
        _ => {
            write_simple_error(&mut stream, "404 Not Found", "unknown source").await;
            return Ok(());
        }
    };

    let encoded_url = parts[4..].join("/");
    let url_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(encoded_url.as_bytes())
        .map_err(|_| "invalid media url".to_string())?;
    let media_url = String::from_utf8(url_bytes).map_err(|_| "invalid media url".to_string())?;

    let cookie = {
        let mgr = sessions.lock().await;
        mgr.cookie_header(&source)
    };

    let upstream = match crate::adapters::proxy_media(
        &source,
        &media_url,
        request.range.as_deref(),
        cookie.as_deref(),
    )
    .await
    {
        Ok(response) => response,
        Err(error) => {
            let body = format!("media upstream error: {error}");
            write_simple_error(&mut stream, "502 Bad Gateway", &body).await;
            return Ok(());
        }
    };

    let status = upstream.status();
    let headers = upstream.headers().clone();
    let mut head = format!(
        "HTTP/1.1 {} {}\r\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or("OK")
    );
    for name in [
        reqwest::header::CONTENT_TYPE.as_str(),
        reqwest::header::CONTENT_LENGTH.as_str(),
        reqwest::header::CONTENT_RANGE.as_str(),
        reqwest::header::ACCEPT_RANGES.as_str(),
        reqwest::header::LAST_MODIFIED.as_str(),
        reqwest::header::ETAG.as_str(),
        reqwest::header::CACHE_CONTROL.as_str(),
    ] {
        if let Some(value) = headers.get(name) {
            if let Ok(text) = value.to_str() {
                head.push_str(&format!("{}: {}\r\n", name, text));
            }
        }
    }
    if !headers.contains_key(reqwest::header::ACCEPT_RANGES) {
        head.push_str("Accept-Ranges: bytes\r\n");
    }
    head.push_str("Connection: close\r\n\r\n");

    if stream.write_all(head.as_bytes()).await.is_err() {
        return Ok(());
    }
    if request.method == "HEAD" {
        let _ = stream.shutdown().await;
        return Ok(());
    }

    let mut upstream = upstream;
    loop {
        match upstream.chunk().await {
            Ok(Some(chunk)) => {
                if stream.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }
    let _ = stream.shutdown().await;
    Ok(())
}
