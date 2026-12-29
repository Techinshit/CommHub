use crate::SourceSite;
use chrono::Utc;
use keyring::{Entry, Error as KeyringError};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

const X_KEYCHAIN_SERVICE: &str = "local.commhub.desktop";
const X_KEYCHAIN_ACCOUNT: &str = "x-session";

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SiteSessionInfo {
    pub logged_in: bool,
    pub cookie_count: usize,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct XSessionInfo {
    pub logged_in: bool,
    pub cookie_count: usize,
    pub updated_at: Option<String>,
    pub opt_in: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SessionStatus {
    pub dcinside: SiteSessionInfo,
    pub arcalive: SiteSessionInfo,
    pub x: XSessionInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct SessionStore {
    dcinside_cookies: HashMap<String, String>,
    dcinside_updated_at: Option<String>,
    arcalive_cookies: HashMap<String, String>,
    arcalive_updated_at: Option<String>,
    #[serde(default)]
    x_opt_in: bool,
    #[serde(default)]
    x_updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct XKeychainPayload {
    auth_token: String,
    ct0: String,
}

pub struct SessionManager {
    path: PathBuf,
    store: SessionStore,
    x_cookies: HashMap<String, String>,
    x_error: Option<String>,
}

fn x_keychain_entry() -> Result<Entry, String> {
    Entry::new(X_KEYCHAIN_SERVICE, X_KEYCHAIN_ACCOUNT)
        .map_err(|e| format!("OS 키체인을 초기화하지 못했습니다: {e}"))
}

fn read_x_keychain() -> Result<Option<XKeychainPayload>, String> {
    let entry = x_keychain_entry()?;
    match entry.get_password() {
        Ok(raw) => {
            let payload: XKeychainPayload = serde_json::from_str(&raw)
                .map_err(|e| format!("OS 키체인에 저장된 X 세션 형식이 올바르지 않습니다: {e}"))?;
            if payload.auth_token.trim().is_empty() || payload.ct0.trim().is_empty() {
                return Err("OS 키체인에 저장된 X 세션이 비어 있습니다.".to_string());
            }
            Ok(Some(payload))
        }
        Err(KeyringError::NoEntry) => Ok(None),
        Err(e) => Err(format!("OS 키체인에서 X 세션을 읽지 못했습니다: {e}")),
    }
}

fn write_x_keychain(payload: &XKeychainPayload) -> Result<(), String> {
    let entry = x_keychain_entry()?;
    let raw = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    entry
        .set_password(&raw)
        .map_err(|e| format!("OS 키체인에 X 세션을 저장하지 못했습니다: {e}"))
}

fn delete_x_keychain() -> Result<(), String> {
    let entry = x_keychain_entry()?;
    match entry.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(e) => Err(format!("OS 키체인에서 X 세션을 삭제하지 못했습니다: {e}")),
    }
}

fn filter_x_cookie_pairs(pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    pairs
        .into_iter()
        .filter(|(name, _)| name == "auth_token" || name == "ct0")
        .collect()
}

impl SessionManager {
    pub fn load(data_dir: &PathBuf) -> Self {
        let path = data_dir.join("sessions.json");
        let store = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<SessionStore>(&raw).ok())
            .unwrap_or_default();
        let mut x_cookies = HashMap::new();
        let mut x_error = None;
        if store.x_opt_in {
            match read_x_keychain() {
                Ok(Some(payload)) => {
                    x_cookies.insert("auth_token".to_string(), payload.auth_token);
                    x_cookies.insert("ct0".to_string(), payload.ct0);
                }
                Ok(None) => {}
                Err(e) => x_error = Some(e),
            }
        }
        Self {
            path,
            store,
            x_cookies,
            x_error,
        }
    }

    fn persist_store(&self, store: &SessionStore) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "세션 저장 폴더를 만들지 못했습니다 ({}): {e}. 앱을 쓰기 가능한 위치로 옮기거나 일반 설치 버전을 사용해 주세요.",
                    parent.display()
                )
            })?;
        }
        let json = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
        std::fs::write(&self.path, json).map_err(|e| {
            format!(
                "세션 파일을 저장하지 못했습니다 ({}): {e}. 앱을 쓰기 가능한 위치로 옮기거나 일반 설치 버전을 사용해 주세요.",
                self.path.display()
            )
        })
    }


    fn save_x_cookie_pairs(&mut self, pairs: Vec<(String, String)>) -> Result<(), String> {
        if !self.store.x_opt_in {
            return Err("X 사용에 먼저 동의해 주세요. X 설정에서 위험 안내를 확인하고 동의해야 합니다.".to_string());
        }
        let filtered = filter_x_cookie_pairs(pairs);
        let map: HashMap<String, String> = filtered.into_iter().collect();
        let auth_token = map
            .get("auth_token")
            .filter(|value| !value.trim().is_empty())
            .cloned()
            .ok_or_else(|| "X 인증 쿠키(auth_token)를 찾지 못했습니다. X 로그인을 완료한 뒤 다시 시도하세요.".to_string())?;
        let ct0 = map
            .get("ct0")
            .filter(|value| !value.trim().is_empty())
            .cloned()
            .ok_or_else(|| "X 보안 쿠키(ct0)를 찾지 못했습니다. X 로그인을 완료한 뒤 다시 시도하세요.".to_string())?;
        let previous_keychain = match (
            self.x_cookies.get("auth_token"),
            self.x_cookies.get("ct0"),
        ) {
            (Some(auth_token), Some(ct0)) => Some(XKeychainPayload {
                auth_token: auth_token.clone(),
                ct0: ct0.clone(),
            }),
            _ => None,
        };
        write_x_keychain(&XKeychainPayload {
            auth_token: auth_token.clone(),
            ct0: ct0.clone(),
        })?;
        let mut saved = HashMap::new();
        saved.insert("auth_token".to_string(), auth_token);
        saved.insert("ct0".to_string(), ct0);
        let now = Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
        let mut next_store = self.store.clone();
        next_store.x_updated_at = Some(now);
        if let Err(error) = self.persist_store(&next_store) {
            match previous_keychain {
                Some(payload) => {
                    let _ = write_x_keychain(&payload);
                }
                None => {
                    let _ = delete_x_keychain();
                }
            }
            return Err(error);
        }
        self.store = next_store;
        self.x_cookies = saved;
        self.x_error = None;
        Ok(())
    }

    pub fn save_cookie_pairs(
        &mut self,
        source: SourceSite,
        pairs: Vec<(String, String)>,
    ) -> Result<(), String> {
        if matches!(source, SourceSite::X) {
            return self.save_x_cookie_pairs(pairs);
        }
        let map: HashMap<String, String> = pairs.into_iter().collect();
        let now = Utc::now().format("%Y-%m-%d %H:%M UTC").to_string();
        let mut next_store = self.store.clone();
        match source {
            SourceSite::Dcinside => {
                next_store.dcinside_cookies = map;
                next_store.dcinside_updated_at = Some(now);
            }
            SourceSite::Arcalive => {
                next_store.arcalive_cookies = map;
                next_store.arcalive_updated_at = Some(now);
            }
            SourceSite::Bluesky | SourceSite::Mastodon => {
                return Err("SNS 소스는 로그인 쿠키를 저장하지 않습니다.".to_string());
            }
            SourceSite::X => unreachable!(),
        }
        self.persist_store(&next_store)?;
        self.store = next_store;
        Ok(())
    }

    pub fn set_x_opt_in(&mut self, enabled: bool) -> Result<(), String> {
        if enabled {
            let mut next_store = self.store.clone();
            next_store.x_opt_in = true;
            self.persist_store(&next_store)?;
            self.store = next_store;
            self.x_error = None;
            return Ok(());
        }
        let mut next_store = self.store.clone();
        next_store.x_opt_in = false;
        next_store.x_updated_at = None;
        self.persist_store(&next_store)?;
        if let Err(error) = delete_x_keychain() {
            let _ = self.persist_store(&self.store);
            return Err(error);
        }
        self.store = next_store;
        self.x_cookies.clear();
        self.x_error = None;
        Ok(())
    }

    pub fn clear(&mut self, source: SourceSite) -> Result<(), String> {
        if matches!(source, SourceSite::X) {
            let mut next_store = self.store.clone();
            next_store.x_updated_at = None;
            self.persist_store(&next_store)?;
            if let Err(error) = delete_x_keychain() {
                let _ = self.persist_store(&self.store);
                return Err(error);
            }
            self.store = next_store;
            self.x_cookies.clear();
            self.x_error = None;
            return Ok(());
        }
        let mut next_store = self.store.clone();
        match source {
            SourceSite::Dcinside => {
                next_store.dcinside_cookies.clear();
                next_store.dcinside_updated_at = None;
            }
            SourceSite::Arcalive => {
                next_store.arcalive_cookies.clear();
                next_store.arcalive_updated_at = None;
            }
            SourceSite::Bluesky | SourceSite::Mastodon => return Ok(()),
            SourceSite::X => unreachable!(),
        }
        self.persist_store(&next_store)?;
        self.store = next_store;
        Ok(())
    }

    /// 모든 로그인 세션·동의 정보와 OS 키체인의 X 세션을 삭제한다.
    pub fn reset_all(&mut self) -> Result<(), String> {
        let keychain_result = delete_x_keychain();
        self.store = SessionStore::default();
        self.x_cookies.clear();
        self.x_error = None;
        keychain_result
    }

    pub fn x_opt_in(&self) -> bool {
        self.store.x_opt_in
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
            SourceSite::X => &self.x_cookies,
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
            x: XSessionInfo {
                logged_in: !self.x_cookies.is_empty(),
                cookie_count: self.x_cookies.len(),
                updated_at: self.store.x_updated_at.clone(),
                opt_in: self.store.x_opt_in,
                error: self.x_error.clone(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manager(opt_in: bool) -> SessionManager {
        SessionManager {
            path: std::env::temp_dir().join("commhub-sessions-test.json"),
            store: SessionStore {
                x_opt_in: opt_in,
                ..SessionStore::default()
            },
            x_cookies: HashMap::new(),
            x_error: None,
        }
    }

    #[test]
    fn x_cookie_filter_only_keeps_auth_token_and_ct0() {
        let filtered = filter_x_cookie_pairs(vec![
            ("auth_token".to_string(), "a".to_string()),
            ("ct0".to_string(), "b".to_string()),
            ("guest_id".to_string(), "c".to_string()),
            ("twid".to_string(), "u=1".to_string()),
        ]);
        assert_eq!(
            filtered,
            vec![
                ("auth_token".to_string(), "a".to_string()),
                ("ct0".to_string(), "b".to_string()),
            ]
        );
    }

    #[test]
    fn x_session_save_requires_opt_in_before_keychain() {
        let mut mgr = manager(false);
        let err = mgr
            .save_cookie_pairs(
                SourceSite::X,
                vec![
                    ("auth_token".to_string(), "secret".to_string()),
                    ("ct0".to_string(), "csrf".to_string()),
                ],
            )
            .unwrap_err();
        assert!(err.contains("동의"));
        assert!(mgr.cookie_pairs(&SourceSite::X).is_empty());
    }

    #[test]
    fn persist_failure_rolls_back_x_opt_in() {
        let blocker = std::env::temp_dir().join(format!(
            "commhub-blocker-{}.tmp",
            std::process::id()
        ));
        std::fs::write(&blocker, b"x").unwrap();
        let mut mgr = SessionManager {
            path: blocker.join("sessions.json"),
            store: SessionStore::default(),
            x_cookies: HashMap::new(),
            x_error: None,
        };
        let err = mgr.set_x_opt_in(true).unwrap_err();
        assert!(err.contains("세션 저장 폴더를 만들지 못했습니다"));
        assert!(!mgr.x_opt_in());
        assert!(!mgr.status().x.opt_in);
        let _ = std::fs::remove_file(&blocker);
    }
}
