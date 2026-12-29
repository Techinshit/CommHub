//! DCInside 공식 앱 API 클라이언트.
//!
//! 2026년 말부터 `gall.dcinside.com`/`m.dcinside.com` 웹 페이지가 Cloudflare 챌린지로
//! 막혀 일반 HTTP 클라이언트로 글을 읽을 수 없다. 공식 앱이 사용하는
//! `app.dcinside.com` API는 `app_id`만 있으면 접근할 수 있어서,
//! 앱과 같은 기기 인증 흐름으로 `app_id`를 발급받아 목록/본문/댓글을 읽는다.

use crate::{BoardSubscription, Comment, DcBoardHead, PostSummary, SourceSite};
use base64::Engine;
use chrono::{FixedOffset, Utc};
use reqwest::header::{HeaderMap, HeaderValue, CONTENT_TYPE, REFERER, USER_AGENT};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::Mutex;

const APP_PACKAGE: &str = "com.dcinside.app.android";
const APP_VERSION_CODE: &str = "100222";
const APP_VERSION_NAME: &str = "5.3.40";
const APP_SIGNATURE: &str = "5rJxRKJ2YLHgBgj6RdMZBl2X0KcftUuMoXVug0bsKd0=";
const APP_UA: &str = "dcinside.app";
const APP_REFERER: &str = "http://www.dcinside.com/";

const FIREBASE_APP_ID: &str = "1:477369754343:android:d2ffdd960120a207727842";
const FIREBASE_API_KEY: &str = "AIzaSyDcbVof_4Bi2GwJ1H8NjSwSTaMPPZeCE38";
const FIREBASE_PROJECT_ID: &str = "dcinside-b3f40";
const FIREBASE_SENDER: &str = "477369754343";
const FIREBASE_CERT: &str = "43BD70DFC365EC1749F0424D28174DA44EE7659D";
const FIREBASE_INSTALLATIONS_SDK: &str = "a:18.0.0";
const FIREBASE_CLIENT: &str =
    "H4sIAAAAAAAA_6tWykhNLCpJSk0sKVayio7VUSpLLSrOzM9TslIyUqoFAFyivEQfAAAA";
const FIREBASE_APP_NAME_HASH: &str = "R1dAH9Ui7M-ynoznwBdw01tLxhI";
const FIREBASE_INFO: &str = "g4IHbGFOdmkToOhBO1boBVxFgO7Wuhk";
const FIREBASE_OS_VERSION: &str = "36";
const FIREBASE_TARGET_SDK: &str = "36";
const FIREBASE_CLIV: &str = "fcm-24.0.2";
const FIREBASE_GMS_VERSION: &str = "254932038";
const FIREBASE_DALVIK_UA: &str =
    "Dalvik/2.1.0 (Linux; U; Android 16; SM-S928N Build/BP4A.251205.006)";
const FIREBASE_GMS_UA: &str = "com.google.android.gms/254932038 (Linux; U; Android 16; ko_KR; SM-S928N; Build/BP4A.251205.006; Cronet/144.0.7500.8)";

const APP_ID_MAX_AGE: Duration = Duration::from_secs(10 * 60 * 60);
const APP_ID_SETTLE: Duration = Duration::from_secs(5);

fn kst_offset() -> FixedOffset {
    FixedOffset::east_opt(9 * 3600).expect("valid KST offset")
}

fn today_kst(now: SystemTime) -> String {
    let dt: chrono::DateTime<Utc> = now.into();
    dt.with_timezone(&kst_offset())
        .format("%Y-%m-%d")
        .to_string()
}

fn normalize_dc_list_time_with_today(value: &str, today: &str) -> String {
    let s = value.trim();
    if s.is_empty() {
        return String::new();
    }
    // 오늘 올라온 글은 앱 API가 "16:26"처럼 시각만 준다.
    if let Some((hour, minute)) = s.split_once(':') {
        if !hour.is_empty()
            && hour.len() <= 2
            && minute.len() == 2
            && hour.chars().all(|c| c.is_ascii_digit())
            && minute.chars().all(|c| c.is_ascii_digit())
        {
            return format!("{} {:0>2}:{}:00", today, hour, minute);
        }
    }
    crate::adapters::format_post_time(s)
}

fn normalize_dc_list_time(value: &str) -> String {
    let today = today_kst(SystemTime::now());
    normalize_dc_list_time_with_today(value, &today)
}

fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "lt" => return Some("<".to_string()),
        "gt" => return Some(">".to_string()),
        "amp" => return Some("&".to_string()),
        "quot" => return Some("\"".to_string()),
        "apos" => return Some("'".to_string()),
        "nbsp" => return Some("\u{00a0}".to_string()),
        _ => {}
    }
    let value = if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
        u32::from_str_radix(hex, 16).ok()?
    } else if let Some(dec) = entity.strip_prefix('#') {
        dec.parse::<u32>().ok()?
    } else {
        return None;
    };
    char::from_u32(value).map(|c| c.to_string())
}

fn decode_html_entities(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(semi) = after.find(';').filter(|&i| i <= 10) {
            let entity = &after[..semi];
            if let Some(decoded) = decode_entity(entity) {
                out.push_str(&decoded);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn html_attr(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn json_first(value: &Value) -> Option<&Value> {
    match value {
        Value::Array(items) => items.first(),
        other => Some(other),
    }
}

fn json_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn json_i32(value: &Value, key: &str) -> i32 {
    match value.get(key) {
        Some(Value::Number(n)) => n.as_i64().unwrap_or(0) as i32,
        Some(Value::String(s)) => s.trim().parse::<i32>().unwrap_or(0),
        _ => 0,
    }
}

fn json_u32(value: &Value, key: &str) -> u32 {
    match value.get(key) {
        Some(Value::Number(n)) => n.as_u64().unwrap_or(0) as u32,
        Some(Value::String(s)) => s.trim().parse::<u32>().unwrap_or(0),
        _ => 0,
    }
}

fn json_error_cause(value: &Value) -> Option<String> {
    let obj = json_first(value)?;
    if obj.get("result").and_then(Value::as_bool) == Some(false) {
        return Some(
            obj.get("cause")
                .and_then(Value::as_str)
                .unwrap_or("DCInside 요청이 거부되었습니다.")
                .to_string(),
        );
    }
    if obj.get("refresh_join").and_then(Value::as_bool) == Some(true) {
        return Some("certification".to_string());
    }
    None
}

#[derive(Clone, Default)]
struct DcAuthState {
    app_id: Option<String>,
    app_id_issued_at: Option<Instant>,
    client_token: Option<String>,
}

static AUTH_STATE: OnceLock<Mutex<DcAuthState>> = OnceLock::new();

fn auth_state() -> &'static Mutex<DcAuthState> {
    AUTH_STATE.get_or_init(|| Mutex::new(DcAuthState::default()))
}

pub async fn reset_auth_cache() {
    let mut state = auth_state().lock().await;
    *state = DcAuthState::default();
}

fn random_bytes(mut seed: u64, len: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        out.push((seed & 0xff) as u8);
    }
    out
}

fn random_seed() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    nanos ^ ((std::process::id() as u64) << 32) ^ 0x9e37_79b9_7f4a_7c15
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn proto_varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    while value >= 0x80 {
        bytes.push(((value & 0x7f) as u8) | 0x80);
        value >>= 7;
    }
    bytes.push(value as u8);
    bytes
}

fn proto_varint_field(field: u32, value: u64) -> Vec<u8> {
    let mut out = proto_varint((field as u64) << 3);
    out.extend(proto_varint(value));
    out
}

fn proto_bool_field(field: u32, value: bool) -> Vec<u8> {
    proto_varint_field(field, u64::from(value))
}

fn proto_bytes_field(field: u32, value: &[u8]) -> Vec<u8> {
    let mut out = proto_varint(((field as u64) << 3) | 2);
    out.extend(proto_varint(value.len() as u64));
    out.extend_from_slice(value);
    out
}

fn proto_str_field(field: u32, value: &str) -> Vec<u8> {
    proto_bytes_field(field, value.as_bytes())
}

fn create_checkin_request() -> Vec<u8> {
    let fingerprint =
        "samsung/e2sxxx/e2s:16/BP4A.251205.006/S928NKSU5AYE1:user/release-keys";
    let device_code = "e2s";
    let model = "SM-S928N";
    let brand = "samsung";
    let now_ms = now_millis();
    let seed = random_seed();
    let random_hex: String = random_bytes(seed, 6)
        .into_iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let random_digits: String = random_bytes(seed ^ 0x1234_5678_9abc_def0, 14)
        .into_iter()
        .map(|b| char::from(b'0' + (b % 10)))
        .collect();

    let mut build = Vec::new();
    build.extend(proto_str_field(1, fingerprint));
    build.extend(proto_str_field(2, device_code));
    build.extend(proto_bool_field(3, false));
    build.extend(proto_str_field(4, fingerprint));
    build.extend(proto_str_field(6, brand));
    build.extend(proto_varint_field(7, now_ms));
    build.extend(proto_str_field(9, device_code));
    build.extend(proto_varint_field(10, 36));
    build.extend(proto_str_field(11, model));
    build.extend(proto_str_field(12, brand));
    build.extend(proto_str_field(13, device_code));

    let mut checkin = Vec::new();
    checkin.extend(proto_bytes_field(1, &build));
    checkin.extend(proto_varint_field(2, 0));
    checkin.extend(proto_str_field(8, "WIFI::"));

    let mut request = Vec::new();
    request.extend(proto_varint_field(1, 0));
    request.extend(proto_varint_field(2, 0));
    request.extend(proto_varint_field(3, 3));
    request.extend(proto_bytes_field(4, &checkin));
    request.extend(proto_str_field(5, model));
    request.extend(proto_str_field(6, "ko_KR"));
    request.extend(proto_varint_field(
        7,
        now_ms * 1000 + u64::from(seed % 1000),
    ));
    request.extend(proto_str_field(9, &random_hex));
    request.extend(proto_str_field(10, &random_digits));
    request.extend(proto_str_field(12, "Asia/Seoul"));
    request.extend(proto_varint_field(14, 3));
    request.extend(proto_str_field(15, "71Q6Rn2DDZl1zPDVaaeEHItd"));
    request.extend(proto_str_field(19, "wifi"));
    request.extend(proto_varint_field(20, 0));
    request.extend(proto_varint_field(22, 0));
    request
}

struct ProtoField<'a> {
    number: u32,
    wire: u8,
    data: &'a [u8],
}

