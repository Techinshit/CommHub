use crate::adapters::format_post_time;
use crate::sns::{escape_html, plain_text_html, safe_http_url, safe_https_url, summarize_title};
use crate::{BoardSubscription, Comment, PostDetail, PostSummary, SourceSite};
use chrono::{DateTime, Utc};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::time::Duration;

const X_TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE_BYTES: usize = 5 * 1024 * 1024;
const X_GRAPHQL_BASE: &str = "https://api.x.com/graphql";
const X_BEARER: &str =
    "AAAAAAAAAAAAAAAAAAAAANRILgAAAAAAnNwIzUejRCOuH5E6I8xnZz4puTs%3D1Zv7ttfk8LF81IUq16cHjhLTvJu4FA33AGWWjCpTnA";
const X_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

const USER_BY_SCREEN_NAME_ID: &str = "gFItwaarqCVk6mXBeVywRA";
const USER_TWEETS_ID: &str = "eSPUiCDNzxD5G7QFxFX4RA";
const TWEET_RESULT_BY_REST_ID: &str = "Rmw8uYjnKGzhFtcqQVlvRQ";
const TWEET_DETAIL_ID: &str = "BD36lCQN4CoTHK5ZsMy-Ug";

const USER_BY_SCREEN_NAME_PV: &[&str] = &[
    "__relay_internal__pv__xclientsfeaturesappviewercansendmoneyrelayprovider",
    "__relay_internal__pv__xclientsfeaturesappviewerisloggedinrelayprovider",
];

const TWEET_RESULT_PV: &[&str] = &[
    "__relay_internal__pv__xclientsfeaturesappviewerisloggedinrelayprovider",
    "__relay_internal__pv__replydownvoteenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentspostctapostctafetchenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentsgrokanalyzepostrelayprovider",
    "__relay_internal__pv__xclientsfeaturestranslationgroktranslatedpostenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestranslationnoteautotranslationenabledrelayprovider",
    "__relay_internal__pv__brandpartnerlabelenabledrelayprovider",
    "__relay_internal__pv__brandpartnerreviewenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentsmediavideochaptersfetchenabledrelayprovider",
    "__relay_internal__pv__brandpartnertaggingenabledrelayprovider",
    "__relay_internal__pv__composerv2enabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetliveeventpostcontextliveeventpostcontextenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetsportspostcontextenabledrelayprovider",
];

const TIMELINE_PV: &[&str] = &[
    "__relay_internal__pv__xclientsfeaturesappviewerisloggedinrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentssupplementaryframeenabledrelayprovider",
    "__relay_internal__pv__replydownvoteenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentspostctapostctafetchenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentsgrokanalyzepostrelayprovider",
    "__relay_internal__pv__xclientsfeaturestranslationgroktranslatedpostenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestranslationnoteautotranslationenabledrelayprovider",
    "__relay_internal__pv__brandpartnerlabelenabledrelayprovider",
    "__relay_internal__pv__brandpartnerreviewenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetcomponentsmediavideochaptersfetchenabledrelayprovider",
    "__relay_internal__pv__brandpartnertaggingenabledrelayprovider",
    "__relay_internal__pv__composerv2enabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetliveeventpostcontextliveeventpostcontextenabledrelayprovider",
    "__relay_internal__pv__xclientsfeaturestweetsportspostcontextenabledrelayprovider",
    "__relay_internal__pv__timelineuserbioautotranslationrelayprovider",
];

fn build_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(X_UA)
        .timeout(X_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())
}

fn normalize_x_handle(raw: &str) -> Result<String, String> {
    let handle = raw.trim().trim_start_matches('@');
    if handle.is_empty()
        || handle.len() > 15
        || !handle
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Err("X 아이디는 @ 없이 영문·숫자·밑줄 1~15자로 입력해 주세요.".to_string());
    }
    Ok(handle.to_string())
}

fn validate_tweet_id(raw: &str) -> Result<String, String> {
    let id = raw.trim();
    if id.is_empty() || id.len() > 25 || !id.chars().all(|c| c.is_ascii_digit()) {
        return Err("X 글 주소가 올바르지 않습니다.".to_string());
    }
    Ok(id.to_string())
}

fn parse_x_cookie(cookie: &str) -> Result<(String, String), String> {
    let mut auth_token = None;
    let mut ct0 = None;
    for part in cookie.split(';') {
        let part = part.trim();
        let Some((name, value)) = part.split_once('=') else {
            continue;
        };
        match name.trim() {
            "auth_token" if !value.trim().is_empty() => auth_token = Some(value.trim().to_string()),
            "ct0" if !value.trim().is_empty() => ct0 = Some(value.trim().to_string()),
            _ => {}
        }
    }
    let auth_token = auth_token.ok_or_else(|| {
        "X 로그인 세션이 없습니다. X 설정에서 로그인 창을 열어 로그인해 주세요.".to_string()
    })?;
    let ct0 = ct0.ok_or_else(|| {
        "X 로그인 세션이 없습니다. X 설정에서 로그인 창을 열어 로그인해 주세요.".to_string()
    })?;
    Ok((auth_token, ct0))
}

