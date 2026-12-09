use crate::settings;
use serde::Serialize;
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

const CORE_MODS: &[&str] = &[
    "Northstar.Client",
    "Northstar.Custom",
    "Northstar.CustomServers",
    "VanillaPlus",
];

#[derive(Debug, Clone, Serialize)]
pub struct ModItem {
    pub name: String,
    pub manifest_name: Option<String>,
    pub author: String,
    pub description: String,
    pub version: String,
    #[serde(rename = "stateVersion")]
    pub state_version: String,
    pub required: bool,
    pub disabled: bool,
    #[serde(rename = "stateControl")]
    pub state_control: bool,
    pub folder_name: String,
    pub folder_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModLibrary {
    pub all: Vec<ModItem>,
    pub enabled: Vec<ModItem>,
    pub disabled: Vec<ModItem>,
}

const SERVER_MODS_FILE: &str = ".tfx-server-mods.json";
const SERVERS: &[&str] = &["cn", "global", "official"];

fn selected_server(conf: &Value) -> &'static str {
    match conf.get("modProfileServer").and_then(|v| v.as_str()) {
        Some("official") => "official",
        Some("global") => "global",
        Some("cn") => "cn",
        _ => {
            if conf.get("northstarRegion").and_then(|v| v.as_str()) == Some("global") {
                "global"
            } else {
                "cn"
            }
        }
    }
}

fn is_independent(conf: &Value) -> bool {
    conf.get("independentServerMods")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

fn resolve_server_profile(conf: &Value, server: &str) -> Option<PathBuf> {
    let region = if server == "global" { "global" } else { "cn" };
    let root_str = settings::resolve_game_root(conf, region);
    if root_str.is_empty() {
        return None;
    }
    let root = PathBuf::from(&root_str);
    if !root.exists() {
        return None;
    }
    let profile = settings::resolve_profile_dir(&root, conf, server == "official");
    if profile.is_dir() {
        Some(profile)
    } else {
        None
    }
}

struct ProfileContext {
    profile: PathBuf,
    shared_ns: Option<PathBuf>,
    server: &'static str,
    independent: bool,
}

fn profile_context_for(conf: &Value) -> Option<ProfileContext> {
    let server = selected_server(conf);
    let independent = is_independent(conf);
    let profile = resolve_server_profile(conf, server)?;
    // Personal mods in R2Northstar are ALWAYS shared with Vanilla+ (R2Titanfall)
    // regardless of `independentServerMods`; only enabled/disabled toggles are isolated.
    let shared_ns = if server == "official" {
        let root_str = settings::resolve_game_root(conf, "cn");
        let root = PathBuf::from(&root_str);
        let ns_profile = settings::resolve_profile_dir(&root, conf, false);
        if ns_profile != profile && ns_profile.is_dir() {
            Some(ns_profile)
        } else {
            None
        }
    } else {
        None
    };
    Some(ProfileContext {
        profile,
        shared_ns,
        server,
        independent,
    })
}

fn profile_context() -> Option<ProfileContext> {
    let conf = settings::load();
    profile_context_for(&conf)
}

fn compatible_choice(server: &str, name: &str, on: bool) -> bool {
    if name.eq_ignore_ascii_case("VanillaPlus") {
        return server == "official";
    }
    if CORE_MODS.contains(&name) {
        return server != "official";
    }
    on
}

fn write_json_atomic(path: &Path, doc: &Value) -> Result<(), String> {
    let body = serde_json::to_string_pretty(doc).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, format!("{body}\n")).map_err(|e| format!("写入 {} 失败: {e}", path.display()))?;
    fs::rename(&tmp, path).map_err(|e| format!("提交 {} 失败: {e}", path.display()))?;
    Ok(())
}

fn read_server_meta(profile: &Path) -> Option<Value> {
    let mut meta = read_json_lenient(&profile.join(SERVER_MODS_FILE))?;
    let obj = meta.as_object_mut()?;
    let schema = obj.get("schemaVersion").and_then(|v| v.as_u64()).unwrap_or(0);
    if schema != 1 && schema != 2 {
        return None;
    }
    if !obj.get("cn").map(|v| v.is_object()).unwrap_or(false)
        || !obj.get("global").map(|v| v.is_object()).unwrap_or(false)
    {
        return None;
    }
    if schema == 1 || !obj.get("official").map(|v| v.is_object()).unwrap_or(false) {
        let active = obj
            .get("activeRegion")
            .and_then(|v| v.as_str())
            .unwrap_or("cn")
            .to_string();
        let seed = obj.get(&active).cloned().unwrap_or_else(|| json!({}));
        obj.insert("official".to_string(), seed);
        obj.insert("schemaVersion".to_string(), json!(2));
    }
    Some(meta)
}

fn build_initial_meta(profile: &Path, active_server: &str, live_doc: &Value, mods: &[ModItem]) -> Value {
    let mut cn_map = Map::new();
    let mut global_map = Map::new();
    let mut official_map = Map::new();
    for m in mods {
        let on = m.required || is_enabled_in_doc(live_doc, &m.name, &m.state_version);
        cn_map.insert(m.name.clone(), Value::Bool(compatible_choice("cn", &m.name, on)));
        global_map.insert(m.name.clone(), Value::Bool(compatible_choice("global", &m.name, on)));
        official_map.insert(m.name.clone(), Value::Bool(compatible_choice("official", &m.name, on)));
    }
    json!({
        "schemaVersion": 2,
        "profile": profile.to_string_lossy(),
        "activeRegion": active_server,
        "cn": Value::Object(cn_map),
        "global": Value::Object(global_map),
        "official": Value::Object(official_map),
    })
}

