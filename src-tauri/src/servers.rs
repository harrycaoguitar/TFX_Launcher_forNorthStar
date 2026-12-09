use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const CN_URL: &str = "https://nscn.wolf109909.top/client/servers";
const GLOBAL_URL: &str = "https://northstar.tf/client/servers";
const MAX_SERVERS: usize = 500;
const CACHE_TTL_MS: u64 = 60_000;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequiredMod {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerItem {
    pub key: String,
    pub name: String,
    pub description: String,
    pub players: u32,
    pub max_players: u32,
    pub map: String,
    pub mode: String,
    pub location: String,
    pub password: bool,
    pub required_mods: Vec<RequiredMod>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerListResponse {
    pub status: String,
    pub error: String,
    pub region: String,
    pub source: String,
    pub source_url: String,
    pub fetched_at: Option<u64>,
    pub checked_at: u64,
    pub servers: Vec<ServerItem>,
    pub truncated: bool,
    pub reported_count: usize,
}

struct CacheEntry {
    response: ServerListResponse,
    fetched_ms: u64,
}

static CACHE: OnceLock<Mutex<HashMap<String, CacheEntry>>> = OnceLock::new();

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Strips Northstar `^RRGGBBAA` color codes and control characters.
fn clean_text(raw: Option<&str>, limit: usize) -> String {
    let s = match raw {
        Some(v) => v,
        None => return String::new(),
    };
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len().min(limit));
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'^' && i + 8 < bytes.len() && bytes[i + 1..i + 9].iter().all(|b| b.is_ascii_hexdigit()) {
            i += 9;
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        i += ch.len_utf8();
        if ch.is_control() {
            out.push(' ');
        } else {
            out.push(ch);
        }
    }
    let trimmed = out.trim();
    trimmed.chars().take(limit).collect()
}

fn sha_key(region: &str, id: &str, name: &str, map: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!("{region}:{id}:{name}:{map}").as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(20);
    for b in digest.iter().take(10) {
        hex.push_str(&format!("{b:02x}"));
    }
    hex
}

pub async fn fetch(region: &str, force: bool) -> ServerListResponse {
    let reg = if region == "global" { "global" } else { "cn" };
    let (source_name, url) = if reg == "global" {
        ("Northstar Global", GLOBAL_URL)
    } else {
        ("Northstar CN", CN_URL)
    };
    let now = now_ms();

    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(map) = cache.lock() {
        if let Some(entry) = map.get(reg) {
            let age = now.saturating_sub(entry.fetched_ms);
            if (!force && age < CACHE_TTL_MS) || age < 4000 {
                return entry.response.clone();
            }
        }
    }

    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(9))
        .user_agent("TFX/2.0.0 server-list")
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return ServerListResponse {
                status: "unavailable".into(),
                error: e.to_string(),
                region: reg.into(),
                source: source_name.into(),
                source_url: url.into(),
                fetched_at: None,
                checked_at: now,
                servers: vec![],
                truncated: false,
                reported_count: 0,
            };
        }
    };

    let fetched = async {
        let resp = client
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !resp.status().is_success() {
            return Err(format!("HTTP {}", resp.status()));
        }
        let rows: Vec<Value> = resp.json().await.map_err(|e| e.to_string())?;
        let reported_count = rows.len();
        let truncated = reported_count > MAX_SERVERS;
        let mut servers = Vec::with_capacity(reported_count.min(MAX_SERVERS));

        for row in rows.into_iter().take(MAX_SERVERS) {
            let name = clean_text(row.get("name").and_then(|v| v.as_str()), 150);
            if name.is_empty() {
                continue;
            }
            let id = row
                .get("id")
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default();
            let map_name = clean_text(row.get("map").and_then(|v| v.as_str()), 100);
            let description = clean_text(row.get("description").and_then(|v| v.as_str()), 1000);
            let players = row.get("playerCount").and_then(|v| v.as_u64()).unwrap_or(0).min(10000) as u32;
            let max_players = row.get("maxPlayers").and_then(|v| v.as_u64()).unwrap_or(0).min(10000) as u32;
            let mode = clean_text(row.get("playlist").and_then(|v| v.as_str()), 100);
            let location = clean_text(row.get("region").and_then(|v| v.as_str()), 80);
            let password = row.get("hasPassword").and_then(|v| v.as_bool()).unwrap_or(false);

            let mut required_mods = Vec::new();
            if let Some(mods) = row
                .get("modInfo")
                .and_then(|m| m.get("Mods"))
                .and_then(|m| m.as_array())
            {
                for m in mods.iter().take(30) {
                    if m.get("RequiredOnClient").and_then(|v| v.as_bool()) == Some(true) {
                        let mname = clean_text(m.get("Name").and_then(|v| v.as_str()), 100);
                        if !mname.is_empty() {
                            let mver = clean_text(m.get("Version").and_then(|v| v.as_str()), 40);
                            required_mods.push(RequiredMod {
                                name: mname,
                                version: mver,
                            });
                        }
                    }
                }
            }

            servers.push(ServerItem {
                key: sha_key(reg, &id, &name, &map_name),
                name,
                description,
                players,
                max_players,
                map: map_name,
                mode,
                location,
                password,
                required_mods,
            });
        }

        let ts = now_ms();
        Ok::<ServerListResponse, String>(ServerListResponse {
            status: "online".into(),
            error: String::new(),
            region: reg.into(),
            source: source_name.into(),
            source_url: url.into(),
            fetched_at: Some(ts),
            checked_at: ts,
            servers,
            truncated,
            reported_count,
        })
    }
    .await;

    match fetched {
        Ok(res) => {
            if let Ok(mut map) = cache.lock() {
                map.insert(
                    reg.to_string(),
                    CacheEntry {
                        response: res.clone(),
                        fetched_ms: now_ms(),
                    },
                );
            }
            res
        }
        Err(err) => {
            if let Ok(map) = cache.lock() {
                if let Some(prev) = map.get(reg) {
                    let mut stale = prev.response.clone();
                    stale.status = "stale".into();
                    stale.error = err;
                    stale.checked_at = now_ms();
                    return stale;
                }
            }
            ServerListResponse {
                status: "unavailable".into(),
                error: err,
                region: reg.into(),
                source: source_name.into(),
                source_url: url.into(),
                fetched_at: None,
                checked_at: now_ms(),
                servers: vec![],
                truncated: false,
                reported_count: 0,
            }
        }
    }
}