fn provider_variables(base: &[(&str, Value)], providers: &[&str]) -> Value {
    let mut map = Map::new();
    for (key, value) in base {
        map.insert((*key).to_string(), value.clone());
    }
    for name in providers {
        map.insert((*name).to_string(), Value::Bool(true));
    }
    Value::Object(map)
}

fn x_error_message(bytes: &[u8]) -> String {
    let Ok(value) = serde_json::from_slice::<Value>(bytes) else {
        return String::new();
    };
    value
        .get("errors")
        .and_then(Value::as_array)
        .map(|errors| {
            errors
                .iter()
                .filter_map(|error| error.get("message").and_then(Value::as_str))
                .take(2)
                .collect::<Vec<_>>()
                .join("; ")
        })
        .unwrap_or_default()
}

async fn x_graphql(
    cookie: &str,
    operation_id: &str,
    operation_name: &str,
    variables: Value,
) -> Result<Value, String> {
    let (auth_token, ct0) = parse_x_cookie(cookie)?;
    let cookie_header = format!("auth_token={auth_token}; ct0={ct0}");
    let url = format!("{X_GRAPHQL_BASE}/{operation_id}/{operation_name}");
    let body = json!({ "queryId": operation_id, "variables": variables });
    let client = build_client()?;
    let mut response = client
        .post(&url)
        .header("Authorization", format!("Bearer {X_BEARER}"))
        .header("x-csrf-token", ct0)
        .header("x-twitter-auth-type", "OAuth2Session")
        .header("x-twitter-active-user", "yes")
        .header("x-twitter-client-language", "en")
        .header("Cookie", cookie_header)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .header("Referer", "https://x.com/")
        .header("Origin", "https://x.com")
        .body(serde_json::to_string(&body).map_err(|e| e.to_string())?)
        .send()
        .await
        .map_err(|e| format!("X 요청 실패: {e}"))?;

    let status = response.status();
    if response
        .content_length()
        .map(|len| len > MAX_RESPONSE_BYTES as u64)
        .unwrap_or(false)
    {
        return Err("X 응답 크기가 너무 큽니다.".to_string());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("X 응답을 읽지 못했습니다: {e}"))?
    {
        if bytes.len() + chunk.len() > MAX_RESPONSE_BYTES {
            return Err("X 응답 크기가 너무 큽니다.".to_string());
        }
        bytes.extend_from_slice(&chunk);
    }

    if !status.is_success() {
        let detail = x_error_message(&bytes);
        if matches!(status.as_u16(), 401 | 403) {
            return Err(
                "X 로그인 세션이 만료되었거나 X에서 요청을 거부했습니다. X 설정에서 다시 로그인해 주세요. (X 내부 정책 변경도 원인일 수 있습니다.)"
                    .to_string(),
            );
        }
        let suffix = if detail.is_empty() {
            String::new()
        } else {
            format!(": {detail}")
        };
        return Err(format!(
            "X API 오류 (HTTP {}){suffix}. X 내부 API가 변경되었을 수 있습니다.",
            status.as_u16()
        ));
    }

    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|e| format!("X 응답을 해석하지 못했습니다: {e}"))?;
    if value.get("data").map(|data| data.is_null()).unwrap_or(true) {
        if let Some(errors) = value.get("errors").and_then(Value::as_array) {
            let message = errors
                .iter()
                .filter_map(|error| error.get("message").and_then(Value::as_str))
                .take(2)
                .collect::<Vec<_>>()
                .join("; ");
            if !message.is_empty() {
                return Err(format!("X 응답 오류: {message}"));
            }
        }
    }
    Ok(value)
}

fn unwrap_tweet(result: &Value) -> Option<&Value> {
    let typename = result.get("__typename").and_then(Value::as_str).unwrap_or("");
    if matches!(typename, "TweetUnavailable" | "TweetTombstone") {
        return None;
    }
    if typename == "TweetWithVisibilityResults" {
        return result.get("tweet").filter(|tweet| tweet.is_object());
    }
    if typename == "TweetPreviewDisplay" {
        return result.get("tweet").filter(|tweet| tweet.is_object());
    }
    if result.get("legacy").is_some()
        || result.get("details").is_some()
        || result.get("rest_id").is_some()
    {
        return Some(result);
    }
    result.get("tweet").filter(|tweet| tweet.is_object())
}

