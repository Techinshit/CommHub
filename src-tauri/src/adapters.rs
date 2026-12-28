use crate::{
    ArcaCategory, ArcaEmoticon, ArcaEmoticonInput, ArcaEmoticonSet, BoardSubscription, Comment,
    DcBoardHead, DcDccon, DcDcconCatalog, DcDcconInput, DcDcconTab, PostDetail, PostSummary,
    SourceSite,
};
use base64::Engine;
use chrono::{DateTime, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Utc};
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE, COOKIE, REFERER, USER_AGENT};
use scraper::{Html, Selector};
use std::time::Duration;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
/// m.dcinside.com은 데스크톱 UA를 Cloudflare 챌린지로 막기 때문에 모바일 UA를 따로 쓴다.
pub(crate) const MOBILE_UA: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";

fn kst_offset() -> FixedOffset {
    FixedOffset::east_opt(9 * 3600).expect("valid KST offset")
}

/// DCInside/ArcaLive가 서로 다른 형식으로 주는 작성 시각을 UTC epoch(ms)로 변환한다.
/// - ArcaLive: RFC3339 (예: `2026-12-25T09:51:08.000Z`)
/// - DCInside: 시간대 없는 시각 (예: `2026-12-25 18:51:08`, `2026.01.02 03:04:05`) → KST로 간주
pub fn post_timestamp_ms(value: &str) -> Option<i64> {
    let s = value.trim();
    if s.is_empty() {
        return None;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        return Some(dt.timestamp_millis());
    }
    let kst = kst_offset();
    for fmt in [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y.%m.%d %H:%M:%S",
        "%Y.%m.%d %H:%M",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            if let Some(dt) = kst.from_local_datetime(&naive).single() {
                return Some(dt.timestamp_millis());
            }
        }
    }
    for fmt in ["%Y-%m-%d", "%Y.%m.%d", "%Y/%m/%d"] {
        if let Ok(date) = NaiveDate::parse_from_str(s, fmt) {
            if let Some(naive) = date.and_hms_opt(0, 0, 0) {
                if let Some(dt) = kst.from_local_datetime(&naive).single() {
                    return Some(dt.timestamp_millis());
                }
            }
        }
    }
    None
}

/// 서로 다른 사이트의 작성 시각 표기를 KST `YYYY-MM-DD HH:MM:SS`로 통일한다.
/// 해석할 수 없으면 원본 문자열을 그대로 반환한다.
pub fn format_post_time(value: &str) -> String {
    let Some(ms) = post_timestamp_ms(value) else {
        return value.trim().to_string();
    };
    let Some(dt) = Utc.timestamp_millis_opt(ms).single() else {
        return value.trim().to_string();
    };
    dt.with_timezone(&kst_offset())
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

fn build_client(referer: &str, cookie: Option<&str>) -> Result<reqwest::Client, String> {
    build_client_with_ua(referer, cookie, UA)
}

fn build_client_with_ua(
    referer: &str,
    cookie: Option<&str>,
    user_agent: &'static str,
) -> Result<reqwest::Client, String> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(user_agent));
    headers.insert(
        REFERER,
        HeaderValue::from_str(referer)
            .unwrap_or_else(|_| HeaderValue::from_static("https://gall.dcinside.com/")),
    );
    if let Some(c) = cookie {
        if let Ok(val) = HeaderValue::from_str(c) {
            headers.insert(COOKIE, val);
        }
    }

    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())
}

fn dc_board_url(board_id: &str, is_minor: bool, page: u32, concept_only: bool) -> String {
    let base = if is_minor {
        format!(
            "https://gall.dcinside.com/mgallery/board/lists/?id={}&page={}",
            board_id, page
        )
    } else {
        format!(
            "https://gall.dcinside.com/board/lists/?id={}&page={}",
            board_id, page
        )
    };
    if concept_only {
        format!("{base}&exception_mode=recommend")
    } else {
        base
    }
}

fn dc_post_url(board_id: &str, post_id: &str, is_minor: bool) -> String {
    if is_minor {
        format!(
            "https://gall.dcinside.com/mgallery/board/view/?id={}&no={}",
            board_id, post_id
        )
    } else {
        format!(
            "https://gall.dcinside.com/board/view/?id={}&no={}",
            board_id, post_id
        )
    }
}

pub async fn fetch_board_posts(
    board: &BoardSubscription,
    page: u32,
    concept_only: bool,
    category_id: Option<&str>,
    cookie: Option<&str>,
) -> Result<Vec<PostSummary>, String> {
    match board.source {
        SourceSite::Dcinside => {
            fetch_dc_posts(board, page, concept_only, category_id, cookie).await
        }
        SourceSite::Arcalive => {
            fetch_arca_posts(board, page, concept_only, category_id, cookie).await
        }
        SourceSite::Bluesky => crate::sns::fetch_bluesky_posts(board, page).await,
        SourceSite::Mastodon => crate::sns::fetch_mastodon_posts(board, page).await,
        SourceSite::X => crate::x::fetch_x_posts(board, page, cookie).await,
    }
}

fn parse_dc_board_heads(html: &str) -> Vec<DcBoardHead> {
    let doc = Html::parse_document(html);
    let Ok(link_sel) = Selector::parse(".center_box a[onclick]") else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut heads = Vec::new();
    for link in doc.select(&link_sel) {
        let Some(onclick) = link.value().attr("onclick") else {
            continue;
        };
        let Some(start) = onclick.find("listSearchHead(") else {
            continue;
        };
        let rest = &onclick[start + "listSearchHead(".len()..];
        let Some(end) = rest.find(')') else {
            continue;
        };
        let code = rest[..end].trim().trim_matches(|c| c == '\'' || c == '"');
        // 'all'은 전체 탭이므로 제외하고, 숫자 말머리 코드만 사용한다.
        if code.is_empty() || !code.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let name = link
            .text()
            .collect::<String>()
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let name = if name.is_empty() {
            code.to_string()
        } else {
            name
        };
        if seen.insert(code.to_string()) {
            heads.push(DcBoardHead {
                id: code.to_string(),
                name,
            });
        }
    }
    heads
}

pub async fn dc_board_heads(
    board_id: &str,
    is_minor: bool,
    cookie: Option<&str>,
) -> Result<Vec<DcBoardHead>, String> {
    let url = dc_board_url(board_id, is_minor, 1, false);
    let client = build_client("https://gall.dcinside.com/", cookie)?;
    let html = client
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    Ok(parse_dc_board_heads(&html))
}

async fn fetch_dc_posts(
    board: &BoardSubscription,
    page: u32,
    concept_only: bool,
    head_id: Option<&str>,
    cookie: Option<&str>,
) -> Result<Vec<PostSummary>, String> {
    let is_minor = board.is_minor_gallery.unwrap_or(false);
    let mut url = dc_board_url(&board.board_id, is_minor, page, concept_only);
    if let Some(head) = head_id.filter(|head| !head.is_empty()) {
        let head_query = {
            let mut query = url::form_urlencoded::Serializer::new(String::new());
            query.append_pair("search_head", head);
            query.finish()
        };
        url.push('&');
        url.push_str(&head_query);
    }
    let client = build_client("https://gall.dcinside.com/", cookie)?;
    let html = client
        .get(&url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    let doc = Html::parse_document(&html);
    let row_sel = Selector::parse("tr.ub-content").map_err(|e| e.to_string())?;
    let num_sel = Selector::parse("td.gall_num").map_err(|e| e.to_string())?;
    let title_sel = Selector::parse("td.gall_tit > a").map_err(|e| e.to_string())?;
    let author_sel = Selector::parse("td.gall_writer").map_err(|e| e.to_string())?;
    let date_sel = Selector::parse("td.gall_date").map_err(|e| e.to_string())?;
    let rec_sel = Selector::parse("td.gall_recommend").map_err(|e| e.to_string())?;

    let mut posts = Vec::new();
    for row in doc.select(&row_sel) {
        let id = row
            .select(&num_sel)
            .next()
            .map(|el| el.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let title = row
            .select(&title_sel)
            .next()
            .map(|el| el.text().collect::<String>().trim().to_string())
            .unwrap_or_default();
        let author = row
            .select(&author_sel)
            .next()
            .and_then(|el| el.value().attr("data-nick"))
            .unwrap_or("익명")
            .to_string();
        let created_at = row
            .select(&date_sel)
            .next()
            .and_then(|el| el.value().attr("title").or_else(|| None))
            .map(|s| s.to_string())
            .unwrap_or_else(|| {
                row.select(&date_sel)
                    .next()
                    .map(|el| el.text().collect::<String>().trim().to_string())
                    .unwrap_or_default()
            });
        let recommend_count = row
            .select(&rec_sel)
            .next()
            .map(|el| {
                el.text()
                    .collect::<String>()
                    .trim()
                    .parse::<i32>()
                    .unwrap_or(0)
            })
            .unwrap_or(0);

        posts.push(PostSummary {
            id: id.clone(),
            source: SourceSite::Dcinside,
            board_id: board.board_id.clone(),
            board_name: board.board_name.clone(),
            title,
            author,
            created_at: format_post_time(&created_at),
            comment_count: 0,
            recommend_count,
            original_url: dc_post_url(&board.board_id, &id, is_minor),
            is_notice: Some(false),
        });
    }
    Ok(posts)
}

/// 아카라이브 웹 페이지는 Cloudflare 챌린지에 막히므로, 공식 앱이 쓰는 JSON API를 사용한다.
const ARCA_APP_UA: &str = "net.umanle.arca.android.playstore/0.9.75";
const ARCA_DEVICE_TOKEN: &str = "0000000000000000000000000000000000000000000000000000000000000000";

fn build_arca_client(cookie: Option<&str>) -> Result<reqwest::Client, String> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(ARCA_APP_UA));
    headers.insert(
        "X-Device-Token",
        HeaderValue::from_static(ARCA_DEVICE_TOKEN),
    );
    if let Some(c) = cookie {
        if let Ok(val) = HeaderValue::from_str(c) {
            headers.insert(COOKIE, val);
        }
    }

    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|e| e.to_string())
}