fn extract_host_port(raw: &str) -> Option<(String, Option<u16>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 255 {
        return None;
    }
    // Strip optional scheme or whitespace
    let clean = trimmed
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split_whitespace()
        .next()?;
    let (host, port) = if let Some(idx) = clean.rfind(':') {
        let h = &clean[..idx];
        let p = clean[idx + 1..].parse::<u16>().ok();
        (h, p)
    } else {
        (clean, None)
    };
    let host = host.trim_matches(|c| c == '[' || c == ']');
    if host.is_empty()
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == ':')
    {
        return None;
    }
    Some((host.to_string(), port))
}

pub fn parse_ping_ms(output: &str) -> Option<u64> {
    for line in output.lines() {
        let lower = line.to_ascii_lowercase();
        // Reply lines on all Windows/Unix locales contain `ttl=` and `<num>ms`
        // (matching `=<num>ms` / `<<num>ms` works even when Chinese Windows CP936/GBK
        // bytes turn `时间` into U+FFFD replacement chars under `from_utf8_lossy`).
        if !lower.contains("ttl=") || !lower.contains("ms") {
            continue;
        }
        let bytes = lower.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'=' || bytes[i] == b'<' {
                let is_lt = bytes[i] == b'<';
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                let start = j;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > start {
                    let mut k = j;
                    while k < bytes.len() && bytes[k] == b' ' {
                        k += 1;
                    }
                    if lower[k..].starts_with("ms") {
                        if let Ok(ms) = lower[start..j].parse::<u64>() {
                            return Some(if is_lt { ms.max(1) } else { ms });
                        }
                    }
                }
            }
            i += 1;
        }
    }
    None
}