fn tweet_id(tweet: &Value) -> Option<String> {
    for value in [
        tweet.get("rest_id"),
        tweet.pointer("/legacy/id_str"),
        tweet.get("id_str"),
    ] {
        let id = match value {
            Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => continue,
        };
        if id.chars().all(|c| c.is_ascii_digit()) {
            return Some(id);
        }
    }
    None
}

struct XAuthor {
    display: String,
    screen: String,
}

fn tweet_author(tweet: &Value, fallback_screen: &str) -> XAuthor {
    let user = tweet
        .pointer("/core/user_results/result")
        .or_else(|| tweet.pointer("/user_results/result"))
        .or_else(|| tweet.get("user"));
    let screen = user
        .and_then(|user| {
            user.pointer("/core/screen_name")
                .and_then(Value::as_str)
                .or_else(|| user.pointer("/legacy/screen_name").and_then(Value::as_str))
                .or_else(|| user.get("screen_name").and_then(Value::as_str))
        })
        .or_else(|| {
            tweet
                .pointer("/legacy/user_screen_name")
                .and_then(Value::as_str)
        })
        .filter(|value| !value.trim().is_empty())
        .unwrap_or(fallback_screen)
        .trim_start_matches('@')
        .to_string();
    let name = user
        .and_then(|user| {
            user.pointer("/core/name")
                .and_then(Value::as_str)
                .or_else(|| user.pointer("/legacy/name").and_then(Value::as_str))
                .or_else(|| user.get("name").and_then(Value::as_str))
        })
        .map(str::trim)
        .filter(|name| !name.is_empty());
    let display = match name {
        Some(name) => name.to_string(),
        None if !screen.is_empty() => format!("@{screen}"),
        None => "X 사용자".to_string(),
    };
    XAuthor { display, screen }
}

fn tweet_counts(tweet: &Value) -> (u32, i32) {
    let reply = tweet
        .pointer("/counts/reply_count")
        .or_else(|| tweet.pointer("/legacy/reply_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0) as u32;
    let favorite = tweet
        .pointer("/counts/favorite_count")
        .or_else(|| tweet.pointer("/legacy/favorite_count"))
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(i32::MAX as u64) as i32;
    (reply, favorite)
}

fn format_twitter_time(raw: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() {
        return String::new();
    }
    if let Ok(dt) = DateTime::parse_from_str(raw, "%a %b %d %H:%M:%S %z %Y") {
        return format_post_time(&dt.to_rfc3339());
    }
    if let Ok(dt) = DateTime::parse_from_rfc2822(raw) {
        return format_post_time(&dt.to_rfc3339());
    }
    format_post_time(raw)
}

fn tweet_time(tweet: &Value) -> String {
    let ms = tweet
        .pointer("/details/created_at_ms")
        .or_else(|| tweet.get("created_at_ms"))
        .and_then(|value| match value {
            Value::Number(n) => n.as_i64(),
            Value::String(s) => s.parse::<i64>().ok(),
            _ => None,
        });
    if let Some(ms) = ms {
        if let Some(dt) = DateTime::<Utc>::from_timestamp_millis(ms) {
            return format_post_time(&dt.to_rfc3339());
        }
    }
    let raw = tweet
        .pointer("/legacy/created_at")
        .and_then(Value::as_str)
        .or_else(|| tweet.get("created_at").and_then(Value::as_str))
        .unwrap_or("");
    format_twitter_time(raw)
}

fn url_entities(tweet: &Value) -> Vec<&Value> {
    tweet
        .get("url_entities")
        .and_then(Value::as_array)
        .or_else(|| tweet.pointer("/legacy/entities/urls").and_then(Value::as_array))
        .map(|items| items.iter().collect())
        .unwrap_or_default()
}

fn media_entities(tweet: &Value) -> Vec<&Value> {
    let candidates = [
        tweet.get("media_entities2").and_then(Value::as_array),
        tweet
            .pointer("/legacy/extended_entities/media")
            .and_then(Value::as_array),
        tweet
            .pointer("/legacy/entities/media")
            .and_then(Value::as_array),
        tweet
            .pointer("/extended_entities/media")
            .and_then(Value::as_array),
        tweet
            .pointer("/entities/media")
            .and_then(Value::as_array),
    ];
    for candidate in candidates.into_iter().flatten() {
        if !candidate.is_empty() {
            return candidate.iter().collect();
        }
    }
    Vec::new()
}

fn clean_tweet_text(tweet: &Value, raw: &str) -> String {
    let mut text = raw.to_string();
    for entity in url_entities(tweet) {
        let Some(short) = entity.get("url").and_then(Value::as_str) else {
            continue;
        };
        let Some(expanded) = entity
            .get("expanded_url")
            .and_then(Value::as_str)
            .and_then(safe_http_url)
        else {
            continue;
        };
        text = text.replace(short, &expanded);
    }
    let media = media_entities(tweet);
    if !media.is_empty() {
        for item in &media {
            if let Some(short) = item.get("url").and_then(Value::as_str) {
                text = text.replace(short, "");
            }
        }
        loop {
            let trimmed = text.trim_end();
            let Some(pos) = trimmed.rfind("https://t.co/") else {
                break;
            };
            let candidate = &trimmed[pos..];
            if candidate
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | ':' | '.'))
            {
                text = trimmed[..pos].to_string();
            } else {
                break;
            }
        }
    }
    text.trim().to_string()
}

