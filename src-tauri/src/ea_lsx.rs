use crate::ea_crypto;
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

pub const LSX_PORT: u16 = 3216;
pub const CONTENT_ID: &str = "1039093";

const BFV_XML: [&str; 33] = [
    include_str!("../resources/ea-lsx/bfv/00.xml"),
    include_str!("../resources/ea-lsx/bfv/01.xml"),
    include_str!("../resources/ea-lsx/bfv/02.xml"),
    include_str!("../resources/ea-lsx/bfv/03.xml"),
    include_str!("../resources/ea-lsx/bfv/04.xml"),
    include_str!("../resources/ea-lsx/bfv/05.xml"),
    include_str!("../resources/ea-lsx/bfv/06.xml"),
    include_str!("../resources/ea-lsx/bfv/07.xml"),
    include_str!("../resources/ea-lsx/bfv/08.xml"),
    include_str!("../resources/ea-lsx/bfv/09.xml"),
    include_str!("../resources/ea-lsx/bfv/10.xml"),
    include_str!("../resources/ea-lsx/bfv/11.xml"),
    include_str!("../resources/ea-lsx/bfv/12.xml"),
    include_str!("../resources/ea-lsx/bfv/13.xml"),
    include_str!("../resources/ea-lsx/bfv/14.xml"),
    include_str!("../resources/ea-lsx/bfv/15.xml"),
    include_str!("../resources/ea-lsx/bfv/16.xml"),
    include_str!("../resources/ea-lsx/bfv/17.xml"),
    include_str!("../resources/ea-lsx/bfv/18.xml"),
    include_str!("../resources/ea-lsx/bfv/19.xml"),
    include_str!("../resources/ea-lsx/bfv/20.xml"),
    include_str!("../resources/ea-lsx/bfv/21.xml"),
    include_str!("../resources/ea-lsx/bfv/22.xml"),
    include_str!("../resources/ea-lsx/bfv/23.xml"),
    include_str!("../resources/ea-lsx/bfv/24.xml"),
    include_str!("../resources/ea-lsx/bfv/25.xml"),
    include_str!("../resources/ea-lsx/bfv/26.xml"),
    include_str!("../resources/ea-lsx/bfv/27.xml"),
    include_str!("../resources/ea-lsx/bfv/28.xml"),
    include_str!("../resources/ea-lsx/bfv/29.xml"),
    include_str!("../resources/ea-lsx/bfv/30.xml"),
    include_str!("../resources/ea-lsx/bfv/31.xml"),
    include_str!("../resources/ea-lsx/bfv/32.xml"),
];
const TTF2_00_XML: &str = include_str!("../resources/ea-lsx/ttf2/00.xml");

#[derive(Clone, Debug)]
pub struct LsxAccount {
    pub access_token: String,
    pub remid: String,
    pub sid: String,
    pub player_name: String,
    pub persona_id: String,
    pub user_id: String,
    pub avatar_path: String,
}

#[derive(Clone)]
pub struct LsxConfig {
    pub account: LsxAccount,
    pub content_id: String,
    pub locale: String,
    pub game_version: String,
}

struct RunningServer {
    shutdown: Option<oneshot::Sender<()>>,
    config: Arc<Mutex<LsxConfig>>,
}

static ACTIVE_LSX: OnceLock<Mutex<Option<RunningServer>>> = OnceLock::new();
fn active_lock() -> &'static Mutex<Option<RunningServer>> {
    ACTIVE_LSX.get_or_init(|| Mutex::new(None))
}

fn lsx_log_file() -> Option<PathBuf> {
    std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .map(|d| d.join("fold-launcher").join("fold-ea-lsx.log"))
}