fn read_proto_varint(bytes: &[u8], start: usize) -> Option<(u64, usize)> {
    let mut result = 0u64;
    let mut shift = 0u32;
    let mut offset = start;
    while offset < bytes.len() && shift < 64 {
        let byte = bytes[offset];
        offset += 1;
        result |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some((result, offset));
        }
        shift += 7;
    }
    None
}

fn parse_proto_fields(bytes: &[u8]) -> Option<Vec<ProtoField<'_>>> {
    let mut fields = Vec::new();
    let mut offset = 0usize;
    while offset < bytes.len() {
        let (key, next) = read_proto_varint(bytes, offset)?;
        offset = next;
        let number = (key >> 3) as u32;
        let wire = (key & 0x07) as u8;
        match wire {
            0 => {
                let (_, next) = read_proto_varint(bytes, offset)?;
                fields.push(ProtoField {
                    number,
                    wire,
                    data: &bytes[offset..next],
                });
                offset = next;
            }
            1 => {
                let end = offset.checked_add(8)?;
                if end > bytes.len() {
                    return None;
                }
                fields.push(ProtoField {
                    number,
                    wire,
                    data: &bytes[offset..end],
                });
                offset = end;
            }
            2 => {
                let (length, next) = read_proto_varint(bytes, offset)?;
                let end = next.checked_add(length as usize)?;
                if end > bytes.len() {
                    return None;
                }
                fields.push(ProtoField {
                    number,
                    wire,
                    data: &bytes[next..end],
                });
                offset = end;
            }
            5 => {
                let end = offset.checked_add(4)?;
                if end > bytes.len() {
                    return None;
                }
                fields.push(ProtoField {
                    number,
                    wire,
                    data: &bytes[offset..end],
                });
                offset = end;
            }
            _ => return None,
        }
    }
    Some(fields)
}

fn read_fixed64_le(bytes: &[u8]) -> Option<u64> {
    let arr: [u8; 8] = bytes.get(..8)?.try_into().ok()?;
    Some(u64::from_le_bytes(arr))
}

fn parse_checkin_credentials(bytes: &[u8]) -> Result<(u64, u64), String> {
    let fields =
        parse_proto_fields(bytes).ok_or_else(|| "Google checkin 응답을 해석하지 못했습니다.".to_string())?;
    let android_id = fields
        .iter()
        .find(|field| field.number == 7 && field.wire == 1)
        .and_then(|field| read_fixed64_le(field.data))
        .ok_or_else(|| "Google checkin 응답에 android_id가 없습니다.".to_string())?;
    let security_token = fields
        .iter()
        .find(|field| field.number == 8 && field.wire == 1)
        .and_then(|field| read_fixed64_le(field.data))
        .ok_or_else(|| "Google checkin 응답에 security_token이 없습니다.".to_string())?;
    Ok((android_id, security_token))
}

fn app_client() -> Result<reqwest::Client, String> {
    let mut headers = HeaderMap::new();
    headers.insert(USER_AGENT, HeaderValue::from_static(APP_UA));
    headers.insert(REFERER, HeaderValue::from_static(APP_REFERER));
    reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())
}

