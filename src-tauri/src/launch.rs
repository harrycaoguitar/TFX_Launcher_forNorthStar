use crate::{ea, process, settings};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tauri::{AppHandle, Emitter};
use windows_sys::Win32::Foundation::{BOOL, HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetWindowThreadProcessId, ShowWindow, SW_HIDE,
};

const CN_MASTER: &str = "https://nscn.wolf109909.top";
const GLOBAL_MASTER: &str = "https://northstar.tf";
const CORE_MOD_DIRS: &[&str] = &[
    "R2Northstar/mods/Northstar.Client",
    "R2Northstar/mods/Northstar.Custom",
    "R2Northstar/mods/Northstar.CustomServers",
];

fn data_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let d_root = PathBuf::from(r"D:\TFX-Launcher-Data\northstar-clients");
    if d_root.is_dir() {
        roots.push(d_root);
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local_base = PathBuf::from(local);
        for name in &["TFX Launcher", "tfx-launcher", "TFX-Launcher"] {
            let p = local_base.join(name).join("northstar-clients");
            if p.is_dir() {
                roots.push(p);
            }
        }
    }
    roots
}

/// Detects whether `root` currently has `cn` or `global` Northstar binaries installed on disk.
pub fn detect_installed_channel(root: &Path) -> Option<(&'static str, String)> {
    let has_root_ns = root.join("Northstar.dll").is_file();
    let has_root_launcher = root.join("launcher.dll").is_file();
    let has_profile_ns = root.join("R2Northstar").join("Northstar.dll").is_file();
    let mod_ver = crate::mods::read_json_lenient(
        &root
            .join("R2Northstar")
            .join("mods")
            .join("Northstar.Client")
            .join("mod.json"),
    )
    .and_then(|v| v.get("Version").and_then(|x| x.as_str()).map(|x| x.to_string()))
    .unwrap_or_default();

    if has_root_ns && has_root_launcher && !has_profile_ns {
        Some(("cn", if mod_ver.is_empty() { "1.17.7".into() } else { mod_ver }))
    } else if has_profile_ns && !has_root_ns {
        Some(("global", if mod_ver.is_empty() { "1.31.13".into() } else { mod_ver }))
    } else {
        None
    }
}

/// Checks strictly on disk whether all required binaries and core mods for `region`
/// (`cn` or `global`) are present so a partially deleted Northstar install never
/// silently launches vanilla Titanfall 2.
pub fn is_channel_ready_on_disk(root: &Path, region: &str) -> bool {
    if !root.join("Titanfall2.exe").is_file() || !root.join("NorthstarLauncher.exe").is_file() {
        return false;
    }
    let has_core_mods = CORE_MOD_DIRS
        .iter()
        .all(|rel| root.join(rel).join("mod.json").is_file());
    if !has_core_mods {
        return false;
    }
    if region == "global" {
        !root.join("Northstar.dll").is_file()
            && root.join("R2Northstar").join("Northstar.dll").is_file()
            && root.join("bin").join("x64_retail").join("wsock32.dll").is_file()
    } else {
        root.join("Northstar.dll").is_file()
            && root.join("launcher.dll").is_file()
            && !root.join("R2Northstar").join("Northstar.dll").is_file()
    }
}

/// Finds a valid cached Northstar distribution bundle (`manifest.json` + `payload/`) for `region`.
fn find_bundle_for_channel(region: &str) -> Option<(PathBuf, Value)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    for data_root in data_roots() {
        // 1. Prefer user's channel-cache snapshots under transactions/*/*/channel-cache/<region>
        if let Ok(tx_roots) = fs::read_dir(data_root.join("transactions")) {
            for r in tx_roots.flatten() {
                if let Ok(profiles) = fs::read_dir(r.path()) {
                    for p in profiles.flatten() {
                        let c = p.path().join("channel-cache").join(region);
                        if c.join("manifest.json").is_file() && c.join("payload").is_dir() {
                            candidates.push(c);
                        }
                    }
                }
            }
        }
        // 2. Cached updates pointer bundles/updates/<region>.json
        let upd_ptr = data_root.join("bundles").join("updates").join(format!("{region}.json"));
        if let Ok(raw) = fs::read_to_string(&upd_ptr) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(dir) = v.get("directory").and_then(|d| d.as_str()) {
                    let c = data_root.join("bundles").join("updates").join(dir);
                    if c.join("manifest.json").is_file() && c.join("payload").is_dir() {
                        candidates.push(c);
                    }
                }
            }
        }
        // 3. Bundled distributions under bundles/bundled/<region>-*
        if let Ok(entries) = fs::read_dir(data_root.join("bundles").join("bundled")) {
            let prefix = format!("{region}-");
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with(&prefix) && e.path().join("manifest.json").is_file() && e.path().join("payload").is_dir() {
                    candidates.push(e.path());
                }
            }
        }
    }

    for dir in candidates {
        if let Ok(raw) = fs::read_to_string(dir.join("manifest.json")) {
            if let Ok(manifest) = serde_json::from_str::<Value>(&raw) {
                if manifest.get("channel").and_then(|v| v.as_str()) == Some(region)
                    && manifest.get("files").and_then(|v| v.as_array()).map(|a| !a.is_empty()).unwrap_or(false)
                {
                    return Some((dir, manifest));
                }
            }
        }
    }
    None
}