fn write_log(line: &str) {
    let Some(path) = lsx_log_file() else { return; };
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > 262_144 {
            let _ = fs::write(&path, "");
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "{line}");
    }
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn fill(template: &str, values: &HashMap<&str, String>) -> String {
    let mut out = String::with_capacity(template.len() + 64);
    let mut rest = template;
    while let Some(start) = rest.find("##") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("##") {
            let key = &after[..end];
            if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                if let Some(val) = values.get(key) {
                    out.push_str(val);
                    rest = &after[end + 2..];
                    continue;
                }
            }
            out.push_str("##");
            rest = after;
        } else {
            out.push_str("##");
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn parse_attributes(text: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len()
            && (bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b':' | b'.' | b'-'))
        {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = &text[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'"' {
                i += 1;
                let val_start = i;
                while i < bytes.len() && bytes[i] != b'"' {
                    i += 1;
                }
                let val = &text[val_start..i];
                if i < bytes.len() {
                    i += 1;
                }
                map.insert(name.to_string(), val.to_string());
            }
        }
    }
    map
}

struct ParsedRequest {
    id: String,
    req_type: String,
    attributes: HashMap<String, String>,
}

fn parse_request(xml: &str) -> Option<ParsedRequest> {
    let req_pos = xml.find("<Request")?;
    let after_req = &xml[req_pos + "<Request".len()..];
    let gt = after_req.find('>')?;
    let req_attrs = parse_attributes(&after_req[..gt]);
    let body_start = &after_req[gt + 1..];
    let req_end = body_start.rfind("</Request>")?;
    let body = &body_start[..req_end];

    let child_lt = body.find('<')?;
    let child_after = &body[child_lt + 1..];
    let mut name_end = 0;
    for (idx, ch) in child_after.char_indices() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | '-') {
            name_end = idx + ch.len_utf8();
        } else {
            break;
        }
    }
    if name_end == 0 {
        return None;
    }
    let req_type = child_after[..name_end].to_string();
    let rest = &child_after[name_end..];
    let child_gt = rest.find('>')?;
    let attr_slice = rest[..child_gt].trim_end_matches('/');
    let attributes = parse_attributes(attr_slice);
    Some(ParsedRequest {
        id: req_attrs.get("id").cloned().unwrap_or_default(),
        req_type,
        attributes,
    })
}

struct ParsedChallenge {
    id: String,
    response: String,
    key: String,
    version: String,
    content_id: String,
}

fn parse_challenge(xml: &str) -> Option<ParsedChallenge> {
    let req_pos = xml.find("<Request")?;
    let req_after = &xml[req_pos + "<Request".len()..];
    let req_gt = req_after.find('>')?;
    let req_attrs = parse_attributes(&req_after[..req_gt]);

    let ch_pos = xml.find("<ChallengeResponse")?;
    let ch_after = &xml[ch_pos + "<ChallengeResponse".len()..];
    let ch_gt = ch_after.find('>')?;
    let ch_attrs = parse_attributes(ch_after[..ch_gt].trim_end_matches('/'));

    let content_id = ch_attrs
        .get("ContentId")
        .or_else(|| ch_attrs.get("contentId"))
        .cloned()
        .unwrap_or_else(|| CONTENT_ID.to_string());

    Some(ParsedChallenge {
        id: req_attrs.get("id").cloned().unwrap_or_default(),
        response: ch_attrs.get("response").cloned().unwrap_or_default(),
        key: ch_attrs.get("key").cloned().unwrap_or_default(),
        version: ch_attrs.get("version").cloned().unwrap_or_default(),
        content_id,
    })
}

fn local_timestamp() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{secs}")
}

