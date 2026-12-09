use crate::{ea_crypto, ea_lsx, settings};
use rand::RngCore;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const CREATE_NO_WINDOW: u32 = 0x08000000;
const CLIENT_ID: &str = "JUNO_PC_CLIENT";
const CLIENT_SECRET: &str = "4mRLtYMb6vq9qglomWEaT4ChxsXWcyqbQpuBNfMPOYOiDmYYQmjuaBsF2Zp0RyVeWkfqhE9TuGgAw7te";
const REDIRECT_URI: &str = "qrc:///html/login_successful.html";
const TOKEN_ENDPOINT: &str = "https://accounts.ea.com/connect/token";
const AUTH_ENDPOINT: &str = "https://accounts.ea.com/connect/auth";
const IDENTITY_ENDPOINT: &str = "https://gateway.ea.com/proxy/identity/pids/me/personas";

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EaAccount {
    pub account_id: String,
    pub player_name: String,
    pub persona_id: String,
    pub user_id: String,
    #[serde(default)]
    pub country: String,
    #[serde(default)]
    pub remid: String,
    #[serde(default)]
    pub sid: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default)]
    pub expires_at: u64,
    #[serde(default)]
    pub login_at: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct EaStore {
    #[serde(default)]
    active_account_id: Option<String>,
    #[serde(default)]
    accounts: Vec<EaAccount>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn new_uuid() -> String {
    let mut b = [0u8; 16];
    rand::thread_rng().fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    )
}

fn ea_store_path() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|d| d.join("fold-launcher").join("ea-accounts.json"))
}

fn load_store() -> EaStore {
    let Some(path) = ea_store_path() else {
        return EaStore::default();
    };
    let Ok(raw) = fs::read_to_string(&path) else {
        return EaStore::default();
    };
    serde_json::from_str::<EaStore>(raw.trim_start_matches('\u{feff}')).unwrap_or_default()
}

fn save_store(store: &EaStore) -> Result<(), String> {
    let path = ea_store_path().ok_or_else(|| "找不到 EA 账户存储目录".to_string())?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_string_pretty(store).map_err(|e| e.to_string())?;
    fs::write(&tmp, body).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(())
}

fn active_account(store: &EaStore) -> Option<EaAccount> {
    if let Some(id) = store.active_account_id.as_deref() {
        if let Some(acc) = store.accounts.iter().find(|a| a.account_id == id) {
            return Some(acc.clone());
        }
    }
    store.accounts.first().cloned()
}

pub fn status() -> Value {
    let store = load_store();
    let now = now_ms();
    let accounts_json: Vec<Value> = store
        .accounts
        .iter()
        .map(|a| {
            let logged = !a.access_token.is_empty() || !a.refresh_token.is_empty();
            let expired = !logged || (a.expires_at > 0 && a.expires_at <= now);
            json!({
                "accountId": a.account_id,
                "playerName": if a.player_name.is_empty() { "Pilot" } else { &a.player_name },
                "userId": if a.user_id.is_empty() { "—" } else { &a.user_id },
                "personaId": a.persona_id,
                "loggedIn": logged,
                "expired": expired,
                "expiresAt": a.expires_at,
                "loginAt": a.login_at,
                "country": if a.country.is_empty() { "CN" } else { &a.country }
            })
        })
        .collect();

    if let Some(acc) = active_account(&store) {
        let logged = !acc.access_token.is_empty() || !acc.refresh_token.is_empty();
        let expired = !logged || (acc.expires_at > 0 && acc.expires_at <= now);
        return json!({
            "ok": true,
            "loggedIn": logged,
            "expired": expired,
            "accountId": acc.account_id,
            "playerName": if acc.player_name.is_empty() { "Pilot" } else { &acc.player_name },
            "personaId": acc.persona_id,
            "userId": if acc.user_id.is_empty() { "—" } else { &acc.user_id },
            "expiresAt": acc.expires_at,
            "loginAt": acc.login_at,
            "country": if acc.country.is_empty() { "CN" } else { &acc.country },
            "ownsGame": logged,
            "accounts": accounts_json
        });
    }

    json!({
        "ok": true,
        "loggedIn": false,
        "expired": false,
        "accountId": null,
        "accounts": [],
        "ownsGame": false
    })
}

