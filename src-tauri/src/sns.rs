use crate::adapters::format_post_time;
use crate::{BoardSubscription, Comment, PostDetail, PostSummary, SourceSite};
use scraper::Html;
use serde_json::Value;
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

const SNS_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024;
const BLUESKY_PUBLIC_API: &str = "https://public.api.bsky.app/xrpc/";

fn build_json_client(resolved: Option<(&str, &[SocketAddr])>) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(concat!(
            "CommHub/",
            env!("CARGO_PKG_VERSION"),
            " (desktop client; +https://github.com/Techinshit/CommHub)"
        ))
        .timeout(SNS_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none());
    if let Some((host, addrs)) = resolved {
        builder = builder.resolve_to_addrs(host, addrs);
    }
    builder.build().map_err(|e| e.to_string())
}

fn encode_query(pairs: &[(&str, &str)]) -> String {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in pairs {
        query.append_pair(key, value);
    }
    query.finish()
}

fn validate_public_host(raw: &str) -> Result<String, String> {
    let host = raw.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || host.contains(':') || host.contains('[') {
        return Err("Mastodon 인스턴스 주소가 올바르지 않습니다.".to_string());
    }
    if host.parse::<IpAddr>().is_ok()
        || host == "localhost"
        || host.ends_with(".localhost")
        || host.ends_with(".local")
        || host.ends_with(".internal")
    {
        return Err("Mastodon 인스턴스는 공개 도메인이어야 합니다.".to_string());
    }
    if !host.contains('.')
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err("Mastodon 인스턴스 주소가 올바르지 않습니다.".to_string());
    }
    if host
        .split('.')
        .any(|label| label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-'))
    {
        return Err("Mastodon 인스턴스 주소가 올바르지 않습니다.".to_string());
    }
    Ok(host)
}

fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let octets = v4.octets();
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                || octets[0] == 0
                || (octets[0] == 100 && (octets[1] & 0xc0) == 64)
                || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
                || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80
                || (first & 0xffc0) == 0xfec0
                || v6
                    .to_ipv4()
                    .map(|v4| is_disallowed_ip(IpAddr::V4(v4)))
                    .unwrap_or(false)
        }
    }
}

async fn resolve_public_addrs(host: &str) -> Result<Vec<SocketAddr>, String> {
    let addrs: Vec<SocketAddr> = tokio::net::lookup_host((host, 443))
        .await
        .map_err(|e| format!("{host} 주소를 확인하지 못했습니다: {e}"))?
        .collect();
    if addrs.is_empty() {
        return Err(format!("{host} 주소를 찾지 못했습니다."));
    }
    if addrs.iter().any(|addr| is_disallowed_ip(addr.ip())) {
        return Err("내부/사설 네트워크 주소로는 요청할 수 없습니다.".to_string());
    }
    Ok(addrs)
}

