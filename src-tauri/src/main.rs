#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adapters;
mod dc_app;
mod media_proxy;
mod sessions;
mod sns;
mod updates;
mod x;

use adapters::{fetch_board_posts, fetch_detail, post_timestamp_ms, proxy_image};
use media_proxy::MediaProxy;
use serde::{Deserialize, Serialize};
use sessions::SessionManager;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::PageLoadEvent;
use tauri::{Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, WindowEvent};
use tokio::sync::{oneshot, Mutex};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceSite {
    Dcinside,
    Arcalive,
    Bluesky,
    Mastodon,
    X,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSubscription {
    pub id: String,
    pub source: SourceSite,
    pub board_id: String,
    pub board_name: String,
    pub is_minor_gallery: Option<bool>,
    pub concept_only: Option<bool>,
    pub folder: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostSummary {
    pub id: String,
    pub source: SourceSite,
    pub board_id: String,
    pub board_name: String,
    pub title: String,
    pub author: String,
    pub created_at: String,
    pub comment_count: u32,
    pub recommend_count: i32,
    pub original_url: String,
    pub is_notice: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub id: String,
    pub author: String,
    pub content_html: String,
    pub created_at: String,
    pub depth: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DcDccon {
    pub package_idx: String,
    pub detail_idx: String,
    pub image_url: String,
    pub alt: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DcDcconInput {
    pub package_idx: String,
    pub detail_idx: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DcDcconTab {
    pub id: String,
    pub title: String,
    pub thumbnail: String,
    pub is_recent: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DcDcconCatalog {
    pub tabs: Vec<DcDcconTab>,
    pub active_tab_id: String,
    pub items: Vec<DcDccon>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcaEmoticonSet {
    pub id: i64,
    pub title: String,
    pub thumbnail: String,
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcaCategory {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub hidden_preview: bool,
    #[serde(default)]
    pub spoiler_alert: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DcBoardHead {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcaEmoticon {
    pub id: i64,
    pub image_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArcaEmoticonInput {
    pub set_id: i64,
    pub item_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PostDetail {
    pub id: String,
    pub source: SourceSite,
    pub board_id: String,
    pub board_name: String,
    pub title: String,
    pub author: String,
    pub created_at: String,
    pub comment_count: u32,
    pub recommend_count: i32,
    pub original_url: String,
    pub content_html: String,
    pub comments: Vec<Comment>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FetchPostsInput {
    pub boards: Vec<BoardSubscription>,
    pub page: u32,
    pub source_filter: String,
    pub search_query: String,
    #[serde(default)]
    pub concept_only: bool,
    #[serde(default)]
    pub category_id: Option<String>,
}

pub struct AppState {
    pub data_dir: PathBuf,
    pub sessions: Arc<Mutex<SessionManager>>,
    pub media_proxy: MediaProxy,
}

fn subscriptions_path(data_dir: &PathBuf) -> PathBuf {
    data_dir.join("subscriptions.json")
}

#[tauri::command]
fn get_subscriptions(state: State<'_, AppState>) -> Result<Vec<BoardSubscription>, String> {
    let path = subscriptions_path(&state.data_dir);
    if !path.exists() {
        return Ok(vec![]);
    }
    let raw = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

#[tauri::command]
fn save_subscriptions(
    state: State<'_, AppState>,
    boards: Vec<BoardSubscription>,
) -> Result<(), String> {
    std::fs::create_dir_all(&state.data_dir).map_err(|e| e.to_string())?;
    let json = serde_json::to_string_pretty(&boards).map_err(|e| e.to_string())?;
    std::fs::write(subscriptions_path(&state.data_dir), json).map_err(|e| e.to_string())
}

#[tauri::command]
async fn get_session_status(state: State<'_, AppState>) -> Result<sessions::SessionStatus, String> {
    let mgr = state.sessions.lock().await;
    Ok(mgr.status())
}

fn cookie_domain_matches(source: &SourceSite, domain: Option<&str>) -> bool {
    let Some(domain) = domain else {
        return !matches!(source, SourceSite::X);
    };
    let domain = domain.trim_start_matches('.');
    match source {
        SourceSite::Dcinside => domain.ends_with("dcinside.com"),
        SourceSite::Arcalive => domain == "arca.live" || domain.ends_with(".arca.live"),
        SourceSite::X => {
            domain == "x.com"
                || domain.ends_with(".x.com")
                || domain == "twitter.com"
                || domain.ends_with(".twitter.com")
        }
        SourceSite::Bluesky | SourceSite::Mastodon => false,
    }
}

fn has_required_x_cookies(pairs: &[(String, String)]) -> bool {
    let has_auth = pairs
        .iter()
        .any(|(name, value)| name == "auth_token" && !value.trim().is_empty());
    let has_ct0 = pairs
        .iter()
        .any(|(name, value)| name == "ct0" && !value.trim().is_empty());
    has_auth && has_ct0
}

fn cookie_pairs(
    source: &SourceSite,
    cookies: Vec<tauri::webview::Cookie<'static>>,
) -> Vec<(String, String)> {
    cookies
        .into_iter()
        .filter(|cookie| cookie_domain_matches(source, cookie.domain()))
        .filter(|cookie| {
            !matches!(source, SourceSite::X)
                || matches!(cookie.name(), "auth_token" | "ct0")
        })
        .map(|cookie| (cookie.name().to_string(), cookie.value().to_string()))
        .collect()
}

fn save_session_cookies(app: tauri::AppHandle, source: SourceSite, pairs: Vec<(String, String)>) {
    if pairs.is_empty() {
        return;
    }
    if matches!(source, SourceSite::X) && !has_required_x_cookies(&pairs) {
        return;
    }
    tauri::async_runtime::spawn(async move {
        let sessions = app.state::<AppState>().sessions.clone();
        let mut mgr = sessions.lock().await;
        match mgr.save_cookie_pairs(source.clone(), pairs) {
            Ok(()) => {
                let status = mgr.status();
                drop(mgr);
                let _ = app.emit("session-updated", status);
            }
            Err(error) => {
                drop(mgr);
                let _ = app.emit("session-error", error);
            }
        }
    });
}

/// 로그인 페이지를 벗어나 실제 사이트 페이지로 돌아왔는지 확인한다.
fn is_logged_in_landing(source: &SourceSite, url: &tauri::Url) -> bool {
    let host = url.host_str().unwrap_or_default();
    let path = url.path();
    match source {
        SourceSite::Dcinside => {
            matches!(
                host,
                "m.dcinside.com" | "www.dcinside.com" | "gall.dcinside.com"
            ) && !path.contains("/login")
        }
        SourceSite::Arcalive => host == "arca.live" && !path.starts_with("/u/login"),
        SourceSite::X => {
            matches!(host, "x.com" | "www.x.com" | "twitter.com" | "www.twitter.com")
                && !path.starts_with("/i/flow")
                && !path.starts_with("/login")
                && !path.starts_with("/account")
        }
        SourceSite::Bluesky | SourceSite::Mastodon => false,
    }
}

#[tauri::command]
async fn open_login_window(app: tauri::AppHandle, source: SourceSite) -> Result<(), String> {
    let (label, title, url) = match source {
        SourceSite::Dcinside => (
            "login_dcinside",
            "DCInside 로그인",
            "https://msign.dcinside.com/login?r_url=https%3A%2F%2Fm.dcinside.com%2F",
        ),
        SourceSite::Arcalive => (
            "login_arcalive",
            "아카라이브 로그인",
            "https://arca.live/u/login?goto=/",
        ),
        SourceSite::X => {
            let opted_in = {
                let mgr = app.state::<AppState>().sessions.clone();
                let mgr = mgr.lock().await;
                mgr.x_opt_in()
            };
            if !opted_in {
                return Err(
                    "X 사용에 먼저 동의해 주세요. X(트위터) 설정에서 위험 안내를 확인하고 동의해야 합니다."
                        .to_string(),
                );
            }
            ("login_x", "X(트위터) 로그인", "https://x.com/i/flow/login")
        }
        SourceSite::Bluesky | SourceSite::Mastodon => {
            return Err("Bluesky/Mastodon 공개 피드는 로그인이 필요하지 않습니다.".to_string());
        }
    };

    if let Some(existing) = app.get_webview_window(label) {
        let _ = existing.set_focus();
        return Ok(());
    }

    let parsed = tauri::Url::parse(url).map_err(|e| e.to_string())?;
    let app_for_load = app.clone();
    let source_for_load = source.clone();
    let mut builder = WebviewWindowBuilder::new(&app, label, WebviewUrl::External(parsed))
        .title(title)
        .inner_size(520.0, 720.0);
    if matches!(source, SourceSite::Dcinside) {
        // PC UA로는 m.dcinside.com 리다이렉트 페이지가 403을 반환하므로 모바일 UA를 사용한다.
        builder = builder.user_agent(adapters::MOBILE_UA);
    }
    builder
        .on_page_load(move |window, payload| {
            // 로그인 완료 후 사이트 페이지가 열리면 쿠키를 자동으로 저장한다.
            if payload.event() != PageLoadEvent::Finished
                || !is_logged_in_landing(&source_for_load, payload.url())
            {
                return;
            }
            if let Ok(cookies) = window.cookies() {
                save_session_cookies(
                    app_for_load.clone(),
                    source_for_load.clone(),
                    cookie_pairs(&source_for_load, cookies),
                );
            }
        })
        .build()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
async fn capture_and_save_cookies(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source: SourceSite,
) -> Result<sessions::SessionStatus, String> {
    let label = match source {
        SourceSite::Dcinside => "login_dcinside",
        SourceSite::Arcalive => "login_arcalive",
        SourceSite::X => "login_x",
        SourceSite::Bluesky | SourceSite::Mastodon => {
            return Err("SNS 소스는 로그인 쿠키를 사용하지 않습니다.".to_string());
        }
    };

    let win = app.get_webview_window(label).ok_or_else(|| {
        "로그인 창이 열려있지 않습니다. 먼저 로그인 창을 열고 로그인을 완료해 주세요.".to_string()
    })?;

    // macOS(WKWebView)에서는 쿠키 조회가 메인 스레드에서 실행되어야 응답을 받을 수 있다.
    let win_for_main = win.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    win.run_on_main_thread(move || {
        let _ = tx.send(win_for_main.cookies());
    })
    .map_err(|e| e.to_string())?;

    let cookies = rx
        .recv_timeout(std::time::Duration::from_secs(5))
        .map_err(|_| "쿠키 응답을 받지 못했습니다.".to_string())?
        .map_err(|e| e.to_string())?;
    let pairs = cookie_pairs(&source, cookies);

    if matches!(source, SourceSite::X) && !has_required_x_cookies(&pairs) {
        return Err(
            "X 로그인 쿠키(auth_token, ct0)를 찾지 못했습니다. X 로그인 창에서 로그인을 완료한 뒤 다시 시도하세요."
                .to_string(),
        );
    }
    if pairs.is_empty() {
        return Err("추출된 쿠키가 없습니다. 로그인 완료 후 다시 시도하세요.".to_string());
    }

    let mut mgr = state.sessions.lock().await;
    mgr.save_cookie_pairs(source, pairs)?;
    Ok(mgr.status())
}

#[tauri::command]
async fn set_x_opt_in(
    state: State<'_, AppState>,
    enabled: bool,
) -> Result<sessions::SessionStatus, String> {
    let mut mgr = state.sessions.lock().await;
    mgr.set_x_opt_in(enabled)?;
    Ok(mgr.status())
}

#[tauri::command]
async fn clear_session(
    state: State<'_, AppState>,
    source: SourceSite,
) -> Result<sessions::SessionStatus, String> {
    let mut mgr = state.sessions.lock().await;
    mgr.clear(source)?;
    Ok(mgr.status())
}

const APP_DATA_FILES: &[&str] = &[
    "subscriptions.json",
    "sessions.json",
    "subscriptions.json.tmp",
    "sessions.json.tmp",
    "subscriptions.json.bak",
    "sessions.json.bak",
];

fn candidate_data_dirs(app: &tauri::AppHandle, current: &PathBuf) -> Vec<PathBuf> {
    let mut dirs = vec![current.clone()];
    if let Ok(dir) = app.path().app_data_dir() {
        dirs.push(dir);
    }
    dirs.push(standard_user_data_dir(app));
    dirs.push(std::env::temp_dir().join("local.commhub.desktop"));
    if let Some(root) = portable_root_dir() {
        dirs.push(root.join("app-data"));
    }
    dirs.sort();
    dirs.dedup();
    dirs
}

/// 구독·세션 파일, X 동의/키체인, 웹뷰 쿠키·로컬 저장소를 모두 삭제한다.
#[tauri::command]
async fn reset_app_data(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<sessions::SessionStatus, String> {
    let windows = app.webview_windows();
    for (_, window) in &windows {
        let _ = window.clear_all_browsing_data();
    }
    for (label, window) in windows {
        if label != "main" {
            let _ = window.close();
        }
    }

    let mut errors = Vec::new();
    let status = {
        let mut mgr = state.sessions.lock().await;
        if let Err(error) = mgr.reset_all() {
            errors.push(error);
        }
        mgr.status()
    };
    crate::dc_app::reset_auth_cache().await;

    for dir in candidate_data_dirs(&app, &state.data_dir) {
        for name in APP_DATA_FILES {
            let path = dir.join(name);
            if !path.exists() {
                continue;
            }
            if let Err(error) = std::fs::remove_file(&path) {
                errors.push(format!("{} 삭제 실패: {error}", path.display()));
            }
        }
    }

    if errors.is_empty() {
        Ok(status)
    } else {
        Err(errors.join(" / "))
    }
}

#[tauri::command]
async fn check_for_update() -> Result<updates::UpdateInfo, String> {
    crate::updates::check_for_update().await
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("http/https 링크만 열 수 있습니다.".to_string());
    }

    #[cfg(target_os = "macos")]
    let mut command = {
        let mut c = std::process::Command::new("open");
        c.arg(parsed.as_str());
        c
    };
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut c = std::process::Command::new("cmd");
        c.args(["/C", "start", "", parsed.as_str()]);
        c
    };
    #[cfg(target_os = "linux")]
    let mut command = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(parsed.as_str());
        c
    };

    command.spawn().map_err(|e| e.to_string())?;
    Ok(())
}

/// DCInside는 댓글 등록 시 Cloudflare Turnstile 토큰을 요구하므로
/// 실제 모바일 글 페이지를 웹뷰로 열어 페이지의 보안 스크립트와 로그인 세션을 그대로 사용한다.
async fn post_dc_comment_webview(
    app: &tauri::AppHandle,
    board_id: &str,
    post_id: &str,
    content: &str,
    nickname: &str,
    password: &str,
    dccon: Option<&DcDcconInput>,
    logged_in: bool,
    session_cookies: &[(String, String)],
) -> Result<(), String> {
    let url = format!("https://m.dcinside.com/board/{}/{}", board_id, post_id);
    let label = format!(
        "dc_comment_submit_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    );

    let config = serde_json::json!({
        "boardId": board_id,
        "postId": post_id,
        "content": content,
        "nickname": nickname,
        "password": password,
        "loggedIn": logged_in,
        "dccon": dccon.map(|d| serde_json::json!({
            "packageIdx": d.package_idx,
            "detailIdx": d.detail_idx,
        })),
    });
    let script = build_dc_comment_script(&config.to_string());

    let (tx, rx) = oneshot::channel::<Result<(), String>>();
    let tx_slot = Arc::new(std::sync::Mutex::new(Some(tx)));
    let injected = Arc::new(AtomicBool::new(false));

    let nav_slot = tx_slot.clone();
    let target_path_for_load = format!("/board/{}/{}", board_id, post_id);
    let nav_app = app.clone();
    let nav_label = label.clone();
    let build_app = app.clone();
    let parsed = tauri::Url::parse(&url).map_err(|e| e.to_string())?;
    // 빈 페이지에서 시작해 저장된 쿠키를 먼저 심는다. m.dcinside.com 홈을 먼저 열면
    // 게스트 PHPSESSID가 내려와 저장된 로그인 세션을 덮어쓸 수 있다.
    let boot_url = tauri::Url::parse("about:blank").map_err(|e| e.to_string())?;
    let tx_for_load = tx_slot.clone();
    let app_for_load = app.clone();
    let label_for_load = label.clone();

    let comment_window = WebviewWindowBuilder::new(&build_app, &label, WebviewUrl::External(boot_url))
        .title("DCInside 댓글 등록 확인")
        .inner_size(540.0, 760.0)
        .center()
        .user_agent(adapters::MOBILE_UA)
        .visible(false)
        .on_navigation(move |target| {
            if target.host_str() != Some("m.dcinside.com") {
                return true;
            }
            if target.path() == "/__commhub_ws_result" {
                let parsed = target
                    .query_pairs()
                    .find(|(key, _)| key == "d")
                    .and_then(|(_, value)| serde_json::from_str::<serde_json::Value>(&value).ok());
                let outcome = match parsed {
                    Some(value) if value.get("ok").and_then(|v| v.as_bool()) == Some(true) => Ok(()),
                    Some(value) => Err(value
                        .get("error")
                        .and_then(|v| v.as_str())
                        .filter(|text| !text.is_empty())
                        .unwrap_or("DCInside 댓글 등록에 실패했습니다.")
                        .to_string()),
                    None => Err("DCInside 댓글 등록 결과를 해석하지 못했습니다.".to_string()),
                };
                if let Ok(mut guard) = nav_slot.lock() {
                    if let Some(sender) = guard.take() {
                        let _ = sender.send(outcome);
                    }
                }
                let close_app = nav_app.clone();
                let close_label = nav_label.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    if let Some(window) = close_app.get_webview_window(&close_label) {
                        let _ = window.close();
                    }
                });
                return false;
            }
            if target.path() == "/__commhub_ws_signal" {
                let event = target
                    .query_pairs()
                    .find(|(key, _)| key == "event")
                    .map(|(_, value)| value.to_string())
                    .unwrap_or_default();
                if event == "show" {
                    if let Some(window) = nav_app.get_webview_window(&nav_label) {
                        let _ = window.show();
                        let _ = window.set_focus();
                    }
                }
                return false;
            }
            true
        })
        .on_page_load(move |window, payload| {
            if payload.event() != PageLoadEvent::Finished {
                return;
            }
            if !payload.url().scheme().starts_with("http") {
                return;
            }
            if payload.url().host_str() != Some("m.dcinside.com") {
                return;
            }
            if payload.url().path() != target_path_for_load {
                return;
            }
            if injected.swap(true, Ordering::SeqCst) {
                return;
            }
            if let Err(error) = window.eval(script.clone()) {
                if let Ok(mut guard) = tx_for_load.lock() {
                    if let Some(sender) = guard.take() {
                        let _ = sender.send(Err(format!(
                            "DCInside 댓글 등록 스크립트를 실행하지 못했습니다: {error}"
                        )));
                    }
                }
                let _ = window.close();
                return;
            }
            // 페이지가 예상과 달리 멈춘 경우에도 무기한 대기하지 않도록 보조 타임아웃을 둔다.
            let app_timeout = app_for_load.clone();
            let label_timeout = label_for_load.clone();
            let tx_timeout = tx_for_load.clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(75)).await;
                if let Ok(mut guard) = tx_timeout.lock() {
                    if let Some(sender) = guard.take() {
                        let _ = sender.send(Err(
                            "DCInside 댓글 등록 시간이 초과되었습니다. 보안 확인 창을 완료했는지 확인해 주세요."
                                .to_string(),
                        ));
                        if let Some(window) = app_timeout.get_webview_window(&label_timeout) {
                            let _ = window.close();
                        }
                    }
                }
            });
        })
        .build()
        .map_err(|e| e.to_string())?;

    // 로그인 창과 쿠키 저장소가 공유되더라도, 앱 재시작 후 세션 쿠키가 유실될 수 있으므로
    // 저장된 DCInside 쿠키를 댓글 웹뷰에 다시 주입한 뒤 실제 글 페이지로 이동한다.
    // - 이전 방문에서 m.dcinside.com에 생긴 게스트 host-only 쿠키가 저장 세션을 덮지 않도록
    //   같은 이름의 충돌 쿠키를 지우고, m.dcinside.com host-only 쿠키로 주입한다.
    // - /dccon/dccon_chk 등 AJAX 요청은 모두 m.dcinside.com으로 가므로 host-only로 충분하다.
    for (name, value) in session_cookies {
        for domain in [".dcinside.com", "m.dcinside.com"] {
            let stale = tauri::webview::Cookie::build((name.clone(), ""))
                .domain(domain)
                .path("/")
                .build();
            let _ = comment_window.delete_cookie(stale);
        }
        let cookie = tauri::webview::Cookie::build((name.clone(), value.clone()))
            .domain("m.dcinside.com")
            .path("/")
            .build();
        let _ = comment_window.set_cookie(cookie);
    }
    // set_cookie/delete_cookie는 메인 스레드 작업으로 전달되므로, 쿠키 반영이 끝난 뒤 이동한다.
    tokio::time::sleep(Duration::from_millis(200)).await;
    comment_window
        .navigate(parsed)
        .map_err(|e| format!("DCInside 댓글 페이지로 이동하지 못했습니다: {e}"))?;

    // 숨김 웹뷰에서 로딩이 지연될 수 있으므로 일정 시간이 지나면 확인 창을 표시한다.
    let fallback_slot = tx_slot.clone();
    let fallback_app = app.clone();
    let fallback_label = label.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(Duration::from_secs(7)).await;
        let pending = fallback_slot
            .lock()
            .map(|guard| guard.is_some())
            .unwrap_or(false);
        if pending {
            if let Some(window) = fallback_app.get_webview_window(&fallback_label) {
                let _ = window.show();
            }
        }
    });

    let close_slot = tx_slot.clone();
    comment_window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            if let Ok(mut guard) = close_slot.lock() {
                if let Some(sender) = guard.take() {
                    let _ = sender.send(Err("DCInside 댓글 등록 창이 닫혔습니다.".to_string()));
                }
            }
        }
    });

    match tokio::time::timeout(Duration::from_secs(80), rx).await {
        Ok(Ok(result)) => result,
        Ok(Err(_)) => Err("DCInside 댓글 등록 결과를 받지 못했습니다.".to_string()),
        Err(_) => {
            if let Some(window) = app.get_webview_window(&label) {
                let _ = window.close();
            }
            Err("DCInside 댓글 등록 시간이 초과되었습니다.".to_string())
        }
    }
}

fn build_dc_comment_script(config_json: &str) -> String {
    let template = r###"(async function () {
  const cfg = __COMMHUB_CONFIG__;
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  const finish = (ok, error) => {
    const data = encodeURIComponent(JSON.stringify({ ok: !!ok, error: error || "" }));
    window.location.href = "https://m.dcinside.com/__commhub_ws_result?d=" + data + "&t=" + Date.now() + "_" + Math.random();
  };
  let showed = false;
  const askShow = () => {
    if (showed) return;
    showed = true;
    window.location.href = "https://m.dcinside.com/__commhub_ws_signal?event=show&t=" + Date.now();
  };
  try {
    if (typeof window.$ !== "function") {
      await sleep(800);
    }
    if (typeof window.$ !== "function") {
      finish(false, "DCInside 페이지 스크립트를 불러오지 못했습니다. 잠시 후 다시 시도해 주세요.");
      return;
    }
    const $ = window.$;
    if (!$("#comment_write").length && !$("#comment_memo").length) {
      if (/login|sign/i.test(location.href) || location.host.indexOf("sign.") === 0) {
        finish(false, "DCInside 로그인이 필요합니다. 로그인 창에서 다시 로그인해 주세요.");
      } else {
        const where = location.host + location.pathname;
        const title = (document.title || "").slice(0, 60);
        finish(false, "DCInside 댓글 작성 폼을 찾지 못했습니다. (" + where + (title ? " / " + title : "") + ") 모바일 글 페이지나 로그인 상태를 확인해 주세요.");
      }
      return;
    }

    const trimVal = (selector) => ($(selector).val() || "").toString().trim();
    const userId = trimVal("#user_id");
    const hasGuestForm = $("#comment_nick").length > 0 && !userId;
    const loggedIn = !hasGuestForm || !!userId;
    const nicknameValue = (cfg.nickname || "").trim() || trimVal("#comment_nick");
    const passwordValue = cfg.password || ($("#comment_pw").val() || "").toString();
    if (!loggedIn && (!nicknameValue || passwordValue.length < 2)) {
      finish(false, "DCInside 로그인 세션이 댓글 작성 페이지에 적용되지 않았습니다. 설정에서 DCInside 로그인을 다시 확인해 주세요. [pageUser=0, guestForm=1, savedSession=" + (cfg.loggedIn ? 1 : 0) + "]");
      return;
    }

    try {
      if (typeof window.dcTsLoad === "function") window.dcTsLoad();
      if (typeof window.dcTsUse === "function") window.dcTsUse($("#comment_write"));
    } catch (e) {}

    const hasTs = $("#dc-turnstile").length > 0;
    let token = "";
    if (hasTs) {
      const started = Date.now();
      while (Date.now() - started < 45000) {
        try {
          if (typeof window.turnstile !== "undefined" && typeof window.dcTs !== "undefined" && window.dcTs.id !== null) {
            token = window.turnstile.getResponse(window.dcTs.id) || "";
            if (token) break;
            if (window.dcTs.state === "interactive") askShow();
          }
        } catch (e) {}
        if (!showed && Date.now() - started > 5000) askShow();
        await sleep(250);
      }
      if (!token) {
        finish(false, "보안 확인(Turnstile) 토큰을 받지 못했습니다. 표시된 확인 창에서 보안 확인을 완료한 뒤 다시 시도해 주세요.");
        return;
      }
    }

    const postForm = async (url, fields) => {
      const csrf = $('meta[name="csrf-token"]').attr("content") || "";
      const body = fields.toString();
      const res = await fetch(url, {
        method: "POST",
        credentials: "include",
        headers: {
          "Content-Type": "application/x-www-form-urlencoded; charset=UTF-8",
          "X-Requested-With": "XMLHttpRequest",
          "X-CSRF-TOKEN": csrf,
        },
        body,
      });
      const text = await res.text();
      let json = null;
      try { json = JSON.parse(text); } catch (e) {}
      return { status: res.status, text, json };
    };
    const isFailure = (json) => {
      if (!json) return true;
      const result = json.result;
      return result === 0 || result === "0" || result === false || result === "false";
    };
    const failMessage = (json, fallback) => {
      if (json && typeof json.cause === "string" && json.cause) return json.cause;
      return fallback;
    };

    const tsParams = (typeof window.dcTsParams === "function") ? (window.dcTsParams() || {}) : {};
    const access = await postForm("/ajax/access", new URLSearchParams([["token_verify", "com_submit"]]));
    if (!access.json || !access.json.Block_key) {
      finish(false, "DCInside 댓글 등록 권한을 확인하지 못했습니다. 잠시 후 다시 시도해 주세요.");
      return;
    }
    const conKey = access.json.Block_key;

    // DCInside 모바일 사이트의 comment_write_ok/comment_edit와 동일하게
    // 서버가 등록 검사에서 요구하는 cmtw_chk 쿠키에 con_key를 심는다.
    // 이 쿠키가 없으면 서버가 "등록하기에 적합한 단어가 아닙니다." 등으로 막는다.
    try {
      if (!navigator.webdriver && (typeof window.isBotWebGL !== "function" || !window.isBotWebGL())) {
        if (typeof window.setCookie_hk_min === "function") {
          window.setCookie_hk_min("cmtw_chk", conKey, 3);
        } else {
          const exp = new Date(Date.now() + 3 * 60 * 1000).toUTCString();
          document.cookie = "cmtw_chk=" + escape(conKey) + "; path=/; expires=" + exp + "; domain=.dcinside.com;";
        }
      }
    } catch (e) {}

    let memo = cfg.content || "";
    let detailIdx = "";
    let isDccon = false;
    if (cfg.dccon) {
      isDccon = true;
      const gallId = (trimVal("#id") || cfg.boardId).replace(/mi\$|pr\$/g, "");
      const chk = await postForm("/dccon/dccon_chk", new URLSearchParams([
        ["detail_idx", cfg.dccon.detailIdx],
        ["package_idx", cfg.dccon.packageIdx],
        ["gall_id", gallId],
        ["mode", "comment"],
      ]));
      if (!chk.json || chk.json.result !== "ok" || !chk.json.img_tag) {
        const fallback = chk.json && chk.json.result === "fail"
          ? "선택한 디시콘을 사용할 수 없습니다. DCInside 로그인 세션을 확인해 주세요."
          : "선택한 디시콘을 사용할 수 없습니다.";
        finish(false, failMessage(chk.json, fallback));
        return;
      }
      memo = chk.json.img_tag;
      detailIdx = chk.json.detail_idx || cfg.dccon.detailIdx;
    } else if (!memo.trim()) {
      finish(false, "댓글 내용을 입력해 주세요.");
      return;
    }

    const fields = new URLSearchParams();
    fields.append("comment_memo", memo);
    fields.append("comment_nick", nicknameValue);
    fields.append("comment_pw", passwordValue);
    fields.append("mode", "com_write");
    fields.append("comment_no", trimVal("#comment_no"));
    if (isDccon) fields.append("detail_idx", detailIdx);
    fields.append("id", trimVal("#id"));
    fields.append("no", trimVal("#no") || cfg.postId);
    fields.append("best_chk", trimVal("#best_chk"));
    let subject = "";
    try {
      subject = $(".gallview-tit-box .tit").text().substring(0, 40).replace(/(<([^>]+)>)/gi, "").trim();
    } catch (e) {}
    if (subject) fields.append("subject", subject);
    fields.append("board_id", trimVal("#board_id"));
    fields.append("reple_id", trimVal("#reple_id"));
    fields.append("cpage", "1");
    fields.append("con_key", conKey);
    fields.append("bw_alert", "");
    const hpName = $(".hide-robot").attr("name") || "";
    if (hpName) fields.append(hpName, "1");
    // 실제 모바일 페이지(comment_write_ok)와 동일하게 hidden 값 그대로 보낸다.
    // 갤 닉네임을 설정하지 않은 계정에서 임의로 "1"을 보내면 빈 갤 닉네임이
    // "등록하기에 적합한 단어가 아닙니다" 오류로 이어질 수 있다.
    if ($("#gall_nickname").length > 0) {
      fields.append("use_gall_nickname", trimVal("#use_gall_nickname"));
    }
    for (const key of Object.keys(tsParams)) {
      fields.append(key, tsParams[key] == null ? "" : String(tsParams[key]));
    }

    const write = await postForm("/ajax/comment-write", fields);
    if (!write.json) {
      finish(false, "DCInside 댓글 등록 응답을 해석하지 못했습니다. (HTTP " + write.status + ")");
      return;
    }
    if (write.json.login === true) {
      finish(false, failMessage(write.json, "DCInside 로그인이 필요합니다. 로그인 창에서 다시 로그인해 주세요."));
      return;
    }
    if (isFailure(write.json)) {
      const word = typeof write.json.word === "string" ? write.json.word : "";
      let message = failMessage(write.json, "DCInside 댓글 등록에 실패했습니다.");
      if (word && message.indexOf(word) === -1) {
        message = "\"" + word + "\" 문구가 " + message;
      }
      const debug = " [result=" + String(write.json.result) + ", cause=" + String(write.json.cause || "") + ", word=" + word + ", pageUser=" + (userId ? 1 : 0) + ", guestForm=" + (hasGuestForm ? 1 : 0) + ", savedLogin=" + (cfg.loggedIn ? 1 : 0) + ", useGall=" + (trimVal("#use_gall_nickname") || "-") + ", nickLen=" + nicknameValue.length + ", pwLen=" + passwordValue.length + "]";
      finish(false, message + debug);
      return;
    }
    finish(true, "");
  } catch (e) {
    finish(false, "DCInside 댓글 등록 중 오류가 발생했습니다: " + (e && e.message ? e.message : String(e)));
  }
})();"###;
    template.replace("__COMMHUB_CONFIG__", config_json)
}

#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn post_comment(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    source: SourceSite,
    board_id: String,
    post_id: String,
    content: String,
    nickname: String,
    password: String,
    dccon: Option<DcDcconInput>,
    emoticon: Option<ArcaEmoticonInput>,
) -> Result<Vec<Comment>, String> {
    if matches!(source, SourceSite::Dcinside) {
        if content.trim().is_empty() && dccon.is_none() {
            return Err("댓글 내용을 입력해 주세요.".to_string());
        }
        let (cookie, logged_in, session_cookies) = {
            let mgr = state.sessions.lock().await;
            let cookie = mgr.cookie_header(&SourceSite::Dcinside);
            let logged_in = mgr.status().dcinside.logged_in;
            let session_cookies = mgr.cookie_pairs(&SourceSite::Dcinside);
            (cookie, logged_in, session_cookies)
        };
        post_dc_comment_webview(
            &app,
            &board_id,
            &post_id,
            &content,
            &nickname,
            &password,
            dccon.as_ref(),
            logged_in,
            &session_cookies,
        )
        .await?;
        return adapters::dc_comments_after_post(&board_id, &post_id, cookie.as_deref()).await;
    }

    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&source)
    };

    adapters::post_comment(
        source,
        &board_id,
        &post_id,
        &content,
        &nickname,
        &password,
        dccon.as_ref(),
        emoticon.as_ref(),
        cookie.as_deref(),
    )
    .await
}