fn tweet_text(tweet: &Value) -> String {
    let raw = tweet
        .pointer("/note_tweet/note_tweet_results/result/text")
        .and_then(Value::as_str)
        .or_else(|| tweet.pointer("/details/full_text").and_then(Value::as_str))
        .or_else(|| tweet.pointer("/legacy/full_text").and_then(Value::as_str))
        .or_else(|| tweet.pointer("/legacy/text").and_then(Value::as_str))
        .or_else(|| tweet.get("text").and_then(Value::as_str))
        .unwrap_or("");
    clean_tweet_text(tweet, raw)
}

fn render_tweet_media(tweet: &Value) -> String {
    let mut html = String::new();
    for media in media_entities(tweet) {
        let kind = media.get("type").and_then(Value::as_str).unwrap_or("");
        let alt = media
            .get("ext_alt_text")
            .or_else(|| media.get("alt_text"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let poster = media
            .get("media_url_https")
            .or_else(|| media.get("media_url"))
            .and_then(Value::as_str)
            .and_then(safe_https_url);
        let is_video = !matches!(kind, "photo" | "image")
            && (media.get("video_info").is_some() || matches!(kind, "video" | "gif" | "animated_gif"));
        if is_video {
            let best_mp4 = media
                .pointer("/video_info/variants")
                .and_then(Value::as_array)
                .and_then(|variants| {
                    variants
                        .iter()
                        .filter_map(|variant| {
                            let content_type = variant
                                .get("content_type")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            if content_type != "video/mp4" {
                                return None;
                            }
                            let url = variant
                                .get("url")
                                .and_then(Value::as_str)
                                .and_then(safe_https_url)?;
                            let bitrate = variant
                                .get("bitrate")
                                .and_then(Value::as_u64)
                                .unwrap_or(0);
                            Some((bitrate, url))
                        })
                        .max_by_key(|(bitrate, _)| *bitrate)
                        .map(|(_, url)| url)
                });
            if let Some(video_url) = best_mp4 {
                let poster_attr = poster
                    .as_ref()
                    .map(|url| format!(" poster=\"{}\"", escape_html(url)))
                    .unwrap_or_default();
                html.push_str(&format!(
                    "<figure><video controls playsinline preload=\"metadata\"{}><source src=\"{}\" type=\"video/mp4\"></video></figure>",
                    poster_attr,
                    escape_html(&video_url)
                ));
                continue;
            }
            if let Some(link) = media
                .get("expanded_url")
                .and_then(Value::as_str)
                .and_then(safe_http_url)
            {
                html.push_str(&format!(
                    "<p><a href=\"{}\" target=\"_blank\" rel=\"noopener noreferrer\">X 동영상 보기</a></p>",
                    escape_html(&link)
                ));
                continue;
            }
        }
        if let Some(src) = poster {
            let alt_text = if alt.is_empty() {
                if is_video {
                    "X 동영상 썸네일"
                } else {
                    "X 이미지"
                }
            } else {
                alt
            };
            html.push_str(&format!(
                "<figure><img src=\"{}\" alt=\"{}\" loading=\"lazy\" referrerpolicy=\"no-referrer\"></figure>",
                escape_html(&src),
                escape_html(alt_text)
            ));
        }
    }
    html
}

fn quoted_tweet(tweet: &Value) -> Option<&Value> {
    tweet
        .pointer("/quoted_tweet_results/result")
        .or_else(|| tweet.pointer("/quoted_status_result/result"))
        .or_else(|| tweet.pointer("/legacy/quoted_status_result/result"))
        .and_then(unwrap_tweet)
}

fn render_tweet_html(tweet: &Value, depth: u32) -> String {
    let mut html = String::new();
    let text = tweet_text(tweet);
    if !text.trim().is_empty() {
        html.push_str(&plain_text_html(&text));
    }
    html.push_str(&render_tweet_media(tweet));
    if depth < 1 {
        if let Some(quoted) = quoted_tweet(tweet) {
            let author = tweet_author(quoted, "");
            let quote_text = tweet_text(quoted);
            let quote_media = render_tweet_media(quoted);
            if !quote_text.trim().is_empty() || !quote_media.trim().is_empty() {
                html.push_str("<blockquote>");
                if !author.screen.is_empty() {
                    html.push_str(&format!(
                        "<p><strong>{}</strong> <span>@{}</span></p>",
                        escape_html(&author.display),
                        escape_html(&author.screen)
                    ));
                } else {
                    html.push_str(&format!(
                        "<p><strong>{}</strong></p>",
                        escape_html(&author.display)
                    ));
                }
                if !quote_text.trim().is_empty() {
                    html.push_str(&plain_text_html(&quote_text));
                }
                html.push_str(&quote_media);
                html.push_str("</blockquote>");
            }
        }
    }
    if html.trim().is_empty() {
        html = "<p>(내용 없음)</p>".to_string();
    }
    html
}

fn post_title(tweet: &Value, text: &str) -> String {
    let fallback = if !media_entities(tweet).is_empty() {
        "[미디어]"
    } else if quoted_tweet(tweet).is_some() {
        "[인용 글]"
    } else {
        "(내용 없음)"
    };
    summarize_title(text, fallback)
}

fn parse_x_post(tweet: &Value, board: &BoardSubscription) -> Option<PostSummary> {
    let id = tweet_id(tweet)?;
    let handle = normalize_x_handle(&board.board_id).unwrap_or_else(|_| board.board_id.clone());
    let author = tweet_author(tweet, &handle);
    let screen = if author.screen.is_empty() {
        handle.as_str()
    } else {
        author.screen.as_str()
    };
    let text = tweet_text(tweet);
    let (reply_count, favorite_count) = tweet_counts(tweet);
    Some(PostSummary {
        id: id.clone(),
        source: SourceSite::X,
        board_id: board.board_id.clone(),
        board_name: board.board_name.clone(),
        title: post_title(tweet, &text),
        author: author.display,
        created_at: tweet_time(tweet),
        comment_count: reply_count,
        recommend_count: favorite_count,
        original_url: format!(
            "https://x.com/{}/status/{}",
            url::form_urlencoded::byte_serialize(screen.as_bytes()).collect::<String>(),
            id
        ),
        is_notice: Some(false),
    })
}

fn collect_item_content_tweets<'a>(item_content: &'a Value, out: &mut Vec<&'a Value>) {
    if let Some(result) = item_content.pointer("/tweet_results/result") {
        if result.is_object() {
            out.push(result);
        }
    }
    if let Some(result) = item_content.pointer("/tweetResult/result") {
        if result.is_object() {
            out.push(result);
        }
    }
}

fn collect_content_tweets<'a>(content: &'a Value, out: &mut Vec<&'a Value>) {
    if let Some(items) = content.get("items").and_then(Value::as_array) {
        for item in items {
            if let Some(inner) = item.get("item") {
                collect_content_tweets(inner, out);
            } else {
                collect_content_tweets(item, out);
            }
        }
    }
    if let Some(item_content) = content.get("itemContent") {
        collect_item_content_tweets(item_content, out);
    }
    if let Some(result) = content.pointer("/tweet_results/result") {
        if result.is_object() {
            out.push(result);
        }
    }
}

