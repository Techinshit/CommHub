//! GitHub Releases를 이용한 업데이트 확인.
//!
//! 별도 서버 없이 공개 저장소의 최신 릴리즈를 조회해 현재 버전보다 새 버전이
//! 있는지 알려준다. 실제 설치는 OS별 포터블 압축 파일을 내려받아 진행하도록
//! 릴리즈 페이지/자산 URL만 전달한다.

use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, USER_AGENT};
use serde::Serialize;
use serde_json::Value;
use std::time::Duration;

const RELEASES_LATEST_URL: &str =
    "https://api.github.com/repos/Techinshit/CommHub/releases/latest";
const RELEASES_PAGE_PREFIX: &str = "https://github.com/Techinshit/CommHub/releases/";
const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: String,
    pub has_update: bool,
    pub release_url: String,
    pub published_at: Option<String>,
    pub notes: Option<String>,
    pub download_url: Option<String>,
    pub asset_name: Option<String>,
}

fn parse_version(value: &str) -> Option<Vec<u64>> {
    let trimmed = value.trim().trim_start_matches(['v', 'V']);
    let core = trimmed
        .split(|c| c == '-' || c == '+')
        .next()
        .unwrap_or_default()
        .trim();
    if core.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in core.split('.') {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() {
            return None;
        }
        parts.push(digits.parse::<u64>().ok()?);
    }
    Some(parts)
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    let (Some(mut latest_parts), Some(mut current_parts)) =
        (parse_version(latest), parse_version(current))
    else {
        return false;
    };
    let max_len = latest_parts.len().max(current_parts.len());
    latest_parts.resize(max_len, 0);
    current_parts.resize(max_len, 0);
    latest_parts > current_parts
}

fn select_asset(assets: &[Value], os: &str) -> Option<(String, String)> {
    let needle = match os {
        "macos" => "macos-universal.zip",
        "windows" => "windows-x64.zip",
        _ => return None,
    };
    assets.iter().find_map(|asset| {
        let name = asset.get("name")?.as_str()?;
        let url = asset.get("browser_download_url")?.as_str()?;
        if name.ends_with(needle) && url.starts_with("https://") {
            Some((name.to_string(), url.to_string()))
        } else {
            None
        }
    })
}

fn safe_release_url(json: &Value, tag: &str) -> String {
    if let Some(url) = json.get("html_url").and_then(Value::as_str) {
        if url.starts_with(RELEASES_PAGE_PREFIX) {
            return url.to_string();
        }
    }
    format!("{RELEASES_PAGE_PREFIX}tag/{tag}")
}

pub async fn check_for_update() -> Result<UpdateInfo, String> {
    let mut headers = HeaderMap::new();
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static("CommHub-Update-Checker/1.0"),
    );
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("application/vnd.github+json"),
    );
    let client = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(8))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .get(RELEASES_LATEST_URL)
        .send()
        .await
        .map_err(|e| format!("업데이트 확인 실패: {e}"))?;
    let status = response.status();
    if !status.is_success() {
        return Err(format!(
            "업데이트 확인 실패 (GitHub HTTP {})",
            status.as_u16()
        ));
    }
    let text = response
        .text()
        .await
        .map_err(|e| format!("업데이트 응답을 받지 못했습니다: {e}"))?;
    let json: Value = serde_json::from_str(&text)
        .map_err(|e| format!("업데이트 응답을 해석하지 못했습니다: {e}"))?;
    let tag = json
        .get("tag_name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .ok_or_else(|| "업데이트 응답에 버전 정보가 없습니다.".to_string())?;
    let latest_version = tag.trim_start_matches(['v', 'V']).to_string();
    let assets = json
        .get("assets")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let os = if cfg!(target_os = "macos") {
        "macos"
    } else if cfg!(target_os = "windows") {
        "windows"
    } else {
        "linux"
    };
    let selected = select_asset(&assets, os);
    let (asset_name, download_url) = match selected {
        Some((name, url)) => (Some(name), Some(url)),
        None => (None, None),
    };

    Ok(UpdateInfo {
        current_version: CURRENT_VERSION.to_string(),
        latest_version: latest_version.clone(),
        has_update: is_newer_version(&latest_version, CURRENT_VERSION),
        release_url: safe_release_url(&json, tag),
        published_at: json
            .get("published_at")
            .and_then(Value::as_str)
            .map(str::to_string),
        notes: json
            .get("body")
            .and_then(Value::as_str)
            .map(|body| body.chars().take(1500).collect::<String>()),
        download_url,
        asset_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer_version("v1.4.1", "1.4.0"));
        assert!(is_newer_version("1.10.0", "1.9.9"));
        assert!(is_newer_version("v2", "1.9.9"));
        assert!(!is_newer_version("v1.4.0", "1.4.0"));
        assert!(!is_newer_version("1.3.9", "1.4.0"));
        assert!(!is_newer_version("not-a-version", "1.4.0"));
    }

    #[tokio::test]
    #[ignore]
    async fn live_check_for_update() {
        let info = check_for_update().await.unwrap();
        eprintln!(
            "current={} latest={} has_update={} url={} asset={:?}",
            info.current_version,
            info.latest_version,
            info.has_update,
            info.release_url,
            info.asset_name
        );
        assert!(info.latest_version.starts_with("1."));
        assert!(info.release_url.starts_with("https://github.com/Techinshit/CommHub/releases/"));
    }

    #[test]
    fn selects_platform_asset() {
        let assets: Vec<Value> = serde_json::from_str(
            r#"[
                {"name":"CommHub-Portable-1.4.1-windows-x64.zip","browser_download_url":"https://github.com/a/b/releases/download/v1.4.1/win.zip"},
                {"name":"CommHub-Portable-1.4.1-macos-universal.zip","browser_download_url":"https://github.com/a/b/releases/download/v1.4.1/mac.zip"}
            ]"#,
        )
        .unwrap();
        let mac = select_asset(&assets, "macos").unwrap();
        assert!(mac.0.ends_with("macos-universal.zip"));
        assert!(mac.1.ends_with("mac.zip"));
        let win = select_asset(&assets, "windows").unwrap();
        assert!(win.0.ends_with("windows-x64.zip"));
        assert!(select_asset(&assets, "linux").is_none());
    }
}