#[tauri::command]
async fn list_dc_dccon_catalog(
    state: State<'_, AppState>,
    board_id: String,
    category_id: Option<String>,
) -> Result<DcDcconCatalog, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&SourceSite::Dcinside)
    };
    adapters::dc_dccon_catalog(&board_id, category_id.as_deref(), cookie.as_deref()).await
}

#[tauri::command]
fn media_proxy_url(
    state: State<'_, AppState>,
    source: SourceSite,
    url: String,
) -> Result<String, String> {
    state.media_proxy.url_for(&source, &url)
}

#[tauri::command]
async fn list_arca_emoticon_sets(
    state: State<'_, AppState>,
) -> Result<Vec<ArcaEmoticonSet>, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&SourceSite::Arcalive)
    };
    adapters::arca_emoticon_sets(cookie.as_deref()).await
}

#[tauri::command]
async fn list_arca_emoticons(
    state: State<'_, AppState>,
    set_id: i64,
) -> Result<Vec<ArcaEmoticon>, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&SourceSite::Arcalive)
    };
    adapters::arca_emoticons(set_id, cookie.as_deref()).await
}

#[tauri::command]
async fn list_dc_board_heads(
    state: State<'_, AppState>,
    board_id: String,
    is_minor_gallery: bool,
) -> Result<Vec<DcBoardHead>, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&SourceSite::Dcinside)
    };
    adapters::dc_board_heads(&board_id, is_minor_gallery, cookie.as_deref()).await
}