async fn fetch_auth_code(cfg: &LsxConfig, setting_id: &str) -> String {
    if cfg.account.access_token.is_empty() || setting_id.is_empty() {
        return String::new();
    }
    let Ok(mut url) = url::Url::parse("https://accounts.ea.com/connect/auth") else {
        return String::new();
    };
    url.query_pairs_mut()
        .append_pair("access_token", &cfg.account.access_token)
        .append_pair("client_id", setting_id)
        .append_pair("response_type", "code")
        .append_pair("release_type", "prod");

    let client = match reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(12))
        .build()
    {
        Ok(c) => c,
        Err(_) => return String::new(),
    };

    let mut req = client
        .get(url)
        .header("User-Agent", "Mozilla/5.0 EA Download Manager Origin/10.5.94.46774")
        .header("X-Origin-Platform", "PCWIN")
        .header("localeInfo", "zh_TW");

    let mut cookie_parts = Vec::new();
    if !cfg.account.remid.is_empty() {
        cookie_parts.push(format!("remid={}", cfg.account.remid));
    }
    if !cfg.account.sid.is_empty() {
        cookie_parts.push(format!("sid={}", cfg.account.sid));
    }
    if !cookie_parts.is_empty() {
        req = req.header("Cookie", cookie_parts.join("; ") + ";");
    }

    if let Ok(resp) = req.send().await {
        if let Some(loc) = resp.headers().get("location").and_then(|v| v.to_str().ok()) {
            if let Ok(parsed) = url::Url::parse(loc) {
                if let Some((_, code)) = parsed.query_pairs().find(|(k, _)| k == "code") {
                    return code.into_owned();
                }
            }
            if let Some(pos) = loc.find("code=") {
                let tail = &loc[pos + 5..];
                let end = tail.find(['&', '#']).unwrap_or(tail.len());
                return tail[..end].to_string();
            }
        }
    }
    String::new()
}

async fn fetch_license(cfg: &LsxConfig, request_token: &str) -> String {
    if cfg.account.access_token.is_empty() {
        return String::new();
    }
    let Ok(mut url) = url::Url::parse("https://proxy.novafusion.ea.com/licenses") else {
        return String::new();
    };
    url.query_pairs_mut()
        .append_pair("ea_eadmtoken", &cfg.account.access_token)
        .append_pair("requestToken", request_token)
        .append_pair("contentId", &cfg.content_id)
        .append_pair("machineHash", "1")
        .append_pair("requestType", "0");

    let client = match reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .build()
    {
        Ok(c) => c,
        Err(_) => return String::new(),
    };

    let mut req = client
        .get(url)
        .header("User-Agent", "EACTransaction")
        .header("X-Requester-Id", "Origin Online Activation");

    let mut cookie_parts = Vec::new();
    if !cfg.account.remid.is_empty() {
        cookie_parts.push(format!("remid={}", cfg.account.remid));
    }
    if !cfg.account.sid.is_empty() {
        cookie_parts.push(format!("sid={}", cfg.account.sid));
    }
    if !cookie_parts.is_empty() {
        req = req.header("Cookie", cookie_parts.join("; ") + ";");
    }

    if let Ok(resp) = req.send().await {
        if resp.status().is_success() {
            if let Ok(bytes) = resp.bytes().await {
                return ea_crypto::game_token_from_license(&bytes);
            }
        }
    }
    String::new()
}