/// Flattens a versioned `enabledmods.json` (`{"Version":1,"Mod":{"1.0":true}}`) to flat `{"Mod":true}`
/// when switching to CN 1.17.7, preserving all user enable/disable choices.
fn flatten_enabled_mods_for_cn(profile: &Path) {
    let path = profile.join("enabledmods.json");
    let Ok(raw) = fs::read_to_string(&path) else { return; };
    let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else { return; };
    if !obj.contains_key("Version") {
        return;
    }
    let mut flat = serde_json::Map::new();
    for (k, v) in obj {
        if k == "Version" {
            continue;
        }
        match v {
            Value::Bool(b) => {
                flat.insert(k, Value::Bool(b));
            }
            Value::Object(ver_map) => {
                let on = ver_map.values().any(|x| x.as_bool() == Some(true));
                flat.insert(k, Value::Bool(on));
            }
            _ => {}
        }
    }
    if let Ok(body) = serde_json::to_string_pretty(&Value::Object(flat)) {
        let tmp = path.with_extension("json.tmp");
        if fs::write(&tmp, body).is_ok() {
            let _ = fs::rename(&tmp, &path);
        }
    }
}

/// Guarantees that Northstar core mods (`Northstar.Client`, `Northstar.Custom`,
/// `Northstar.CustomServers`) are enabled in `<profile>/enabledmods.json`, disables any
/// stray `VanillaPlus` entry inside a Northstar profile, and flattens versioned JSON when
/// launching CN 1.17.7 (which cannot parse `{"Version": 1, ...}` and would otherwise
/// boot into the vanilla main menu while showing the Northstar taskbar icon).
pub fn ensure_northstar_core_mods_enabled(profile: &Path, is_cn: bool) {
    if is_cn {
        flatten_enabled_mods_for_cn(profile);
    }
    let path = profile.join("enabledmods.json");
    let Ok(raw) = fs::read_to_string(&path) else { return; };
    let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(raw.trim_start_matches('\u{feff}')) else {
        return;
    };
    let mut changed = false;
    let is_versioned = obj.contains_key("Version");
    for core in ["Northstar.Client", "Northstar.Custom", "Northstar.CustomServers"] {
        match obj.get_mut(core) {
            Some(Value::Bool(b)) if !*b => {
                *b = true;
                changed = true;
            }
            Some(Value::Object(ver_map)) => {
                let any_disabled = ver_map.values().any(|v| v.as_bool() == Some(false));
                if any_disabled || ver_map.is_empty() {
                    for v in ver_map.values_mut() {
                        *v = Value::Bool(true);
                    }
                    if ver_map.is_empty() {
                        obj.remove(core);
                    }
                    changed = true;
                }
            }
            None if !is_versioned => {
                obj.insert(core.to_string(), Value::Bool(true));
                changed = true;
            }
            _ => {}
        }
    }
    // Never allow VanillaPlus to stay enabled inside a Northstar profile.
    if let Some(vp) = obj.get_mut("VanillaPlus") {
        match vp {
            Value::Bool(b) if *b => {
                *b = false;
                changed = true;
            }
            Value::Object(ver_map) => {
                if ver_map.values().any(|v| v.as_bool() == Some(true)) {
                    for v in ver_map.values_mut() {
                        *v = Value::Bool(false);
                    }
                    changed = true;
                }
            }
            _ => {}
        }
    }
    if changed {
        if let Ok(body) = serde_json::to_string_pretty(&Value::Object(obj)) {
            let tmp = path.with_extension("json.tmp");
            if fs::write(&tmp, body).is_ok() {
                let _ = fs::rename(&tmp, &path);
            }
        }
    }
}

/// Switches the installed Northstar core files in `root` to `target_region` (`cn` or `global`)
/// using the validated local bundle cache. Touches ONLY official Northstar loader & core mod files;
/// never modifies user Mods or DDS/VTF skins.
pub fn ensure_channel_installed(root: &Path, target_region: &str) -> Result<bool, String> {
    let reg = if target_region == "global" { "global" } else { "cn" };
    if is_channel_ready_on_disk(root, reg) {
        return Ok(false);
    }
    let Some((bundle_dir, manifest)) = find_bundle_for_channel(reg) else {
        return Err(format!(
            "当前游戏目录安装的是另一区服的北极星内核，且未在本地缓存中找到 {reg} 发行版文件。请先用 2.0 切换一次或安装对应区服客户端。"
        ));
    };

    let payload_dir = bundle_dir.join("payload");
    let files = manifest
        .get("files")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "北极星客户端清单缺少文件列表".to_string())?;

    // 1. Remove conflicting loader binaries from the opposite channel only.
    if reg == "cn" {
        let _ = fs::remove_file(root.join("R2Northstar").join("Northstar.dll"));
    } else {
        let _ = fs::remove_file(root.join("Northstar.dll"));
        let _ = fs::remove_file(root.join("launcher.dll"));
    }

    // 2. Replace ONLY the 3 official Northstar core mod folders (never touch user mods!).
    for core_rel in CORE_MOD_DIRS {
        let target_dir = root.join(core_rel);
        if target_dir.is_dir() {
            let _ = fs::remove_dir_all(&target_dir);
        }
    }

    // 3. Copy all official distribution files from payload -> root.
    for entry in files {
        let Some(rel) = entry.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        if rel.contains("..") || rel.starts_with('/') || rel.starts_with('\\') {
            continue;
        }
        let src = payload_dir.join(rel);
        let dst = root.join(rel);
        if !src.is_file() {
            return Err(format!("北极星缓存文件缺失：{rel}"));
        }
        if let Some(parent) = dst.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("创建目录失败 {rel}：{e}"))?;
        }
        fs::copy(&src, &dst).map_err(|e| format!("写入北极星文件失败 {rel}：{e}"))?;
    }

    if reg == "cn" {
        flatten_enabled_mods_for_cn(&root.join("R2Northstar"));
    }

    Ok(true)
}