fn reconcile_meta(meta: &mut Value, live_doc: &Value, mods: &[ModItem], active_server: &str) {
    for m in mods {
        let on = m.required || is_enabled_in_doc(live_doc, &m.name, &m.state_version);
        if let Some(map) = meta.get_mut(active_server).and_then(|v| v.as_object_mut()) {
            map.insert(m.name.clone(), Value::Bool(compatible_choice(active_server, &m.name, on)));
        }
        for &other in SERVERS {
            if other == active_server {
                continue;
            }
            if let Some(map) = meta.get_mut(other).and_then(|v| v.as_object_mut()) {
                if !map.contains_key(&m.name) {
                    map.insert(m.name.clone(), Value::Bool(compatible_choice(other, &m.name, false)));
                } else {
                    let prev = map.get(&m.name).and_then(|v| v.as_bool()).unwrap_or(false);
                    map.insert(m.name.clone(), Value::Bool(compatible_choice(other, &m.name, prev)));
                }
            }
        }
    }
}

fn project_enabledmods(meta: &Value, server: &str, mods: &[ModItem]) -> Value {
    let choices = meta.get(server).and_then(|v| v.as_object());
    let versioned = server != "cn";
    let mut doc = Map::new();
    if versioned {
        doc.insert("Version".to_string(), json!(1));
    }
    for m in mods {
        let chosen = choices
            .and_then(|c| c.get(&m.name))
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let on = compatible_choice(server, &m.name, m.required || chosen);
        if versioned {
            let entry = doc
                .entry(m.name.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(vmap) = entry.as_object_mut() {
                vmap.insert(m.state_version.clone(), Value::Bool(on));
            }
        } else {
            doc.insert(m.name.clone(), Value::Bool(on));
        }
    }
    Value::Object(doc)
}

fn list_profile_mods_with_shared(
    profile: &Path,
    shared_ns: Option<&Path>,
    enabled_doc: &Value,
    fallback_ns_doc: Option<&Value>,
) -> Vec<ModItem> {
    let mut items = Vec::new();
    scan_profile_into(profile, enabled_doc, None, &mut items);
    if let Some(ns_profile) = shared_ns {
        let mut shared_items = Vec::new();
        scan_profile_into(ns_profile, enabled_doc, fallback_ns_doc, &mut shared_items);
        for item in shared_items {
            if item.required
                || CORE_MODS.contains(&item.name.as_str())
                || item.name.eq_ignore_ascii_case("VanillaPlus")
                || items
                    .iter()
                    .any(|existing| existing.name == item.name || existing.folder_name == item.folder_name)
            {
                continue;
            }
            items.push(item);
        }
    }
    items
}

fn resolve_shared_ns_for_server(conf: &Value, server: &str, profile: &Path) -> Option<PathBuf> {
    if server != "official" {
        return None;
    }
    let root_str = settings::resolve_game_root(conf, "cn");
    if root_str.is_empty() {
        return None;
    }
    let ns_profile = settings::resolve_profile_dir(&PathBuf::from(&root_str), conf, false);
    if ns_profile != profile && ns_profile.is_dir() {
        Some(ns_profile)
    } else {
        None
    }
}

/// Synchronizes `<profile>/.tfx-server-mods.json` and projects `<profile>/enabledmods.json`
/// whenever settings change (`cn` / `global` / `official` or `independentServerMods` toggle).
pub fn transition_server_profiles(before: &Value, next: &Value) {
    let before_ind = is_independent(before);
    let next_ind = is_independent(next);
    if !before_ind && !next_ind {
        return;
    }

    let old_server = selected_server(before);
    let next_server = selected_server(next);
    let old_profile = resolve_server_profile(before, old_server);
    let next_profile = resolve_server_profile(next, next_server);

    if before_ind {
        if let Some(ref prof) = old_profile {
            let live_doc = read_json_lenient(&prof.join("enabledmods.json")).unwrap_or_else(|| json!({}));
            let shared_ns = resolve_shared_ns_for_server(before, old_server, prof);
            let mods = list_profile_mods_with_shared(prof, shared_ns.as_deref(), &live_doc, None);
            let mut meta = read_server_meta(prof)
                .unwrap_or_else(|| build_initial_meta(prof, old_server, &live_doc, &mods));
            let active = meta
                .get("activeRegion")
                .and_then(|v| v.as_str())
                .unwrap_or(old_server)
                .to_string();
            if active == old_server {
                reconcile_meta(&mut meta, &live_doc, &mods, old_server);
            } else {
                let projected = project_enabledmods(&meta, old_server, &mods);
                let _ = write_json_atomic(&prof.join("enabledmods.json"), &projected);
                if let Some(obj) = meta.as_object_mut() {
                    obj.insert("activeRegion".to_string(), json!(old_server));
                }
            }
            let _ = write_json_atomic(&prof.join(SERVER_MODS_FILE), &meta);
        }
    }

    if next_ind {
        if let Some(ref prof) = next_profile {
            let live_doc = read_json_lenient(&prof.join("enabledmods.json")).unwrap_or_else(|| json!({}));
            let shared_ns = resolve_shared_ns_for_server(next, next_server, prof);
            let fallback_ns = if !before_ind {
                shared_ns
                    .as_ref()
                    .and_then(|p| read_json_lenient(&p.join("enabledmods.json")))
            } else {
                None
            };
            let mods = list_profile_mods_with_shared(
                prof,
                shared_ns.as_deref(),
                &live_doc,
                fallback_ns.as_ref(),
            );
            let mut meta = match read_server_meta(prof) {
                Some(mut existing) => {
                    if !before_ind {
                        // Re-enabling adopts currently shared choices ONLY for the selected server.
                        reconcile_meta(&mut existing, &live_doc, &mods, next_server);
                    } else if old_profile.as_deref() != Some(prof.as_path()) {
                        let active = existing
                            .get("activeRegion")
                            .and_then(|v| v.as_str())
                            .unwrap_or(next_server)
                            .to_string();
                        reconcile_meta(&mut existing, &live_doc, &mods, &active);
                    }
                    existing
                }
                None => build_initial_meta(prof, next_server, &live_doc, &mods),
            };
            let projected = project_enabledmods(&meta, next_server, &mods);
            let _ = write_json_atomic(&prof.join("enabledmods.json"), &projected);
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("activeRegion".to_string(), json!(next_server));
            }
            let _ = write_json_atomic(&prof.join(SERVER_MODS_FILE), &meta);
        }
    }
}