async fn arca_api_get<T: serde::de::DeserializeOwned>(
    path: &str,
    cookie: Option<&str>,
) -> Result<T, String> {
    let url = format!("https://arca.live/api/app{}", path);
    let client = build_arca_client(cookie)?;
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let text = resp.text().await.map_err(|e| e.to_string())?;

    if !status.is_success() {
        let message = serde_json::from_str::<serde_json::Value>(&text)
            .ok()
            .and_then(|v| {
                v.get("message")
                    .and_then(|m| m.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("아카라이브 API 오류 (HTTP {})", status.as_u16()));
        if status == reqwest::StatusCode::FORBIDDEN {
            if cookie.is_none() {
                return Err(
                    "아카라이브 로그인이 필요합니다. 로그인 창에서 로그인해 주세요.".to_string(),
                );
            }
            if message.contains("권한이 없습니다") {
                // 비활성화(폐쇄)된 채널이거나, 계정 설정의
                // '모바일 앱에서 민감한 콘텐츠 표시하지 않기'가 켜져 있으면 403으로 거부된다.
                return Err(
                    "아카라이브에서 이 채널/글에 접근할 권한이 없습니다. 비활성화(폐쇄)된 채널이거나, 계정 설정(https://arca.live/settings/etc)에서 '모바일 앱에서 민감한 콘텐츠 표시하지 않기'가 켜져 있을 수 있습니다."
                        .to_string(),
                );
            }
        }
        return Err(message);
    }

    serde_json::from_str(&text).map_err(|e| format!("아카라이브 응답 파싱 실패: {e}"))
}

fn absolute_image_url(base: &str, raw: &str) -> String {
    if raw.starts_with("//") {
        format!("https:{raw}")
    } else if raw.starts_with('/') {
        format!("{}{}", base.trim_end_matches('/'), raw)
    } else {
        raw.to_string()
    }
}

#[derive(serde::Deserialize)]
struct ArcaEmoticonSetRaw {
    id: i64,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    thumbnail: Option<String>,
    #[serde(default)]
    count: Option<u32>,
}

#[derive(serde::Deserialize)]
struct ArcaEmoticonRaw {
    id: i64,
    #[serde(rename = "imageUrl", default)]
    image_url: Option<String>,
}

pub async fn arca_emoticon_sets(cookie: Option<&str>) -> Result<Vec<ArcaEmoticonSet>, String> {
    let sets: Vec<ArcaEmoticonSetRaw> = arca_api_get("/list/emoticon", cookie).await?;
    Ok(sets
        .into_iter()
        .map(|set| ArcaEmoticonSet {
            id: set.id,
            title: set.title.unwrap_or_else(|| format!("콘 세트 #{}", set.id)),
            thumbnail: set
                .thumbnail
                .map(|url| absolute_image_url("https://arca.live", &url))
                .unwrap_or_default(),
            count: set.count.unwrap_or(0),
        })
        .collect())
}

pub async fn arca_emoticons(
    set_id: i64,
    cookie: Option<&str>,
) -> Result<Vec<ArcaEmoticon>, String> {
    let items: Vec<ArcaEmoticonRaw> =
        arca_api_get(&format!("/list/emoticon/{}", set_id), cookie).await?;
    Ok(items
        .into_iter()
        .filter_map(|item| {
            item.image_url.map(|url| ArcaEmoticon {
                id: item.id,
                image_url: absolute_image_url("https://arca.live", &url),
            })
        })
        .collect())
}

#[derive(serde::Deserialize)]
struct ArcaArticleSummary {
    id: i64,
    title: String,
    nickname: String,
    #[serde(rename = "createdAt", default)]
    created_at: String,
    #[serde(rename = "commentCount", default)]
    comment_count: u32,
    #[serde(rename = "ratingUp", default)]
    recommend_count: i32,
}

#[derive(serde::Deserialize)]
struct ArcaListResponse {
    #[serde(default)]
    articles: Vec<ArcaArticleSummary>,
}

#[derive(serde::Deserialize)]
struct ArcaArticleView {
    title: String,
    nickname: String,
    #[serde(rename = "createdAt", default)]
    created_at: String,
    #[serde(default)]
    content: String,
    #[serde(rename = "contentType", default)]
    content_type: String,
    #[serde(rename = "commentCount", default)]
    comment_count: u32,
    #[serde(rename = "ratingUp", default)]
    recommend_count: i32,
    #[serde(rename = "boardName", default)]
    board_name: Option<String>,
    #[serde(rename = "boardSlug", default)]
    board_slug: Option<String>,
}

#[derive(serde::Deserialize)]
struct ArcaComment {
    id: i64,
    #[serde(default)]
    nickname: Option<String>,
    #[serde(rename = "contentType", default)]
    content_type: Option<String>,
    #[serde(default)]
    content: Option<String>,
    #[serde(rename = "createdAt", default)]
    created_at: Option<String>,
    #[serde(default)]
    depth: Option<u32>,
    #[serde(default)]
    image: Option<String>,
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn arca_comments(comments: Vec<ArcaComment>) -> Vec<Comment> {
    comments
        .into_iter()
        .map(|comment| {
            let content_html = match comment.content_type.as_deref() {
                Some("text") | None => {
                    let text = comment.content.as_deref().unwrap_or("");
                    format!("<p>{}</p>", escape_html(text).replace('\n', "<br>"))
                }
                _ => comment
                    .image
                    .as_deref()
                    .map(|image| {
                        let url = if image.starts_with("//") {
                            format!("https:{image}")
                        } else {
                            image.to_string()
                        };
                        format!("<img src=\"{}\" alt=\"아카콘\">", escape_html(&url))
                    })
                    .unwrap_or_default(),
            };

            Comment {
                id: comment.id.to_string(),
                author: comment.nickname.unwrap_or_else(|| "익명".to_string()),
                content_html,
                created_at: comment.created_at.unwrap_or_default(),
                depth: comment.depth.unwrap_or(0),
            }
        })
        .filter(|comment| !comment.content_html.trim().is_empty())
        .collect()
}

fn arca_content_html(view: &ArcaArticleView) -> String {
    if view.content_type == "html" {
        return view.content.clone();
    }
    let escaped = view
        .content
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('\n', "<br>");
    format!("<p>{escaped}</p>")
}

#[derive(serde::Deserialize)]
struct ArcaChannelInfoRaw {
    channel: ArcaChannelRaw,
}

#[derive(serde::Deserialize)]
struct ArcaChannelRaw {
    #[serde(rename = "categoryData", default)]
    category_data: Vec<ArcaCategoryRaw>,
}

#[derive(serde::Deserialize)]
struct ArcaCategoryRaw {
    id: String,
    #[serde(rename = "displayName", default)]
    display_name: Option<String>,
    #[serde(rename = "hiddenPreview", default)]
    hidden_preview: Option<bool>,
    #[serde(rename = "spoilerAlert", default)]
    spoiler_alert: Option<bool>,
}

pub async fn arca_channel_categories(
    board_id: &str,
    cookie: Option<&str>,
) -> Result<Vec<ArcaCategory>, String> {
    let info: ArcaChannelInfoRaw =
        arca_api_get(&format!("/info/channel/{}", board_id), cookie).await?;
    Ok(info
        .channel
        .category_data
        .into_iter()
        .map(|category| ArcaCategory {
            name: category
                .display_name
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| category.id.clone()),
            id: category.id,
            hidden_preview: category.hidden_preview.unwrap_or(false),
            spoiler_alert: category.spoiler_alert.unwrap_or(false),
        })
        .collect())
}

async fn fetch_arca_posts(
    board: &BoardSubscription,
    page: u32,
    concept_only: bool,
    category_id: Option<&str>,
    cookie: Option<&str>,
) -> Result<Vec<PostSummary>, String> {
    // 아카라이브 앱 API에서 개념글 목록은 mode=best로 조회하고,
    // 카테고리 탭(예: 19)은 category 파라미터로 조회한다.
    let path = {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("p", &page.to_string());
        if concept_only {
            query.append_pair("mode", "best");
        }
        if let Some(category) = category_id.filter(|category| !category.is_empty()) {
            query.append_pair("category", category);
        }
        format!("/list/channel/{}?{}", board.board_id, query.finish())
    };
    let data: ArcaListResponse = arca_api_get(&path, cookie).await?;

    Ok(data
        .articles
        .into_iter()
        .map(|article| PostSummary {
            id: article.id.to_string(),
            source: SourceSite::Arcalive,
            board_id: board.board_id.clone(),
            board_name: board.board_name.clone(),
            title: article.title,
            author: article.nickname,
            created_at: format_post_time(&article.created_at),
            comment_count: article.comment_count,
            recommend_count: article.recommend_count,
            original_url: format!("https://arca.live/b/{}/{}", board.board_id, article.id),
            is_notice: Some(false),
        })
        .collect())
}

fn text_of(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    doc.select(&sel)
        .next()
        .map(|el| {
            el.text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .filter(|s| !s.is_empty())
}

fn inner_html_of(doc: &Html, selector: &str) -> Option<String> {
    let sel = Selector::parse(selector).ok()?;
    doc.select(&sel)
        .next()
        .map(|el| el.inner_html())
        .filter(|s| !s.trim().is_empty())
}

fn is_cloudflare_challenge(html: &str) -> bool {
    html.contains("Just a moment") || html.contains("cf_chl_opt") || html.contains("_cf_chl")
}

fn dc_page_problem(status: reqwest::StatusCode, html: &str) -> Option<String> {
    if is_cloudflare_challenge(html) {
        return Some(format!(
            "DCInside가 자동 요청을 차단했습니다(Cloudflare, HTTP {}). 잠시 후 다시 시도하거나 디시 로그인 세션을 저장해 주세요.",
            status.as_u16()
        ));
    }
    if html.contains("삭제했거나 존재하지 않는") {
        return Some("글을 찾을 수 없습니다. 삭제되었거나 비공개 상태일 수 있습니다.".to_string());
    }
    if !status.is_success() {
        return Some(format!("DCInside 응답 오류 (HTTP {})", status.as_u16()));
    }
    None
}

struct ParsedDcDetail {
    title: Option<String>,
    author: Option<String>,
    created_at: Option<String>,
    content_html: Option<String>,
    comments: Vec<Comment>,
    comment_count: Option<u32>,
}

fn parse_dc_comments(doc: &Html) -> Vec<Comment> {
    // 모바일 뷰와 데스크톱 뷰의 댓글 목록 셀렉터를 순서대로 시도한다.
    for list_selector in [
        // 대댓글은 class가 comment가 아니라 comment-add라서 함께 선택해야 한다.
        "ul.all-comment-lst > li.comment, ul.all-comment-lst > li.comment-add",
        ".cmt_list li",
        "#comment_box li.ub-content",
    ] {
        let Ok(list_sel) = Selector::parse(list_selector) else {
            continue;
        };
        let items: Vec<_> = doc.select(&list_sel).collect();
        if items.is_empty() {
            continue;
        }

        let author_sel = Selector::parse(".nick, .nickname, .ginfo-area .nick").unwrap();
        let content_sel = Selector::parse("p.txt, .usertxt, .cmt_txtbox p").unwrap();
        let date_sel = Selector::parse("span.date, .date_time").unwrap();

        let comments: Vec<Comment> = items
            .iter()
            .map(|item| {
                let author = item
                    .select(&author_sel)
                    .next()
                    .map(|el| el.text().collect::<String>().trim().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "익명".to_string());
                let content_html = item
                    .select(&content_sel)
                    .next()
                    .map(|el| el.inner_html())
                    .unwrap_or_default();
                let created_at = item
                    .select(&date_sel)
                    .next()
                    .map(|el| el.text().collect::<String>().trim().to_string())
                    .unwrap_or_default();
                let id = item
                    .value()
                    .attr("no")
                    .or_else(|| item.value().attr("data-no"))
                    .unwrap_or_default()
                    .to_string();
                // 모바일 뷰는 대댓글에 comment-add, 데스크톱 뷰는 reply 클래스를 붙인다.
                let class = item.value().attr("class").unwrap_or("");
                let depth = if class
                    .split_whitespace()
                    .any(|token| token == "comment-add" || token == "reply")
                {
                    1
                } else {
                    0
                };

                Comment {
                    id,
                    author,
                    content_html,
                    created_at,
                    depth,
                }
            })
            .filter(|comment| !comment.content_html.trim().is_empty())
            .collect();

        if !comments.is_empty() {
            return comments;
        }
    }

    Vec::new()
}

/// 데스크톱 뷰(gall.dcinside.com)와 모바일 뷰(m.dcinside.com)는 서로 다른 마크업을 쓴다.
/// 알려진 셀렉터를 순서대로 시도해 두 뷰 모두에서 본문/메타데이터를 뽑아낸다.
fn parse_dc_detail(doc: &Html) -> ParsedDcDetail {
    let title = [".title_subject", ".gallview-tit-box .tit"]
        .iter()
        .find_map(|sel| text_of(doc, sel));
    let author = [
        ".gall_writer .nickname",
        ".gallview-tit-box .ginfo-area .nick",
    ]
    .iter()
    .find_map(|sel| text_of(doc, sel));
    let created_at = [".gall_date", ".gallview-tit-box .gall_date"]
        .iter()
        .find_map(|sel| text_of(doc, sel))
        .or_else(|| {
            // 모바일: 작성자 li와 날짜 li가 나란히 있어, 연도로 시작하는 텍스트만 날짜로 취급한다.
            let sel = Selector::parse(".gallview-tit-box .ginfo2 li").ok()?;
            doc.select(&sel)
                .filter_map(|el| {
                    let text = el.text().collect::<String>().trim().to_string();
                    let is_date = text.contains('.')
                        && text.chars().take(4).count() == 4
                        && text.chars().take(4).all(|c| c.is_ascii_digit());
                    is_date.then_some(text)
                })
                .last()
        });
    let content_html = [".write_div", ".writing_view_box", ".thum-txtin"]
        .iter()
        .find_map(|sel| inner_html_of(doc, sel));
    let comments = parse_dc_comments(doc);
    let comment_count = Selector::parse("#reple_totalCnt")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| el.value().attr("value"))
        .and_then(|value| value.parse::<u32>().ok());

    ParsedDcDetail {
        title,
        author,
        created_at,
        content_html,
        comments,
        comment_count,
    }
}

struct IframeSpan {
    start: usize,
    end: usize,
    src: String,
}

fn iframe_spans(html: &str) -> Vec<IframeSpan> {
    let lower = html.to_ascii_lowercase();
    let iframe_sel = match Selector::parse("iframe") {
        Ok(sel) => sel,
        Err(_) => return Vec::new(),
    };
    let mut spans = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = lower[cursor..].find("<iframe") {
        let start = cursor + relative;
        let Some(gt_relative) = lower[start..].find('>') else {
            break;
        };
        let tag_end = start + gt_relative + 1;
        let tag = &html[start..tag_end];
        let src = Html::parse_fragment(tag)
            .select(&iframe_sel)
            .next()
            .and_then(|el| el.value().attr("src"))
            .unwrap_or_default()
            .to_string();
        let mut end = tag_end;
        if let Some(close_relative) = lower[tag_end..].find("</iframe>") {
            end = tag_end + close_relative + "</iframe>".len();
        }
        if !src.is_empty() {
            spans.push(IframeSpan { start, end, src });
        }
        cursor = end.max(tag_end);
    }
    spans
}

/// DCInside 모바일 영상 글은 `<iframe src=".../movie/player?...">`를 넣고,
/// 실제 재생은 플레이어 페이지 안의 `<video><source></video>`가 담당한다.
/// 본문 렌더러가 바로 재생할 수 있도록 iframe을 video 태그로 치환한다.
async fn resolve_dc_movie_embeds(html: String, post_url: &str, cookie: Option<&str>) -> String {
    let spans = iframe_spans(&html);
    if spans.is_empty() {
        return html;
    }
    let Ok(client) = build_client_with_ua(post_url, cookie, MOBILE_UA) else {
        return html;
    };

    let mut out = String::with_capacity(html.len());
    let mut last = 0;
    for span in spans {
        if span.start < last {
            continue;
        }
        out.push_str(&html[last..span.start]);
        let mut replacement: Option<String> = None;
        if span.src.contains("/movie/player") {
            let player_url = absolute_image_url("https://m.dcinside.com", &span.src);
            if let Ok(resp) = client.get(&player_url).send().await {
                if let Ok(player_html) = resp.text().await {
                    replacement = dc_movie_video_tag(&player_html, &player_url);
                }
            }
            if replacement.is_none() {
                let href = escape_html(&player_url);
                replacement = Some(format!(
                    "<p><a href=\"{href}\">DCInside 영상 플레이어 열기</a></p>"
                ));
            }
        }
        match replacement {
            Some(tag) => out.push_str(&tag),
            None => out.push_str(&html[span.start..span.end]),
        }
        last = span.end;
    }
    out.push_str(&html[last..]);
    out
}

fn dc_movie_video_tag(player_html: &str, player_url: &str) -> Option<String> {
    let doc = Html::parse_document(player_html);
    let video_sel = Selector::parse("video").ok()?;
    let source_sel = Selector::parse("source").ok()?;
    let video = doc.select(&video_sel).next()?;
    let poster = video.value().attr("poster").map(str::to_string);
    let src = video.value().attr("src").map(str::to_string).or_else(|| {
        video
            .select(&source_sel)
            .next()
            .and_then(|source| source.value().attr("src"))
            .map(str::to_string)
    })?;
    let src_abs = absolute_image_url(player_url, &src);
    let mut attrs = format!(
        "controls playsinline preload=\"metadata\" src=\"{}\"",
        escape_html(&src_abs)
    );
    if let Some(poster) = poster.filter(|value| !value.is_empty()) {
        let poster_abs = absolute_image_url(player_url, &poster);
        attrs.push_str(&format!(" poster=\"{}\"", escape_html(&poster_abs)));
    }
    Some(format!("<p><video {attrs}></video></p>"))
}

async fn fetch_dc_detail(
    board_id: &str,
    post_id: &str,
    is_minor: bool,
    cookie: Option<&str>,
) -> Result<PostDetail, String> {
    let url = dc_post_url(board_id, post_id, is_minor);
    let referer = dc_board_url(board_id, is_minor, 1, false);
    let client = build_client(&referer, cookie)?;
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    let status = resp.status();
    let html = resp.text().await.map_err(|e| e.to_string())?;
    let mut parsed = {
        // scraper::Html은 Send가 아니므로 await 전에 반드시 스코프를 벗어나게 한다.
        let doc = Html::parse_document(&html);
        parse_dc_detail(&doc)
    };
    let mut problem = dc_page_problem(status, &html);

    // 데스크톱 뷰가 Cloudflare 챌린지/개편 등으로 본문을 주지 않으면 모바일 뷰로 재시도한다.
    if parsed.content_html.is_none() {
        let mobile_url = format!("https://m.dcinside.com/board/{}/{}", board_id, post_id);
        if let Ok(client) = build_client_with_ua("https://m.dcinside.com/", cookie, MOBILE_UA) {
            if let Ok(resp) = client.get(&mobile_url).send().await {
                let mobile_status = resp.status();
                if let Ok(mobile_html) = resp.text().await {
                    let mobile = {
                        let mobile_doc = Html::parse_document(&mobile_html);
                        parse_dc_detail(&mobile_doc)
                    };

                    parsed.title = parsed.title.or(mobile.title);
                    parsed.author = parsed.author.or(mobile.author);
                    parsed.created_at = parsed.created_at.or(mobile.created_at);
                    parsed.content_html = mobile.content_html;
                    if parsed.comments.is_empty() {
                        parsed.comments = mobile.comments;
                    }
                    parsed.comment_count = parsed.comment_count.or(mobile.comment_count);
                    problem = dc_page_problem(mobile_status, &mobile_html).or(problem);
                }
            }
        }
    }

    let content_html = parsed.content_html.ok_or_else(|| {
        problem.unwrap_or_else(|| {
            "DCInside 본문(.write_div/.thum-txtin)을 찾지 못했습니다.".to_string()
        })
    })?;
    let mobile_url = format!("https://m.dcinside.com/board/{}/{}", board_id, post_id);
    let content_html = if content_html.to_ascii_lowercase().contains("<iframe") {
        resolve_dc_movie_embeds(content_html, &mobile_url, cookie).await
    } else {
        content_html
    };

    Ok(PostDetail {
        id: post_id.to_string(),
        source: SourceSite::Dcinside,
        board_id: board_id.to_string(),
        board_name: board_id.to_string(),
        title: parsed.title.unwrap_or_else(|| format!("글 #{}", post_id)),
        author: parsed.author.unwrap_or_else(|| "익명".to_string()),
        created_at: format_post_time(&parsed.created_at.unwrap_or_default()),
        comment_count: parsed.comment_count.unwrap_or(parsed.comments.len() as u32),
        recommend_count: 0,
        original_url: url,
        content_html,
        comments: parsed.comments,
    })
}

pub async fn fetch_detail(
    source: SourceSite,
    board_id: &str,
    post_id: &str,
    is_minor: bool,
    cookie: Option<&str>,
) -> Result<PostDetail, String> {
    match source {
        SourceSite::Dcinside => fetch_dc_detail(board_id, post_id, is_minor, cookie).await,
        SourceSite::Arcalive => {
            let view: ArcaArticleView =
                arca_api_get(&format!("/view/article/breaking/{}", post_id), cookie).await?;
            let content_html = arca_content_html(&view);
            let slug = view
                .board_slug
                .clone()
                .unwrap_or_else(|| board_id.to_string());
            let comments: Vec<ArcaComment> =
                arca_api_get(&format!("/list/comment/{}/{}", slug, post_id), cookie)
                    .await
                    .unwrap_or_default();

            Ok(PostDetail {
                id: post_id.to_string(),
                source: SourceSite::Arcalive,
                board_id: slug.clone(),
                board_name: view.board_name.unwrap_or_else(|| board_id.to_string()),
                title: view.title,
                author: view.nickname,
                created_at: format_post_time(&view.created_at),
                comment_count: view.comment_count,
                recommend_count: view.recommend_count,
                original_url: format!("https://arca.live/b/{}/{}", slug, post_id),
                content_html,
                comments: arca_comments(comments),
            })
        }
        SourceSite::Bluesky => crate::sns::fetch_bluesky_detail(board_id, post_id).await,
        SourceSite::Mastodon => crate::sns::fetch_mastodon_detail(board_id, post_id).await,
        SourceSite::X => crate::x::fetch_x_detail(board_id, post_id, cookie).await,
    }
}

fn form_body(fields: &[(String, String)]) -> String {
    let mut serializer = url::form_urlencoded::Serializer::new(String::new());
    for (key, value) in fields {
        serializer.append_pair(key, value);
    }
    serializer.finish()
}

fn extract_js_alert(html: &str) -> Option<String> {
    let start = html.find("alert(")? + "alert(".len();
    let rest = &html[start..];
    let quote = rest.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &rest[quote.len_utf8()..];
    let end = rest.find(quote)?;
    Some(rest[..end].trim().to_string()).filter(|message| !message.is_empty())
}

fn dc_comment_form(
    doc: &Html,
    mobile_url: &str,
    content: &str,
    nickname: &str,
    password: &str,
) -> Option<(String, Vec<(String, String)>)> {
    let form_sel = Selector::parse("#comment_write").ok()?;
    let form = doc.select(&form_sel).next()?;

    let action = url::Url::parse(mobile_url)
        .and_then(|base| base.join(form.value().attr("action").unwrap_or("")))
        .map(|url| url.to_string())
        .unwrap_or_else(|_| mobile_url.to_string());

    let csrf = Selector::parse("meta[name=csrf-token]")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| el.value().attr("content"))
        .unwrap_or_default()
        .to_string();

    let field_sel = Selector::parse("input, textarea").ok()?;
    let mut fields: Vec<(String, String)> = Vec::new();
    for input in form.select(&field_sel) {
        let Some(name) = input.value().attr("name").filter(|name| !name.is_empty()) else {
            continue;
        };
        let existing = input.value().attr("value").unwrap_or("");
        let value = match name {
            "comment_memo" => content.to_string(),
            "comment_nick" => nickname.to_string(),
            "comment_pw" => password.to_string(),
            "_token" if existing.is_empty() => csrf.clone(),
            _ => existing.to_string(),
        };
        fields.push((name.to_string(), value));
    }
    if !fields.iter().any(|(name, _)| name == "comment_memo") {
        fields.push(("comment_memo".to_string(), content.to_string()));
    }

    Some((action, fields))
}

fn meta_csrf_token(doc: &Html) -> Option<String> {
    let sel = Selector::parse("meta[name=csrf-token]").ok()?;
    doc.select(&sel)
        .next()
        .and_then(|el| el.value().attr("content"))
        .map(str::to_string)
        .filter(|token| !token.is_empty())
}

async fn dc_csrf_token(client: &reqwest::Client, url: &str) -> Result<String, String> {
    let html = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let doc = Html::parse_document(&html);
    meta_csrf_token(&doc).ok_or_else(|| {
        "DCInside CSRF 토큰을 찾지 못했습니다. 로그인 세션을 확인해 주세요.".to_string()
    })
}

fn dc_onclick_tab_id(onclick: &str) -> Option<String> {
    let marker = "getDccon_tab(this,";
    let start = onclick.find(marker)? + marker.len();
    let rest = onclick[start..].trim_start();
    let quote = rest.chars().next()?;
    if quote != '\'' && quote != '"' {
        return None;
    }
    let rest = &rest[quote.len_utf8()..];
    let end = rest.find(quote)?;
    let id = rest[..end].trim();
    (!id.is_empty()).then(|| id.to_string())
}

fn parse_dc_dccon_tabs(doc: &Html) -> Vec<DcDcconTab> {
    let Ok(list_sel) = Selector::parse("#dccon_package_list .dccon-top-slide li") else {
        return Vec::new();
    };
    let Ok(a_sel) = Selector::parse("a") else {
        return Vec::new();
    };
    let Ok(img_sel) = Selector::parse("img") else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut tabs = Vec::new();
    for li in doc.select(&list_sel) {
        let Some(anchor) = li.select(&a_sel).next() else {
            continue;
        };
        let Some(onclick) = anchor.value().attr("onclick") else {
            continue;
        };
        let Some(id) = dc_onclick_tab_id(onclick) else {
            continue;
        };
        if !seen.insert(id.clone()) {
            continue;
        }
        let img = anchor.select(&img_sel).next();
        let raw_thumbnail = img
            .and_then(|img| {
                img.value()
                    .attr("data-original")
                    .or_else(|| img.value().attr("data-src"))
                    .or_else(|| img.value().attr("src"))
            })
            .unwrap_or_default();
        let thumbnail = if raw_thumbnail.is_empty() {
            String::new()
        } else {
            absolute_image_url("https://m.dcinside.com", raw_thumbnail)
        };
        let alt = img
            .and_then(|img| img.value().attr("alt"))
            .unwrap_or_default()
            .trim();
        let is_recent = id == "0";
        let title = if is_recent {
            "최근 사용".to_string()
        } else if !alt.is_empty() {
            alt.to_string()
        } else {
            format!("콘팩 {}", id)
        };
        tabs.push(DcDcconTab {
            id,
            title,
            thumbnail,
            is_recent,
        });
    }
    tabs
}

fn parse_dc_dccon_items(doc: &Html, root_selector: Option<&str>) -> Vec<DcDccon> {
    let selector_text = match root_selector {
        Some(root) => format!("{} .sm-img[data-dccon-package][data-dccon-detail]", root),
        None => ".sm-img[data-dccon-package][data-dccon-detail]".to_string(),
    };
    let Ok(item_sel) = Selector::parse(&selector_text) else {
        return Vec::new();
    };
    let Ok(img_sel) = Selector::parse("img") else {
        return Vec::new();
    };
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for item in doc.select(&item_sel) {
        let package_idx = item
            .value()
            .attr("data-dccon-package")
            .unwrap_or_default()
            .to_string();
        let detail_idx = item
            .value()
            .attr("data-dccon-detail")
            .unwrap_or_default()
            .to_string();
        if package_idx.is_empty()
            || detail_idx.is_empty()
            || !seen.insert((package_idx.clone(), detail_idx.clone()))
        {
            continue;
        }
        let img = item.select(&img_sel).next();
        let image_url = img
            .and_then(|img| {
                img.value()
                    .attr("data-original")
                    .or_else(|| img.value().attr("data-src"))
                    .or_else(|| img.value().attr("src"))
            })
            .map(|src| absolute_image_url("https://m.dcinside.com", src))
            .unwrap_or_default();
        let alt = img
            .and_then(|img| img.value().attr("alt"))
            .unwrap_or("디시콘")
            .to_string();
        items.push(DcDccon {
            package_idx,
            detail_idx,
            image_url,
            alt,
        });
        if items.len() >= 300 {
            break;
        }
    }
    items
}

/// 모바일 디시콘 피커의 탭(최근 사용/보유 콘팩)과 선택한 탭의 콘 목록을 함께 가져온다.
pub async fn dc_dccon_catalog(
    board_id: &str,
    category_id: Option<&str>,
    cookie: Option<&str>,
) -> Result<DcDcconCatalog, String> {
    let list_url = format!("https://m.dcinside.com/board/{}", board_id);
    // DCInside는 Referer가 갤러리/글 페이지가 아니면 "잠시 후 다시 이용 바랍니다."로 거부한다.
    let client = build_client_with_ua(&list_url, cookie, MOBILE_UA)?;
    let csrf = dc_csrf_token(&client, &list_url).await?;

    let resp = client
        .post("https://m.dcinside.com/dccon/getDccon")
        .header("X-CSRF-TOKEN", &csrf)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body("")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let html = resp.text().await.map_err(|e| e.to_string())?;

    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&html) {
        if value.get("result").and_then(|r| r.as_bool()) == Some(false) {
            return Err(value
                .get("cause")
                .and_then(|cause| cause.as_str())
                .unwrap_or("디시콘 목록을 불러오지 못했습니다.")
                .to_string());
        }
    }
    if !status.is_success() {
        return Err(format!("디시콘 목록 요청 실패 (HTTP {})", status.as_u16()));
    }

    let (tabs, active_tab_id, embedded_items) = {
        let doc = Html::parse_document(&html);
        let mut tabs = parse_dc_dccon_tabs(&doc);
        if tabs.is_empty() {
            tabs.push(DcDcconTab {
                id: "0".to_string(),
                title: "최근 사용".to_string(),
                thumbnail: String::new(),
                is_recent: true,
            });
        }

        let active_tab_id = category_id
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .filter(|id| tabs.iter().any(|tab| tab.id == *id))
            .map(str::to_string)
            .unwrap_or_else(|| {
                tabs.iter()
                    .find(|tab| tab.is_recent)
                    .map(|tab| tab.id.clone())
                    .unwrap_or_else(|| tabs[0].id.clone())
            });

        let embedded_root = format!("#d_box_{} ", active_tab_id);
        let embedded_box_selector = format!("#d_box_{}", active_tab_id);
        let has_embedded_box = Selector::parse(&embedded_box_selector)
            .ok()
            .map(|sel| doc.select(&sel).next().is_some())
            .unwrap_or(false);
        let embedded_items = if has_embedded_box {
            Some(parse_dc_dccon_items(&doc, Some(&embedded_root)))
        } else {
            None
        };
        (tabs, active_tab_id, embedded_items)
    };
    let items = match embedded_items {
        Some(items) => items,
        None => {
            let tab_resp = client
                .post("https://m.dcinside.com/dccon/getDccon_tab")
                .header("X-CSRF-TOKEN", &csrf)
                .header("X-Requested-With", "XMLHttpRequest")
                .header(
                    CONTENT_TYPE,
                    "application/x-www-form-urlencoded; charset=UTF-8",
                )
                .body(form_body(&[("idx".to_string(), active_tab_id.clone())]))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            let tab_status = tab_resp.status();
            let tab_html = tab_resp.text().await.map_err(|e| e.to_string())?;
            if !tab_status.is_success() {
                return Err(format!(
                    "디시콘 탭을 불러오지 못했습니다. (HTTP {})",
                    tab_status.as_u16()
                ));
            }
            let tab_doc = Html::parse_document(&tab_html);
            parse_dc_dccon_items(&tab_doc, None)
        }
    };

    Ok(DcDcconCatalog {
        tabs,
        active_tab_id,
        items,
    })
}

fn dc_honeypot_name(doc: &Html) -> String {
    Selector::parse(".hide-robot")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| el.value().attr("name"))
        .unwrap_or_default()
        .to_string()
}