async fn ping_host_icmp(host: String) -> Option<u64> {
    tokio::task::spawn_blocking(move || {
        let mut cmd = std::process::Command::new("ping");
        cmd.args(["-n", "1", "-w", "1200", &host]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        if let Ok(out) = cmd.output() {
            let text = String::from_utf8_lossy(&out.stdout);
            if let Some(ms) = parse_ping_ms(&text) {
                return Some(ms);
            }
        }
        None
    })
    .await
    .ok()
    .flatten()
}

async fn tcp_connect_rtt(host: &str, port: u16) -> Option<u64> {
    let addr = format!("{host}:{port}");
    let started = std::time::Instant::now();
    let tcp_ok = tokio::time::timeout(
        Duration::from_millis(800),
        tokio::net::TcpStream::connect(&addr),
    )
    .await
    .map(|r| r.is_ok())
    .unwrap_or(false);
    if tcp_ok {
        Some(started.elapsed().as_millis().max(1) as u64)
    } else {
        None
    }
}

fn playlist_to_zh(raw: &str) -> &'static str {
    match raw.to_ascii_lowercase().as_str() {
        "aitdm" => "消耗战",
        "ps" | "pvp" => "铁驭对铁驭",
        "ttdm" => "泰坦争斗",
        "lts" => "最后泰坦",
        "tdm" => "小规模冲突",
        "ctf" => "夺旗",
        "cp" => "强化据点",
        "bh" => "赏金猎人",
        "lf" => "实弹演习",
        "coliseum" => "竞技场",
        "ffa" => "自由混战",
        "gg" => "军备竞赛",
        "inf" | "infection" => "感染",
        "pk" | "parkour" => "跑酷",
        "fw" => "边境战争",
        "fd_easy" => "边境防御 简单",
        "fd_normal" => "边境防御 普通",
        "fd_hard" => "边境防御 困难",
        "fd_master" => "边境防御 大师",
        "fd_insane" => "边境防御 疯狂",
        "private_match" => "私人对局",
        _ => "社区模式",
    }
}