async fn respond(cfg: &LsxConfig, xml: &str) -> (String, String) {
    let Some(req) = parse_request(xml) else {
        return (String::new(), "invalid".into());
    };
    let req_type = req.req_type.clone();

    let mut base: HashMap<&str, String> = HashMap::new();
    base.insert("ID", req.id.clone());
    base.insert("PID", cfg.account.persona_id.clone());
    base.insert("DSNM", xml_escape(&cfg.account.player_name));
    base.insert("UID", cfg.account.user_id.clone());
    base.insert("AvatarId", xml_escape(&cfg.account.avatar_path));
    base.insert("SystemTime", local_timestamp());
    base.insert("Locale", cfg.locale.clone());
    base.insert("Version", cfg.game_version.clone());

    let pick = |idx: usize, map: &HashMap<&str, String>| fill(BFV_XML[idx], map);

    let body = match req_type.as_str() {
        "GetConfig" => pick(2, &base),
        "GetAuthCode" => {
            let setting_id = req
                .attributes
                .get("ClientId")
                .or_else(|| req.attributes.get("UserId"))
                .or_else(|| req.attributes.get("SettingId"))
                .map(|s| s.as_str())
                .unwrap_or("");
            let code = fetch_auth_code(cfg, setting_id).await;
            base.insert("AuthCode", code);
            pick(3, &base)
        }
        "GetAuthToken" => format!(
            "<LSX><Response id=\"{}\" sender=\"Utility\"><AuthToken value=\"{}\" /></Response></LSX>",
            xml_escape(&req.id),
            xml_escape(&cfg.account.access_token)
        ),
        "GetBlockList" => pick(4, &base),
        "GetGameInfo" => {
            let gid = req.attributes.get("GameInfoId").map(|s| s.as_str()).unwrap_or("");
            match gid {
                "FREETRIAL" => pick(19, &base),
                "UPTODATE" => {
                    base.insert("Locale", "true".into());
                    pick(20, &base)
                }
                "INSTALLED_LANGUAGE" => pick(20, &base),
                _ => pick(5, &base),
            }
        }
        "GetInternetConnectedState" => pick(6, &base),
        "GetPresence" => {
            let s = pick(7, &base);
            if let Some(pos) = s.find("RichPresence=\"") {
                let tail = &s[pos + "RichPresence=\"".len()..];
                if let Some(end) = tail.find('"') {
                    format!("{}{}{}", &s[..pos], "RichPresence=\"Titanfall 2\"", &tail[end + 1..])
                } else {
                    s
                }
            } else {
                s
            }
        }
        "GetProfile" => pick(8, &base),
        "RequestLicense" => {
            let token = req
                .attributes
                .get("RequestToken")
                .or_else(|| req.attributes.get("Token"))
                .or_else(|| req.attributes.get("UserId"))
                .map(|s| s.as_str())
                .unwrap_or("");
            let lic = fetch_license(cfg, token).await;
            base.insert("License", lic);
            pick(15, &base)
        }
        "GetSetting" => {
            let sid = req.attributes.get("SettingId").map(|s| s.as_str()).unwrap_or("");
            match sid {
                "ENVIRONMENT" => pick(9, &base),
                "IS_IGO_AVAILABLE" | "IS_IGO_ENABLED" => pick(10, &base),
                _ => String::new(),
            }
        }
        "QueryFriends" => format!(
            "<LSX><Response id=\"{}\" sender=\"XMPP\"><QueryFriendsResponse /></Response></LSX>",
            xml_escape(&req.id)
        ),
        "QueryImage" => {
            let img_id = req
                .attributes
                .get("ImageId")
                .or_else(|| req.attributes.get("UserId"))
                .map(|s| s.as_str())
                .unwrap_or("");
            let w = req
                .attributes
                .get("Width")
                .or_else(|| req.attributes.get("Height"))
                .map(|s| s.as_str())
                .unwrap_or("96");
            if cfg.account.avatar_path.is_empty() {
                format!(
                    "<LSX><Response id=\"{}\" sender=\"EbisuSDK\"><QueryImageResponse Result=\"1\" /></Response></LSX>",
                    xml_escape(&req.id)
                )
            } else {
                format!(
                    "<LSX><Response id=\"{}\" sender=\"EbisuSDK\"><QueryImageResponse Result=\"0\"><Image ImageId=\"{}\" Width=\"{}\" Height=\"{}\" ResourcePath=\"{}\" /></QueryImageResponse></Response></LSX>",
                    xml_escape(&req.id),
                    xml_escape(img_id),
                    xml_escape(w),
                    xml_escape(w),
                    xml_escape(&cfg.account.avatar_path)
                )
            }
        }
        "QueryPresence" => pick(13, &base),
        "SetPresence" => pick(14, &base),
        "SetDownloaderUtilization" => pick(23, &base),
        "GetAllGameInfo" => fill(TTF2_00_XML, &base),
        "IsProgressiveInstallationAvailable" => {
            let s = pick(17, &base);
            if let Some(item_id) = req.attributes.get("ItemId") {
                if let Some(pos) = s.find("ItemId=\"") {
                    let tail = &s[pos + "ItemId=\"".len()..];
                    if let Some(end) = tail.find('"') {
                        return (
                            format!(
                                "{}ItemId=\"{}\"{}",
                                &s[..pos],
                                xml_escape(item_id),
                                &tail[end + 1..]
                            ),
                            req_type,
                        );
                    }
                }
            }
            s
        }
        "QueryContent" => match cfg.content_id.as_str() {
            "16426154" => pick(30, &base),
            "16426154_beta" => pick(32, &base),
            _ => pick(18, &base),
        },
        "QueryEntitlements" => match cfg.content_id.as_str() {
            "198387" => pick(27, &base),
            "16426154" => pick(29, &base),
            "16426154_beta" => pick(31, &base),
            _ => pick(21, &base),
        },
        "QueryOffers" => pick(22, &base),
        "QueryChunkStatus" => pick(24, &base),
        "GetPresenceVisibility" => pick(25, &base),
        "GetWalletBalance" => pick(26, &base),
        "GetSettings" => pick(28, &base),
        _ => String::new(),
    };
    (body, req_type)
}