async fn get_json(url: &str) -> Result<Value, String> {
    let parsed = url::Url::parse(url).map_err(|e| e.to_string())?;
    if parsed.scheme() != "https" {
        return Err("https URL만 요청할 수 있습니다.".to_string());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("자격 증명이 포함된 URL은 요청할 수 없습니다.".to_string());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "호스트가 없는 URL입니다.".to_string())?
        .to_string();
    // 검증한 IP로 연결을 고정해 DNS 재바인딩으로 내부 주소에 접근하는 것을 막는다.
    let resolved = if host == "public.api.bsky.app" {
        None
    } else {
        let validated = validate_public_host(&host)?;
        let addrs = resolve_public_addrs(&validated).await?;
        Some((validated, addrs))
    };

    let client = build_json_client(
        resolved
            .as_ref()
            .map(|(host, addrs)| (host.as_str(), addrs.as_slice())),
    )?;
    let mut response = client
        .get(parsed)
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("SNS 요청 실패: {e}"))?;
    let status = response.status();
    if response
        .content_length()
        .map(|len| len > MAX_RESPONSE_BYTES as u64)
        .unwrap_or(false)
    {
        return Err("SNS 응답 크기가 너무 큽니다.".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("SNS 응답을 읽지 못했습니다: {e}"))?
    {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("SNS 응답 크기가 너무 큽니다.".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }
    if !status.is_success() {
        let body = String::from_utf8_lossy(&bytes);
        let snippet: String = body.chars().take(200).collect();
        return Err(format!(
            "SNS API 오류 (HTTP {}): {}",
            status.as_u16(),
            snippet.trim()
        ));
    }
    serde_json::from_slice(&bytes).map_err(|e| format!("SNS 응답을 해석하지 못했습니다: {e}"))
}

fn encode_path_segment(raw: &str) -> String {
    url::form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}

fn normalize_bluesky_handle(raw: &str) -> Result<String, String> {
    let handle = raw.trim().trim_start_matches('@').to_ascii_lowercase();
    if handle.is_empty()
        || handle.len() > 253
        || !handle.contains('.')
        || !handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        || handle
            .split('.')
            .any(|label| label.is_empty() || label.len() > 63 || label.starts_with('-') || label.ends_with('-'))
    {
        return Err("Bluesky 핸들은 예: bsky.app 형식이어야 합니다.".to_string());
    }
    Ok(handle)
}

fn parse_mastodon_account(raw: &str) -> Result<(String, String), String> {
    let trimmed = raw.trim().trim_start_matches('@');
    let Some((user, host)) = trimmed.rsplit_once('@') else {
        return Err("Mastodon 계정은 @user@instance 형식으로 입력해 주세요.".to_string());
    };
    let user = user.trim();
    if user.is_empty()
        || user.len() > 100
        || user.chars().any(|c| c.is_whitespace() || c == '/' || c == '@')
    {
        return Err("Mastodon 계정 이름이 올바르지 않습니다.".to_string());
    }
    let host = validate_public_host(host)?;
    Ok((user.to_string(), host))
}

pub(crate) fn safe_https_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if parsed.scheme() != "https" || parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.to_string())
}

pub(crate) fn safe_http_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return None;
    }
    Some(parsed.to_string())
}

pub(crate) fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(crate) fn plain_text_html(text: &str) -> String {
    let mut out = String::from("<p>");
    for (index, line) in text.trim().split('\n').enumerate() {
        if index > 0 {
            out.push_str("<br>");
        }
        out.push_str(&escape_html(line));
    }
    out.push_str("</p>");
    out
}

pub(crate) fn summarize_title(text: &str, fallback: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("");
    if line.is_empty() {
        return fallback.to_string();
    }
    let mut title: String = line.chars().take(140).collect();
    if line.chars().count() > 140 {
        title.push('…');
    }
    title
}