fn dc_hidden_value(doc: &Html, id: &str) -> String {
    Selector::parse(&format!("input#{id}"))
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|el| el.value().attr("value"))
        .unwrap_or_default()
        .to_string()
}

fn dc_post_subject(doc: &Html) -> String {
    let Ok(sel) = Selector::parse(".gallview-tit-box .tit") else {
        return String::new();
    };
    doc.select(&sel)
        .next()
        .map(|el| el.text().collect::<String>())
        .unwrap_or_default()
        .trim()
        .chars()
        .take(40)
        .collect()
}

fn json_result_is_failure(value: &serde_json::Value) -> bool {
    match value.get("result") {
        Some(serde_json::Value::Bool(ok)) => !*ok,
        Some(serde_json::Value::Number(num)) => num.as_i64() == Some(0),
        Some(serde_json::Value::String(text)) => text == "0" || text == "false",
        _ => false,
    }
}

struct DcCommentPageMeta {
    csrf: String,
    honeypot: String,
    gall_id: String,
    board_id: String,
    post_id: String,
    best_chk: String,
    reple_id: String,
    cpage: String,
    comment_no: String,
    subject: String,
    use_gall_nickname: String,
}

impl DcCommentPageMeta {
    fn from_doc(doc: &Html) -> Self {
        Self {
            csrf: meta_csrf_token(doc).unwrap_or_default(),
            honeypot: dc_honeypot_name(doc),
            gall_id: dc_hidden_value(doc, "id"),
            board_id: dc_hidden_value(doc, "board_id"),
            post_id: dc_hidden_value(doc, "no"),
            best_chk: dc_hidden_value(doc, "best_chk"),
            reple_id: dc_hidden_value(doc, "reple_id"),
            cpage: dc_hidden_value(doc, "cpage"),
            comment_no: dc_hidden_value(doc, "comment_no"),
            subject: dc_post_subject(doc),
            use_gall_nickname: dc_hidden_value(doc, "use_gall_nickname"),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn post_dc_dccon_comment(
    client: &reqwest::Client,
    board_id: &str,
    post_id: &str,
    dccon: &DcDcconInput,
    nickname: &str,
    password: &str,
    page: &DcCommentPageMeta,
) -> Result<Vec<Comment>, String> {
    let csrf = page.csrf.clone();
    let honeypot = page.honeypot.clone();
    let check_body = form_body(&[
        ("detail_idx".to_string(), dccon.detail_idx.clone()),
        ("package_idx".to_string(), dccon.package_idx.clone()),
        ("gall_id".to_string(), board_id.to_string()),
        ("mode".to_string(), "comment".to_string()),
    ]);
    let check_text = client
        .post("https://m.dcinside.com/dccon/dccon_chk")
        .header("X-CSRF-TOKEN", &csrf)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(check_body)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let check: serde_json::Value = serde_json::from_str(&check_text).map_err(|e| e.to_string())?;

    if check.get("result").and_then(|result| result.as_str()) != Some("ok") {
        return Err(check
            .get("cause")
            .and_then(|cause| cause.as_str())
            .unwrap_or("해당 디시콘을 사용할 수 없습니다.")
            .to_string());
    }
    let img_tag = check
        .get("img_tag")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();
    let detail_idx = check
        .get("detail_idx")
        .and_then(|value| value.as_str())
        .unwrap_or(&dccon.detail_idx)
        .to_string();

    let access_text = client
        .post("https://m.dcinside.com/ajax/access")
        .header("X-CSRF-TOKEN", &csrf)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body("token_verify=com_submit")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let access: serde_json::Value =
        serde_json::from_str(&access_text).map_err(|e| e.to_string())?;
    let con_key = access
        .get("Block_key")
        .and_then(|value| value.as_str())
        .unwrap_or_default()
        .to_string();

    // 실제 모바일 댓글 JS(insertDcconComment)와 동일하게 페이지의 hidden 값을 그대로 보낸다.
    let page_gall_id = if page.gall_id.is_empty() {
        board_id.to_string()
    } else {
        page.gall_id.clone()
    };
    let form_board_id = if page.board_id.is_empty() {
        board_id.to_string()
    } else {
        page.board_id.clone()
    };
    let page_post_id = if page.post_id.is_empty() {
        post_id.to_string()
    } else {
        page.post_id.clone()
    };
    let best_chk = page.best_chk.clone();
    let reple_id = page.reple_id.clone();
    let cpage = if page.cpage.is_empty() {
        "1".to_string()
    } else {
        page.cpage.clone()
    };
    let comment_no = page.comment_no.clone();
    let use_gall_nickname = page.use_gall_nickname.clone();
    let subject = page.subject.clone();

    let mut fields = vec![
        ("comment_memo".to_string(), img_tag),
        ("comment_nick".to_string(), nickname.to_string()),
        ("comment_pw".to_string(), password.to_string()),
        ("mode".to_string(), "com_write".to_string()),
        ("comment_no".to_string(), comment_no),
        ("detail_idx".to_string(), detail_idx),
        ("id".to_string(), page_gall_id),
        ("no".to_string(), page_post_id),
        ("best_chk".to_string(), best_chk),
        ("board_id".to_string(), form_board_id),
        ("reple_id".to_string(), reple_id),
        ("con_key".to_string(), con_key),
        ("cpage".to_string(), cpage),
    ];
    if !subject.is_empty() {
        fields.push(("subject".to_string(), subject));
    }
    if !honeypot.is_empty() {
        fields.push((honeypot, "1".to_string()));
    }
    if !use_gall_nickname.is_empty() {
        fields.push(("use_gall_nickname".to_string(), use_gall_nickname));
    }

    let resp = client
        .post("https://m.dcinside.com/ajax/comment-write")
        .header("X-CSRF-TOKEN", &csrf)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(form_body(&fields))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| e.to_string())?;
    let value: serde_json::Value = serde_json::from_str(&body).map_err(|_| {
        format!(
            "DCInside 디시콘 댓글 응답을 해석하지 못했습니다. (HTTP {})",
            status.as_u16()
        )
    })?;
    if json_result_is_failure(&value) {
        return Err(value
            .get("cause")
            .and_then(|cause| cause.as_str())
            .unwrap_or("디시콘 댓글 등록에 실패했습니다.")
            .to_string());
    }

    let html = client
        .get(format!(
            "https://m.dcinside.com/board/{}/{}",
            board_id, post_id
        ))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let doc = Html::parse_document(&html);
    Ok(parse_dc_comments(&doc))
}

async fn post_dc_comment(
    board_id: &str,
    post_id: &str,
    content: &str,
    nickname: &str,
    password: &str,
    dccon: Option<&DcDcconInput>,
    cookie: Option<&str>,
) -> Result<Vec<Comment>, String> {
    let mobile_url = format!("https://m.dcinside.com/board/{}/{}", board_id, post_id);
    // Referer가 글 페이지가 아니면 DCInside가 디시콘 조회/검증을 "잠시 후 다시 이용 바랍니다."로 거부한다.
    let client = build_client_with_ua(&mobile_url, cookie, MOBILE_UA)?;
    let html = client
        .get(&mobile_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    if let Some(dccon) = dccon {
        let meta = {
            let doc = Html::parse_document(&html);
            DcCommentPageMeta::from_doc(&doc)
        };
        return post_dc_dccon_comment(&client, board_id, post_id, dccon, nickname, password, &meta)
            .await;
    }

    let (action, fields) = {
        let doc = Html::parse_document(&html);
        dc_comment_form(&doc, &mobile_url, content, nickname, password).ok_or_else(|| {
            "DCInside 댓글 작성 폼을 찾지 못했습니다. 로그인 상태를 확인해 주세요.".to_string()
        })?
    };

    let resp = client
        .post(&action)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(&fields))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| e.to_string())?;

    let doc = Html::parse_document(&body);
    let has_comment_form = Selector::parse("#comment_write")
        .ok()
        .map(|sel| doc.select(&sel).next().is_some())
        .unwrap_or(false);
    if has_comment_form {
        return Ok(parse_dc_comments(&doc));
    }
    if let Some(message) = extract_js_alert(&body) {
        return Err(message);
    }
    if !status.is_success() {
        return Err(format!(
            "DCInside 댓글 등록 실패 (HTTP {})",
            status.as_u16()
        ));
    }

    Err("DCInside 댓글 등록 결과를 확인하지 못했습니다.".to_string())
}

async fn post_arca_comment(
    board_id: &str,
    post_id: &str,
    content: &str,
    nickname: &str,
    password: &str,
    emoticon: Option<&ArcaEmoticonInput>,
    cookie: Option<&str>,
) -> Result<Vec<Comment>, String> {
    let client = build_arca_client(cookie)?;
    let mut fields = match emoticon {
        Some(emoticon) => vec![
            ("contentType".to_string(), "emoticon".to_string()),
            ("emoticonId".to_string(), emoticon.set_id.to_string()),
            ("attachmentId".to_string(), emoticon.item_id.to_string()),
        ],
        None => vec![
            ("contentType".to_string(), "text".to_string()),
            ("content".to_string(), content.to_string()),
        ],
    };
    if !nickname.is_empty() {
        fields.push(("nickname".to_string(), nickname.to_string()));
    }
    if !password.is_empty() {
        fields.push(("password".to_string(), password.to_string()));
    }

    let resp = client
        .post(format!(
            "https://arca.live/api/app/comment/{}/{}",
            board_id, post_id
        ))
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form_body(&fields))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status();
    let body = resp.text().await.map_err(|e| e.to_string())?;