fn collect_entry_tweets<'a>(entry: &'a Value, out: &mut Vec<&'a Value>) {
    let content = entry.get("content").unwrap_or(entry);
    collect_content_tweets(content, out);
}

fn extract_timeline_tweets<'a>(timeline: &'a Value) -> Vec<&'a Value> {
    let mut out = Vec::new();
    if let Some(instructions) = timeline.get("instructions").and_then(Value::as_array) {
        for instruction in instructions {
            if let Some(entries) = instruction.get("entries").and_then(Value::as_array) {
                for entry in entries {
                    collect_entry_tweets(entry, &mut out);
                }
            }
            if let Some(entry) = instruction.get("entry") {
                collect_entry_tweets(entry, &mut out);
            }
        }
    } else if let Some(entries) = timeline.get("entries").and_then(Value::as_array) {
        for entry in entries {
            collect_entry_tweets(entry, &mut out);
        }
    } else if timeline.is_object() && timeline.get("content").is_some() {
        collect_entry_tweets(timeline, &mut out);
    }
    out
}

pub async fn fetch_x_posts(
    board: &BoardSubscription,
    page: u32,
    cookie: Option<&str>,
) -> Result<Vec<PostSummary>, String> {
    if page > 1 {
        return Ok(Vec::new());
    }
    let handle = normalize_x_handle(&board.board_id)?;
    let cookie = cookie
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            "X 로그인 세션이 필요합니다. 왼쪽의 X(트위터) 설정에서 로그인해 주세요.".to_string()
        })?;

    let profile_vars = provider_variables(
        &[
            ("screenName", json!(handle)),
            ("withIdentity", Value::Bool(false)),
        ],
        USER_BY_SCREEN_NAME_PV,
    );
    let profile = x_graphql(
        cookie,
        USER_BY_SCREEN_NAME_ID,
        "UserByScreenName",
        profile_vars,
    )
    .await?;
    let user = profile
        .pointer("/data/user_result_by_screen_name/result")
        .filter(|user| user.is_object())
        .ok_or_else(|| format!("X 계정(@{handle})을 찾지 못했습니다."))?;
    let typename = user.get("__typename").and_then(Value::as_str).unwrap_or("");
    if matches!(typename, "UserUnavailable" | "UserTombstone") || user.get("reason").is_some() {
        return Err(format!(
            "X 계정(@{handle})에 접근할 수 없습니다. 비공개·정지·삭제된 계정일 수 있습니다."
        ));
    }

    let tweets_vars = provider_variables(
        &[
            ("count", json!(20)),
            ("cursor", Value::Null),
            ("screenName", json!(handle)),
            ("sortByMostLiked", Value::Bool(false)),
        ],
        TIMELINE_PV,
    );
    let response = x_graphql(cookie, USER_TWEETS_ID, "UserTweets", tweets_vars).await?;
    let profile_timeline = response
        .pointer("/data/user_result_by_screen_name/result/profile_with_replies_timeline_v2")
        .or_else(|| response.pointer("/data/user/result/timeline_v2"))
        .ok_or_else(|| {
            "X 글 목록 응답 형식이 변경되었거나 계정 정보를 불러오지 못했습니다.".to_string()
        })?;
    let mut timeline = profile_timeline
        .get("timeline")
        .or_else(|| profile_timeline.get("__timeline_urt"))
        .unwrap_or(profile_timeline);
    if timeline.get("instructions").is_none()
        && timeline.get("entries").is_none()
        && timeline.get("content").is_none()
    {
        if let Some(inner) = timeline.get("timeline") {
            timeline = inner;
        }
    }
    let has_structure = timeline.get("instructions").and_then(Value::as_array).is_some()
        || timeline.get("entries").and_then(Value::as_array).is_some()
        || timeline.get("content").is_some();
    if !has_structure {
        return Err(
            "X가 글 목록을 반환하지 않았습니다. 로그인 세션이 만료되었거나 X 내부 API가 변경되었을 수 있습니다."
                .to_string(),
        );
    }

    let mut posts = Vec::new();
    let mut seen = HashSet::new();
    for result in extract_timeline_tweets(timeline) {
        let Some(tweet) = unwrap_tweet(result) else {
            continue;
        };
        let Some(id) = tweet_id(tweet) else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        if let Some(post) = parse_x_post(tweet, board) {
            posts.push(post);
        }
    }
    Ok(posts)
}