/// Ensures `enabledmods.json` is projected to the exact server being launched when
/// `independentServerMods` is enabled.
pub fn ensure_profile_projected_for_launch(root: &Path, conf: &Value, server: &str) {
    if !is_independent(conf) {
        return;
    }
    let profile = settings::resolve_profile_dir(root, conf, server == "official");
    if !profile.is_dir() {
        return;
    }
    let live_doc = read_json_lenient(&profile.join("enabledmods.json")).unwrap_or_else(|| json!({}));
    let shared_ns = resolve_shared_ns_for_server(conf, server, &profile);
    let mods = list_profile_mods_with_shared(&profile, shared_ns.as_deref(), &live_doc, None);
    let mut meta = read_server_meta(&profile)
        .unwrap_or_else(|| build_initial_meta(&profile, server, &live_doc, &mods));
    let active = meta
        .get("activeRegion")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    if active == server {
        reconcile_meta(&mut meta, &live_doc, &mods, server);
    }
    let projected = project_enabledmods(&meta, server, &mods);
    let _ = write_json_atomic(&profile.join("enabledmods.json"), &projected);
    if let Some(obj) = meta.as_object_mut() {
        obj.insert("activeRegion".to_string(), json!(server));
    }
    let _ = write_json_atomic(&profile.join(SERVER_MODS_FILE), &meta);
}

fn strip_jsonc(input: &str) -> String {
    let s = input.trim_start_matches('\u{feff}');
    let bytes = s.as_bytes();
    let mut no_comments = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let mut in_string = false;
    let mut escaped = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            no_comments.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            i += 1;
            continue;
        }

        if b == b'"' {
            in_string = true;
            no_comments.push(b);
            i += 1;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
        } else {
            no_comments.push(b);
            i += 1;
        }
    }

    // Remove trailing commas before `}` or `]` outside strings.
    let mut out = Vec::with_capacity(no_comments.len());
    let mut j = 0;
    in_string = false;
    escaped = false;
    while j < no_comments.len() {
        let b = no_comments[j];
        if in_string {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            j += 1;
            continue;
        }
        if b == b'"' {
            in_string = true;
            out.push(b);
            j += 1;
        } else if b == b',' {
            let mut k = j + 1;
            while k < no_comments.len() && no_comments[k].is_ascii_whitespace() {
                k += 1;
            }
            if k < no_comments.len() && (no_comments[k] == b'}' || no_comments[k] == b']') {
                j += 1;
                continue;
            }
            out.push(b);
            j += 1;
        } else {
            out.push(b);
            j += 1;
        }
    }

    String::from_utf8_lossy(&out).into_owned()
}

pub(crate) fn read_json_lenient(path: &Path) -> Option<Value> {
    let raw = fs::read_to_string(path).ok()?;
    let cleaned = strip_jsonc(&raw);
    serde_json::from_str(&cleaned).ok()
}

fn is_enabled_in_doc(doc: &Value, name: &str, version: &str) -> bool {
    let obj = match doc.as_object() {
        Some(o) => o,
        None => return true,
    };
    let versioned = obj.get("Version").and_then(|v| v.as_u64()).is_some();
    match obj.get(name) {
        Some(Value::Bool(b)) => *b,
        Some(Value::Object(versions)) if versioned => {
            if let Some(Value::Bool(b)) = versions.get(version) {
                *b
            } else {
                versions.values().next().and_then(|v| v.as_bool()).unwrap_or(true)
            }
        }
        _ => true,
    }
}