    if !status.is_success() {
        let message = serde_json::from_str::<serde_json::Value>(&body)
            .ok()
            .and_then(|value| {
                value
                    .get("message")
                    .and_then(|m| m.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_else(|| format!("HTTP {}", status.as_u16()));
        return Err(format!(
            "아카라이브 댓글 등록 실패: {}. 앱 로그인 토큰이 필요할 수 있습니다.",
            message
        ));
    }

    let comments: Vec<ArcaComment> =
        arca_api_get(&format!("/list/comment/{}/{}", board_id, post_id), cookie)
            .await
            .unwrap_or_default();
    Ok(arca_comments(comments))
}

#[allow(clippy::too_many_arguments)]
pub async fn post_comment(
    source: SourceSite,
    board_id: &str,
    post_id: &str,
    content: &str,
    nickname: &str,
    password: &str,
    dccon: Option<&DcDcconInput>,
    emoticon: Option<&ArcaEmoticonInput>,
    cookie: Option<&str>,
) -> Result<Vec<Comment>, String> {
    if content.trim().is_empty() && dccon.is_none() && emoticon.is_none() {
        return Err("댓글 내용을 입력해 주세요.".to_string());
    }

    match source {
        SourceSite::Dcinside => {
            post_dc_comment(
                board_id, post_id, content, nickname, password, dccon, cookie,
            )
            .await
        }
        SourceSite::Arcalive => {
            post_arca_comment(
                board_id, post_id, content, nickname, password, emoticon, cookie,
            )
            .await
        }
        SourceSite::Bluesky | SourceSite::Mastodon | SourceSite::X => {
            Err("SNS 글에는 앱에서 댓글을 작성할 수 없습니다.".to_string())
        }
    }
}

/// 댓글 등록 직후 모바일 글 페이지를 다시 받아 최신 댓글 목록을 파싱한다.
pub async fn dc_comments_after_post(
    board_id: &str,
    post_id: &str,
    cookie: Option<&str>,
) -> Result<Vec<Comment>, String> {
    let mobile_url = format!("https://m.dcinside.com/board/{}/{}", board_id, post_id);
    let client = build_client_with_ua(&mobile_url, cookie, MOBILE_UA)?;
    let html = client
        .get(&mobile_url)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;
    let doc = Html::parse_document(&html);
    Ok(parse_dc_comments(&doc))
}

/// 로컬 미디어 프록시가 원본 사이트에서 영상/포스터를 가져올 때 사용한다.
/// Range 헤더를 그대로 전달하고, 압축 해제로 Content-Length가 틀어지지 않도록 압축을 끈다.
pub async fn proxy_media(
    source: &SourceSite,
    media_url: &str,
    range: Option<&str>,
    cookie: Option<&str>,
) -> Result<reqwest::Response, String> {
    let (referer, user_agent) = match source {
        SourceSite::Dcinside => ("https://m.dcinside.com/", MOBILE_UA),
        SourceSite::Arcalive => ("https://arca.live/", UA),
        SourceSite::Bluesky | SourceSite::Mastodon | SourceSite::X => {
            return Err("SNS 미디어는 로컬 미디어 프록시를 사용하지 않습니다.".to_string());
        }
    };
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(user_agent));
    headers.insert(
        REFERER,
        HeaderValue::from_str(referer)
            .unwrap_or_else(|_| HeaderValue::from_static("https://m.dcinside.com/")),
    );
    if let Some(cookie) = cookie {
        if let Ok(value) = HeaderValue::from_str(cookie) {
            headers.insert(COOKIE, value);
        }
    }
    let client = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(45))
        .no_gzip()
        .no_brotli()
        .no_deflate()
        .build()
        .map_err(|e| e.to_string())?;

    let mut request = client.get(media_url).header("Accept", "*/*");
    if let Some(range) = range {
        request = request.header("Range", range);
    }
    let response = request.send().await.map_err(|e| e.to_string())?;
    Ok(response)
}

pub async fn proxy_image(
    source: SourceSite,
    image_url: &str,
    cookie: Option<&str>,
) -> Result<String, String> {
    let referer = match source {
        SourceSite::Dcinside => "https://gall.dcinside.com/",
        SourceSite::Arcalive => "https://arca.live/",
        SourceSite::Bluesky | SourceSite::Mastodon | SourceSite::X => {
            return Err("SNS 이미지는 로컬 이미지 프록시를 사용하지 않습니다.".to_string());
        }
    };
    let client = build_client(referer, cookie)?;
    let resp = client
        .get(image_url)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let mime = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("image/jpeg")
        .split(';')
        .next()
        .unwrap_or("image/jpeg")
        .to_string();
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Ok(format!("data:{};base64,{}", mime, encoded))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dc_and_arca_timestamps_to_same_instant() {
        // DCInside 18:51:08 KST == ArcaLive 09:51:08 UTC
        let dc = post_timestamp_ms("2026-12-25 18:51:08").unwrap();
        let arca = post_timestamp_ms("2026-12-25T09:51:08.000Z").unwrap();
        assert_eq!(dc, arca);
        assert_eq!(format_post_time("2026-12-25T09:51:08.000Z"), "2026-12-25 18:51:08");
        assert_eq!(format_post_time("2026.01.02 03:04:05"), "2026-01-02 03:04:05");
        assert_eq!(format_post_time(""), "");
        assert_eq!(format_post_time("방금 전"), "방금 전");
    }

    #[test]
    fn arca_timezone_offset_is_respected() {
        let utc = post_timestamp_ms("2026-12-25T09:51:08Z").unwrap();
        let kst = post_timestamp_ms("2026-12-25T18:51:08+09:00").unwrap();
        assert_eq!(utc, kst);
    }

    #[test]
    fn parses_desktop_dc_detail() {
        let html = r#"<html><body>
            <span class="title_subject">데스크톱 제목</span>
            <span class="gall_writer"><span class="nickname">작성자</span></span>
            <span class="gall_date">2026.01.02 03:04:05</span>
            <div class="writing_view_box"><div class="write_div"><p>데스크톱 본문</p></div></div>
        </body></html>"#;
        let doc = Html::parse_document(html);
        let parsed = parse_dc_detail(&doc);

        assert_eq!(parsed.title.as_deref(), Some("데스크톱 제목"));
        assert_eq!(parsed.author.as_deref(), Some("작성자"));
        assert_eq!(parsed.created_at.as_deref(), Some("2026.01.02 03:04:05"));
        assert!(parsed.content_html.unwrap().contains("데스크톱 본문"));
    }

    #[test]
    fn parses_mobile_dc_detail() {
        let html = r#"<html><body>
            <div class="gallview-tit-box">
                <span class="tit">모바일 제목</span>
                <div class="btm">
                    <ul class="ginfo2">
                        <li><div class="ginfo-area"><button class="nick">닉네임</button><span>(112.149)</span></div></li>
                        <li>2015.05.25 22:43</li>
                    </ul>
                </div>
            </div>
            <div class="thum-txtin"><p>모바일 본문</p></div>
        </body></html>"#;
        let doc = Html::parse_document(html);
        let parsed = parse_dc_detail(&doc);

        assert_eq!(parsed.title.as_deref(), Some("모바일 제목"));
        assert_eq!(parsed.author.as_deref(), Some("닉네임"));
        assert_eq!(parsed.created_at.as_deref(), Some("2015.05.25 22:43"));
        assert!(parsed.content_html.unwrap().contains("모바일 본문"));
    }

    #[test]
    fn marks_dc_replies_by_class() {
        let html = r#"<html><body>
            <ul class="all-comment-lst">
                <li class="comment " no="1"><div class="ginfo-area"><button class="nick">a</button></div><p class="txt">부모</p><span class="date">1</span></li>
                <li class="comment-add " no="2"><div class="ginfo-area"><button class="nick">b</button></div><p class="txt">대댓글</p><span class="date">2</span></li>
            </ul>
        </body></html>"#;
        let doc = Html::parse_document(html);
        let comments = parse_dc_comments(&doc);

        assert_eq!(comments.len(), 2);
        assert_eq!(comments[0].depth, 0);
        assert_eq!(comments[1].depth, 1);
    }

    #[test]
    fn builds_dc_comment_form() {
        let html = r#"<html><head><meta name="csrf-token" content="csrf123"></head><body>
            <form id="comment_write" method="POST" action="/board/eft/123">
                <input name="_token" type="hidden">
                <input type="text" name="comment_nick" value="">
                <input type="password" name="comment_pw">
                <textarea name="comment_memo"></textarea>
                <input type="text" name="65a060" class="hide-robot">
            </form>
        </body></html>"#;
        let doc = Html::parse_document(html);
        let (action, fields) = dc_comment_form(
            &doc,
            "https://m.dcinside.com/board/eft/123",
            "안녕",
            "닉",
            "pw",
        )
        .unwrap();

        assert_eq!(action, "https://m.dcinside.com/board/eft/123");
        let map: std::collections::HashMap<_, _> = fields.into_iter().collect();
        assert_eq!(map.get("_token").map(String::as_str), Some("csrf123"));
        assert_eq!(map.get("comment_memo").map(String::as_str), Some("안녕"));
        assert_eq!(map.get("comment_nick").map(String::as_str), Some("닉"));
        assert_eq!(map.get("comment_pw").map(String::as_str), Some("pw"));
        assert_eq!(map.get("65a060").map(String::as_str), Some(""));
    }

    #[test]
    fn reads_dc_dccon_comment_page_meta() {
        let html = r#"<html><head><meta name="csrf-token" content="csrf123"></head><body>
            <div class="gallview-tit-box"><span class="tit">  테스트 제목 </span></div>
            <input id="id" name="id" type="hidden" value="eft">
            <input id="board_id" name="board_id" type="hidden" value="1">
            <input id="no" name="no" type="hidden" value="2957633">
            <input id="best_chk" name="best_chk" type="hidden" value="">
            <input id="reple_id" name="reple_id" type="hidden" value="">
            <input id="cpage" name="cpage" type="hidden" value="1">
            <input id="comment_no" name="comment_no" type="hidden" value="">
            <input id="use_gall_nickname" name="use_gall_nickname" type="hidden" value="1">
            <input type="text" name="65a060" class="hide-robot">
        </body></html>"#;
        let doc = Html::parse_document(html);
        let meta = DcCommentPageMeta::from_doc(&doc);

        assert_eq!(meta.csrf, "csrf123");
        assert_eq!(meta.honeypot, "65a060");
        assert_eq!(meta.gall_id, "eft");
        assert_eq!(meta.board_id, "1");
        assert_eq!(meta.post_id, "2957633");
        assert_eq!(meta.cpage, "1");
        assert_eq!(meta.use_gall_nickname, "1");
        assert_eq!(meta.subject, "테스트 제목");
    }

    #[test]
    fn converts_dc_movie_player_to_video_tag() {
        let html = r#"<div class="thum-txtin"><p>영상 글</p>
            <iframe src="https://m.dcinside.com/movie/player?no=123&amp;mobile=M&amp;gid=eft"></iframe>
        </div>"#;
        let spans = iframe_spans(html);
        assert_eq!(spans.len(), 1);
        assert!(spans[0].src.contains("/movie/player"));

        let player = r#"<html><body>
            <video poster="https://nstatic.dcinside.com/poster.jpg" controls>
                <source src="https://dcm6.dcinside.co.kr/viewmovie.php?no=123&amp;type=mp4" type="video/mp4">
            </video>
        </body></html>"#;
        let tag = dc_movie_video_tag(
            player,
            "https://m.dcinside.com/movie/player?no=123&mobile=M",
        )
        .unwrap();
        assert!(tag.contains("<video "));
        assert!(tag.contains("https://dcm6.dcinside.co.kr/viewmovie.php?no=123&amp;type=mp4"));
        assert!(tag.contains("poster=\"https://nstatic.dcinside.com/poster.jpg\""));
    }

    #[test]
    fn parses_dc_board_heads() {
        let html = r#"<html><body>
            <div class="center_box"><div class="inner"><ul>
                <li><a href="javascript:;" onclick="listSearchHead('all')" class="on">전체</a></li>
                <li><a href="javascript:;" onclick="listSearchHead(20)">질문</a></li>
                <li><a href="javascript:;" onclick="listSearchHead(30)">정보&amp;팁</a></li>
            </ul></div></div>
        </body></html>"#;
        let heads = parse_dc_board_heads(html);
        assert_eq!(heads.len(), 2);
        assert_eq!(heads[0].id, "20");
        assert_eq!(heads[0].name, "질문");
        assert_eq!(heads[1].id, "30");
        assert_eq!(heads[1].name, "정보&팁");
    }

    #[test]
    fn parses_dc_dccon_tabs_and_items() {
        let html = r#"<html><body>
            <div id="dccon_package_list">
                <ul class="dccon-top-slide">
                    <li><a href="javascript:;" onclick="getDccon_tab(this, '0')"><img src="https://dcimg5.dcinside.com/recent.png" alt=""></a></li>
                    <li><a href="javascript:;" onclick="getDccon_tab(this, '173617')"><img src="//dcimg5.dcinside.com/pack.png" alt="일상 콘"></a></li>
                </ul>
            </div>
            <div id="d_box_0">
                <div class="sm-img" data-dccon-package="10" data-dccon-detail="20">
                    <img data-original="//dcimg5.dcinside.com/a.png" alt="콘A">
                </div>
            </div>
        </body></html>"#;
        let doc = Html::parse_document(html);
        let tabs = parse_dc_dccon_tabs(&doc);
        assert_eq!(tabs.len(), 2);
        assert_eq!(tabs[0].id, "0");
        assert_eq!(tabs[0].title, "최근 사용");
        assert!(tabs[0].is_recent);
        assert_eq!(tabs[1].id, "173617");
        assert_eq!(tabs[1].title, "일상 콘");
        assert_eq!(tabs[1].thumbnail, "https://dcimg5.dcinside.com/pack.png");

        let items = parse_dc_dccon_items(&doc, Some("#d_box_0 "));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].package_idx, "10");
        assert_eq!(items[0].detail_idx, "20");
        assert_eq!(items[0].image_url, "https://dcimg5.dcinside.com/a.png");
    }
}