async fn issue_checkin_credentials() -> Result<(u64, u64), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;
    let response = client
        .post("https://android.clients.google.com/checkin")
        .header(USER_AGENT, APP_UA)
        .header(REFERER, APP_REFERER)
        .header(CONTENT_TYPE, "application/x-protobuf")
        .body(create_checkin_request())
        .send()
        .await
        .map_err(|e| format!("DCInside 기기 인증 요청 실패: {e}"))?;
    let status = response.status();
    let bytes = response.bytes().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "DCInside 기기 인증 실패 (Google checkin HTTP {})",
            status.as_u16()
        ));
    }
    parse_checkin_credentials(&bytes)
}

async fn issue_client_token() -> Result<String, String> {
    let (android_id, security_token) = issue_checkin_credentials().await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(15))
        .build()
        .map_err(|e| e.to_string())?;

    let firebase_body = format!(
        r#"{{"appId":"{}","authVersion":"FIS_v2","sdkVersion":"{}"}}"#,
        FIREBASE_APP_ID, FIREBASE_INSTALLATIONS_SDK
    );
    let firebase_response = client
        .post(format!(
            "https://firebaseinstallations.googleapis.com/v1/projects/{}/installations",
            FIREBASE_PROJECT_ID
        ))
        .header(CONTENT_TYPE, "application/json")
        .header("X-Android-Package", APP_PACKAGE)
        .header("X-Android-Cert", FIREBASE_CERT)
        .header("x-firebase-client", FIREBASE_CLIENT)
        .header("x-goog-api-key", FIREBASE_API_KEY)
        .header(USER_AGENT, FIREBASE_DALVIK_UA)
        .body(firebase_body)
        .send()
        .await
        .map_err(|e| format!("DCInside Firebase 인증 요청 실패: {e}"))?;
    let firebase_text = firebase_response.text().await.map_err(|e| e.to_string())?;
    let firebase_json: Value = serde_json::from_str(&firebase_text)
        .map_err(|_| "DCInside Firebase 응답을 해석하지 못했습니다.".to_string())?;
    let fid = json_str(&firebase_json, "fid")
        .ok_or_else(|| "DCInside Firebase 응답에 fid가 없습니다.".to_string())?
        .to_string();
    let auth_token = firebase_json
        .get("authToken")
        .and_then(|value| json_str(value, "token"))
        .ok_or_else(|| "DCInside Firebase 응답에 인증 토큰이 없습니다.".to_string())?
        .to_string();

    let form = {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (key, value) in [
            ("X-subtype", FIREBASE_SENDER.to_string()),
            ("sender", FIREBASE_SENDER.to_string()),
            ("X-scope", "*".to_string()),
            ("X-app_ver", APP_VERSION_CODE.to_string()),
            ("X-osv", FIREBASE_OS_VERSION.to_string()),
            ("X-cliv", FIREBASE_CLIV.to_string()),
            ("X-gmsv", FIREBASE_GMS_VERSION.to_string()),
            ("X-appid", fid.clone()),
            ("X-Goog-Firebase-Installations-Auth", auth_token),
            ("X-gmp_app_id", FIREBASE_APP_ID.to_string()),
            ("X-firebase-app-name-hash", FIREBASE_APP_NAME_HASH.to_string()),
            ("X-app_ver_name", APP_VERSION_NAME.to_string()),
            ("app", APP_PACKAGE.to_string()),
            ("device", android_id.to_string()),
            ("app_ver", APP_VERSION_CODE.to_string()),
            ("info", FIREBASE_INFO.to_string()),
            ("gcm_ver", FIREBASE_GMS_VERSION.to_string()),
            ("plat", "0".to_string()),
            ("cert", FIREBASE_CERT.to_string()),
            ("target_ver", FIREBASE_TARGET_SDK.to_string()),
        ] {
            serializer.append_pair(key, &value);
        }
        serializer.finish()
    };

    let gcm_response = client
        .post("https://android.apis.google.com/c2dm/register3")
        .header(
            "Authorization",
            format!("AidLogin {android_id}:{security_token}"),
        )
        .header("app", APP_PACKAGE)
        .header("gcm_ver", FIREBASE_GMS_VERSION)
        .header("app_ver", APP_VERSION_CODE)
        .header(USER_AGENT, FIREBASE_GMS_UA)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(form)
        .send()
        .await
        .map_err(|e| format!("DCInside 푸시 토큰 요청 실패: {e}"))?;
    let status = gcm_response.status();
    let text = gcm_response.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        return Err(format!(
            "DCInside 푸시 토큰 발급 실패 (HTTP {})",
            status.as_u16()
        ));
    }
    url::form_urlencoded::parse(text.as_bytes())
        .find(|(key, _)| key == "token")
        .map(|(_, value)| value.into_owned())
        .filter(|token| !token.is_empty())
        .ok_or_else(|| "DCInside 푸시 토큰 응답에 token이 없습니다.".to_string())
}