#[tauri::command]
async fn list_arca_categories(
    state: State<'_, AppState>,
    board_id: String,
) -> Result<Vec<ArcaCategory>, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&SourceSite::Arcalive)
    };
    adapters::arca_channel_categories(&board_id, cookie.as_deref()).await
}

#[tauri::command]
async fn fetch_unified_posts(
    state: State<'_, AppState>,
    input: FetchPostsInput,
) -> Result<Vec<PostSummary>, String> {
    let cookie_headers = {
        let mgr = state.sessions.lock().await;
        (
            mgr.cookie_header(&SourceSite::Dcinside),
            mgr.cookie_header(&SourceSite::Arcalive),
            mgr.cookie_header(&SourceSite::X),
        )
    };

    let mut all_posts: Vec<PostSummary> = Vec::new();
    let mut errors: Vec<String> = Vec::new();
    for board in &input.boards {
        if input.source_filter != "all" && input.source_filter != source_key(&board.source) {
            continue;
        }

        let cookie = match board.source {
            SourceSite::Dcinside => cookie_headers.0.as_deref(),
            SourceSite::Arcalive => cookie_headers.1.as_deref(),
            SourceSite::X => cookie_headers.2.as_deref(),
            SourceSite::Bluesky | SourceSite::Mastodon => None,
        };

        match fetch_board_posts(
            board,
            input.page,
            input.concept_only,
            input.category_id.as_deref(),
            cookie,
        )
        .await
        {
            Ok(mut items) => all_posts.append(&mut items),
            Err(e) => errors.push(format!("{}: {}", board.board_name, e)),
        }
    }

    if all_posts.is_empty() && !errors.is_empty() {
        return Err(errors.join(" / "));
    }

    if !input.search_query.is_empty() {
        let q = input.search_query.to_lowercase();
        all_posts.retain(|p| p.title.to_lowercase().contains(&q));
    }

    sort_posts_by_time_desc(&mut all_posts);
    Ok(all_posts)
}