fn upsert_account(account: EaAccount, activate: bool) -> Result<EaAccount, String> {
    let mut store = load_store();
    let mut next = account;
    if let Some(pos) = store.accounts.iter().position(|a| {
        (!next.account_id.is_empty() && a.account_id == next.account_id)
            || (!next.user_id.is_empty() && a.user_id == next.user_id)
    }) {
        next.account_id = store.accounts[pos].account_id.clone();
        store.accounts[pos] = next.clone();
    } else {
        if next.account_id.is_empty() {
            next.account_id = new_uuid();
        }
        store.accounts.push(next.clone());
    }
    if activate || store.active_account_id.as_deref().unwrap_or("").is_empty() {
        store.active_account_id = Some(next.account_id.clone());
    }
    save_store(&store)?;
    Ok(next)
}

fn read_set_cookies(headers: &reqwest::header::HeaderMap) -> (String, String) {
    let mut remid = String::new();
    let mut sid = String::new();
    for val in headers.get_all(reqwest::header::SET_COOKIE) {
        let Ok(s) = val.to_str() else { continue; };
        let pair = s.split(';').next().unwrap_or("");
        if let Some((k, v)) = pair.split_once('=') {
            let name = k.trim().to_ascii_lowercase();
            let v = v.trim();
            if name == "remid" && !v.is_empty() {
                remid = v.to_string();
            } else if name == "sid" && !v.is_empty() {
                sid = v.to_string();
            }
        }
    }
    (remid, sid)
}

async fn exchange_code(code: &str, code_verifier: &str) -> Result<(String, String, u64, String, String), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("网络客户端初始化失败：{e}"))?;

    let resp = client
        .post(TOKEN_ENDPOINT)
        .form(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", code_verifier),
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
            ("redirect_uri", REDIRECT_URI),
            ("token_format", "JWS"),
        ])
        .send()
        .await
        .map_err(|e| format!("连接 EA 换取令牌失败：{e}"))?;

    let status = resp.status();
    let (remid, sid) = read_set_cookies(resp.headers());
    let body: Value = resp
        .json()
        .await
        .map_err(|_| "EA 返回的令牌格式无效。".to_string())?;

    if !status.is_success() || body.get("error").is_some() {
        let msg = body
            .get("error_description")
            .or_else(|| body.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("EA 登录未完成，请重新登录。");
        return Err(msg.to_string());
    }

    let access_token = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "EA 未返回 access_token。".to_string())?
        .to_string();
    let refresh_token = body
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let expires_in = body.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(3600);
    let expires_at = now_ms() + expires_in * 1000;
    Ok((access_token, refresh_token, expires_at, remid, sid))
}

async fn refresh_token_req(refresh_tok: &str) -> Result<(String, String, u64, String, String), String> {
    if refresh_tok.is_empty() {
        return Err("EA 登录已过期，请重新登录。".into());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("网络客户端初始化失败：{e}"))?;

    let resp = client
        .post(TOKEN_ENDPOINT)
        .form(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh_tok),
            ("client_id", CLIENT_ID),
            ("client_secret", CLIENT_SECRET),
        ])
        .send()
        .await
        .map_err(|e| format!("刷新 EA 令牌失败：{e}"))?;

    let status = resp.status();
    let (remid, sid) = read_set_cookies(resp.headers());
    let body: Value = resp
        .json()
        .await
        .map_err(|_| "EA 刷新响应无效。".to_string())?;

    if !status.is_success() || body.get("error").is_some() {
        return Err("EA 登录已过期，请重新登录。".into());
    }

    let access_token = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "EA 未返回 access_token。".to_string())?
        .to_string();
    let next_refresh = body
        .get("refresh_token")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(refresh_tok)
        .to_string();
    let expires_in = body.get("expires_in").and_then(|v| v.as_u64()).unwrap_or(3600);
    Ok((access_token, next_refresh, now_ms() + expires_in * 1000, remid, sid))
}