fn scan_mods_in_dir(dir: &Path, enabled_doc: &Value, out: &mut Vec<ModItem>, pkg_author: Option<&str>) {
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let mod_json = match read_json_lenient(&path.join("mod.json")) {
            Some(v) => v,
            None => continue,
        };
        let name = mod_json
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("unknown")
            .trim()
            .to_string();
        if name.eq_ignore_ascii_case("TFX.DirectConnect") {
            continue;
        }
        let version = mod_json
            .get("Version")
            .and_then(|v| v.as_str())
            .unwrap_or("1.0.0")
            .trim()
            .to_string();
        let description = mod_json
            .get("Description")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let author = pkg_author
            .map(|s| s.to_string())
            .or_else(|| {
                fs::read_to_string(path.join("thunderstore_author.txt"))
                    .ok()
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
            })
            .or_else(|| {
                mod_json
                    .get("Author")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim().to_string())
            })
            .unwrap_or_default();
        let manifest_name = read_json_lenient(&path.join("manifest.json"))
            .and_then(|m| m.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()));
        let required = CORE_MODS.contains(&name.as_str())
            || mod_json
                .get("RequiredOnClient")
                .and_then(|v| v.as_bool())
                .unwrap_or(false)
                && CORE_MODS.iter().any(|c| name.eq_ignore_ascii_case(c));
        let disabled = !required && !is_enabled_in_doc(enabled_doc, &name, &version);
        let folder_name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        out.push(ModItem {
            name,
            manifest_name,
            author,
            description,
            version: version.clone(),
            state_version: version,
            required,
            disabled,
            state_control: !required,
            folder_name,
            folder_path: path.to_string_lossy().into_owned(),
        });
    }
}

fn has_mod_entry(doc: &Value, name: &str) -> bool {
    doc.as_object().map(|o| o.contains_key(name)).unwrap_or(false)
}

fn scan_profile_into(
    profile: &Path,
    enabled_doc: &Value,
    fallback_doc: Option<&Value>,
    out: &mut Vec<ModItem>,
) {
    let mut temp = Vec::new();
    scan_mods_in_dir(&profile.join("mods"), enabled_doc, &mut temp, None);

    if let Ok(pkgs) = fs::read_dir(profile.join("packages")) {
        for pkg in pkgs.flatten() {
            let pkg_path = pkg.path();
            if !pkg_path.is_dir() {
                continue;
            }
            let pkg_name = pkg.file_name().to_string_lossy().into_owned();
            let author = pkg_name.split('-').next().filter(|s| !s.is_empty());
            let mods_sub = pkg_path.join("mods");
            if mods_sub.is_dir() {
                scan_mods_in_dir(&mods_sub, enabled_doc, &mut temp, author);
            }
        }
    }

    if let Some(fb) = fallback_doc {
        for item in &mut temp {
            if !item.required && !has_mod_entry(enabled_doc, &item.name) && has_mod_entry(fb, &item.name) {
                item.disabled = !is_enabled_in_doc(fb, &item.name, &item.state_version);
            }
        }
    }

    out.extend(temp);
}

pub fn scan_library() -> ModLibrary {
    scan_library_with_conf(&settings::load())
}

pub fn scan_library_with_conf(conf: &Value) -> ModLibrary {
    let ctx = match profile_context_for(conf) {
        Some(ctx) => ctx,
        None => {
            return ModLibrary {
                all: vec![],
                enabled: vec![],
                disabled: vec![],
            };
        }
    };

    if ctx.independent {
        let live_doc = read_json_lenient(&ctx.profile.join("enabledmods.json")).unwrap_or_else(|| json!({}));
        let mods = list_profile_mods_with_shared(&ctx.profile, ctx.shared_ns.as_deref(), &live_doc, None);
        let mut meta = read_server_meta(&ctx.profile)
            .unwrap_or_else(|| build_initial_meta(&ctx.profile, ctx.server, &live_doc, &mods));
        let active = meta
            .get("activeRegion")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if active != ctx.server {
            let projected = project_enabledmods(&meta, ctx.server, &mods);
            let _ = write_json_atomic(&ctx.profile.join("enabledmods.json"), &projected);
            if let Some(obj) = meta.as_object_mut() {
                obj.insert("activeRegion".to_string(), json!(ctx.server));
            }
            let _ = write_json_atomic(&ctx.profile.join(SERVER_MODS_FILE), &meta);
        } else if !ctx.profile.join(SERVER_MODS_FILE).is_file() {
            let _ = write_json_atomic(&ctx.profile.join(SERVER_MODS_FILE), &meta);
        }
    }

    let enabled_doc = read_json_lenient(&ctx.profile.join("enabledmods.json")).unwrap_or_else(|| json!({}));
    // When independent mode is OFF, personal mods shared with R2Northstar read their state
    // directly from R2Northstar/enabledmods.json (the shared truth), while R2Titanfall keeps
    // VanillaPlus / CORE_MODS states in R2Titanfall/enabledmods.json.
    let all = if !ctx.independent && ctx.server == "official" {
        let ns_doc = ctx
            .shared_ns
            .as_ref()
            .and_then(|p| read_json_lenient(&p.join("enabledmods.json")));
        let mut items = Vec::new();
        scan_profile_into(&ctx.profile, &enabled_doc, None, &mut items);
        if let Some(ref ns_profile) = ctx.shared_ns {
            let shared_primary = ns_doc.as_ref().unwrap_or(&enabled_doc);
            let mut shared_items = Vec::new();
            scan_profile_into(ns_profile, shared_primary, Some(&enabled_doc), &mut shared_items);
            for item in shared_items {
                if item.required
                    || CORE_MODS.contains(&item.name.as_str())
                    || item.name.eq_ignore_ascii_case("VanillaPlus")
                    || items
                        .iter()
                        .any(|existing| existing.name == item.name || existing.folder_name == item.folder_name)
                {
                    continue;
                }
                items.push(item);
            }
        }
        items
    } else {
        list_profile_mods_with_shared(&ctx.profile, ctx.shared_ns.as_deref(), &enabled_doc, None)
    };

    let enabled = all.iter().filter(|m| !m.disabled).cloned().collect();
    let disabled = all.iter().filter(|m| m.disabled).cloned().collect();
    ModLibrary {
        all,
        enabled,
        disabled,
    }
}