fn value_to_id(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(s) if !s.is_empty() => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn strip_tag_blocks(input: &str, tag: &str) -> String {
    let lower = input.to_ascii_lowercase();
    let open_prefix = format!("<{tag}");
    let close_marker = format!("</{tag}>");
    let mut result = String::new();
    let mut cursor = 0;
    while let Some(rel_start) = lower[cursor..].find(&open_prefix) {
        let start = cursor + rel_start;
        result.push_str(&input[cursor..start]);
        let Some(rel_end) = lower[start..].find(&close_marker) else {
            cursor = input.len();
            break;
        };
        cursor = start + rel_end + close_marker.len();
    }
    result.push_str(&input[cursor..]);
    result
}

/// Mastodon의 HTML 본문을 태그가 제거된 평문으로 변환한다.
/// 외부 HTML을 그대로 렌더링하지 않기 위한 조치다.
fn html_to_text(html: &str) -> String {
    let without_scripts = strip_tag_blocks(&strip_tag_blocks(html, "script"), "style");
    let prepared = without_scripts
        .replace("<br />", "\n")
        .replace("<br/>", "\n")
        .replace("<br>", "\n")
        .replace("</p>", "\n")
        .replace("</div>", "\n")
        .replace("</li>", "\n");
    let doc = Html::parse_document(&format!("<!doctype html><html><body>{prepared}</body></html>"));
    let raw: String = doc.root_element().text().collect();
    raw.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

fn bluesky_replies(items: &[Value], depth: u32) -> Vec<Comment> {
    let mut out = Vec::new();
    for item in items {
        let Some(post) = item.get("post") else {
            continue;
        };
        let Some(uri) = post.get("uri").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let record = post.get("record").unwrap_or(&Value::Null);
        let text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let author = post.get("author").unwrap_or(&Value::Null);
        let display = author
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .or_else(|| author.get("handle").and_then(Value::as_str))
            .unwrap_or("익명");
        let created = record
            .get("createdAt")
            .and_then(Value::as_str)
            .or_else(|| post.get("indexedAt").and_then(Value::as_str))
            .unwrap_or("");
        out.push(Comment {
            id: uri.to_string(),
            author: display.to_string(),
            content_html: if text.trim().is_empty() {
                "<p>(내용 없음)</p>".to_string()
            } else {
                plain_text_html(text)
            },
            created_at: format_post_time(created),
            depth: depth.min(2),
        });
        if depth < 2 {
            if let Some(children) = item.get("replies").and_then(Value::as_array) {
                out.extend(bluesky_replies(children, depth + 1));
            }
        }
    }
    out
}

fn render_bluesky_embed(embed: &Value) -> String {
    let mut html = String::new();
    let kind = embed.get("$type").and_then(Value::as_str).unwrap_or("");
    match kind {
        "app.bsky.embed.images#view" => {
            if let Some(images) = embed.get("images").and_then(Value::as_array) {
                for image in images {
                    let url = image
                        .get("fullsize")
                        .and_then(Value::as_str)
                        .or_else(|| image.get("thumb").and_then(Value::as_str))
                        .and_then(safe_https_url);
                    if let Some(url) = url {
                        let alt = image.get("alt").and_then(Value::as_str).unwrap_or("");
                        html.push_str(&format!(
                            "<figure><img src=\"{}\" alt=\"{}\" loading=\"lazy\" referrerpolicy=\"no-referrer\"></figure>",
                            escape_html(&url),
                            escape_html(alt)
                        ));
                    }
                }
            }
        }
        "app.bsky.embed.video#view" => {
            if let Some(thumb) = embed
                .get("thumbnail")
                .and_then(Value::as_str)
                .and_then(safe_https_url)
            {
                html.push_str(&format!(
                    "<figure><img src=\"{}\" alt=\"동영상 썸네일\" loading=\"lazy\" referrerpolicy=\"no-referrer\"></figure>",
                    escape_html(&thumb)
                ));
            }
            if let Some(playlist) = embed
                .get("playlist")
                .and_then(Value::as_str)
                .and_then(safe_http_url)
            {
                html.push_str(&format!(
                    "<p><a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">동영상 보기</a></p>",
                    escape_html(&playlist)
                ));
            }
        }
        "app.bsky.embed.external#view" => {
            if let Some(external) = embed.get("external") {
                if let Some(uri) = external
                    .get("uri")
                    .and_then(Value::as_str)
                    .and_then(safe_http_url)
                {
                    let title = external.get("title").and_then(Value::as_str).unwrap_or(&uri);
                    let description = external
                        .get("description")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if let Some(thumb) = external
                        .get("thumb")
                        .and_then(Value::as_str)
                        .and_then(safe_https_url)
                    {
                        html.push_str(&format!(
                            "<figure><img src=\"{}\" alt=\"{}\" loading=\"lazy\" referrerpolicy=\"no-referrer\"></figure>",
                            escape_html(&thumb),
                            escape_html(title)
                        ));
                    }
                    html.push_str(&format!(
                        "<p><a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">{}</a></p>",
                        escape_html(&uri),
                        escape_html(title)
                    ));
                    if !description.trim().is_empty() {
                        html.push_str(&format!("<p>{}</p>", escape_html(description)));
                    }
                }
            }
        }
        "app.bsky.embed.record#view" | "app.bsky.embed.recordWithMedia#view" => {
            if kind == "app.bsky.embed.recordWithMedia#view" {
                if let Some(media) = embed.get("media") {
                    html.push_str(&render_bluesky_embed(media));
                }
            }
            if let Some(record) = embed.get("record") {
                let value = record.get("value").unwrap_or(&Value::Null);
                let text = value.get("text").and_then(Value::as_str).unwrap_or("");
                let author = record
                    .get("author")
                    .and_then(|author| {
                        author
                            .get("displayName")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                            .or_else(|| author.get("handle").and_then(Value::as_str))
                    })
                    .unwrap_or("");
                if !text.trim().is_empty() || !author.is_empty() {
                    html.push_str("<blockquote>");
                    if !author.is_empty() {
                        html.push_str(&format!("<p><strong>{}</strong></p>", escape_html(author)));
                    }
                    if !text.trim().is_empty() {
                        html.push_str(&plain_text_html(text));
                    }
                    html.push_str("</blockquote>");
                }
            }
        }
        _ => {}
    }
    html
}

fn render_mastodon_media(status: &Value) -> String {
    let mut html = String::new();
    let Some(attachments) = status.get("media_attachments").and_then(Value::as_array) else {
        return html;
    };
    for media in attachments {
        let kind = media.get("type").and_then(Value::as_str).unwrap_or("");
        let url = media.get("url").and_then(Value::as_str).and_then(safe_https_url);
        let preview = media
            .get("preview_url")
            .and_then(Value::as_str)
            .and_then(safe_https_url)
            .or_else(|| url.clone());
        let description = media.get("description").and_then(Value::as_str).unwrap_or("");
        match kind {
            "image" => {
                if let Some(src) = url.or(preview) {
                    html.push_str(&format!(
                        "<figure><img src=\"{}\" alt=\"{}\" loading=\"lazy\" referrerpolicy=\"no-referrer\"></figure>",
                        escape_html(&src),
                        escape_html(description)
                    ));
                }
            }
            "gifv" | "video" => {
                if let Some(video_url) = url.filter(|u| u.to_ascii_lowercase().contains(".mp4")) {
                    let poster = preview
                        .map(|poster| format!(" poster=\"{}\"", escape_html(&poster)))
                        .unwrap_or_default();
                    html.push_str(&format!(
                        "<video controls playsinline preload=\"metadata\"{}><source src=\"{}\" type=\"video/mp4\"></video>",
                        poster,
                        escape_html(&video_url)
                    ));
                } else if let Some(poster) = preview {
                    html.push_str(&format!(
                        "<figure><img src=\"{}\" alt=\"{}\" loading=\"lazy\" referrerpolicy=\"no-referrer\"></figure>",
                        escape_html(&poster),
                        escape_html(description)
                    ));
                }
            }
            "audio" => {
                if let Some(src) = url {
                    html.push_str(&format!(
                        "<p><a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">오디오 첨부</a></p>",
                        escape_html(&src)
                    ));
                }
            }
            _ => {}
        }
    }
    html
}

fn mastodon_author(account: &Value) -> String {
    let display = account
        .get("display_name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if !display.is_empty() {
        display.to_string()
    } else {
        let acct = account
            .get("acct")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim_start_matches('@');
        format!("@{acct}")
    }
}

fn parse_bluesky_feed(data: &Value, board: &BoardSubscription) -> Vec<PostSummary> {
    let mut posts = Vec::new();
    for item in data
        .get("feed")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let post = item.get("post").unwrap_or(item);
        let Some(uri) = post
            .get("uri")
            .and_then(Value::as_str)
            .filter(|uri| !uri.is_empty())
        else {
            continue;
        };
        let record = post.get("record").unwrap_or(&Value::Null);
        let text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let author = post.get("author").unwrap_or(&Value::Null);
        let author_handle = author
            .get("handle")
            .and_then(Value::as_str)
            .filter(|handle| !handle.is_empty())
            .unwrap_or(&board.board_id);
        let display = author
            .get("displayName")
            .and_then(Value::as_str)
            .filter(|name| !name.trim().is_empty())
            .unwrap_or(author_handle);
        let embed = post.get("embed");
        let fallback = if embed.is_some() { "[미디어]" } else { "(내용 없음)" };
        let created = record
            .get("createdAt")
            .and_then(Value::as_str)
            .or_else(|| post.get("indexedAt").and_then(Value::as_str))
            .unwrap_or("");
        let rkey = uri.rsplit('/').next().unwrap_or("");
        posts.push(PostSummary {
            id: uri.to_string(),
            source: SourceSite::Bluesky,
            board_id: board.board_id.clone(),
            board_name: board.board_name.clone(),
            title: summarize_title(text, fallback),
            author: display.to_string(),
            created_at: format_post_time(created),
            comment_count: post.get("replyCount").and_then(Value::as_u64).unwrap_or(0) as u32,
            recommend_count: post.get("likeCount").and_then(Value::as_i64).unwrap_or(0) as i32,
            original_url: format!(
                "https://bsky.app/profile/{}/post/{}",
                encode_path_segment(author_handle),
                encode_path_segment(rkey)
            ),
            is_notice: Some(false),
        });
    }
    posts
}

fn parse_mastodon_statuses(
    statuses: &[Value],
    board: &BoardSubscription,
    host: &str,
) -> Vec<PostSummary> {
    let mut posts = Vec::new();
    for item in statuses {
        let Some(outer_id) = value_to_id(item.get("id")) else {
            continue;
        };
        let target = item
            .get("reblog")
            .filter(|reblog| !reblog.is_null())
            .unwrap_or(item);
        let account = target.get("account").unwrap_or(&Value::Null);
        let author = mastodon_author(account);
        let text = html_to_text(target.get("content").and_then(Value::as_str).unwrap_or(""));
        let has_media = target
            .get("media_attachments")
            .and_then(Value::as_array)
            .map(|items| !items.is_empty())
            .unwrap_or(false);
        let fallback = if has_media { "[미디어]" } else { "(내용 없음)" };
        let created = target
            .get("created_at")
            .and_then(Value::as_str)
            .unwrap_or("");
        let original_url = target
            .get("url")
            .and_then(Value::as_str)
            .and_then(safe_http_url)
            .unwrap_or_else(|| {
                let acct = account
                    .get("acct")
                    .and_then(Value::as_str)
                    .unwrap_or(board.board_id.as_str());
                let local = acct.split('@').next().unwrap_or(acct);
                format!("https://{host}/@{local}/{outer_id}")
            });
        posts.push(PostSummary {
            id: outer_id,
            source: SourceSite::Mastodon,
            board_id: board.board_id.clone(),
            board_name: board.board_name.clone(),
            title: summarize_title(&text, fallback),
            author,
            created_at: format_post_time(created),
            comment_count: target
                .get("replies_count")
                .and_then(Value::as_u64)
                .unwrap_or(0) as u32,
            recommend_count: target
                .get("favourites_count")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32,
            original_url,
            is_notice: Some(false),
        });
    }
    posts
}

pub async fn fetch_bluesky_posts(
    board: &BoardSubscription,
    page: u32,
) -> Result<Vec<PostSummary>, String> {
    if page > 1 {
        return Ok(Vec::new());
    }
    let handle = normalize_bluesky_handle(&board.board_id)?;
    let query = encode_query(&[
        ("actor", handle.as_str()),
        ("limit", "40"),
        ("filter", "posts_no_replies"),
    ]);
    let data = get_json(&format!(
        "{BLUESKY_PUBLIC_API}app.bsky.feed.getAuthorFeed?{query}"
    ))
    .await?;
    Ok(parse_bluesky_feed(&data, board))
}

pub async fn fetch_bluesky_detail(board_id: &str, post_id: &str) -> Result<PostDetail, String> {
    if !post_id.starts_with("at://") {
        return Err("Bluesky 글 주소가 올바르지 않습니다.".to_string());
    }
    let query = encode_query(&[("uri", post_id), ("depth", "2"), ("parentHeight", "0")]);
    let data = get_json(&format!(
        "{BLUESKY_PUBLIC_API}app.bsky.feed.getPostThread?{query}"
    ))
    .await?;
    let thread = data
        .get("thread")
        .ok_or_else(|| "Bluesky 글을 찾지 못했습니다.".to_string())?;
    let post = thread
        .get("post")
        .ok_or_else(|| "Bluesky 글을 찾지 못했습니다. 비공개/삭제된 글일 수 있습니다.".to_string())?;
    let record = post.get("record").unwrap_or(&Value::Null);
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let author = post.get("author").unwrap_or(&Value::Null);
    let author_handle = author
        .get("handle")
        .and_then(Value::as_str)
        .unwrap_or(board_id.trim_start_matches('@'));
    let display = author
        .get("displayName")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .unwrap_or(author_handle);
    let embed_html = post
        .get("embed")
        .map(render_bluesky_embed)
        .unwrap_or_default();
    let text_html = if text.trim().is_empty() {
        String::new()
    } else {
        plain_text_html(text)
    };
    let mut content_html = format!("{text_html}{embed_html}");
    if content_html.trim().is_empty() {
        content_html = "<p>(내용 없음)</p>".to_string();
    }
    let fallback = if post.get("embed").is_some() {
        "[미디어]"
    } else {
        "(내용 없음)"
    };
    let created = record
        .get("createdAt")
        .and_then(Value::as_str)
        .or_else(|| post.get("indexedAt").and_then(Value::as_str))
        .unwrap_or("");
    let rkey = post_id.rsplit('/').next().unwrap_or("");
    let comments = thread
        .get("replies")
        .and_then(Value::as_array)
        .map(|replies| {
            let limited = &replies[..replies.len().min(20)];
            bluesky_replies(limited, 0)
        })
        .unwrap_or_default();
    Ok(PostDetail {
        id: post_id.to_string(),
        source: SourceSite::Bluesky,
        board_id: board_id.to_string(),
        board_name: format!("@{}", board_id.trim_start_matches('@')),
        title: summarize_title(text, fallback),
        author: display.to_string(),
        created_at: format_post_time(created),
        comment_count: post.get("replyCount").and_then(Value::as_u64).unwrap_or(0) as u32,
        recommend_count: post.get("likeCount").and_then(Value::as_i64).unwrap_or(0) as i32,
        original_url: format!(
            "https://bsky.app/profile/{}/post/{}",
            encode_path_segment(author_handle),
            encode_path_segment(rkey)
        ),
        content_html,
        comments,
    })
}

pub async fn fetch_mastodon_posts(
    board: &BoardSubscription,
    page: u32,
) -> Result<Vec<PostSummary>, String> {
    if page > 1 {
        return Ok(Vec::new());
    }
    let (user, host) = parse_mastodon_account(&board.board_id)?;
    let lookup_query = encode_query(&[("acct", user.as_str())]);
    let account = get_json(&format!(
        "https://{host}/api/v1/accounts/lookup?{lookup_query}"
    ))
    .await?;
    let account_id = value_to_id(account.get("id"))
        .ok_or_else(|| "Mastodon 계정을 찾지 못했습니다.".to_string())?;
    let encoded_id: String = url::form_urlencoded::byte_serialize(account_id.as_bytes()).collect();
    let statuses_query = encode_query(&[("limit", "40"), ("exclude_replies", "true")]);
    let statuses = get_json(&format!(
        "https://{host}/api/v1/accounts/{encoded_id}/statuses?{statuses_query}"
    ))
    .await?;
    let statuses = statuses
        .as_array()
        .ok_or_else(|| "Mastodon 글 목록 형식이 올바르지 않습니다.".to_string())?;
    Ok(parse_mastodon_statuses(statuses, board, &host))
}

pub async fn fetch_mastodon_detail(board_id: &str, post_id: &str) -> Result<PostDetail, String> {
    let (user, host) = parse_mastodon_account(board_id)?;
    if post_id.is_empty() || !post_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err("Mastodon 글 주소가 올바르지 않습니다.".to_string());
    }
    let status = get_json(&format!("https://{host}/api/v1/statuses/{post_id}")).await?;
    let target = status
        .get("reblog")
        .filter(|reblog| !reblog.is_null())
        .unwrap_or(&status);
    let account = target.get("account").unwrap_or(&Value::Null);
    let author = mastodon_author(account);
    let text = html_to_text(target.get("content").and_then(Value::as_str).unwrap_or(""));
    let spoiler = target
        .get("spoiler_text")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    let mut content_html = String::new();
    if !spoiler.is_empty() {
        content_html.push_str(&format!("<p><strong>{}</strong></p>", escape_html(spoiler)));
    }
    if !text.is_empty() {
        content_html.push_str(&plain_text_html(&text));
    }
    content_html.push_str(&render_mastodon_media(target));
    let has_media = target
        .get("media_attachments")
        .and_then(Value::as_array)
        .map(|items| !items.is_empty())
        .unwrap_or(false);
    if content_html.trim().is_empty() {
        content_html = "<p>(내용 없음)</p>".to_string();
    }
    let fallback = if has_media { "[미디어]" } else { "(내용 없음)" };
    let created = target
        .get("created_at")
        .and_then(Value::as_str)
        .unwrap_or("");
    let original_url = target
        .get("url")
        .and_then(Value::as_str)
        .and_then(safe_http_url)
        .unwrap_or_else(|| {
            let acct = account
                .get("acct")
                .and_then(Value::as_str)
                .unwrap_or(user.as_str());
            let local = acct.split('@').next().unwrap_or(acct);
            format!("https://{host}/@{local}/{post_id}")
        });

    let mut comments = Vec::new();
    let context_id = value_to_id(target.get("id"))
        .filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or_else(|| post_id.to_string());
    if let Ok(context) = get_json(&format!(
        "https://{host}/api/v1/statuses/{context_id}/context"
    ))
    .await
    {
        if let Some(descendants) = context.get("descendants").and_then(Value::as_array) {
            for reply in descendants.iter().take(40) {
                let Some(id) = value_to_id(reply.get("id")) else {
                    continue;
                };
                let reply_account = reply.get("account").unwrap_or(&Value::Null);
                let reply_text =
                    html_to_text(reply.get("content").and_then(Value::as_str).unwrap_or(""));
                let mut reply_html = if reply_text.is_empty() {
                    String::new()
                } else {
                    plain_text_html(&reply_text)
                };
                reply_html.push_str(&render_mastodon_media(reply));
                if reply_html.trim().is_empty() {
                    continue;
                }
                let depth = if reply.get("in_reply_to_id").and_then(Value::as_str) == Some(post_id) {
                    0
                } else {
                    1
                };
                comments.push(Comment {
                    id,
                    author: mastodon_author(reply_account),
                    content_html: reply_html,
                    created_at: format_post_time(
                        reply
                            .get("created_at")
                            .and_then(Value::as_str)
                            .unwrap_or(""),
                    ),
                    depth,
                });
            }
        }
    }

    Ok(PostDetail {
        id: post_id.to_string(),
        source: SourceSite::Mastodon,
        board_id: board_id.to_string(),
        board_name: format!("@{}", board_id.trim_start_matches('@')),
        title: summarize_title(&text, fallback),
        author,
        created_at: format_post_time(created),
        comment_count: target
            .get("replies_count")
            .and_then(Value::as_u64)
            .unwrap_or(comments.len() as u64) as u32,
        recommend_count: target
            .get("favourites_count")
            .and_then(Value::as_i64)
            .unwrap_or(0) as i32,
        original_url,
        content_html,
        comments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board(source: SourceSite, board_id: &str) -> BoardSubscription {
        BoardSubscription {
            id: format!("{board_id}-1"),
            source,
            board_id: board_id.to_string(),
            board_name: "테스트 계정".to_string(),
            is_minor_gallery: Some(false),
            concept_only: Some(false),
            folder: None,
        }
    }

    #[test]
    fn validates_sns_identifiers() {
        assert_eq!(normalize_bluesky_handle("@bsky.app").unwrap(), "bsky.app");
        assert!(normalize_bluesky_handle("bsky").is_err());
        assert!(normalize_bluesky_handle("https://bsky.app").is_err());

        let (user, host) = parse_mastodon_account("@Gargron@mastodon.social").unwrap();
        assert_eq!(user, "Gargron");
        assert_eq!(host, "mastodon.social");
        assert!(parse_mastodon_account("Gargron").is_err());
        assert!(parse_mastodon_account("@user@localhost").is_err());
        assert!(parse_mastodon_account("@user@127.0.0.1").is_err());
        assert!(parse_mastodon_account("@user@10.0.0.5").is_err());
        assert!(validate_public_host("169.254.169.254").is_err());
        assert!(validate_public_host("[::1]").is_err());
    }

    #[test]
    fn blocks_private_addresses() {
        assert!(is_disallowed_ip("127.0.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("10.1.2.3".parse().unwrap()));
        assert!(is_disallowed_ip("172.16.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("192.168.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("169.254.169.254".parse().unwrap()));
        assert!(is_disallowed_ip("100.64.0.1".parse().unwrap()));
        assert!(is_disallowed_ip("::1".parse().unwrap()));
        assert!(is_disallowed_ip("fc00::1".parse().unwrap()));
        assert!(!is_disallowed_ip("8.8.8.8".parse().unwrap()));
        assert!(!is_disallowed_ip("1.1.1.1".parse().unwrap()));
    }

    #[test]
    fn sanitizes_external_content() {
        assert!(safe_https_url("javascript:alert(1)").is_none());
        assert!(safe_https_url("http://example.com/a.png").is_none());
        assert!(safe_https_url("https://cdn.bsky.app/a.png").is_some());
        assert!(safe_http_url("https://example.com").is_some());
        assert!(safe_http_url("data:text/html,hi").is_none());

        let html = plain_text_html("<script>alert(1)</script>\n둘째 줄 & \"따옴표\"");
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("<br>"));
        assert!(html.contains("&amp;"));
    }

    #[test]
    fn strips_scripts_and_tags_from_mastodon_html() {
        let text = html_to_text(
            "<p>안녕 <b>세계</b></p><script>alert(1)</script><p>둘째&nbsp;줄</p>",
        );
        assert_eq!(text, "안녕 세계\n둘째\u{a0}줄");
        assert_eq!(html_to_text("<p>앞</p><script>alert(1)"), "앞");
        assert_eq!(html_to_text("<style>p{color:red}</style><p>본문</p>"), "본문");
    }

    #[test]
    fn parses_bluesky_author_feed() {
        let data: Value = serde_json::from_str(
            r#"{
              "feed": [{
                "post": {
                  "uri": "at://did:plc:abc/app.bsky.feed.post/3abc",
                  "author": { "handle": "alice.bsky.social", "displayName": "Alice" },
                  "record": { "text": "첫 줄\n둘째 줄", "createdAt": "2026-12-25T09:51:08.000Z" },
                  "replyCount": 2,
                  "likeCount": 5
                }
              }]
            }"#,
        )
        .unwrap();
        let posts = parse_bluesky_feed(&data, &board(SourceSite::Bluesky, "alice.bsky.social"));
        assert_eq!(posts.len(), 1);
        let post = &posts[0];
        assert_eq!(post.source, SourceSite::Bluesky);
        assert_eq!(post.title, "첫 줄");
        assert_eq!(post.author, "Alice");
        assert_eq!(post.created_at, "2026-12-25 18:51:08");
        assert_eq!(post.comment_count, 2);
        assert_eq!(post.recommend_count, 5);
        assert_eq!(
            post.original_url,
            "https://bsky.app/profile/alice.bsky.social/post/3abc"
        );
    }

    #[test]
    fn parses_mastodon_statuses_including_reblogs() {
        let statuses: Vec<Value> = serde_json::from_str(
            r#"[
              {
                "id": "100",
                "reblog": {
                  "id": "200",
                  "created_at": "2026-12-25T09:51:08.000Z",
                  "content": "<p>리블로그 본문</p>",
                  "url": "https://example.social/@bob/200",
                  "replies_count": 1,
                  "favourites_count": 3,
                  "media_attachments": [],
                  "account": { "acct": "bob", "display_name": "Bob" }
                }
              },
              {
                "id": "101",
                "created_at": "2026-12-25T10:00:00.000Z",
                "content": "<p>직접 쓴 글</p>",
                "url": "https://example.social/@alice/101",
                "replies_count": 0,
                "favourites_count": 1,
                "media_attachments": [],
                "account": { "acct": "alice", "display_name": "" }
              }
            ]"#,
        )
        .unwrap();
        let posts = parse_mastodon_statuses(
            &statuses,
            &board(SourceSite::Mastodon, "alice@example.social"),
            "example.social",
        );
        assert_eq!(posts.len(), 2);
        assert_eq!(posts[0].id, "100");
        assert_eq!(posts[0].title, "리블로그 본문");
        assert_eq!(posts[0].author, "Bob");
        assert_eq!(posts[0].original_url, "https://example.social/@bob/200");
        assert_eq!(posts[0].created_at, "2026-12-25 18:51:08");
        assert_eq!(posts[1].author, "@alice");
    }
}