pub fn northstar_client_status(region: &str) -> Value {
    let conf = settings::load();
    let reg = if region == "global" { "global" } else { "cn" };
    let root = settings::resolve_game_root(&conf, reg);
    let root_path = PathBuf::from(&root);
    let detected = if !root.is_empty() && root_path.is_dir() {
        detect_installed_channel(&root_path)
    } else {
        None
    };
    let active = !root.is_empty() && is_channel_ready_on_disk(&root_path, reg);
    let installed = active;
    let version = if active {
        detected
            .as_ref()
            .filter(|(c, _)| *c == reg)
            .map(|(_, v)| v.clone())
            .unwrap_or_else(|| {
                if reg == "global" {
                    "1.31.16".to_string()
                } else {
                    "1.17.7".to_string()
                }
            })
    } else {
        String::new()
    };

    json!({
        "ok": true,
        "installed": installed,
        "active": active,
        "version": version,
        "installedVersion": version,
        "selectedVersion": version,
        "region": reg,
        "root": root
    })
}

pub fn copy_global_loader_for_official(root: &Path) -> bool {
    let profile = root.join("R2Titanfall");
    let dst_bin = root.join("bin").join("x64_retail");
    let _ = fs::create_dir_all(&profile);
    let _ = fs::create_dir_all(&dst_bin);

    // 1. Try cached global bundle first
    if let Some((bundle_dir, _)) = find_bundle_for_channel("global") {
        let payload = bundle_dir.join("payload");
        let src_ns = payload.join("R2Northstar").join("Northstar.dll");
        let src_wsock = payload.join("bin").join("x64_retail").join("wsock32.dll");
        if src_ns.is_file() && src_wsock.is_file() {
            if fs::copy(&src_ns, profile.join("Northstar.dll")).is_ok()
                && fs::copy(&src_wsock, dst_bin.join("wsock32.dll")).is_ok()
            {
                return true;
            }
        }
    }
    // 2. Fallback: already-installed Global R2Northstar/Northstar.dll in game root
    let live_ns = root.join("R2Northstar").join("Northstar.dll");
    let live_wsock = dst_bin.join("wsock32.dll");
    if live_ns.is_file() && live_wsock.is_file() {
        return fs::copy(&live_ns, profile.join("Northstar.dll")).is_ok();
    }
    false
}

pub fn vanilla_client_status() -> Value {
    let conf = settings::load();
    let root = settings::resolve_game_root(&conf, "cn");
    let root_path = PathBuf::from(&root);
    let installed = !root.is_empty() && crate::installer::is_vanilla_plus_installed(&root_path);
    json!({
        "ok": true,
        "installed": installed,
        "verified": installed,
        "version": if installed { "2.5.1" } else { "" },
        "root": root
    })
}

pub fn dds_protection_status() -> Value {
    let conf = settings::load();
    let root = settings::resolve_game_root(&conf, "cn");
    let ready = !root.is_empty() && settings::is_valid_game_dir(&PathBuf::from(&root));
    let enabled = conf
        .get("ddsProtectionEnabled")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    json!({
        "ok": true,
        "game": { "ready": ready, "path": root },
        "protection": { "enabled": enabled, "state": if ready { "ready" } else { "missing" }, "originalsReady": ready }
    })
}

pub fn dds_protection_set(enabled: bool) -> Result<Value, String> {
    settings::save(&json!({ "ddsProtectionEnabled": enabled }))?;
    Ok(dds_protection_status())
}

fn is_private_match_or_qa_kv(lower: &str) -> bool {
    lower == "+map"
        || lower.starts_with("+map=")
        || lower == "+map_background"
        || lower.starts_with("+map_background=")
        || lower == "-tfx_qa_autojoin"
        || lower.starts_with("-tfx_qa_autojoin=")
        || lower == "+ns_auth_allow_insecure"
        || lower.starts_with("+ns_auth_allow_insecure=")
        || lower == "+ns_report_server_to_masterserver"
        || lower.starts_with("+ns_report_server_to_masterserver=")
        || lower == "+ns_matchmaker_hostname"
        || lower.starts_with("+ns_matchmaker_hostname=")
}

/// Automatically writes `<root>/ns_startup_args.txt` to match the active mode
/// (`cn`, `global`, or `vanilla`) so stale masterserver / `+map` / `-profile`
/// flags in another game directory never override launches.
pub fn sync_startup_args_file(root: &Path, raw_nsargs: &str, game_version: &str, region: &str) {
    if !root.is_dir() {
        return;
    }
    let startup_path = root.join("ns_startup_args.txt");
    let mut tokens = Vec::new();
    let clean = build_launch_args(raw_nsargs, game_version, region, false);
    if !clean.iter().any(|a| a.eq_ignore_ascii_case("-multiple")) {
        tokens.push("-multiple".to_string());
    }
    for tok in clean {
        if game_version != "northstar" && tok.eq_ignore_ascii_case("-noallocconsole") {
            continue;
        }
        if !tokens.iter().any(|existing| existing == &tok) || tok.starts_with("http") {
            tokens.push(tok);
        }
    }
    let line = tokens.join(" ");
    let tmp = root.join("ns_startup_args.txt.tmp");
    if fs::write(&tmp, format!("{line}\r\n")).is_ok() {
        let _ = fs::rename(&tmp, &startup_path);
    }
}

pub fn sync_startup_args_from_conf(conf: &Value) {
    let server = conf
        .get("modProfileServer")
        .and_then(|v| v.as_str())
        .unwrap_or("cn");
    let gv = if server == "official" { "vanilla" } else { "northstar" };
    let region = if server == "global" { "global" } else { "cn" };
    let root_str = settings::resolve_game_root(conf, region);
    if root_str.is_empty() {
        return;
    }
    let raw_nsargs = conf.get("nsargs").and_then(|v| v.as_str()).unwrap_or("-multiple");
    sync_startup_args_file(Path::new(&root_str), raw_nsargs, gv, region);
}