fn source_key(source: &SourceSite) -> &'static str {
    match source {
        SourceSite::Dcinside => "dcinside",
        SourceSite::Arcalive => "arcalive",
        SourceSite::Bluesky => "bluesky",
        SourceSite::Mastodon => "mastodon",
        SourceSite::X => "x",
    }
}

/// 갤/채널 구분 없이 실제 작성 시각 기준으로 최신순 정렬한다.
/// (사이트별 표기 형식이 달라 문자열 비교만으로는 한쪽 소스가 뭉쳐서 정렬된다.)
fn sort_posts_by_time_desc(posts: &mut [PostSummary]) {
    posts.sort_by(|a, b| {
        let ta = post_timestamp_ms(&a.created_at);
        let tb = post_timestamp_ms(&b.created_at);
        match (ta, tb) {
            (Some(ta), Some(tb)) => tb.cmp(&ta),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => b.created_at.cmp(&a.created_at),
        }
    });
}

#[tauri::command]
async fn fetch_post_detail(
    state: State<'_, AppState>,
    source: SourceSite,
    board_id: String,
    post_id: String,
    is_minor_gallery: bool,
) -> Result<PostDetail, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&source)
    };

    fetch_detail(
        source,
        &board_id,
        &post_id,
        is_minor_gallery,
        cookie.as_deref(),
    )
    .await
}