/// Fetches the merged direct-connect catalog:
/// - All 15 encrypted built-in fallback nodes (always available even if masterserver is down)
/// - Plus all other currently online Northstar CN masterserver rooms (auto-pulled live!)
pub async fn fetch_direct_catalog() -> Value {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(8))
        .user_agent("TFX/2.1.4 server-list")
        .build()
        .ok();

    let live_list: Vec<Value> = if let Some(ref c) = client {
        match c.get(CN_URL).header("Accept", "application/json").send().await {
            Ok(resp) if resp.status().is_success() => resp.json::<Vec<Value>>().await.unwrap_or_default(),
            Ok(resp) => {
                crate::logger::warn("direct", &format!("CN masterserver HTTP {}", resp.status()));
                Vec::new()
            }
            Err(e) => {
                crate::logger::warn("direct", &format!("CN masterserver fetch failed: {e}"));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    crate::logger::info("direct", &format!("fetch_direct_catalog live_count={}", live_list.len()));

    let mut matched_ms_ids: Vec<String> = Vec::new();
    let mut items: Vec<(u64, usize, Value)> = Vec::new();

    // 1. All built-in encrypted nodes (enriched with live masterserver player count if online)
    for (idx, b) in crate::direct_registry::all_builtin().iter().enumerate() {
        let mut live_players: Option<(u64, u64)> = None;
        for s in &live_list {
            let clean = clean_text(s.get("name").and_then(|v| v.as_str()), 160);
            let lower = clean.to_lowercase();
            if !b.keywords.is_empty() && b.keywords.iter().all(|k| lower.contains(&k.to_lowercase())) {
                if let Some(sid) = s.get("id").and_then(|v| v.as_str()) {
                    matched_ms_ids.push(sid.to_string());
                }
                if let (Some(cur), Some(max)) = (
                    s.get("playerCount").and_then(|v| v.as_u64()),
                    s.get("maxPlayers").and_then(|v| v.as_u64()),
                ) {
                    live_players = Some((cur, max));
                }
                break;
            }
        }
        let sort_players = live_players.map(|(c, _)| c).unwrap_or(0);
        items.push((
            sort_players,
            idx,
            serde_json::json!({
                "id": b.id,
                "name": b.name,
                "mode": b.mode,
                "builtin": true,
                "live": false,
                "players": live_players.map(|(c, m)| serde_json::json!({ "current": c, "max": m })),
            }),
        ));
    }

    // 2. Append all other currently online non-password CN servers from masterserver
    let base_idx = items.len();
    for (offset, s) in live_list.iter().enumerate() {
        let Some(sid) = s.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if sid.is_empty() || matched_ms_ids.iter().any(|m| m == sid) {
            continue;
        }
        if s.get("hasPassword").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let name = clean_text(s.get("name").and_then(|v| v.as_str()), 100);
        if name.is_empty() {
            continue;
        }
        let playlist = s.get("playlist").and_then(|v| v.as_str()).unwrap_or("");
        let cur = s.get("playerCount").and_then(|v| v.as_u64()).unwrap_or(0);
        let max = s.get("maxPlayers").and_then(|v| v.as_u64()).unwrap_or(12);
        items.push((
            cur,
            base_idx + offset,
            serde_json::json!({
                "id": format!("ms:{sid}"),
                "name": name,
                "mode": playlist_to_zh(playlist),
                "builtin": true,
                "live": true,
                "players": { "current": cur, "max": max },
            }),
        ));
    }

    // Sort: active rooms with more players first, then preserve original order
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let servers: Vec<Value> = items.into_iter().map(|(_, _, v)| v).collect();
    serde_json::json!({ "ok": true, "servers": servers })
}

async fn fetch_status_players(client: &reqwest::Client, host: &str, status_port: u16) -> Option<(u64, u64)> {
    let url = format!("http://{host}:{status_port}/status");
    let res = client.get(&url).send().await.ok()?;
    if !res.status().is_success() {
        return None;
    }
    let val: Value = res.json().await.ok()?;
    let current = val
        .get("playercount")
        .or_else(|| val.get("playerCount"))
        .and_then(|v| v.as_u64())?;
    let max = val
        .get("maxplayers")
        .or_else(|| val.get("maxPlayers"))
        .and_then(|v| v.as_u64())?;
    Some((current, max))
}

pub async fn ping_direct_servers(targets: Vec<String>) -> Value {
    let list: Vec<String> = targets.into_iter().take(64).collect();
    // 1. Deduplicate hosts so servers sharing an IP only send 1 ICMP ping.
    let mut unique_hosts: Vec<String> = Vec::new();
    let mut parsed: Vec<(String, Option<(String, Option<u16>)>, Option<u16>)> = Vec::with_capacity(list.len());
    for t in list {
        let resolved = crate::direct_registry::resolve_endpoint(&t);
        let status_port = resolved.as_ref().and_then(|(_, sp)| *sp);
        let hp = resolved.as_ref().and_then(|(addr, _)| extract_host_port(addr));
        if let Some((ref host, _)) = hp {
            if !unique_hosts.iter().any(|h| h == host) {
                unique_hosts.push(host.clone());
            }
        }
        parsed.push((t, hp, status_port));
    }

    let mut icmp_handles = Vec::with_capacity(unique_hosts.len());
    for h in unique_hosts {
        icmp_handles.push(tokio::spawn(async move {
            let ms = ping_host_icmp(h.clone()).await;
            (h, ms)
        }));
    }
    let mut host_icmp: HashMap<String, Option<u64>> = HashMap::new();
    for handle in icmp_handles {
        if let Ok((h, ms)) = handle.await {
            host_icmp.insert(h, ms);
        }
    }

    let http_client = reqwest::Client::builder()
        .timeout(Duration::from_millis(1800))
        .no_proxy()
        .build()
        .ok();

    let ms_client = reqwest::Client::builder()
        .timeout(Duration::from_secs(6))
        .user_agent("TFX/2.1.4 server-list")
        .build()
        .ok();

    // Also opportunistically fetch CN masterserver list for live player counts when masterserver is online.
    let ms_servers: Vec<(String, u64, u64)> = if let Some(ref client) = ms_client {
        match client.get(CN_URL).header("Accept", "application/json").send().await {
            Ok(resp) if resp.status().is_success() => resp
                .json::<Vec<Value>>()
                .await
                .unwrap_or_default()
                .into_iter()
                .filter_map(|item| {
                    let name = clean_text(item.get("name").and_then(|v| v.as_str()), 160).to_lowercase();
                    let cur = item.get("playerCount").and_then(|v| v.as_u64())?;
                    let max = item.get("maxPlayers").and_then(|v| v.as_u64())?;
                    Some((name, cur, max))
                })
                .collect(),
            _ => Vec::new(),
        }
    } else {
        Vec::new()
    };

    // 2. Map ICMP results to targets, run TCP fallback when needed, and query `/status` or masterserver for player counts.
    let mut final_handles = Vec::with_capacity(parsed.len());
    for (target, hp, status_port) in parsed {
        let icmp_val = hp
            .as_ref()
            .and_then(|(h, _)| host_icmp.get(h).copied().flatten());
        let client_opt = http_client.clone();
        let kws = crate::direct_registry::keywords_for(&target);
        let ms_match = if !kws.is_empty() && !ms_servers.is_empty() {
            ms_servers
                .iter()
                .find(|(name, _, _)| kws.iter().all(|k| name.contains(&k.to_lowercase())))
                .map(|(_, cur, max)| (*cur, *max))
        } else {
            None
        };
        final_handles.push(tokio::spawn(async move {
            let players = match (&hp, status_port, &client_opt) {
                (Some((host, _)), Some(sp), Some(client)) => {
                    fetch_status_players(client, host, sp).await.or(ms_match)
                }
                _ => ms_match,
            };
            if let Some(ms) = icmp_val {
                return (target, Some(ms), players);
            }
            if let Some((host, Some(port))) = hp {
                if let Some(ms) = tcp_connect_rtt(&host, port).await {
                    return (target, Some(ms), players);
                }
            }
            (target, None, players)
        }));
    }

    let mut results = serde_json::Map::new();
    let mut players_map = serde_json::Map::new();
    for h in final_handles {
        if let Ok((target, ms, players)) = h.await {
            results.insert(
                target.clone(),
                match ms {
                    Some(v) => Value::from(v),
                    None => Value::Null,
                },
            );
            players_map.insert(
                target,
                match players {
                    Some((cur, max)) => serde_json::json!({ "current": cur, "max": max }),
                    None => Value::Null,
                },
            );
        }
    }
    serde_json::json!({
        "ok": true,
        "results": Value::Object(results),
        "players": Value::Object(players_map),
        "checkedAt": now_ms()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ping_ms_handles_zh_and_en_outputs() {
        assert_eq!(parse_ping_ms("来自 1.2.3.4 的回复: 字节=32 时间=28ms TTL=54"), Some(28));
        assert_eq!(parse_ping_ms("来自 127.0.0.1 的回复: 字节=32 时间<1ms TTL=128"), Some(1));
        assert_eq!(parse_ping_ms("\u{FFFD}\u{FFFD} 1.2.3.4: \u{FFFD}\u{FFFD}=32 \u{FFFD}\u{FFFD}=35ms TTL=54"), Some(35));
        assert_eq!(parse_ping_ms("Reply from 1.2.3.4: bytes=32 time=42ms TTL=54"), Some(42));
        assert_eq!(parse_ping_ms("Request timed out."), None);
    }
}