fn update_enabled_file(
    profile: &Path,
    rows: &[&Value],
    current_lib: &ModLibrary,
    skip_special: bool,
) -> Result<(), String> {
    let state_path = profile.join("enabledmods.json");
    let mut doc = read_json_lenient(&state_path).unwrap_or_else(|| json!({}));
    if !doc.is_object() {
        doc = json!({});
    }
    let versioned = doc.get("Version").and_then(|v| v.as_u64()).is_some();

    if let Some(obj) = doc.as_object_mut() {
        for row in rows {
            let enabled = row.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
            if let Some(names) = row.get("names").and_then(|v| v.as_array()) {
                for n in names {
                    if let Some(name) = n.as_str() {
                        if CORE_MODS.contains(&name) && !enabled {
                            continue;
                        }
                        if skip_special && (CORE_MODS.contains(&name) || name.eq_ignore_ascii_case("VanillaPlus")) {
                            continue;
                        }
                        if versioned {
                            let ver = current_lib
                                .all
                                .iter()
                                .find(|m| m.name == name)
                                .map(|m| m.state_version.clone())
                                .unwrap_or_else(|| "1.0.0".to_string());
                            let entry = obj
                                .entry(name.to_string())
                                .or_insert_with(|| Value::Object(Map::new()));
                            if let Some(vmap) = entry.as_object_mut() {
                                vmap.insert(ver, Value::Bool(enabled));
                            } else {
                                *entry = json!({ ver: enabled });
                            }
                        } else {
                            obj.insert(name.to_string(), Value::Bool(enabled));
                        }
                    }
                }
            }
        }
    }

    let body = serde_json::to_string_pretty(&doc).map_err(|e| e.to_string())?;
    let tmp = state_path.with_extension("json.tmp");
    fs::write(&tmp, &body).map_err(|e| format!("写入 enabledmods.json 失败: {e}"))?;
    fs::rename(&tmp, &state_path).map_err(|e| format!("提交 enabledmods.json 失败: {e}"))?;
    Ok(())
}

pub fn set_mod_state(selections: &Value) -> Result<ModLibrary, String> {
    set_mod_state_with_conf(&settings::load(), selections)
}

pub fn set_mod_state_with_conf(conf: &Value, selections: &Value) -> Result<ModLibrary, String> {
    let ctx = profile_context_for(conf).ok_or_else(|| "未找到 Northstar 配置目录".to_string())?;

    let rows: Vec<&Value> = if let Some(arr) = selections.get("selections").and_then(|v| v.as_array()) {
        arr.iter().collect()
    } else if selections.get("names").is_some() {
        vec![selections]
    } else {
        vec![]
    };

    let current_lib = scan_library_with_conf(conf);
    update_enabled_file(&ctx.profile, &rows, &current_lib, false)?;

    if ctx.independent {
        let live_doc = read_json_lenient(&ctx.profile.join("enabledmods.json")).unwrap_or_else(|| json!({}));
        let mods = list_profile_mods_with_shared(&ctx.profile, ctx.shared_ns.as_deref(), &live_doc, None);
        let mut meta = read_server_meta(&ctx.profile)
            .unwrap_or_else(|| build_initial_meta(&ctx.profile, ctx.server, &live_doc, &mods));
        if let Some(server_map) = meta.get_mut(ctx.server).and_then(|v| v.as_object_mut()) {
            for row in &rows {
                let enabled = row.get("enabled").and_then(|v| v.as_bool()).unwrap_or(true);
                if let Some(names) = row.get("names").and_then(|v| v.as_array()) {
                    for n in names {
                        if let Some(name) = n.as_str() {
                            server_map.insert(
                                name.to_string(),
                                Value::Bool(compatible_choice(ctx.server, name, enabled)),
                            );
                        }
                    }
                }
            }
        }
        if let Some(obj) = meta.as_object_mut() {
            obj.insert("activeRegion".to_string(), json!(ctx.server));
        }
        let _ = write_json_atomic(&ctx.profile.join(SERVER_MODS_FILE), &meta);
    } else if let Some(ref ns_profile) = ctx.shared_ns {
        let _ = update_enabled_file(ns_profile, &rows, &current_lib, true);
    } else if let Some(official_profile) = resolve_server_profile(conf, "official") {
        // Shared mode: keep R2Titanfall/enabledmods.json synced when toggling from CN/Global.
        if official_profile != ctx.profile && official_profile.is_dir() {
            let _ = update_enabled_file(&official_profile, &rows, &current_lib, true);
        }
    }
    Ok(scan_library_with_conf(conf))
}

#[cfg(windows)]
fn create_dir_junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(link)
        .arg(target)
        .creation_flags(CREATE_NO_WINDOW)
        .output();
}