/// Exact 1:1 port of 2.0 `northstar-region.js` & `official-launch.js` launch arguments,
/// stripping private-match `+map` and QA flags across CN, Global, and Vanilla modes.
pub fn build_launch_args(raw_nsargs: &str, game_version: &str, region: &str, vanilla_mods: bool) -> Vec<String> {
    let tokens: Vec<String> = raw_nsargs.split_whitespace().map(|s| s.to_string()).collect();
    let mut out = Vec::new();

    if game_version == "northstar" {
        let mut i = 0;
        while i < tokens.len() {
            let lower = tokens[i].to_ascii_lowercase();
            if lower.starts_with("+ns_masterserver_hostname=") {
                i += 1;
                continue;
            }
            if lower == "+ns_masterserver_hostname" || is_private_match_or_qa_kv(&lower) {
                let has_eq = lower.contains('=');
                i += 1;
                if !has_eq && i < tokens.len() && !tokens[i].starts_with('+') && !tokens[i].starts_with('-') {
                    i += 1;
                }
                continue;
            }
            if lower == "-vanilla"
                || lower.starts_with("-vanilla=")
                || lower == "-nostubs"
                || lower.starts_with("-nostubs=")
                || lower == "-northstar=0"
                || lower == "-northstar=false"
                || lower == "-norestrictservercommands"
                || lower.starts_with("-norestrictservercommands=")
            {
                i += 1;
                continue;
            }
            out.push(tokens[i].clone());
            i += 1;
        }
        let host = if region == "global" { GLOBAL_MASTER } else { CN_MASTER };
        out.push("+ns_masterserver_hostname".to_string());
        out.push(host.to_string());
        if !out.iter().any(|a| a.eq_ignore_ascii_case("-noallocconsole")) {
            out.push("-noallocconsole".to_string());
        }
        return out;
    }

    // Vanilla (clean or with VanillaPlus mods)
    let mut i = 0;
    while i < tokens.len() {
        let lower = tokens[i].to_ascii_lowercase();
        let is_flag = matches!(
            lower.as_str(),
            "-northstar" | "-vanilla" | "-norestrictservercommands" | "-noallocconsole"
        ) || lower.starts_with("-northstar=")
            || lower.starts_with("-vanilla=")
            || lower.starts_with("-norestrictservercommands=")
            || lower.starts_with("-noallocconsole=");
        if is_flag {
            i += 1;
            continue;
        }
        let is_kv = lower == "-profile"
            || lower.starts_with("-profile=")
            || lower == "-northstardll"
            || lower.starts_with("-northstardll=")
            || lower.starts_with("+ns_")
            || is_private_match_or_qa_kv(&lower);
        if is_kv {
            let has_eq = lower.contains('=');
            i += 1;
            if !has_eq && i < tokens.len() && !tokens[i].starts_with('+') && !tokens[i].starts_with('-') {
                i += 1;
            }
            continue;
        }
        out.push(tokens[i].clone());
        i += 1;
    }

    if vanilla_mods {
        out.push("-northstar".to_string());
        out.push("-vanilla".to_string());
        out.push("-profile=R2Titanfall".to_string());
        out.push("-noallocconsole".to_string());
    }
    out
}

unsafe extern "system" fn hide_console_enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let target_pid = lparam as u32;
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == target_pid {
        let mut class_buf = [0u16; 64];
        let len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
        if len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..len as usize]);
            if class_name == "ConsoleWindowClass" {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }
    1
}