async fn fetch_x_replies(cookie: &str, focal_id: &str, handle: &str) -> Vec<Comment> {
    let vars = provider_variables(
        &[
            ("focalTweetId", json!(focal_id)),
            ("cursor", Value::Null),
            ("rankingMode", json!("Relevance")),
            ("referrer", Value::Null),
            ("withFocalTweet", Value::Bool(true)),
            ("withRuxInjections", Value::Bool(false)),
        ],
        TIMELINE_PV,
    );
    let Ok(response) = x_graphql(cookie, TWEET_DETAIL_ID, "TweetDetail", vars).await else {
        return Vec::new();
    };
    let Some(timeline) = response
        .pointer("/data/threaded_conversation_with_injections_v2")
        .or_else(|| response.pointer("/data/threaded_conversation_with_injections"))
    else {
        return Vec::new();
    };
    let mut comments = Vec::new();
    let mut seen = HashSet::new();
    for result in extract_timeline_tweets(timeline) {
        if comments.len() >= 40 {
            break;
        }
        let Some(tweet) = unwrap_tweet(result) else {
            continue;
        };
        let Some(id) = tweet_id(tweet) else {
            continue;
        };
        if id == focal_id || !seen.insert(id.clone()) {
            continue;
        }
        let author = tweet_author(tweet, handle);
        let content_html = render_tweet_html(tweet, 0);
        comments.push(Comment {
            id,
            author: author.display,
            content_html,
            created_at: tweet_time(tweet),
            depth: 0,
        });
    }
    comments
}