async fn request_app_id(client_token: &str) -> Result<String, String> {
    let client = app_client()?;
    let check_response = client
        .get("https://json2.dcinside.com/json0/app_check_A_rina_one_new.php")
        .send()
        .await
        .map_err(|e| format!("DCInside 앱 확인 요청 실패: {e}"))?;
    let check_text = check_response.text().await.map_err(|e| e.to_string())?;
    let check_json: Value = serde_json::from_str(&check_text)
        .map_err(|_| "DCInside 앱 확인 응답을 해석하지 못했습니다.".to_string())?;
    let check = json_first(&check_json)
        .ok_or_else(|| "DCInside 앱 확인 응답이 비어 있습니다.".to_string())?;
    let date = json_str(check, "date")
        .ok_or_else(|| "DCInside 앱 확인 응답에 date가 없습니다.".to_string())?;

    let mut hasher = Sha256::new();
    hasher.update(format!("dcArdchk_{date}").as_bytes());
    let value_token: String = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();

    let response = client
        .post("https://msign.dcinside.com/auth/mobile_app_verification")
        .form(&[
            ("value_token", value_token.as_str()),
            ("signature", APP_SIGNATURE),
            ("pkg", APP_PACKAGE),
            ("vCode", APP_VERSION_CODE),
            ("vName", APP_VERSION_NAME),
            ("client_token", client_token),
        ])
        .send()
        .await
        .map_err(|e| format!("DCInside app_id 요청 실패: {e}"))?;
    let status = response.status();
    let text = response.text().await.map_err(|e| e.to_string())?;
    let json: Value = serde_json::from_str(&text).map_err(|_| {
        if text.contains("Just a moment") || text.contains("Attention Required") {
            "DCInside 인증 서버가 요청을 차단했습니다.".to_string()
        } else {
            format!("DCInside app_id 응답을 해석하지 못했습니다. (HTTP {})", status.as_u16())
        }
    })?;
    json_str(&json, "app_id")
        .map(str::to_string)
        .ok_or_else(|| "DCInside app_id 발급에 실패했습니다.".to_string())
}

async fn ensure_app_id(force_refresh: bool) -> Result<String, String> {
    let mut state = auth_state().lock().await;
    if force_refresh {
        if let (Some(app_id), Some(issued_at)) =
            (state.app_id.as_ref(), state.app_id_issued_at.as_ref())
        {
            let age = issued_at.elapsed();
            if age < APP_ID_SETTLE {
                // 갓 발급한 app_id가 서버에 반영될 시간을 조금 기다린 뒤 같은 값을 다시 쓴다.
                let wait = APP_ID_SETTLE - age;
                let existing = app_id.clone();
                drop(state);
                tokio::time::sleep(wait).await;
                return Ok(existing);
            }
        }
        state.app_id = None;
        state.app_id_issued_at = None;
    } else if let (Some(app_id), Some(issued_at)) =
        (state.app_id.as_ref(), state.app_id_issued_at.as_ref())
    {
        if issued_at.elapsed() < APP_ID_MAX_AGE {
            return Ok(app_id.clone());
        }
        state.app_id = None;
        state.app_id_issued_at = None;
    }

    issue_and_store(&mut state).await
}

async fn issue_and_store(state: &mut DcAuthState) -> Result<String, String> {
    let client_token = if let Some(token) = state.client_token.clone() {
        token
    } else {
        let token = issue_client_token().await?;
        state.client_token = Some(token.clone());
        token
    };
    match request_app_id(&client_token).await {
        Ok(app_id) => {
            state.app_id = Some(app_id.clone());
            state.app_id_issued_at = Some(Instant::now());
            Ok(app_id)
        }
        Err(first_error) => {
            // 저장해 둔 client_token이 만료됐을 수 있으므로 새 기기 토큰으로 한 번 더 시도한다.
            let fresh_token = issue_client_token().await?;
            state.client_token = Some(fresh_token.clone());
            let app_id = request_app_id(&fresh_token)
                .await
                .map_err(|second_error| format!("{first_error} / {second_error}"))?;
            state.app_id = Some(app_id.clone());
            state.app_id_issued_at = Some(Instant::now());
            Ok(app_id)
        }
    }
}