/// Always links personal (non-core) mods from the shared Northstar profile into `R2Titanfall`
/// so Vanilla+ sees the same installed mod inventory. Only mirrors `enabledmods.json` toggle
/// states from `R2Northstar` when `independentServerMods` is false.
pub fn sync_shared_mods_for_official_launch(root: &Path, conf: &Value) {
    let independent = is_independent(conf);
    let official_profile = root.join("R2Titanfall");
    let ns_profile = settings::resolve_profile_dir(root, conf, false);
    if !official_profile.is_dir() || !ns_profile.is_dir() || ns_profile == official_profile {
        return;
    }

    let official_mods = official_profile.join("mods");
    let _ = fs::create_dir_all(&official_mods);
    if let Ok(entries) = fs::read_dir(ns_profile.join("mods")) {
        for entry in entries.flatten() {
            let src = entry.path();
            if !src.is_dir() {
                continue;
            }
            let mod_name = read_json_lenient(&src.join("mod.json"))
                .and_then(|v| v.get("Name").and_then(|n| n.as_str()).map(|s| s.trim().to_string()))
                .unwrap_or_default();
            if CORE_MODS.contains(&mod_name.as_str()) || mod_name.eq_ignore_ascii_case("VanillaPlus") {
                continue;
            }
            let dst = official_mods.join(entry.file_name());
            if !dst.exists() {
                #[cfg(windows)]
                create_dir_junction(&dst, &src);
            }
        }
    }

    let official_pkgs = official_profile.join("packages");
    let _ = fs::create_dir_all(&official_pkgs);
    if let Ok(entries) = fs::read_dir(ns_profile.join("packages")) {
        for entry in entries.flatten() {
            let src = entry.path();
            if !src.is_dir() {
                continue;
            }
            let folder = entry.file_name().to_string_lossy().into_owned();
            if folder.to_ascii_lowercase().contains("vanillaplus") {
                continue;
            }
            let dst = official_pkgs.join(entry.file_name());
            if !dst.exists() {
                #[cfg(windows)]
                create_dir_junction(&dst, &src);
            }
        }
    }

    if independent {
        return;
    }

    // Mirror shared personal mod enabled/disabled states from R2Northstar/enabledmods.json
    // into R2Titanfall/enabledmods.json while keeping VanillaPlus enabled and Northstar core disabled.
    let ns_doc = read_json_lenient(&ns_profile.join("enabledmods.json")).unwrap_or_else(|| json!({}));
    let off_path = official_profile.join("enabledmods.json");
    let mut off_doc = read_json_lenient(&off_path).unwrap_or_else(|| json!({ "Version": 1 }));
    if !off_doc.is_object() {
        off_doc = json!({ "Version": 1 });
    }
    let versioned = off_doc.get("Version").and_then(|v| v.as_u64()).is_some();
    let ns_mods = list_profile_mods_with_shared(&ns_profile, None, &ns_doc, None);
    if let Some(obj) = off_doc.as_object_mut() {
        for m in &ns_mods {
            if CORE_MODS.contains(&m.name.as_str()) || m.name.eq_ignore_ascii_case("VanillaPlus") {
                continue;
            }
            let on = is_enabled_in_doc(&ns_doc, &m.name, &m.state_version);
            if versioned {
                let entry = obj
                    .entry(m.name.clone())
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(vmap) = entry.as_object_mut() {
                    vmap.insert(m.state_version.clone(), Value::Bool(on));
                } else {
                    *entry = json!({ m.state_version.clone(): on });
                }
            } else {
                obj.insert(m.name.clone(), Value::Bool(on));
            }
        }
    }
    let _ = write_json_atomic(&off_path, &off_doc);
}