pub async fn fetch_x_detail(
    board_id: &str,
    post_id: &str,
    cookie: Option<&str>,
) -> Result<PostDetail, String> {
    let handle = normalize_x_handle(board_id)?;
    let id = validate_tweet_id(post_id)?;
    let cookie = cookie
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            "X 로그인 세션이 필요합니다. 왼쪽의 X(트위터) 설정에서 로그인해 주세요.".to_string()
        })?;
    let vars = provider_variables(
        &[
            ("restId", json!(id)),
            ("withFocalTweet", Value::Bool(true)),
        ],
        TWEET_RESULT_PV,
    );
    let response = x_graphql(
        cookie,
        TWEET_RESULT_BY_REST_ID,
        "TweetResultByRestId",
        vars,
    )
    .await?;
    let result = response
        .pointer("/data/tweet_result_by_rest_id/result")
        .ok_or_else(|| "X 글을 찾지 못했습니다. 비공개/삭제된 글일 수 있습니다.".to_string())?;
    let tweet = unwrap_tweet(result)
        .ok_or_else(|| "X 글을 찾지 못했습니다. 비공개/삭제된 글일 수 있습니다.".to_string())?;
    let author = tweet_author(tweet, &handle);
    let screen = if author.screen.is_empty() {
        handle.as_str()
    } else {
        author.screen.as_str()
    };
    let text = tweet_text(tweet);
    let (reply_count, favorite_count) = tweet_counts(tweet);
    let content_html = render_tweet_html(tweet, 0);
    let comments = fetch_x_replies(cookie, &id, &handle).await;
    Ok(PostDetail {
        id: id.clone(),
        source: SourceSite::X,
        board_id: board_id.to_string(),
        board_name: format!("@{}", board_id.trim_start_matches('@')),
        title: post_title(tweet, &text),
        author: author.display,
        created_at: tweet_time(tweet),
        comment_count: if reply_count > 0 {
            reply_count
        } else {
            comments.len() as u32
        },
        recommend_count: favorite_count,
        original_url: format!(
            "https://x.com/{}/status/{}",
            url::form_urlencoded::byte_serialize(screen.as_bytes()).collect::<String>(),
            id
        ),
        content_html,
        comments,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn board() -> BoardSubscription {
        BoardSubscription {
            id: "x-elonmusk".to_string(),
            source: SourceSite::X,
            board_id: "elonmusk".to_string(),
            board_name: "@elonmusk".to_string(),
            is_minor_gallery: Some(false),
            concept_only: Some(false),
            folder: None,
        }
    }

    #[test]
    fn validates_x_handles_and_tweet_ids() {
        assert_eq!(normalize_x_handle("@elonmusk").unwrap(), "elonmusk");
        assert_eq!(normalize_x_handle("jack").unwrap(), "jack");
        assert!(normalize_x_handle("").is_err());
        assert!(normalize_x_handle("https://x.com/elonmusk").is_err());
        assert!(normalize_x_handle("too_long_handle_x").is_err());
        assert_eq!(validate_tweet_id("2137416651914317937").unwrap(), "2137416651914317937");
        assert!(validate_tweet_id("20/status").is_err());
        assert!(validate_tweet_id("").is_err());
    }

    #[test]
    fn parses_cookie_header_for_x_session() {
        let (auth, ct0) = parse_x_cookie("ct0=abc123; auth_token=secret; other=1").unwrap();
        assert_eq!(auth, "secret");
        assert_eq!(ct0, "abc123");
        assert!(parse_x_cookie("auth_token=secret").is_err());
        assert!(parse_x_cookie("ct0=abc").is_err());
    }

    #[test]
    fn parses_new_schema_tweet_and_media() {
        let tweet: Value = serde_json::from_str(
            r#"{
              "__typename": "Tweet",
              "rest_id": "2137416651914317937",
              "core": { "user_results": { "result": {
                "__typename": "User",
                "core": { "name": "Elon Musk", "screen_name": "elonmusk" }
              } } },
              "counts": { "reply_count": 859, "favorite_count": 14227 },
              "details": { "created_at_ms": 1798434815000, "full_text": "안녕 <script>alert(1)</script> https://t.co/sec" },
              "legacy": { "entities": {} },
              "url_entities": [{ "url": "https://t.co/sec", "expanded_url": "https://example.com/a?b=1" }],
              "media_entities2": []
            }"#,
        )
        .unwrap();
        let post = parse_x_post(&tweet, &board()).unwrap();
        assert_eq!(post.source, SourceSite::X);
        assert_eq!(post.id, "2137416651914317937");
        assert_eq!(post.author, "Elon Musk");
        assert_eq!(post.original_url, "https://x.com/elonmusk/status/2137416651914317937");
        assert_eq!(post.comment_count, 859);
        assert_eq!(post.recommend_count, 14227);
        assert_eq!(post.created_at, "2026-12-28 14:13:35");
        let html = render_tweet_html(&tweet, 0);
        assert!(!html.contains("<script>"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("https://example.com/a?b=1"));
    }

    #[test]
    fn renders_safe_media_and_quoted_tweet() {
        let tweet: Value = serde_json::from_str(
            r#"{
              "__typename": "Tweet",
              "rest_id": "100",
              "core": { "user_results": { "result": {
                "core": { "name": "Alice", "screen_name": "alice" }
              } } },
              "details": { "created_at_ms": 1700000000000, "full_text": "hello https://t.co/media" },
              "media_entities2": [{
                "type": "video",
                "url": "https://t.co/media",
                "media_url_https": "https://pbs.twimg.com/thumb.jpg",
                "video_info": { "variants": [
                  { "content_type": "video/mp4", "bitrate": 100, "url": "http://insecure.example/v.mp4" },
                  { "content_type": "video/mp4", "bitrate": 900, "url": "https://video.twimg.com/v.mp4" }
                ] }
              }],
              "quoted_tweet_results": { "result": {
                "__typename": "Tweet",
                "rest_id": "99",
                "core": { "user_results": { "result": {
                  "core": { "name": "Bob", "screen_name": "bob" }
                } } },
                "details": { "full_text": "quoted text" },
                "media_entities2": [
                  { "type": "photo", "media_url_https": "https://pbs.twimg.com/q.jpg" },
                  { "type": "photo", "media_url_https": "http://bad.example/q.jpg" }
                ]
              } }
            }"#,
        )
        .unwrap();
        let html = render_tweet_html(&tweet, 0);
        assert!(html.contains("https://video.twimg.com/v.mp4"));
        assert!(!html.contains("insecure.example"));
        assert!(html.contains("<blockquote>"));
        assert!(html.contains("quoted text"));
        assert!(html.contains("https://pbs.twimg.com/q.jpg"));
        assert!(!html.contains("bad.example"));
        assert!(!html.contains("https://t.co/media"));
    }

    #[test]
    fn parses_xss_timeline_instructions() {
        let timeline: Value = serde_json::from_str(
            r#"{
              "instructions": [{
                "type": "TimelineAddEntries",
                "entries": [
                  { "entryId": "tweet-1", "content": {
                    "__typename": "TimelineTimelineItem",
                    "itemContent": {
                      "__typename": "TimelineTweet",
                      "tweet_results": { "result": {
                        "__typename": "Tweet",
                        "rest_id": "1",
                        "core": { "user_results": { "result": {
                          "core": { "name": "Alice", "screen_name": "alice" }
                        } } },
                        "details": { "full_text": "first post", "created_at_ms": 1700000000000 },
                        "legacy": { "entities": {} }
                      } }
                    }
                  } },
                  { "entryId": "cursor-1", "content": {
                    "__typename": "TimelineTimelineCursor",
                    "value": "abc"
                  } },
                  { "entryId": "module-1", "content": {
                    "__typename": "TimelineTimelineModule",
                    "items": [{
                      "item": {
                        "itemContent": {
                          "tweet_results": { "result": {
                            "__typename": "TweetWithVisibilityResults",
                            "tweet": {
                              "__typename": "Tweet",
                              "rest_id": "2",
                              "core": { "user_results": { "result": {
                                "core": { "name": "Bob", "screen_name": "bob" }
                              } } },
                              "details": { "full_text": "second post" },
                              "legacy": { "entities": {} }
                            }
                          } }
                        }
                      }
                    }]
                  } }
                ]
              }]
            }"#,
        )
        .unwrap();
        let results = extract_timeline_tweets(&timeline);
        assert_eq!(results.len(), 2);
        let first = unwrap_tweet(results[0]).unwrap();
        let second = unwrap_tweet(results[1]).unwrap();
        assert_eq!(tweet_id(first).unwrap(), "1");
        assert_eq!(tweet_id(second).unwrap(), "2");
        assert_eq!(tweet_text(second), "second post");
    }

    #[test]
    fn handles_classic_tweet_schema() {
        let tweet: Value = serde_json::from_str(
            r#"{
              "__typename": "Tweet",
              "rest_id": "123",
              "core": { "user_results": { "result": {
                "legacy": { "name": "Classic", "screen_name": "classic" }
              } } },
              "legacy": {
                "full_text": "legacy body https://t.co/pic",
                "created_at": "Wed Oct 10 20:19:24 +0000 2018",
                "reply_count": 3,
                "favorite_count": 7,
                "extended_entities": { "media": [{
                  "type": "photo",
                  "url": "https://t.co/pic",
                  "media_url_https": "https://pbs.twimg.com/media/p.jpg"
                }] }
              }
            }"#,
        )
        .unwrap();
        let post = parse_x_post(&tweet, &board()).unwrap();
        assert_eq!(post.id, "123");
        assert_eq!(post.author, "Classic");
        assert_eq!(post.created_at, "2018-10-11 05:19:24");
        assert_eq!(post.title, "legacy body");
        let html = render_tweet_html(&tweet, 0);
        assert!(html.contains("<img"));
        assert!(!html.contains("&lt;img"));
    }
}