async fn request_app_api(path: &str, params: &[(&str, String)]) -> Result<Value, String> {
    let app_id = ensure_app_id(false).await?;
    let mut target = url::Url::parse(&format!("http://app.dcinside.com{path}"))
        .map_err(|e| e.to_string())?;
    {
        let mut query = target.query_pairs_mut();
        query.append_pair("app_id", &app_id);
        for (key, value) in params {
            query.append_pair(key, value);
        }
    }
    let hash = base64::engine::general_purpose::STANDARD.encode(target.as_str().as_bytes());
    let mut redirect =
        url::Url::parse("http://app.dcinside.com/api/redirect.php").map_err(|e| e.to_string())?;
    redirect.query_pairs_mut().append_pair("hash", &hash);
    let client = app_client()?;
    let response = client
        .get(redirect)
        .send()
        .await
        .map_err(|e| format!("DCInside 앱 API 연결 실패: {e}"))?;
    let status = response.status();
    let text = response.text().await.map_err(|e| e.to_string())?;
    if !status.is_success() {
        if text.contains("Just a moment") || text.contains("Attention Required") {
            return Err("DCInside 서버가 요청을 차단했습니다.".to_string());
        }
        return Err(format!("DCInside 앱 API 오류 (HTTP {})", status.as_u16()));
    }
    serde_json::from_str(&text).map_err(|_| {
        if text.contains("Just a moment") || text.contains("Attention Required") {
            "DCInside 서버가 요청을 차단했습니다.".to_string()
        } else {
            "DCInside 앱 API 응답을 해석하지 못했습니다.".to_string()
        }
    })
}

async fn app_api_get(path: &str, params: &[(&str, String)]) -> Result<Value, String> {
    let mut retried_certification = false;
    loop {
        let value = request_app_api(path, params).await?;
        match json_error_cause(&value) {
            None => return Ok(value),
            Some(cause) if cause == "certification" && !retried_certification => {
                retried_certification = true;
                ensure_app_id(true).await?;
            }
            Some(cause) if cause == "certification" => {
                return Err("DCInside 앱 인증이 만료되었습니다. 잠시 후 다시 시도해 주세요.".to_string());
            }
            Some(cause) => return Err(format!("DCInside 오류: {cause}")),
        }
    }
}

fn dc_public_post_url(board_id: &str, post_id: &str, is_minor: bool) -> String {
    if is_minor {
        format!("https://gall.dcinside.com/mgallery/board/view/?id={board_id}&no={post_id}")
    } else {
        format!("https://gall.dcinside.com/board/view/?id={board_id}&no={post_id}")
    }
}

pub async fn fetch_dc_posts(
    board: &BoardSubscription,
    page: u32,
    concept_only: bool,
    head_id: Option<&str>,
) -> Result<Vec<PostSummary>, String> {
    let mut params = vec![
        ("id", board.board_id.clone()),
        ("page", page.max(1).to_string()),
    ];
    if concept_only {
        params.push(("recommend", "1".to_string()));
    }
    if let Some(head) = head_id.filter(|head| !head.trim().is_empty()) {
        params.push(("headid", head.trim().to_string()));
    }
    let value = app_api_get("/api/gall_list_new.php", &params).await?;
    let obj = json_first(&value).unwrap_or(&value);
    let items = obj
        .get("gall_list")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let is_minor = board.is_minor_gallery.unwrap_or(false);
    let mut posts = Vec::with_capacity(items.len());
    for item in items {
        let Some(no) = json_str(&item, "no") else {
            continue;
        };
        if no.is_empty() || !no.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let title = decode_html_entities(json_str(&item, "subject").unwrap_or(""));
        let author = json_str(&item, "name")
            .or_else(|| json_str(&item, "user_id"))
            .unwrap_or("익명")
            .to_string();
        let created_at = normalize_dc_list_time(json_str(&item, "date_time").unwrap_or(""));
        posts.push(PostSummary {
            id: no.to_string(),
            source: SourceSite::Dcinside,
            board_id: board.board_id.clone(),
            board_name: board.board_name.clone(),
            title,
            author,
            created_at,
            comment_count: json_u32(&item, "total_comment"),
            recommend_count: json_i32(&item, "recommend"),
            original_url: dc_public_post_url(&board.board_id, no, is_minor),
            is_notice: Some(false),
        });
    }
    Ok(posts)
}

pub async fn dc_board_heads(board_id: &str) -> Result<Vec<DcBoardHead>, String> {
    let value = app_api_get(
        "/api/gall_list_new.php",
        &[
            ("id", board_id.to_string()),
            ("page", "1".to_string()),
        ],
    )
    .await?;
    let obj = json_first(&value).unwrap_or(&value);
    let Some(info) = obj
        .get("gall_info")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
    else {
        return Ok(Vec::new());
    };
    let mut heads = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if let Some(items) = info.get("head_text").and_then(Value::as_array) {
        for item in items {
            let Some(no) = json_str(item, "no") else {
                continue;
            };
            if !no.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            let name = decode_html_entities(json_str(item, "name").unwrap_or(no));
            if seen.insert(no.to_string()) {
                heads.push(DcBoardHead {
                    id: no.to_string(),
                    name,
                });
            }
        }
    }
    Ok(heads)
}