async fn fetch_identity(access_token: &str) -> Result<(String, String, String), String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("网络客户端初始化失败：{e}"))?;

    let resp = client
        .get(IDENTITY_ENDPOINT)
        .header("X-Expand-Results", "true")
        .header("Authorization", format!("Bearer {access_token}"))
        .send()
        .await
        .map_err(|e| format!("读取 EA 账号信息失败：{e}"))?;

    if !resp.status().is_success() {
        return Err(format!("读取 EA 账号信息失败（HTTP {}）。", resp.status().as_u16()));
    }
    let json: Value = resp.json().await.map_err(|_| "EA 账号信息格式无效。".to_string())?;
    let personas = json.get("personas").and_then(|p| p.get("persona"));
    let list: Vec<&Value> = match personas {
        Some(Value::Array(arr)) => arr.iter().collect(),
        Some(obj @ Value::Object(_)) => vec![obj],
        _ => Vec::new(),
    };
    let persona = list
        .iter()
        .copied()
        .find(|item| item.get("namespaceName").and_then(|v| v.as_str()) == Some("cem_ea_id"))
        .or_else(|| list.first().copied())
        .ok_or_else(|| "EA 账号没有可用的玩家档案。".to_string())?;

    let player_name = persona
        .get("displayName")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let persona_id = match persona.get("personaId") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    let user_id = match persona.get("pidId") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    };
    Ok((player_name, persona_id, user_id))
}

fn create_auth_url() -> (String, String) {
    let mut verifier_bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut verifier_bytes);
    let code_verifier = ea_crypto::base64url(&verifier_bytes);
    let challenge_hash = Sha256::digest(code_verifier.as_bytes());
    let challenge = ea_crypto::base64url(&challenge_hash);

    let mut nonce_bytes = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut nonce_bytes);
    let nonce = i32::from_le_bytes(nonce_bytes).to_string();

    let mut u = url::Url::parse(AUTH_ENDPOINT).expect("valid auth endpoint");
    u.query_pairs_mut()
        .append_pair("client_id", CLIENT_ID)
        .append_pair("sbiod_enabled", "false")
        .append_pair("response_type", "code")
        .append_pair("locale", "en_US")
        .append_pair("pc_sign", &ea_crypto::create_pc_sign())
        .append_pair("nonce", &nonce)
        .append_pair("code_challenge_method", "S256")
        .append_pair("code_challenge", &challenge);
    (u.to_string(), code_verifier)
}

fn extract_callback_code(raw: &str) -> Option<Result<String, String>> {
    if !raw.to_ascii_lowercase().starts_with("qrc:") {
        return None;
    }
    let parsed = url::Url::parse(raw).ok()?;
    let path_lower = parsed.path().trim_start_matches('/').to_ascii_lowercase();
    let host_lower = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let is_cb = path_lower == "html/login_successful.html"
        || (host_lower == "html" && path_lower == "login_successful.html")
        || path_lower == "login_successful.html";
    if !is_cb {
        return None;
    }
    let mut pairs: HashMap<String, String> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if let Some(frag) = parsed.fragment() {
        for (k, v) in url::form_urlencoded::parse(frag.as_bytes()) {
            pairs.entry(k.into_owned()).or_insert_with(|| v.into_owned());
        }
    }
    if let Some(err) = pairs.get("error").or_else(|| pairs.get("error_code")) {
        return Some(Err(format!("EA 登录未完成：{err}")));
    }
    if let Some(code) = pairs.get("code") {
        if !code.is_empty() {
            return Some(Ok(code.clone()));
        }
    }
    Some(Err("EA 登录回调缺少授权码，请重试。".into()))
}