pub fn remove_mod(name: &str) -> Result<ModLibrary, String> {
    if CORE_MODS.contains(&name) {
        return Err("北极星核心组件不可卸载。".into());
    }
    let lib = scan_library();
    if name == "allmods" {
        for item in lib.all {
            if !item.required && !item.folder_path.is_empty() {
                let _ = fs::remove_dir_all(&item.folder_path);
            }
        }
        return Ok(scan_library());
    }
    if let Some(item) = lib.all.into_iter().find(|m| m.name == name && !m.required) {
        let target = PathBuf::from(&item.folder_path);
        if target.is_dir() {
            fs::remove_dir_all(&target).map_err(|e| format!("卸载模组失败：{e}"))?;
        }
    }
    Ok(scan_library())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_jsonc_parses_vanillaplus_style_comments_and_trailing_commas() {
        let raw = "\u{feff}{\n\t\"Name\": \"VanillaPlus\",\n\t\"Description\": \"https://northstar.tf // keep in string\",\n\t\"Dependencies\": {\n\t\t// Core\n\t\t\"VP_HAS_CLIENT\": \"Northstar.Client\",\n\t\t/* Block */\n\t\t\"VP_HAS_CUSTOM\": \"Northstar.Custom\",\n\t},\n}";
        let parsed: Value = serde_json::from_str(&strip_jsonc(raw)).expect("valid json after strip");
        assert_eq!(parsed["Name"], "VanillaPlus");
        assert_eq!(parsed["Description"], "https://northstar.tf // keep in string");
        assert_eq!(parsed["Dependencies"]["VP_HAS_CUSTOM"], "Northstar.Custom");
    }

    #[test]
    fn shared_official_scan_includes_northstar_personal_mods() {
        let base = std::env::temp_dir().join(format!("tfx_shared_mod_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let ns_mods = base.join("R2Northstar").join("mods");
        let off_mods = base.join("R2Titanfall").join("mods");
        fs::create_dir_all(ns_mods.join("Northstar.Client")).unwrap();
        fs::create_dir_all(ns_mods.join("MySkinMod")).unwrap();
        fs::create_dir_all(off_mods.join("NP.VanillaPlus")).unwrap();
        fs::write(ns_mods.join("Northstar.Client").join("mod.json"), r#"{"Name":"Northstar.Client","Version":"1.0.0"}"#).unwrap();
        fs::write(ns_mods.join("MySkinMod").join("mod.json"), r#"{"Name":"MySkinMod","Version":"1.2.0"}"#).unwrap();
        fs::write(off_mods.join("NP.VanillaPlus").join("mod.json"), r#"{"Name":"VanillaPlus","Version":"2.5.1"}"#).unwrap();

        let off_doc = json!({});
        let ns_doc = json!({"MySkinMod": false});
        let mut all = Vec::new();
        scan_profile_into(&base.join("R2Titanfall"), &off_doc, None, &mut all);
        let mut shared = Vec::new();
        scan_profile_into(&base.join("R2Northstar"), &off_doc, Some(&ns_doc), &mut shared);
        for item in shared {
            if !item.required && !CORE_MODS.contains(&item.name.as_str()) && !item.name.eq_ignore_ascii_case("VanillaPlus") {
                all.push(item);
            }
        }
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|m| m.name == "VanillaPlus" && !m.disabled));
        assert!(all.iter().any(|m| m.name == "MySkinMod" && m.disabled));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn independent_server_mods_isolate_cn_and_global_toggles() {
        let base = std::env::temp_dir().join(format!("tfx_indep_mod_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let ns_mods = base.join("R2Northstar").join("mods");
        fs::create_dir_all(ns_mods.join("Northstar.Client")).unwrap();
        fs::create_dir_all(ns_mods.join("VisualOpt")).unwrap();
        fs::write(ns_mods.join("Northstar.Client").join("mod.json"), r#"{"Name":"Northstar.Client","Version":"1.0.0"}"#).unwrap();
        fs::write(ns_mods.join("VisualOpt").join("mod.json"), r#"{"Name":"画面优化","Version":"1.0.2"}"#).unwrap();
        // Start with 画面优化 disabled in shared enabledmods.json
        fs::write(base.join("R2Northstar").join("enabledmods.json"), r#"{"画面优化": false}"#).unwrap();

        let conf_shared_cn = json!({
            "gamepath": base.to_string_lossy(),
            "globalGamepath": base.to_string_lossy(),
            "modProfileServer": "cn",
            "northstarRegion": "cn",
            "independentServerMods": false
        });
        let conf_indep_cn = json!({
            "gamepath": base.to_string_lossy(),
            "globalGamepath": base.to_string_lossy(),
            "modProfileServer": "cn",
            "northstarRegion": "cn",
            "independentServerMods": true
        });
        let conf_indep_global = json!({
            "gamepath": base.to_string_lossy(),
            "globalGamepath": base.to_string_lossy(),
            "modProfileServer": "global",
            "northstarRegion": "global",
            "independentServerMods": true
        });

        // 1. Enable independent mode while on CN
        transition_server_profiles(&conf_shared_cn, &conf_indep_cn);

        // 2. Enable 画面优化 on CN only (simulate set_mod_state on CN)
        let profile = base.join("R2Northstar");
        fs::write(profile.join("enabledmods.json"), r#"{"Northstar.Client": true, "画面优化": true}"#).unwrap();
        let mut meta = read_server_meta(&profile).expect("meta created");
        meta["cn"]["画面优化"] = json!(true);
        meta["activeRegion"] = json!("cn");
        write_json_atomic(&profile.join(SERVER_MODS_FILE), &meta).unwrap();

        // 3. Switch CN -> Global: Global must still have 画面优化 disabled!
        transition_server_profiles(&conf_indep_cn, &conf_indep_global);
        let global_doc = read_json_lenient(&profile.join("enabledmods.json")).unwrap();
        assert!(!is_enabled_in_doc(&global_doc, "画面优化", "1.0.2"), "Global must NOT inherit CN toggle");

        // 4. Switch Global -> CN: CN must still have 画面优化 enabled!
        transition_server_profiles(&conf_indep_global, &conf_indep_cn);
        let cn_doc = read_json_lenient(&profile.join("enabledmods.json")).unwrap();
        assert!(is_enabled_in_doc(&cn_doc, "画面优化", "1.0.2"), "CN must retain its own toggle");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn official_keeps_shared_mod_inventory_even_when_independent_is_on() {
        let base = std::env::temp_dir().join(format!("tfx_indep_off_inv_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let ns_mods = base.join("R2Northstar").join("mods");
        let off_mods = base.join("R2Titanfall").join("mods");
        fs::create_dir_all(ns_mods.join("VisualOpt")).unwrap();
        fs::create_dir_all(off_mods.join("NP.VanillaPlus")).unwrap();
        fs::write(ns_mods.join("VisualOpt").join("mod.json"), r#"{"Name":"画面优化","Version":"1.0.2"}"#).unwrap();
        fs::write(off_mods.join("NP.VanillaPlus").join("mod.json"), r#"{"Name":"VanillaPlus","Version":"2.5.1"}"#).unwrap();
        fs::write(base.join("R2Northstar").join("enabledmods.json"), r#"{"画面优化": true}"#).unwrap();
        fs::write(base.join("R2Titanfall").join("enabledmods.json"), r#"{"Version":1,"VanillaPlus":{"2.5.1":true},"画面优化":{"1.0.2":false}}"#).unwrap();

        let conf_off_indep = json!({
            "gamepath": base.to_string_lossy(),
            "globalGamepath": base.to_string_lossy(),
            "modProfileServer": "official",
            "northstarRegion": "cn",
            "independentServerMods": true
        });
        let ctx = profile_context_for(&conf_off_indep).expect("official context");
        assert!(ctx.shared_ns.is_some(), "official must always share R2Northstar personal mod inventory");
        let off_doc = read_json_lenient(&ctx.profile.join("enabledmods.json")).unwrap();
        let all = list_profile_mods_with_shared(&ctx.profile, ctx.shared_ns.as_deref(), &off_doc, None);
        assert_eq!(all.len(), 2);
        assert!(all.iter().any(|m| m.name == "VanillaPlus" && !m.disabled));
        assert!(all.iter().any(|m| m.name == "画面优化" && m.disabled), "official independent toggle must stay false even when R2Northstar is true");

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn full_independent_toggle_lifecycle_cn_global_official() {
        let base = std::env::temp_dir().join(format!("tfx_full_indep_lifecycle_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let ns_mods = base.join("R2Northstar").join("mods");
        let off_mods = base.join("R2Titanfall").join("mods");
        fs::create_dir_all(ns_mods.join("Northstar.Client")).unwrap();
        fs::create_dir_all(ns_mods.join("VisualOpt")).unwrap();
        fs::create_dir_all(ns_mods.join("PixelPop")).unwrap();
        fs::create_dir_all(off_mods.join("NP.VanillaPlus")).unwrap();
        fs::write(ns_mods.join("Northstar.Client").join("mod.json"), r#"{"Name":"Northstar.Client","Version":"1.18.0"}"#).unwrap();
        fs::write(ns_mods.join("VisualOpt").join("mod.json"), r#"{"Name":"画面优化","Version":"1.0.2"}"#).unwrap();
        fs::write(ns_mods.join("PixelPop").join("mod.json"), r#"{"Name":"Pixel Pop","Version":"1.0.0"}"#).unwrap();
        fs::write(off_mods.join("NP.VanillaPlus").join("mod.json"), r#"{"Name":"VanillaPlus","Version":"2.5.1"}"#).unwrap();
        fs::write(base.join("R2Northstar").join("enabledmods.json"), r#"{"画面优化":true,"Pixel Pop":true}"#).unwrap();
        fs::write(base.join("R2Titanfall").join("enabledmods.json"), r#"{"Version":1,"VanillaPlus":{"2.5.1":true}}"#).unwrap();

        let make_conf = |server: &str, indep: bool| {
            json!({
                "gamepath": base.to_string_lossy(),
                "globalGamepath": base.to_string_lossy(),
                "modProfileServer": server,
                "northstarRegion": if server == "global" { "global" } else { "cn" },
                "independentServerMods": indep,
                "nsargs": "-multiple"
            })
        };
        let is_on = |lib: &ModLibrary, name: &str| {
            lib.all.iter().find(|m| m.name == name).map(|m| !m.disabled).expect("mod present")
        };

        // 1. Shared mode (indep=false): disabling 画面优化 in CN also updates Official.
        let cn_shared = make_conf("cn", false);
        set_mod_state_with_conf(&cn_shared, &json!({"names":["画面优化"],"enabled":false})).unwrap();
        let off_shared_lib = scan_library_with_conf(&make_conf("official", false));
        assert!(!is_on(&off_shared_lib, "画面优化"), "shared mode CN -> Official must sync");
        assert!(is_on(&off_shared_lib, "Pixel Pop"));

        // 2. Enable independent mode (false -> true) on CN, then enable 画面优化 in CN only.
        let cn_indep = make_conf("cn", true);
        transition_server_profiles(&cn_shared, &cn_indep);
        set_mod_state_with_conf(&cn_indep, &json!({"names":["画面优化"],"enabled":true})).unwrap();

        // 3. Switch to Global (indep=true): 画面优化 must stay disabled on Global!
        let gl_indep = make_conf("global", true);
        transition_server_profiles(&cn_indep, &gl_indep);
        let gl_lib = scan_library_with_conf(&gl_indep);
        assert!(!is_on(&gl_lib, "画面优化"), "Global must NOT inherit CN independent toggle");

        // 4. Switch to Official (indep=true): 画面优化 must stay disabled on Official, and inventory still has all 3 mods!
        let off_indep = make_conf("official", true);
        transition_server_profiles(&gl_indep, &off_indep);
        let off_indep_lib = scan_library_with_conf(&off_indep);
        assert!(!is_on(&off_indep_lib, "画面优化"), "Official must NOT inherit CN independent toggle");
        assert!(off_indep_lib.all.iter().any(|m| m.name == "Pixel Pop"), "Official must keep shared personal mod list");

        // 5. Switch back to CN (indep=true): CN still has 画面优化 enabled!
        transition_server_profiles(&off_indep, &cn_indep);
        let cn_lib = scan_library_with_conf(&cn_indep);
        assert!(is_on(&cn_lib, "画面优化"), "CN must preserve its own independent toggle");

        // 6. Turn independent mode OFF (true -> false) on CN: shared mode resumes syncing!
        transition_server_profiles(&cn_indep, &cn_shared);
        set_mod_state_with_conf(&cn_shared, &json!({"names":["Pixel Pop"],"enabled":false})).unwrap();
        let off_shared_after = scan_library_with_conf(&make_conf("official", false));
        assert!(!is_on(&off_shared_after, "Pixel Pop"), "turning independent OFF must resume shared sync");

        let _ = fs::remove_dir_all(&base);
    }
}