#[tauri::command]
async fn proxy_image_data_url(
    state: State<'_, AppState>,
    source: SourceSite,
    image_url: String,
) -> Result<String, String> {
    let cookie = {
        let mgr = state.sessions.lock().await;
        mgr.cookie_header(&source)
    };

    proxy_image(source, &image_url, cookie.as_deref()).await
}

fn dir_is_writable(dir: &PathBuf) -> bool {
    if std::fs::create_dir_all(dir).is_err() {
        return false;
    }
    let probe = dir.join(format!(".commhub-write-test-{}", std::process::id()));
    match std::fs::write(&probe, b"ok") {
        Ok(()) => {
            let _ = std::fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

fn portable_root_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?.to_path_buf();
    let mut roots = Vec::new();
    if cfg!(target_os = "macos") {
        // .../CommHub-Portable/CommHub.app/Contents/MacOS/comm-hub-tauri
        // 데이터는 .app 번들 밖의 포터블 폴더에 저장한다.
        if exe_dir.file_name().and_then(|n| n.to_str()) == Some("MacOS") {
            if let Some(contents) = exe_dir.parent() {
                if let Some(app_bundle) = contents.parent() {
                    if app_bundle.extension().and_then(|e| e.to_str()) == Some("app") {
                        if let Some(root) = app_bundle.parent() {
                            roots.push(root.to_path_buf());
                        }
                    }
                }
            }
        }
    }
    roots.push(exe_dir);
    roots.into_iter().find(|root| {
        root.join(".commhub-portable").exists()
            || std::fs::read_to_string(root.join("README.txt"))
                .map(|text| text.contains("CommHub Portable"))
                .unwrap_or(false)
    })
}

fn standard_user_data_dir(app: &tauri::AppHandle) -> PathBuf {
    if let Ok(home) = app.path().home_dir() {
        if cfg!(target_os = "windows") {
            let base = std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(|| home.join("AppData").join("Roaming"));
            return base.join("local.commhub.desktop");
        }
        if cfg!(target_os = "macos") {
            return home
                .join("Library")
                .join("Application Support")
                .join("local.commhub.desktop");
        }
        return home
            .join(".local")
            .join("share")
            .join("local.commhub.desktop");
    }
    std::env::temp_dir().join("local.commhub.desktop")
}

/// 새 데이터 폴더가 비어 있으면 이전 버전이 사용하던 위치에서 최신 파일을 복사한다.
fn migrate_legacy_data(target: &PathBuf, sources: &[PathBuf]) {
    for name in ["subscriptions.json", "sessions.json"] {
        let target_path = target.join(name);
        if target_path.exists() {
            continue;
        }
        let latest = sources
            .iter()
            .filter_map(|dir| {
                let path = dir.join(name);
                let meta = std::fs::metadata(&path).ok()?;
                if !meta.is_file() {
                    return None;
                }
                Some((meta.modified().ok(), path))
            })
            .max_by(|a, b| match (&a.0, &b.0) {
                (Some(x), Some(y)) => x.cmp(y),
                (Some(_), None) => std::cmp::Ordering::Greater,
                (None, Some(_)) => std::cmp::Ordering::Less,
                (None, None) => std::cmp::Ordering::Equal,
            });
        if let Some((_, source_path)) = latest {
            if let Ok(bytes) = std::fs::read(&source_path) {
                let _ = std::fs::write(&target_path, bytes);
            }
        }
    }
}

/// 포터블 앱은 압축을 푼 폴더의 `app-data`를 우선 사용한다.
/// 읽기 전용 위치(예: macOS App Translocation)이면 쓰기 가능한 사용자 폴더로 전환한다.
fn resolve_data_dir(app: &tauri::App) -> PathBuf {
    let preferred = app
        .path()
        .app_data_dir()
        .unwrap_or_else(|_| std::env::temp_dir().join("local.commhub.desktop"));
    let user_fallback = standard_user_data_dir(app.handle());
    let legacy_sources = vec![preferred.clone(), user_fallback.clone()];

    if let Some(root) = portable_root_dir() {
        let portable_data = root.join("app-data");
        if dir_is_writable(&portable_data) {
            migrate_legacy_data(&portable_data, &legacy_sources);
            return portable_data;
        }
    }

    if dir_is_writable(&preferred) {
        migrate_legacy_data(&preferred, &[user_fallback.clone()]);
        return preferred;
    }

    if dir_is_writable(&user_fallback) {
        migrate_legacy_data(&user_fallback, &[preferred.clone()]);
        return user_fallback;
    }

    let temp = std::env::temp_dir().join("local.commhub.desktop");
    if dir_is_writable(&temp) {
        return temp;
    }
    preferred
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = resolve_data_dir(app);
            std::fs::create_dir_all(&data_dir).ok();

            let sessions = Arc::new(Mutex::new(SessionManager::load(&data_dir)));
            let media_proxy = MediaProxy::start(sessions.clone());
            app.manage(AppState {
                data_dir,
                sessions,
                media_proxy,
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_subscriptions,
            save_subscriptions,
            get_session_status,
            open_login_window,
            capture_and_save_cookies,
            set_x_opt_in,
            clear_session,
            reset_app_data,
            check_for_update,
            list_dc_board_heads,
            list_arca_categories,
            fetch_unified_posts,
            fetch_post_detail,
            proxy_image_data_url,
            open_external_url,
            post_comment,
            list_dc_dccon_catalog,
            media_proxy_url,
            list_arca_emoticon_sets,
            list_arca_emoticons,
        ])
        .run(tauri::generate_context!())
        .expect("error while running CommHub");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn post(source: SourceSite, created_at: &str, title: &str) -> PostSummary {
        PostSummary {
            id: "1".to_string(),
            source,
            board_id: "board".to_string(),
            board_name: "board".to_string(),
            title: title.to_string(),
            author: "author".to_string(),
            created_at: created_at.to_string(),
            comment_count: 0,
            recommend_count: 0,
            original_url: "https://example.com".to_string(),
            is_notice: Some(false),
        }
    }

    #[test]
    fn sorts_mixed_sources_by_actual_time() {
        let mut posts = vec![
            post(SourceSite::Dcinside, "2026-12-25 18:51:08", "dc newest"),
            post(SourceSite::Arcalive, "2026-12-25T09:00:00.000Z", "arca 18:00 KST"),
            post(SourceSite::Arcalive, "2026-12-25T10:00:00.000Z", "arca 19:00 KST"),
            post(SourceSite::Dcinside, "2026-12-25 18:10:00", "dc 18:10"),
        ];

        sort_posts_by_time_desc(&mut posts);
        let titles: Vec<&str> = posts.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(
            titles,
            vec!["arca 19:00 KST", "dc newest", "dc 18:10", "arca 18:00 KST"]
        );
    }

    #[test]
    fn x_cookie_domain_matching_is_strict() {
        assert!(cookie_domain_matches(&SourceSite::X, Some(".x.com")));
        assert!(cookie_domain_matches(&SourceSite::X, Some("x.com")));
        assert!(cookie_domain_matches(
            &SourceSite::X,
            Some("api.x.com")
        ));
        assert!(cookie_domain_matches(
            &SourceSite::X,
            Some(".twitter.com")
        ));
        assert!(!cookie_domain_matches(&SourceSite::X, Some("evilx.com")));
        assert!(!cookie_domain_matches(&SourceSite::X, Some("example.com")));
        assert!(!cookie_domain_matches(&SourceSite::X, None));
    }

    #[test]
    fn x_required_cookies_need_both_values() {
        assert!(has_required_x_cookies(&[
            ("auth_token".to_string(), "a".to_string()),
            ("ct0".to_string(), "b".to_string()),
        ]));
        assert!(!has_required_x_cookies(&[
            ("auth_token".to_string(), "a".to_string()),
        ]));
        assert!(!has_required_x_cookies(&[
            ("auth_token".to_string(), " ".to_string()),
            ("ct0".to_string(), "b".to_string()),
        ]));
    }

    #[test]
    fn writable_data_dir_probe_rejects_file_path() {
        let file_path = std::env::temp_dir().join(format!(
            "commhub-not-a-dir-{}.tmp",
            std::process::id()
        ));
        std::fs::write(&file_path, b"x").unwrap();
        assert!(!dir_is_writable(&file_path));
        let _ = std::fs::remove_file(&file_path);
    }

    #[test]
    fn migrates_legacy_data_without_overwriting_existing_files() {
        let base = std::env::temp_dir().join(format!(
            "commhub-migrate-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&base);
        let old_dir = base.join("old");
        let new_dir = base.join("new");
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::create_dir_all(&new_dir).unwrap();
        std::fs::write(old_dir.join("subscriptions.json"), b"[{\"old\":true}]").unwrap();
        std::fs::write(new_dir.join("subscriptions.json"), b"[{\"new\":true}]").unwrap();
        std::fs::write(old_dir.join("sessions.json"), b"{\"x_opt_in\":true}").unwrap();

        migrate_legacy_data(&new_dir, &[old_dir.clone()]);

        assert_eq!(
            std::fs::read_to_string(new_dir.join("subscriptions.json")).unwrap(),
            "[{\"new\":true}]"
        );
        assert_eq!(
            std::fs::read_to_string(new_dir.join("sessions.json")).unwrap(),
            "{\"x_opt_in\":true}"
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