/// Hides ONLY `ConsoleWindowClass` windows owned by `pid` (never touches the Titanfall 2 game window).
fn spawn_console_hider(pid: u32) {
    std::thread::spawn(move || {
        for _ in 0..35 {
            unsafe {
                EnumWindows(Some(hide_console_enum_proc), pid as LPARAM);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
}

pub fn sanitize_connect_addr(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 128 {
        return None;
    }
    if !trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | ':' | '-' | '[' | ']'))
    {
        return None;
    }
    Some(trimmed.to_string())
}

/// Stages or removes a lightweight one-shot Squirrel UI helper mod (`TFX.DirectConnect`)
/// inside `<profile>/mods/` so Northstar executes `ClientCommand("connect <ip:port>")`
/// right after the main menu initializes (and removes it on normal launches).
fn sanitize_master_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 96 {
        return None;
    }
    if trimmed
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Inspects the installed Northstar.Client scripts / Northstar.dll on disk to determine
/// whether the active Northstar build exposes `NSGetGameServers()` (Global 1.31.x)
/// or index-based `NSGetServerID(i)` / `NSGetServerName(i)` (CN 1.17.7 / older forks).
pub fn detect_has_ns_get_game_servers(root: &Path, profile_dir: &Path, region: &str) -> bool {
    let browser_nut = profile_dir
        .join("mods")
        .join("Northstar.Client")
        .join("mod")
        .join("scripts")
        .join("vscripts")
        .join("ui")
        .join("menu_ns_serverbrowser.nut");
    if let Ok(text) = fs::read_to_string(&browser_nut) {
        if text.contains("NSGetGameServers") {
            return true;
        }
        if text.contains("NSGetServerName") || text.contains("NSGetServerCount") {
            return false;
        }
    }
    if let Some((ch, _)) = detect_installed_channel(root) {
        if ch == "cn" {
            return false;
        }
        let dll_path = profile_dir.join("Northstar.dll");
        if let Ok(bytes) = fs::read(&dll_path) {
            return bytes
                .windows(b"NSGetGameServers".len())
                .any(|w| w == b"NSGetGameServers");
        }
    }
    region == "global"
}

pub fn build_direct_connect_nut(
    use_game_servers_api: bool,
    addr: Option<&str>,
    master_id: Option<&str>,
    keywords: &[String],
) -> String {
    let is_global = use_game_servers_api;
    let has_auth_match = master_id.is_some() || !keywords.is_empty();
    let match_expr = if let Some(mid) = master_id {
        if is_global {
            format!("srv.id == \"{mid}\"")
        } else {
            format!("srvId == \"{mid}\"")
        }
    } else if !keywords.is_empty() {
        keywords
            .iter()
            .map(|kw| {
                let escaped = kw.replace('\\', "\\\\").replace('"', "\\\"");
                format!("lowerName.find( \"{}\" ) != null", escaped.to_lowercase())
            })
            .collect::<Vec<_>>()
            .join(" && ")
    } else {
        "false".to_string()
    };
    let fallback_cmd = match addr {
        Some(target) => format!("ClientCommand( \"connect {target}\" )"),
        None => "// No fallback IP for live masterserver-only room".to_string(),
    };
    let server_loop = if is_global {
        format!(
            r#"            array<ServerInfo> servers = NSGetGameServers()
            foreach ( ServerInfo srv in servers )
            {{
                string lowerName = srv.name.tolower()
                if ( {match_expr} )
                {{
                    printt( "[TFX.DirectConnect] Matched masterserver room: " + srv.name + " (id=" + srv.id + ")" )
                    NSTryAuthWithServer( srv.index, "" )"#
        )
    } else {
        format!(
            r#"            int serverCount = NSGetServerCount()
            for ( int i = 0; i < serverCount; i++ )
            {{
                string srvId = NSGetServerID( i )
                string srvName = NSGetServerName( i )
                string lowerName = srvName.tolower()
                if ( {match_expr} )
                {{
                    printt( "[TFX.DirectConnect] Matched masterserver room: " + srvName + " (id=" + srvId + ")" )
                    NSTryAuthWithServer( i, "" )"#
        )
    };
    format!(
        r#"untyped
global function TFX_DirectConnect_Init

struct {{
    bool didRun = false
}} file

void function TFX_DirectConnect_Init()
{{
    if ( file.didRun )
        return
    file.didRun = true
    thread TFX_DirectConnect_Run()
}}

void function TFX_DirectConnect_Run()
{{
    wait 2.0
    float waited = 0.0
    printt( "[TFX.DirectConnect] Waiting for Northstar masterserver authentication..." )
    while ( waited < 30.0 && !NSIsMasterServerAuthenticated() )
    {{
        wait 0.25
        waited += 0.25
    }}

    // Mode 1: Official Northstar masterserver auth flow (works even if server disables insecure connect)
    if ( NSIsMasterServerAuthenticated() && ({has_auth}) )
    {{
        printt( "[TFX.DirectConnect] Masterserver authenticated after " + waited + "s, requesting server list..." )
        if ( !NSIsRequestingServerList() )
        {{
            NSClearRecievedServerList()
            NSRequestServerList()
        }}
        float listWait = 0.0
        while ( NSIsRequestingServerList() && listWait < 10.0 )
        {{
            wait 0.2
            listWait += 0.2
        }}
        if ( NSMasterServerConnectionSuccessful() && NSGetServerCount() > 0 )
        {{
{server_loop}
                    float authWait = 0.0
                    while ( NSIsAuthenticatingWithServer() && authWait < 12.0 )
                    {{
                        wait 0.2
                        authWait += 0.2
                    }}
                    if ( NSWasAuthSuccessful() )
                    {{
                        printt( "[TFX.DirectConnect] Server auth succeeded, connecting via NSConnectToAuthedServer()" )
                        NSConnectToAuthedServer()
                        return
                    }}
                    printt( "[TFX.DirectConnect] Server auth failed: " + NSGetAuthFailReason() )
                    break
                }}
            }}
        }}
        else
        {{
            printt( "[TFX.DirectConnect] Server list request empty or failed" )
        }}
    }}
    else
    {{
        printt( "[TFX.DirectConnect] Masterserver auth timed out after " + waited + "s, falling back to direct connect" )
    }}

    // Mode 2: Seamless fallback to direct UDP connect (when masterserver is down or server unlisted)
    {fallback_cmd}
}}
"#,
        has_auth = if has_auth_match { "true" } else { "false" },
        server_loop = server_loop,
        fallback_cmd = fallback_cmd
    )
}

fn sync_direct_connect_mod(
    root: &Path,
    profile_dir: &Path,
    region: &str,
    addr: Option<&str>,
    master_id: Option<&str>,
    keywords: &[String],
) {
    let mod_dir = profile_dir.join("mods").join("TFX.DirectConnect");
    if addr.is_none() && master_id.is_none() {
        if mod_dir.exists() {
            let _ = fs::remove_dir_all(&mod_dir);
        }
        return;
    }
    let ui_dir = mod_dir.join("mod").join("scripts").join("vscripts").join("ui");
    if fs::create_dir_all(&ui_dir).is_err() {
        return;
    }
    let mod_json = r#"{
  "Name": "TFX.DirectConnect",
  "Description": "TFX Launcher one-shot direct connect helper",
  "Version": "1.0.0",
  "LoadPriority": 100,
  "Scripts": [
    {
      "Path": "ui/tfx_direct_connect.nut",
      "RunOn": "UI",
      "UICallback": {
        "After": "TFX_DirectConnect_Init"
      }
    }
  ]
}
"#;
    let use_game_servers_api = detect_has_ns_get_game_servers(root, profile_dir, region);
    let nut_script = build_direct_connect_nut(use_game_servers_api, addr, master_id, keywords);
    let _ = fs::write(mod_dir.join("mod.json"), mod_json);
    let _ = fs::write(ui_dir.join("tfx_direct_connect.nut"), nut_script);

    // Schedule automatic cleanup right after Northstar finishes loading UI scripts
    // (watches nslog for UICodeCallback_UIInit; max 45s ceiling) so the temporary helper
    // mod never lingers on disk.
    static DIRECT_MOD_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let my_gen = DIRECT_MOD_GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    let cleanup_dir = mod_dir.clone();
    let logs_dir = profile_dir.join("logs");
    let started_at = std::time::SystemTime::now();
    tokio::spawn(async move {
        for _ in 0..45 {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            if DIRECT_MOD_GEN.load(std::sync::atomic::Ordering::SeqCst) != my_gen {
                return;
            }
            if let Ok(entries) = fs::read_dir(&logs_dir) {
                let mut ui_loaded = false;
                for entry in entries.flatten() {
                    let p = entry.path();
                    let is_nslog = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .map(|n| n.starts_with("nslog") && n.ends_with(".txt"))
                        .unwrap_or(false);
                    if !is_nslog {
                        continue;
                    }
                    let recent = entry
                        .metadata()
                        .and_then(|m| m.modified())
                        .map(|t| t >= started_at)
                        .unwrap_or(false);
                    if recent {
                        if let Ok(text) = fs::read_to_string(&p) {
                            if text.contains("UICodeCallback_UIInit") {
                                ui_loaded = true;
                                break;
                            }
                        }
                    }
                }
                if ui_loaded {
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                    break;
                }
            }
        }
        // Phase 1: Immediately wipe the server address from disk by replacing the script
        // with a valid no-op stub. Keeping the file present and non-empty prevents Titanfall 2
        // from throwing "Engine Error: Script not found or empty" when the player changes
        // video settings or reloads the UI VM while the game is still running.
        let nut_path = cleanup_dir
            .join("mod")
            .join("scripts")
            .join("vscripts")
            .join("ui")
            .join("tfx_direct_connect.nut");
        if DIRECT_MOD_GEN.load(std::sync::atomic::Ordering::SeqCst) == my_gen && nut_path.exists() {
            let _ = fs::write(
                &nut_path,
                "untyped\nglobal function TFX_DirectConnect_Init\nvoid function TFX_DirectConnect_Init() {}\n",
            );
        }

        // Phase 2: Wait until Titanfall2.exe / NorthstarLauncher.exe has actually exited,
        // then remove the temporary TFX.DirectConnect directory cleanly.
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3)).await;
            if DIRECT_MOD_GEN.load(std::sync::atomic::Ordering::SeqCst) != my_gen {
                return;
            }
            let snap = crate::process::snapshot();
            let game_running = snap.processes.iter().any(|p| {
                let n = p.image.to_ascii_lowercase();
                n == "titanfall2.exe" || n == "northstarlauncher.exe"
            });
            if !game_running {
                if cleanup_dir.exists() {
                    let _ = fs::remove_dir_all(&cleanup_dir);
                }
                return;
            }
        }
    });

    let enabled_path = profile_dir.join("enabledmods.json");
    if let Ok(raw) = fs::read_to_string(&enabled_path) {
        if let Ok(mut doc) = serde_json::from_str::<Value>(&raw) {
            if let Some(obj) = doc.as_object_mut() {
                if obj.get("TFX.DirectConnect").and_then(|v| v.as_bool()) != Some(true) {
                    obj.insert("TFX.DirectConnect".to_string(), Value::Bool(true));
                    if let Ok(text) = serde_json::to_string_pretty(&doc) {
                        let _ = fs::write(&enabled_path, text);
                    }
                }
            }
        }
    }
}

pub fn resolve_origin_startup_suppression(
    ea_emulator: bool,
    lsx_owner: &crate::ea_lsx::LsxPortOwner,
    official_ea_running: bool,
    external_emu_proc: Option<&str>,
) -> Option<String> {
    if ea_emulator {
        return Some("builtin-ea-emulator".to_string());
    }
    if let crate::ea_lsx::LsxPortOwner::ExternalEmulator(holder) = lsx_owner {
        return Some(format!("external-lsx:{holder}"));
    }
    if let Some(proc_name) = external_emu_proc {
        if !proc_name.trim().is_empty() {
            return Some(format!("external-emulator-process:{proc_name}"));
        }
    }
    if official_ea_running || matches!(lsx_owner, crate::ea_lsx::LsxPortOwner::OfficialEa(_)) {
        return Some("official-ea-already-running".to_string());
    }
    None
}

/// Returns true when `root` uses the Global 1.31.x `wsock32.dll` proxy + `R2Northstar/Northstar.dll`
/// layout (where `Titanfall2.exe -northstar` loads Northstar directly without `NorthstarLauncher.exe`).
/// CN 1.17.7 uses root `Northstar.dll` + `launcher.dll` and MUST be launched via `NorthstarLauncher.exe`.
pub fn uses_wsock_proxy_layout(root: &Path) -> bool {
    !root.join("Northstar.dll").is_file()
        && root.join("R2Northstar").join("Northstar.dll").is_file()
        && root.join("bin").join("x64_retail").join("wsock32.dll").is_file()
}

pub fn resolve_launch_executable(root: &Path, gv: &str, ea_emulator: bool) -> &'static str {
    if gv != "northstar" {
        return "Titanfall2.exe";
    }
    if ea_emulator && uses_wsock_proxy_layout(root) {
        "Titanfall2.exe"
    } else {
        "NorthstarLauncher.exe"
    }
}

pub fn apply_ea_launch_flags(
    args: &mut Vec<String>,
    gv: &str,
    uses_proxy_loader: bool,
    suppress_origin_startup: bool,
) {
    if gv == "northstar" && uses_proxy_loader {
        if !args
            .iter()
            .any(|a| a.eq_ignore_ascii_case("-northstar") || a.to_ascii_lowercase().starts_with("-northstar="))
        {
            args.push("-northstar".to_string());
        }
    }
    if suppress_origin_startup {
        if !args
            .iter()
            .any(|a| a.eq_ignore_ascii_case("-noOriginStartup") || a.to_ascii_lowercase().starts_with("-nooriginstartup="))
        {
            // NorthstarLauncher.exe checks "-noOriginStartup" case-sensitively via strstr.
            args.push("-noOriginStartup".to_string());
        }
    }
}

pub async fn launch_game(app: &AppHandle, game_version: &str, connect_addr: Option<&str>) -> Result<Value, String> {
    let gv = if game_version == "vanilla" { "vanilla" } else { "northstar" };
    let conf = settings::load();
    let ea_emulator = conf.get("eaEmulator").and_then(|v| v.as_bool()).unwrap_or(false);
    let region = conf
        .get("northstarRegion")
        .and_then(|v| v.as_str())
        .unwrap_or("cn");
    let vanilla_mods = gv == "vanilla"
        && conf
            .get("vanillaModsEnabled")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

    let root = settings::resolve_game_root(&conf, if gv == "vanilla" { "cn" } else { region });
    if root.is_empty() {
        let msg = if gv == "northstar" && region == "global" {
            "请先设置国际服独立游戏目录。"
        } else {
            "尚未选择游戏目录，请先在首页选择 Titanfall 2 目录。"
        };
        let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": msg }));
        return Err(msg.into());
    }
    let root_path = PathBuf::from(&root);
    crate::logger::info(
        "launch",
        &format!(
            "launch_game version={gv} region={region} direct={} ea_emulator={ea_emulator} root={root}",
            connect_addr.is_some()
        ),
    );
    if !settings::is_valid_game_dir(&root_path) {
        let msg = "所选目录缺少 Titanfall2.exe 或 r2 资源目录。";
        crate::logger::error("launch", msg);
        let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": msg }));
        return Err(msg.into());
    }

    let _ = app.emit("launch-status", json!({ "state": "starting", "gameVersion": gv }));

    // Native <2ms Win32 process guard — zero PowerShell!
    let snap = process::snapshot();
    if process::has_game_running(&snap, Some(&root)) {
        let msg = "泰坦陨落 2 或北极星客户端已在运行，请先退出后再启动。";
        let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": msg }));
        return Err(msg.into());
    }

    // If built-in EA emulator is OFF, ensure any lingering TFX LSX listener is stopped
    // so it never conflicts with EA App or a third-party EA emulator on port 3216.
    if !ea_emulator && crate::ea_lsx::is_running() {
        crate::ea_lsx::stop();
    }

    // Detect external EA emulators (port 3216 LSX listener or known emulator processes)
    // and already-running EA App / Origin so NorthstarLauncher.exe will NOT auto-launch
    // EA App and conflict with an active EA emulator.
    let lsx_owner = if ea_emulator {
        crate::ea_lsx::LsxPortOwner::SelfBuiltin
    } else {
        crate::ea_lsx::inspect_lsx_port_owner()
    };
    let official_ea_running = process::has_official_ea_running(&snap);
    let external_emu_proc = if ea_emulator {
        None
    } else {
        process::detect_external_ea_emulator_process()
    };
    let suppress_reason = resolve_origin_startup_suppression(
        ea_emulator,
        &lsx_owner,
        official_ea_running,
        external_emu_proc.as_deref(),
    );
    if let Some(reason) = suppress_reason.as_deref() {
        crate::logger::info(
            "launch",
            &format!("Suppressing Origin/EA auto-startup via -noOriginStartup (reason={reason})"),
        );
    }

    // Automatically swap the installed Northstar distribution (CN 1.17.7 <-> Global 1.31.13)
    // when both share the same Titanfall 2 directory.
    if gv == "northstar" {
        if let Err(err) = ensure_channel_installed(&root_path, region) {
            let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": &err }));
            return Err(err);
        }
        if !is_channel_ready_on_disk(&root_path, region) {
            let label = if region == "global" { "NorthstarEN" } else { "NorthstarCN" };
            let msg = format!("{label} 核心文件缺失或已被删除，请先重新安装后再启动。");
            crate::logger::error("launch", &msg);
            let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": &msg }));
            return Err(msg);
        }
        crate::mods::ensure_profile_projected_for_launch(&root_path, &conf, if region == "global" { "global" } else { "cn" });
        let ns_profile = settings::resolve_profile_dir(&root_path, &conf, false);
        let is_cn_installed = !uses_wsock_proxy_layout(&root_path);
        ensure_northstar_core_mods_enabled(&ns_profile, is_cn_installed);
    } else if vanilla_mods {
        if !crate::installer::is_vanilla_plus_installed(&root_path) {
            let msg = "Vanilla+ 官服模组组件文件缺失或已被删除，请先重新安装后再启动。".to_string();
            crate::logger::error("launch", &msg);
            let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": &msg }));
            return Err(msg);
        }
        crate::mods::sync_shared_mods_for_official_launch(&root_path, &conf);
        crate::mods::ensure_profile_projected_for_launch(&root_path, &conf, "official");
    }

    let proxy_loader = gv == "northstar" && uses_wsock_proxy_layout(&root_path);
    let exe_name = resolve_launch_executable(&root_path, gv, ea_emulator);
    let exe_path = root_path.join(exe_name);
    if !exe_path.is_file() {
        let msg = format!("缺少 {exe_name}，请检查所选游戏目录或重新安装北极星客户端。");
        let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": msg }));
        return Err(msg);
    }

    let raw_nsargs = conf.get("nsargs").and_then(|v| v.as_str()).unwrap_or("");
    let mut args = build_launch_args(raw_nsargs, gv, region, vanilla_mods);
    if gv == "northstar" {
        let resolved_profile = settings::resolve_profile_dir(&root_path, &conf, false);
        if resolved_profile == root_path.join("R2Northstar") {
            let mut stripped = Vec::with_capacity(args.len());
            let mut idx = 0;
            while idx < args.len() {
                let lower = args[idx].to_ascii_lowercase();
                if lower.starts_with("-profile=") {
                    idx += 1;
                    continue;
                }
                if lower == "-profile" {
                    idx += 1;
                    if idx < args.len() && !args[idx].starts_with('-') && !args[idx].starts_with('+') {
                        idx += 1;
                    }
                    continue;
                }
                stripped.push(args[idx].clone());
                idx += 1;
            }
            args = stripped;
        }
    }
    apply_ea_launch_flags(&mut args, gv, proxy_loader, suppress_reason.is_some());
    let startup_arg_str = args.join(" ");
    sync_startup_args_file(&root_path, &startup_arg_str, gv, region);
    let master_connect_id = connect_addr
        .and_then(|raw| raw.trim().strip_prefix("ms:"))
        .and_then(sanitize_master_id);
    let clean_connect_addr = connect_addr
        .and_then(crate::direct_registry::resolve_target)
        .and_then(|resolved| sanitize_connect_addr(&resolved));
    let connect_keywords = connect_addr
        .map(crate::direct_registry::keywords_for)
        .unwrap_or_default();

    let ea_env = if ea_emulator {
        let _ = app.emit("launch-status", json!({ "state": "starting", "gameVersion": gv, "phase": "prepare-ea" }));
        match ea::prepare_for_launch(&root_path).await {
            Ok(env) => Some(env),
            Err(err) => {
                let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": &err }));
                return Err(err);
            }
        }
    } else {
        None
    };

    // Sync `ns_masterserver_hostname` inside `autoexec_ns_client.cfg` if present,
    // and stage (or clean up) the one-shot `TFX.DirectConnect` Squirrel UI helper mod.
    if gv == "northstar" {
        let profile = settings::resolve_profile_dir(&root_path, &conf, false);
        sync_direct_connect_mod(
            &root_path,
            &profile,
            region,
            clean_connect_addr.as_deref(),
            master_connect_id.as_deref(),
            &connect_keywords,
        );
        let cfg_path = profile
            .join("mods")
            .join("Northstar.Client")
            .join("mod")
            .join("cfg")
            .join("autoexec_ns_client.cfg");
        let target_host = if region == "global" { GLOBAL_MASTER } else { CN_MASTER };
        if let Ok(body) = fs::read_to_string(&cfg_path) {
            let mut found = false;
            let eol = if body.contains("\r\n") { "\r\n" } else { "\n" };
            let mut lines: Vec<String> = body
                .lines()
                .map(|line| {
                    let trimmed = line.trim_start();
                    if trimmed.to_ascii_lowercase().starts_with("ns_masterserver_hostname") {
                        found = true;
                        format!("ns_masterserver_hostname \"{target_host}\"")
                    } else {
                        line.to_string()
                    }
                })
                .collect();
            if !found {
                lines.push(format!("ns_masterserver_hostname \"{target_host}\""));
            }
            let updated = lines.join(eol) + eol;
            if updated != body {
                let tmp = cfg_path.with_extension("cfg.tmp");
                if fs::write(&tmp, &updated).is_ok() {
                    let _ = fs::rename(&tmp, &cfg_path);
                }
            }
        }
    }

    let _ = app.emit("launch-status", json!({ "state": "starting", "gameVersion": gv, "phase": "wait-game" }));

    let mut cmd = Command::new(&exe_path);
    cmd.args(&args)
        .current_dir(&root_path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(env_map) = ea_env {
        cmd.envs(env_map);
        let existing_path = std::env::var_os("PATH").unwrap_or_default();
        let bin_dir = root_path.join("bin").join("x64_retail");
        let combined_path = format!(
            "{};{};{}",
            bin_dir.display(),
            root_path.display(),
            existing_path.to_string_lossy()
        );
        cmd.env("PATH", combined_path);
    }
    let child = cmd.spawn()
        .map_err(|e| {
            let msg = format!("拉起 {exe_name} 失败：{e}");
            let _ = app.emit("launch-status", json!({ "state": "failed", "gameVersion": gv, "error": &msg }));
            msg
        })?;

    let pid = child.id();
    if gv == "northstar" || vanilla_mods {
        spawn_console_hider(pid);
    }

    let _ = app.emit("launch-status", json!({ "state": "starting", "gameVersion": gv, "phase": "spawned", "pid": pid }));

    let app_clone = app.clone();
    let gv_owned = gv.to_string();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
        let _ = app_clone.emit("launch-status", json!({ "state": "confirmed", "gameVersion": gv_owned, "pid": pid }));
    });

    Ok(json!({ "ok": true, "pid": pid, "executable": exe_path.to_string_lossy(), "args": args }))
}