pub struct DcView {
    pub title: String,
    pub author: String,
    pub created_at: String,
    pub comment_count: Option<u32>,
    pub recommend_count: i32,
    pub content_html: String,
}

pub async fn fetch_dc_view(board_id: &str, post_id: &str) -> Result<DcView, String> {
    let value = app_api_get(
        "/api/gall_view_new.php",
        &[
            ("id", board_id.to_string()),
            ("no", post_id.to_string()),
        ],
    )
    .await?;
    let obj = json_first(&value).unwrap_or(&value);
    let info = obj.get("view_info").unwrap_or(obj);
    let main = obj.get("view_main").unwrap_or(obj);
    let memo = json_str(main, "memo")
        .or_else(|| json_str(info, "memo"))
        .unwrap_or("");
    if memo.is_empty() && info.get("subject").is_none() {
        return Err("DCInside 본문을 찾지 못했습니다.".to_string());
    }
    let content_html = decode_html_entities(memo);
    let comment_count = info.get("total_comment").and_then(|v| match v {
        Value::Number(n) => n.as_u64().map(|n| n as u32),
        Value::String(s) => s.trim().parse::<u32>().ok(),
        _ => None,
    });
    let created_at = json_str(info, "date_time")
        .map(crate::adapters::format_post_time)
        .unwrap_or_default();
    Ok(DcView {
        title: decode_html_entities(json_str(info, "subject").unwrap_or("")),
        author: json_str(info, "name")
            .or_else(|| json_str(info, "user_id"))
            .unwrap_or("익명")
            .to_string(),
        created_at,
        comment_count,
        recommend_count: json_i32(main, "recommend"),
        content_html,
    })
}

fn comment_content_html(item: &Value) -> String {
    let mut html = decode_html_entities(json_str(item, "comment_memo").unwrap_or(""));
    if html.contains('\n') {
        html = html.replace('\n', "<br>");
    }
    if let Some(mention) = item.get("mention") {
        if let Some(name) = json_str(mention, "name") {
            html = format!("<span class=\"mention\">@{}</span> {}", html_attr(name), html);
        }
    }
    if let Some(dccon) = json_str(item, "dccon") {
        let mut img = format!("<img src=\"{}\" alt=\"디시콘\"", html_attr(dccon));
        if let Some(mp4) = json_str(item, "dccon_mp4") {
            img.push_str(&format!(" data-mp4=\"{}\"", html_attr(mp4)));
        }
        img.push('>');
        html.push_str(&img);
    }
    html
}