pub async fn login(app: AppHandle, reset: bool, account_id: String) -> Result<Value, String> {
    if ea_lsx::is_running() {
        return Err("请先退出游戏后再管理 EA 账号。".into());
    }
    if let Some(existing) = app.get_webview_window("ea-login") {
        let _ = existing.set_focus();
        return Err("EA 登录窗口已经打开，请在该窗口完成登录。".into());
    }

    let (auth_url, code_verifier) = create_auth_url();
    let parsed_url: url::Url = auth_url.parse().map_err(|e| format!("构造登录链接失败：{e}"))?;

    let (tx, rx) = tokio::sync::oneshot::channel::<Result<String, String>>();
    let tx_slot = Arc::new(Mutex::new(Some(tx)));
    let tx_nav = tx_slot.clone();
    let tx_close = tx_slot.clone();

    let mut builder = WebviewWindowBuilder::new(&app, "ea-login", WebviewUrl::External(parsed_url))
        .title("EA 登录")
        .inner_size(560.0, 780.0)
        .min_inner_size(420.0, 560.0)
        .center()
        .resizable(true)
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36")
        .on_navigation(move |url| {
            let s = url.as_str();
            if let Some(res) = extract_callback_code(s) {
                if let Some(sender) = tx_nav.lock().unwrap().take() {
                    let _ = sender.send(res);
                }
                return false;
            }
            true
        });

    if reset {
        builder = builder.incognito(true);
    }

    let win = builder
        .build()
        .map_err(|e| format!("无法打开 EA 登录窗口：{e}"))?;

    win.on_window_event(move |event| {
        if matches!(event, WindowEvent::CloseRequested { .. } | WindowEvent::Destroyed) {
            if let Some(sender) = tx_close.lock().unwrap().take() {
                let _ = sender.send(Err("EA 登录已取消。".into()));
            }
        }
    });

    let code_result = match tokio::time::timeout(Duration::from_secs(600), rx).await {
        Ok(Ok(res)) => res,
        Ok(Err(_)) => Err("EA 登录已取消。".into()),
        Err(_) => Err("EA 登录超时，请重新尝试。".into()),
    };

    if let Some(w) = app.get_webview_window("ea-login") {
        let _ = w.close();
    }

    let code = code_result?;
    let (access_token, refresh_token, expires_at, remid, sid) =
        exchange_code(&code, &code_verifier).await?;
    let (player_name, persona_id, user_id) = fetch_identity(&access_token).await?;
    if user_id.is_empty() {
        return Err("EA 未返回账号 ID，请重新登录。".into());
    }

    let saved = upsert_account(
        EaAccount {
            account_id,
            player_name,
            persona_id,
            user_id,
            country: "CN".into(),
            remid,
            sid,
            access_token,
            refresh_token,
            expires_at,
            login_at: format!("{}", now_ms()),
        },
        true,
    )?;

    let _ = saved;
    Ok(json!({ "ok": true, "status": status() }))
}

pub async fn ensure_valid_account() -> Result<EaAccount, String> {
    let store = load_store();
    let mut acc = active_account(&store)
        .ok_or_else(|| "EA 模拟器需要先登录 EA 账号，请在「EA 模拟器」页面点击「连接 EA 账户」。".to_string())?;

    let now = now_ms();
    let needs_refresh = acc.access_token.is_empty()
        || (acc.expires_at > 0 && acc.expires_at <= now + 5 * 60 * 1000);

    if needs_refresh {
        let (access_token, refresh_token, expires_at, remid, sid) =
            refresh_token_req(&acc.refresh_token).await?;
        acc.access_token = access_token;
        acc.refresh_token = refresh_token;
        acc.expires_at = expires_at;
        if !remid.is_empty() {
            acc.remid = remid;
        }
        if !sid.is_empty() {
            acc.sid = sid;
        }
        if acc.player_name.is_empty() || acc.persona_id.is_empty() || acc.user_id.is_empty() {
            if let Ok((pn, pid, uid)) = fetch_identity(&acc.access_token).await {
                acc.player_name = pn;
                acc.persona_id = pid;
                acc.user_id = uid;
            }
        }
        acc = upsert_account(acc, true)?;
    } else if acc.player_name.is_empty() || acc.persona_id.is_empty() || acc.user_id.is_empty() {
        let (pn, pid, uid) = fetch_identity(&acc.access_token).await?;
        acc.player_name = pn;
        acc.persona_id = pid;
        acc.user_id = uid;
        acc = upsert_account(acc, true)?;
    }

    Ok(acc)
}

