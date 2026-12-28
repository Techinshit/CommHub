use crate::SourceSite;
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SiteSessionInfo {
    pub logged_in: bool,
    pub cookie_count: usize,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    pub dcinside: SiteSessionInfo,
    pub arcalive: SiteSessionInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SessionStore {
    dcinside_cookies: HashMap<String, String>,
    dcinside_updated_at: Option<String>,
    arcalive_cookies: HashMap<String, String>,
    arcalive_updated_at: Option<String>,
}

pub struct SessionManager {
    path: PathBuf,
    store: SessionStore,
}

impl SessionManager {
    pub fn load(data_dir: &PathBuf) -> Self {
        let path = data_dir.join("sessions.json");
        let store = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<SessionStore>(&raw).ok())
            .unwrap_or_default();
        Self { path, store }
    }

    fn persist(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(&self.store).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, json).map_err(|e| e.to_string())
    }

    pub fn save_cookie_pairs(
        &mut self,
        source: SourceSite,
        pairs: Vec<(String, String)>,
    ) -> Result<(), String> {
        let map: HashMap<String, String> = pairs.into_iter().collect();
        let now = Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
        match source {
            SourceSite::Dcinside => {
                self.store.dcinside_cookies = map;
                self.store.dcinside_updated_at = Some(now);
            }
            SourceSite::Arcalive => {
                self.store.arcalive_cookies = map;
                self.store.arcalive_updated_at = Some(now);
            }
            SourceSite::Bluesky | SourceSite::Mastodon => {
                return Err("SNS 소스는 로그인 쿠키를 저장하지 않습니다.".to_string());
            }
        }
        self.persist()
    }

    pub fn clear(&mut self, source: SourceSite) -> Result<(), String> {
        match source {
            SourceSite::Dcinside => {
                self.store.dcinside_cookies.clear();
                self.store.dcinside_updated_at = None;
            }
            SourceSite::Arcalive => {
                self.store.arcalive_cookies.clear();
                self.store.arcalive_updated_at = None;
            }
            SourceSite::Bluesky | SourceSite::Mastodon => {}
        }
        self.persist()
    }

    pub fn cookie_header(&self, source: &SourceSite) -> Option<String> {
        let pairs = self.cookie_pairs(source);
        if pairs.is_empty() {
            return None;
        }
        let header = pairs
            .into_iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("; ");
        Some(header)
    }

    pub fn cookie_pairs(&self, source: &SourceSite) -> Vec<(String, String)> {
        let map = match source {
            SourceSite::Dcinside => &self.store.dcinside_cookies,
            SourceSite::Arcalive => &self.store.arcalive_cookies,
            SourceSite::Bluesky | SourceSite::Mastodon => return Vec::new(),
        };
        let mut pairs: Vec<(String, String)> =
            map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        pairs
    }

    pub fn status(&self) -> SessionStatus {
        SessionStatus {
            dcinside: SiteSessionInfo {
                logged_in: !self.store.dcinside_cookies.is_empty(),
                cookie_count: self.store.dcinside_cookies.len(),
                updated_at: self.store.dcinside_updated_at.clone(),
            },
            arcalive: SiteSessionInfo {
                logged_in: !self.store.arcalive_cookies.is_empty(),
                cookie_count: self.store.arcalive_cookies.len(),
                updated_at: self.store.arcalive_updated_at.clone(),
            },
        }
    }
}