pub async fn fetch_dc_comments(board_id: &str, post_id: &str) -> Result<Vec<Comment>, String> {
    let mut comments = Vec::new();
    let mut page = 1u32;
    loop {
        let value = app_api_get(
            "/api/comment_new.php",
            &[
                ("id", board_id.to_string()),
                ("no", post_id.to_string()),
                ("re_page", page.to_string()),
            ],
        )
        .await?;
        let obj = json_first(&value).unwrap_or(&value);
        let items = obj
            .get("comment_list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if items.is_empty() {
            break;
        }
        for item in items {
            let content_html = comment_content_html(&item);
            if content_html.trim().is_empty() {
                continue;
            }
            let id = json_str(&item, "comment_no")
                .map(str::to_string)
                .unwrap_or_default();
            let author = json_str(&item, "name")
                .or_else(|| json_str(&item, "user_id"))
                .unwrap_or("익명")
                .to_string();
            let created_at = json_str(&item, "date_time")
                .map(crate::adapters::format_post_time)
                .unwrap_or_default();
            let depth = if item
                .get("under_step")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                1
            } else {
                0
            };
            comments.push(Comment {
                id,
                author,
                content_html,
                created_at,
                depth,
            });
        }
        let total_page = obj.get("total_page").and_then(|value| match value {
            Value::Number(n) => n.as_u64().map(|n| n as u32),
            Value::String(s) => s.trim().parse::<u32>().ok(),
            _ => None,
        }).unwrap_or(page);
        // 댓글 수가 매우 많은 글에서 요청이 폭주하지 않도록 최대 10페이지까지만 읽는다.
        if page >= total_page || page >= 10 {
            break;
        }
        page += 1;
    }
    Ok(comments)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dc_list_times() {
        assert_eq!(
            normalize_dc_list_time_with_today("16:26", "2026-12-29"),
            "2026-12-29 16:26:00"
        );
        assert_eq!(
            normalize_dc_list_time_with_today("2026.12.27", "2026-12-29"),
            "2026-12-27 00:00:00"
        );
    }

    #[test]
    fn decodes_html_entities() {
        assert_eq!(
            decode_html_entities("&lt;p&gt;A &amp; B &quot;C&quot; &#39;D&#39;&lt;/p&gt;"),
            "<p>A & B \"C\" 'D'</p>"
        );
        assert_eq!(decode_html_entities("a &unknown; b"), "a &unknown; b");
    }

    #[test]
    fn parses_dc_app_list_and_heads() {
        let value: Value = serde_json::from_str(
            r#"[{"gall_info":[{"gall_title":"테스트","head_text":[{"no":"0","name":"일반"},{"no":"70","name":"창작"}]}],"gall_list":[{"no":"123","subject":"제목 &lt;&lt;","name":"작성자","date_time":"16:26","total_comment":"3","recommend":"5"}]}]"#,
        )
        .unwrap();
        let obj = json_first(&value).unwrap();
        let info = obj["gall_info"][0].clone();
        let heads: Vec<_> = info["head_text"]
            .as_array()
            .unwrap()
            .iter()
            .map(|h| (json_str(h, "no").unwrap(), json_str(h, "name").unwrap()))
            .collect();
        assert_eq!(heads[0], ("0", "일반"));
        assert_eq!(heads[1], ("70", "창작"));
        let item = &obj["gall_list"][0];
        assert_eq!(json_u32(item, "total_comment"), 3);
        assert_eq!(json_i32(item, "recommend"), 5);
        assert_eq!(decode_html_entities(json_str(item, "subject").unwrap()), "제목 <<");
    }

    #[test]
    fn parses_dc_app_comments() {
        let value: Value = serde_json::from_str(
            r#"[{"total_comment":"2","total_page":"1","comment_list":[{"comment_no":"1","name":"a","comment_memo":"안녕","date_time":"2026.12.29 16:26"},{"comment_no":"2","name":"b","comment_memo":"답글","date_time":"2026.12.29 16:27","under_step":true,"dccon":"https://dcimg5.dcinside.com/dccon.php?no=1"}]}]"#,
        )
        .unwrap();
        let obj = json_first(&value).unwrap();
        let items = obj["comment_list"].as_array().unwrap();
        assert_eq!(comment_content_html(&items[0]), "안녕");
        let reply = comment_content_html(&items[1]);
        assert!(reply.contains("답글"));
        assert!(reply.contains("<img src=\"https://dcimg5.dcinside.com/dccon.php?no=1\""));
        assert_eq!(items[1]["under_step"].as_bool(), Some(true));
    }

    #[test]
    fn parses_checkin_protobuf_fixed64_fields() {
        let mut bytes = Vec::new();
        bytes.extend(proto_varint((7 << 3) | 1));
        bytes.extend(12345u64.to_le_bytes());
        bytes.extend(proto_varint((8 << 3) | 1));
        bytes.extend(67890u64.to_le_bytes());
        let (android_id, security_token) = parse_checkin_credentials(&bytes).unwrap();
        assert_eq!(android_id, 12345);
        assert_eq!(security_token, 67890);
    }

    #[tokio::test]
    #[ignore]
    async fn live_dc_app_smoke() {
        let board = BoardSubscription {
            id: "test".to_string(),
            source: SourceSite::Dcinside,
            board_id: "programming".to_string(),
            board_name: "프로그래밍".to_string(),
            is_minor_gallery: Some(false),
            concept_only: None,
            folder: None,
        };
        let posts = fetch_dc_posts(&board, 1, false, None).await.unwrap();
        eprintln!("live posts {}", posts.len());
        assert!(!posts.is_empty());
        let view = fetch_dc_view("programming", &posts[0].id).await.unwrap();
        eprintln!(
            "live view title={} content_len={} comments={}",
            view.title,
            view.content_html.len(),
            view.comment_count.unwrap_or(0)
        );
        let comments = fetch_dc_comments("programming", &posts[0].id)
            .await
            .unwrap();
        eprintln!("live comments {}", comments.len());
        let heads = dc_board_heads("lobotomycorporation").await.unwrap();
        eprintln!("live heads {}", heads.len());
        assert!(!heads.is_empty());
    }

    #[test]
    fn checkin_request_contains_expected_fields() {
        let request = create_checkin_request();
        let fields = parse_proto_fields(&request).unwrap();
        assert!(fields.iter().any(|f| f.number == 4 && f.wire == 2));
        assert!(fields.iter().any(|f| f.number == 5 && f.wire == 2));
        assert!(fields.iter().any(|f| f.number == 15 && f.wire == 2));
    }
}