pub async fn refresh() -> Result<Value, String> {
    ensure_valid_account().await?;
    Ok(json!({ "ok": true, "status": status() }))
}

pub fn ensure_origin_registry_hint() -> bool {
    let client_path = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("System32")
        .join("sdiagnhost.exe");
    let client_str = client_path.to_string_lossy().into_owned();
    let mut ok = false;
    for key in [r"HKCU\SOFTWARE\Origin", r"HKCU\SOFTWARE\WOW6432Node\Origin"] {
        let res = Command::new("reg.exe")
            .args(["add", key, "/v", "ClientPath", "/t", "REG_SZ", "/d", &client_str, "/f"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
        if res.map(|o| o.status.success()).unwrap_or(false) {
            ok = true;
        }
    }
    ok
}

fn read_game_version(root: &Path) -> String {
    let xml_path = root.join("__Installer").join("installerdata.xml");
    if let Ok(text) = fs::read_to_string(xml_path) {
        let lower = text.to_ascii_lowercase();
        if let Some(pos) = lower.find("<gameversion") {
            let tail = &text[pos..];
            if let Some(vpos) = tail.to_ascii_lowercase().find("version=\"") {
                let vtail = &tail[vpos + 9..];
                if let Some(end) = vtail.find('"') {
                    let ver = vtail[..end].trim();
                    if !ver.is_empty() {
                        return ver.to_string();
                    }
                }
            }
        }
    }
    "1.0.0.0".to_string()
}

fn read_game_locale() -> String {
    for key in [
        r"HKLM\SOFTWARE\Respawn\Titanfall2",
        r"HKLM\SOFTWARE\WOW6432Node\Respawn\Titanfall2",
    ] {
        if let Ok(out) = Command::new("reg.exe")
            .args(["query", key, "/v", "Locale"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
        {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    if line.contains("Locale") && line.contains("REG_SZ") {
                        if let Some(val) = line.split("REG_SZ").nth(1) {
                            let loc = val.trim();
                            if !loc.is_empty() {
                                return loc.to_string();
                            }
                        }
                    }
                }
            }
        }
    }
    "en_US".to_string()
}

pub async fn prepare_for_launch(root: &Path) -> Result<HashMap<String, String>, String> {
    let acc = ensure_valid_account().await?;
    ensure_origin_registry_hint();
    let locale = read_game_locale();
    let game_version = read_game_version(root);

    ea_lsx::start_or_update(ea_lsx::LsxConfig {
        account: ea_lsx::LsxAccount {
            access_token: acc.access_token.clone(),
            remid: acc.remid.clone(),
            sid: acc.sid.clone(),
            player_name: acc.player_name.clone(),
            persona_id: acc.persona_id.clone(),
            user_id: acc.user_id.clone(),
            avatar_path: String::new(),
        },
        content_id: ea_lsx::CONTENT_ID.to_string(),
        locale: locale.clone(),
        game_version,
    })
    .await?;

    let mut env = HashMap::new();
    env.insert("EAFreeTrialGame".into(), "false".into());
    env.insert("EAAuthCode".into(), "NeedsAFreshAuthCode".into());
    env.insert("EALaunchOfflineMode".into(), "false".into());
    env.insert("OriginSessionKey".into(), new_uuid());
    env.insert("EAGameLocale".into(), locale);
    env.insert("EALaunchEnv".into(), "production".into());
    env.insert("EALaunchEAID".into(), acc.player_name);
    env.insert("EALicenseToken".into(), "Origin.OFR.50.0000721".into());
    env.insert("EAEntitlementSource".into(), "EA".into());
    env.insert("EAUseIGOAPI".into(), "1".into());
    env.insert("EALaunchUserAuthToken".into(), acc.access_token.clone());
    env.insert("EAGenericAuthToken".into(), acc.access_token.clone());
    env.insert("EALaunchCode".into(), "unavailable".into());
    env.insert("EARtPLaunchCode".into(), ea_crypto::rtp_handshake_code());
    env.insert("EALsxPort".into(), ea_lsx::LSX_PORT.to_string());
    env.insert("EAEgsProxyIpcPort".into(), "1705".into());
    env.insert("EASteamProxyIpcPort".into(), "1704".into());
    env.insert("EAExternalSource".into(), "EA".into());
    env.insert("EASecureLaunchTokenTemp".into(), "1001006949032".into());
    env.insert("SteamAppId".into(), "".into());
    env.insert("ContentId".into(), ea_lsx::CONTENT_ID.into());
    env.insert("EAConnectionId".into(), ea_lsx::CONTENT_ID.into());
    env.insert("OPENSSL_ia32cap".into(), "~0x200000200000000".into());
    env.insert("EALaunchOwner".into(), "EA".into());
    env.insert("EAAccessTokenJWS".into(), acc.access_token);
    Ok(env)
}

pub async fn repair() -> Value {
    let reg_ok = ensure_origin_registry_hint();
    let updated_settings = settings::save(&json!({ "eaEmulator": true })).ok();
    if let Ok(acc) = ensure_valid_account().await {
        let conf = settings::load();
        let root = settings::resolve_game_root(&conf, "cn");
        let _ = ea_lsx::start_or_update(ea_lsx::LsxConfig {
            account: ea_lsx::LsxAccount {
                access_token: acc.access_token,
                remid: acc.remid,
                sid: acc.sid,
                player_name: acc.player_name,
                persona_id: acc.persona_id,
                user_id: acc.user_id,
                avatar_path: String::new(),
            },
            content_id: ea_lsx::CONTENT_ID.to_string(),
            locale: read_game_locale(),
            game_version: if root.is_empty() {
                "1.0.0.0".into()
            } else {
                read_game_version(&PathBuf::from(&root))
            },
        })
        .await;
    }
    let diag = diagnostics_inner().await;
    json!({
        "ok": true,
        "repaired": reg_ok,
        "settings": updated_settings,
        "diagnostics": diag
    })
}

pub async fn diagnostics() -> Value {
    json!({
        "ok": true,
        "diagnostics": diagnostics_inner().await
    })
}

async fn diagnostics_inner() -> Value {
    let conf = settings::load();
    let ea_enabled = conf.get("eaEmulator").and_then(|v| v.as_bool()).unwrap_or(false);
    let root = settings::resolve_game_root(&conf, "cn");
    let root_ok = !root.is_empty() && settings::is_valid_game_dir(&PathBuf::from(&root));
    let bridge_ok = !root.is_empty()
        && (PathBuf::from(&root).join("NorthstarLauncher.exe").is_file()
            || PathBuf::from(&root).join("Titanfall2.exe").is_file());
    let acc = status();
    let logged = acc.get("loggedIn").and_then(|v| v.as_bool()).unwrap_or(false);
    let expired = acc.get("expired").and_then(|v| v.as_bool()).unwrap_or(false);

    let lsx_owner = ea_lsx::inspect_lsx_port_owner();
    let (lsx_val, lsx_detail) = match &lsx_owner {
        ea_lsx::LsxPortOwner::SelfBuiltin => (
            "运行中",
            "TFX 内置 LSX 3216 端口已监听".to_string(),
        ),
        ea_lsx::LsxPortOwner::ExternalEmulator(holder) => (
            "外部模拟器",
            format!("检测到外部 EA 模拟器 ({holder}) 正在监听 3216 端口，启动游戏时将自动跳过拉起 EA App 以避免冲突"),
        ),
        ea_lsx::LsxPortOwner::OfficialEa(holder) => (
            "EA App 运行中",
            format!("检测到官方 EA 客户端 ({holder}) 已监听 3216 端口"),
        ),
        ea_lsx::LsxPortOwner::None => (
            "待命",
            "本地 LSX 通道待命，启动游戏或修复连接时自动拉起".to_string(),
        ),
    };

    let net_start = Instant::now();
    let net_ok = reqwest::Client::builder()
        .timeout(Duration::from_secs(4))
        .build()
        .ok()
        .map(|c| c.head(AUTH_ENDPOINT).send());
    let (net_state, net_val, net_detail) = match net_ok {
        Some(fut) => match fut.await {
            Ok(_) => {
                let ms = net_start.elapsed().as_millis();
                ("ok", "可连接", format!("EA 认证节点连通正常，响应 {ms} ms"))
            }
            Err(_) => ("warn", "连接超时", "无法直连 accounts.ea.com，请检查网络或代理".to_string()),
        },
        None => ("warn", "未知", "网络客户端初始化失败".to_string()),
    };

    let all_ok = root_ok && bridge_ok && net_state == "ok" && (!ea_enabled || (logged && !expired));
    let now_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    json!({
        "at": format!("{now_ts}"),
        "view": {
            "state": if all_ok { "ok" } else { "warn" },
            "label": if all_ok { "连接正常" } else { "部分项目需关注" },
            "checks": [
                {
                    "id": "emulator",
                    "title": "本地模拟器开关",
                    "value": if ea_enabled { "已启用" } else { "未启用" },
                    "state": "ok",
                    "detail": if ea_enabled { "已启用内置 EA 模拟器，启动时将通过本地 LSX 桥接" } else { "当前未启用，将通过 EA App / Steam 启动" }
                },
                {
                    "id": "account",
                    "title": "账户凭据",
                    "value": if logged && !expired { "已连接" } else if logged { "已过期" } else { "未登录" },
                    "state": if logged && !expired { "ok" } else { "warn" },
                    "detail": if logged && !expired { "EA OAuth 凭据有效" } else if logged { "EA 凭据已过期，点击刷新或重新登录" } else { "请点击「连接 EA 账户」登录你的 EA 账号" }
                },
                {
                    "id": "game",
                    "title": "游戏目录",
                    "value": if root_ok { "已找到" } else { "未配置" },
                    "state": if root_ok { "ok" } else { "warn" },
                    "detail": if root_ok { "已检测到 Titanfall2.exe 主程序与 r2 目录" } else { "请在首页选择 Titanfall 2 游戏目录" }
                },
                {
                    "id": "bridge",
                    "title": "游戏启动桥接",
                    "value": if bridge_ok { "已就绪" } else { "未就绪" },
                    "state": if bridge_ok { "ok" } else { "warn" },
                    "detail": if bridge_ok { "启动程序完整且可读" } else { "未检测到可执行的启动入口" }
                },
                {
                    "id": "lsx",
                    "title": "LSX 通道",
                    "value": lsx_val,
                    "state": "ok",
                    "detail": lsx_detail
                },
                {
                    "id": "network",
                    "title": "EA 登录网络",
                    "value": net_val,
                    "state": net_state,
                    "detail": net_detail
                }
            ]
        }
    })
}

pub fn switch_account(account_id: &str) -> Result<Value, String> {
    if ea_lsx::is_running() {
        return Err("请先退出游戏后再切换 EA 账号。".into());
    }
    let path = ea_store_path().ok_or_else(|| "找不到 EA 账户存储目录".to_string())?;
    let raw = fs::read_to_string(&path).map_err(|_| "尚未保存任何 EA 账户".to_string())?;
    let mut store: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    if let Some(obj) = store.as_object_mut() {
        obj.insert("activeAccountId".to_string(), json!(account_id));
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(&store).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    Ok(json!({ "ok": true, "status": status() }))
}

pub fn logout() -> Result<Value, String> {
    if ea_lsx::is_running() {
        return Err("请先退出游戏后再退出 EA 账号。".into());
    }
    let mut store = load_store();
    if let Some(active) = store.active_account_id.take() {
        store.accounts.retain(|a| a.account_id != active);
    } else {
        store.accounts.clear();
    }
    store.active_account_id = store.accounts.first().map(|a| a.account_id.clone());
    save_store(&store)?;
    Ok(json!({ "ok": true, "status": status() }))
}