async fn read_null_frame(socket: &mut TcpStream, buf: &mut Vec<u8>) -> Option<String> {
    loop {
        if let Some(pos) = buf.iter().position(|&b| b == 0) {
            let msg = String::from_utf8_lossy(&buf[..pos]).into_owned();
            buf.drain(..=pos);
            return Some(msg);
        }
        if buf.len() > 1024 * 1024 {
            return None;
        }
        let mut chunk = [0u8; 4096];
        match socket.read(&mut chunk).await {
            Ok(0) | Err(_) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
}

async fn write_null_frame(socket: &mut TcpStream, text: &str) -> bool {
    let mut payload = Vec::with_capacity(text.len() + 1);
    payload.extend_from_slice(text.as_bytes());
    payload.push(0);
    socket.write_all(&payload).await.is_ok()
}

async fn handle_client(mut socket: TcpStream, config_ref: Arc<Mutex<LsxConfig>>) {
    let _ = socket.set_nodelay(true);
    let mut buf = Vec::with_capacity(4096);

    let mut challenge_map = HashMap::new();
    challenge_map.insert("KEY", ea_crypto::START_KEY.to_string());
    let challenge_xml = fill(BFV_XML[0], &challenge_map);
    if !write_null_frame(&mut socket, &challenge_xml).await {
        return;
    }

    let Some(challenge_raw) = read_null_frame(&mut socket, &mut buf).await else {
        return;
    };
    let Some(challenge) = parse_challenge(&challenge_raw) else {
        write_log(r#"{"stage":"challenge-invalid"}"#);
        return;
    };
    if !ea_crypto::check_challenge_response(&challenge.response) {
        write_log(r#"{"stage":"challenge-rejected"}"#);
        return;
    }

    let accepted = ea_crypto::make_challenge_response(&challenge.key);
    let seed = ea_crypto::seed_from_challenge(&accepted);
    let fixed_key = challenge.version == "2";

    let mut accept_map = HashMap::new();
    accept_map.insert("ID", challenge.id);
    accept_map.insert("RESPONSE", accepted);
    if !write_null_frame(&mut socket, &fill(BFV_XML[1], &accept_map)).await {
        return;
    }
    write_log(&format!(r#"{{"stage":"connected","fixedKey":{fixed_key}}}"#));

    while let Some(payload) = read_null_frame(&mut socket, &mut buf).await {
        let request = if fixed_key {
            ea_crypto::decrypt_lsx_fixed(&payload)
        } else {
            ea_crypto::decrypt_lsx(&payload, seed)
        };
        if request.is_empty() {
            continue;
        }
        let cfg = config_ref.lock().unwrap().clone();
        let (response, req_type) = respond(&cfg, &request).await;
        write_log(&format!(r#"{{"stage":"request","type":"{req_type}","bytes":{}}}"#, response.len()));
        let encrypted = if response.is_empty() {
            String::new()
        } else if fixed_key {
            ea_crypto::encrypt_lsx_fixed(&response)
        } else {
            ea_crypto::encrypt_lsx(&response, seed)
        };
        if !write_null_frame(&mut socket, &encrypted).await {
            break;
        }
    }
}

const RECLAIMABLE_LSX_IMAGES: &[&str] = &[
    "eadesktop.exe",
    "eabackgroundservice.exe",
    "origin.exe",
    "originwebhelperservice.exe",
    "link2ea.exe",
    "eaconnect_microsoft.exe",
    "tfx-launcher.exe",
    "tfx-launcher-tauri.exe",
    "ea-emulator.exe",
    "lsx.exe",
];

pub fn is_reclaimable_lsx_image(image: &str) -> bool {
    let lower = image.trim().to_ascii_lowercase();
    RECLAIMABLE_LSX_IMAGES.contains(&lower.as_str())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LsxPortOwner {
    None,
    SelfBuiltin,
    OfficialEa(String),
    ExternalEmulator(String),
}

/// Classifies TCP port 3216 holders into official EA client vs external EA emulator.
pub fn classify_lsx_holders(holders: &[(u32, String)]) -> LsxPortOwner {
    if holders.is_empty() {
        return LsxPortOwner::None;
    }
    let mut official: Option<String> = None;
    for (pid, img) in holders {
        let trimmed = img.trim();
        if !trimmed.is_empty() && crate::process::is_official_ea_image(trimmed) {
            if official.is_none() {
                official = Some(trimmed.to_string());
            }
        } else {
            let label = if trimmed.is_empty() {
                format!("PID {pid}")
            } else {
                trimmed.to_string()
            };
            return LsxPortOwner::ExternalEmulator(label);
        }
    }
    match official {
        Some(img) => LsxPortOwner::OfficialEa(img),
        None => LsxPortOwner::None,
    }
}

/// Inspects who currently owns local LSX TCP port 3216 without modifying or killing any process.
pub fn inspect_lsx_port_owner() -> LsxPortOwner {
    if is_running() {
        return LsxPortOwner::SelfBuiltin;
    }
    #[cfg(windows)]
    {
        let pids = find_listening_pids_on_port(LSX_PORT);
        if !pids.is_empty() {
            let holders: Vec<(u32, String)> = pids
                .into_iter()
                .map(|pid| {
                    let img = crate::process::image_name_for_pid(pid).unwrap_or_default();
                    (pid, img)
                })
                .collect();
            let classified = classify_lsx_holders(&holders);
            if classified != LsxPortOwner::None {
                return classified;
            }
        }
    }
    if std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([127, 0, 0, 1], LSX_PORT)),
        std::time::Duration::from_millis(60),
    )
    .is_ok()
    {
        let snap = crate::process::snapshot();
        if crate::process::has_official_ea_running(&snap) {
            return LsxPortOwner::OfficialEa("EADesktop.exe".to_string());
        }
        return LsxPortOwner::ExternalEmulator("127.0.0.1:3216".to_string());
    }
    LsxPortOwner::None
}

#[cfg(windows)]
fn find_listening_pids_on_port(port: u16) -> Vec<u32> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let out = match std::process::Command::new("netstat")
        .args(["-ano", "-p", "tcp"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(o) => o,
        Err(_) => return vec![],
    };
    let text = String::from_utf8_lossy(&out.stdout);
    let needle = format!(":{port}");
    let my_pid = std::process::id();
    let mut pids = Vec::new();
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        // Listening TCP sockets always have foreign address ending in `:0` across all Windows locales.
        if cols.len() >= 5
            && cols[0].eq_ignore_ascii_case("TCP")
            && cols[1].ends_with(&needle)
            && cols[2].ends_with(":0")
        {
            if let Ok(pid) = cols[cols.len() - 1].parse::<u32>() {
                if pid > 4 && pid != my_pid && !pids.contains(&pid) {
                    pids.push(pid);
                }
            }
        }
    }
    pids
}

#[cfg(windows)]
fn reclaim_lsx_port(port: u16) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;

    let holders = find_listening_pids_on_port(port);
    let mut foreign: Vec<(u32, String)> = Vec::new();
    let mut stop_ea_service = false;

    for pid in &holders {
        let image = crate::process::image_name_for_pid(*pid).unwrap_or_default();
        if image == "eabackgroundservice.exe" {
            stop_ea_service = true;
        }
        if !image.is_empty() && !is_reclaimable_lsx_image(&image) {
            foreign.push((*pid, image));
        }
    }

    if !foreign.is_empty() {
        let desc = foreign
            .iter()
            .map(|(pid, img)| format!("{img} (PID {pid})"))
            .collect::<Vec<_>>()
            .join("、");
        return Err(format!(
            "端口 {port} 正被无关程序 {desc} 占用，为避免误杀未自动关闭，请先退出该程序后重试。"
        ));
    }

    if stop_ea_service {
        let _ = std::process::Command::new("sc")
            .args(["stop", "EABackgroundService"])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    // Only terminate allowlisted EA / Origin / lingering launcher processes holding port 3216.
    for pid in holders {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .creation_flags(CREATE_NO_WINDOW)
            .output();
    }

    // Also close EA Desktop UI if it was running alongside EABackgroundService so it doesn't respawn it.
    if stop_ea_service {
        for img in &["EADesktop.exe", "EABackgroundService.exe"] {
            let _ = std::process::Command::new("taskkill")
                .args(["/F", "/T", "/IM", img])
                .creation_flags(CREATE_NO_WINDOW)
                .output();
        }
    }
    Ok(())
}

pub async fn start_or_update(cfg: LsxConfig) -> Result<(), String> {
    {
        let guard = active_lock().lock().unwrap();
        if let Some(running) = guard.as_ref() {
            *running.config.lock().unwrap() = cfg;
            return Ok(());
        }
    }

    let listener = match TcpListener::bind(("127.0.0.1", LSX_PORT)).await {
        Ok(l) => l,
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            write_log(r#"{"stage":"reclaim_port","port":3216}"#);
            #[cfg(windows)]
            reclaim_lsx_port(LSX_PORT)?;

            let mut bound = None;
            for _ in 0..12 {
                tokio::time::sleep(std::time::Duration::from_millis(150)).await;
                if let Ok(l) = TcpListener::bind(("127.0.0.1", LSX_PORT)).await {
                    bound = Some(l);
                    break;
                }
            }
            match bound {
                Some(l) => l,
                None => {
                    return Err("端口 3216 正被系统级 EA 后台服务 (EABackgroundService) 占用且需要管理员权限停止，请右键以管理员身份运行启动器或手动退出 EA App 后重试。".to_string());
                }
            }
        }
        Err(e) => {
            return Err(format!("无法启动 EA 模拟器 LSX 服务：{e}"));
        }
    };

    let (tx, mut rx) = oneshot::channel::<()>();
    let config_arc = Arc::new(Mutex::new(cfg));
    let config_for_task = config_arc.clone();

    tauri::async_runtime::spawn(async move {
        loop {
            tokio::select! {
                _ = &mut rx => break,
                accepted = listener.accept() => {
                    match accepted {
                        Ok((socket, _)) => {
                            let cfg_clone = config_for_task.clone();
                            tauri::async_runtime::spawn(handle_client(socket, cfg_clone));
                        }
                        Err(_) => break,
                    }
                }
            }
        }
    });

    let mut guard = active_lock().lock().unwrap();
    *guard = Some(RunningServer {
        shutdown: Some(tx),
        config: config_arc,
    });
    write_log(r#"{"stage":"started","port":3216}"#);
    Ok(())
}

pub fn stop() {
    let mut guard = active_lock().lock().unwrap();
    if let Some(mut running) = guard.take() {
        if let Some(tx) = running.shutdown.take() {
            let _ = tx.send(());
        }
    }
}

pub fn is_running() -> bool {
    active_lock().lock().unwrap().is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reclaimable_lsx_allowlist_protects_unrelated_processes() {
        assert!(is_reclaimable_lsx_image("EADesktop.exe"));
        assert!(is_reclaimable_lsx_image("EABackgroundService.exe"));
        assert!(is_reclaimable_lsx_image("Origin.exe"));
        assert!(is_reclaimable_lsx_image("TFX-Launcher.exe"));
        assert!(!is_reclaimable_lsx_image("node.exe"));
        assert!(!is_reclaimable_lsx_image("clash-verge.exe"));
        assert!(!is_reclaimable_lsx_image("python.exe"));
    }
}
