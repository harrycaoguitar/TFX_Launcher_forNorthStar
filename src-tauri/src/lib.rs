mod arsenal;
mod catalog;
mod delta;
mod direct_registry;
mod ea;
mod ea_crypto;
mod ea_lsx;
mod icepick;
mod installer;
mod launch;
mod logger;
mod mods;
mod process;
mod servers;
mod settings;

use serde_json::{json, Value};
use std::path::PathBuf;
use std::process::Command;
use tauri::{AppHandle, Emitter, Window};

#[tauri::command]
fn load_settings() -> Value {
    settings::load()
}

#[tauri::command]
fn save_settings(app: AppHandle, patch: Value) -> Result<Value, String> {
    let keys: Vec<String> = patch
        .as_object()
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default();
    logger::info("settings", &format!("save_settings keys={}", keys.join(",")));
    let updated = settings::save(&patch)?;
    let _ = app.emit("changed-settings", &updated);
    Ok(updated)
}

#[tauri::command]
fn restore_default_settings(app: AppHandle) -> Result<Value, String> {
    let updated = settings::restore_defaults()?;
    let _ = app.emit("changed-settings", &updated);
    Ok(updated)
}

#[tauri::command]
fn check_game_processes() -> process::ProcessSnapshot {
    process::snapshot()
}

#[tauri::command]
async fn get_servers(region: String, force: bool) -> servers::ServerListResponse {
    servers::fetch(&region, force).await
}

#[tauri::command]
async fn get_direct_servers() -> Value {
    servers::fetch_direct_catalog().await
}

#[tauri::command]
async fn ping_direct_servers(targets: Vec<String>) -> Value {
    servers::ping_direct_servers(targets).await
}

#[tauri::command]
fn get_mods() -> mods::ModLibrary {
    mods::scan_library()
}

#[tauri::command]
fn set_mod_state(app: AppHandle, payload: Value) -> Result<Value, String> {
    let lib = mods::set_mod_state(&payload)?;
    let _ = app.emit("mods", &lib);
    Ok(json!({ "ok": true, "mods": lib }))
}

#[tauri::command]
fn remove_mod(app: AppHandle, name: String) -> Result<Value, String> {
    let lib = mods::remove_mod(&name)?;
    let _ = app.emit("mods", &lib);
    let _ = app.emit("removed-mod", json!({ "name": name }));
    Ok(json!({ "ok": true, "mods": lib }))
}

#[tauri::command]
async fn fetch_thunderstore() -> Result<Value, String> {
    catalog::fetch_thunderstore().await
}

#[tauri::command]
async fn install_from_url(
    app: AppHandle,
    url: String,
    owner: String,
    name: String,
    version: String,
) -> Result<Value, String> {
    catalog::install_from_url(&app, &url, &owner, &name, &version).await
}

#[tauri::command]
async fn check_update(kind: String) -> Value {
    catalog::check_update(&kind).await
}

#[tauri::command]
fn clear_download_cache() -> Value {
    catalog::clear_download_cache()
}

#[tauri::command]
fn northstar_client_status(region: String) -> Value {
    launch::northstar_client_status(&region)
}

#[tauri::command]
fn vanilla_client_status() -> Value {
    launch::vanilla_client_status()
}

#[tauri::command]
fn dds_protection_status() -> Value {
    launch::dds_protection_status()
}

#[tauri::command]
fn dds_protection_set(enabled: bool) -> Result<Value, String> {
    launch::dds_protection_set(enabled)
}

#[tauri::command]
async fn launch_game(app: AppHandle, game_version: String, connect_addr: Option<String>) -> Result<Value, String> {
    launch::launch_game(&app, &game_version, connect_addr.as_deref()).await
}

#[tauri::command]
async fn install_northstar_client(app: AppHandle, region: String) -> Result<Value, String> {
    installer::install_northstar(&app, &region).await
}

#[tauri::command]
async fn install_vanilla_client(app: AppHandle) -> Result<Value, String> {
    installer::install_vanilla_plus(&app).await
}

#[tauri::command]
fn icepick_status() -> Value {
    icepick::status()
}

#[tauri::command]
fn icepick_select() -> Result<Value, String> {
    icepick::select_directory()
}

#[tauri::command]
fn icepick_toggle(id: String) -> Result<Value, String> {
    icepick::toggle(&id)
}

#[tauri::command]
fn icepick_remove(id: String) -> Result<Value, String> {
    icepick::remove(&id)
}

#[tauri::command]
fn weapon_library_list() -> Value {
    arsenal::weapon_library_list()
}

#[tauri::command]
fn skin_import_select(app: AppHandle, kind: String) -> Result<Value, String> {
    arsenal::select_and_inspect(&app, &kind)
}

#[tauri::command]
fn skin_import_inspect(app: AppHandle, path: String) -> Result<Value, String> {
    arsenal::inspect_path(&app, PathBuf::from(path))
}

#[tauri::command]
fn skin_import_clear() -> Value {
    arsenal::clear_selection()
}

#[tauri::command]
fn skin_import_install(app: AppHandle) -> Result<Value, String> {
    arsenal::install_pending(&app)
}

#[tauri::command]
fn weapon_library_restore(app: AppHandle, weapon_id: String, record_id: Option<String>) -> Result<Value, String> {
    arsenal::restore_record(&app, &weapon_id, record_id.as_deref())
}

#[tauri::command]
async fn ea_login(app: AppHandle, reset: Option<bool>, account_id: Option<String>) -> Value {
    match ea::login(app, reset.unwrap_or(false), account_id.unwrap_or_default()).await {
        Ok(v) => v,
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

#[tauri::command]
async fn ea_refresh() -> Value {
    match ea::refresh().await {
        Ok(v) => v,
        Err(e) => json!({ "ok": false, "error": e }),
    }
}

#[tauri::command]
async fn ea_repair() -> Value {
    ea::repair().await
}

#[tauri::command]
fn ea_status() -> Value {
    ea::status()
}

#[tauri::command]
async fn ea_diagnostics() -> Value {
    ea::diagnostics().await
}

#[tauri::command]
fn ea_switch_account(account_id: String) -> Result<Value, String> {
    ea::switch_account(&account_id)
}

#[tauri::command]
fn ea_logout() -> Result<Value, String> {
    ea::logout()
}

#[tauri::command]
fn log_client_event(level: Option<String>, scope: Option<String>, message: String) {
    let sc = scope.as_deref().unwrap_or("ui");
    match level.as_deref().unwrap_or("INFO").to_ascii_uppercase().as_str() {
        "ERROR" => logger::error(sc, &message),
        "WARN" => logger::warn(sc, &message),
        _ => logger::info(sc, &message),
    }
}

#[tauri::command]
fn open_logs_folder() -> Result<(), String> {
    logger::info("logs", "User opened launcher logs");
    let dir = logger::log_dir().ok_or_else(|| "无法定位日志目录".to_string())?;
    let _ = std::fs::create_dir_all(&dir);
    if let Some(log_path) = logger::log_file() {
        if log_path.is_file() {
            let mut cmd = Command::new("explorer.exe");
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.raw_arg(format!("/select,\"{}\"", log_path.display()));
            }
            #[cfg(not(windows))]
            {
                cmd.arg(&dir);
            }
            return cmd.spawn().map(|_| ()).map_err(|e| e.to_string());
        }
    }
    Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn r1delta_status() -> Value {
    delta::status()
}

#[tauri::command]
fn r1delta_select() -> Result<Value, String> {
    delta::select_directory()
}

#[tauri::command]
fn r1delta_addons_list() -> Value {
    delta::list_addons()
}

#[tauri::command]
fn r1delta_addons_toggle(id: String) -> Result<Value, String> {
    delta::toggle_addon(&id)
}

#[tauri::command]
fn r1delta_addons_remove(id: String) -> Result<Value, String> {
    delta::remove_addon(&id)
}

#[tauri::command]
fn r1delta_launch(steam: bool) -> Result<Value, String> {
    delta::launch(steam)
}

#[tauri::command]
async fn pick_game_directory(app: AppHandle, window: Window, global: bool) -> Result<Value, String> {
    let conf = settings::load();
    let current = settings::resolve_game_root(&conf, if global { "global" } else { "cn" });
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title(if global { "选择国际服 Titanfall 2 游戏目录" } else { "选择 Titanfall 2 游戏目录" })
        .set_parent(&window);
    if !current.is_empty() {
        let p = PathBuf::from(&current);
        if p.is_dir() {
            dialog = dialog.set_directory(p);
        }
    }
    let picked = dialog.pick_folder().await;
    let Some(dir) = picked else {
        return Ok(json!({ "ok": true, "cancelled": true }));
    };
    let path_str = dir.path().to_string_lossy().into_owned();
    let patch = if global {
        json!({ "globalGamepath": path_str })
    } else {
        json!({ "gamepath": path_str, "chinaInstallTarget": "" })
    };
    let updated = settings::save(&patch)?;
    let _ = app.emit("changed-settings", &updated);
    let _ = app.emit(if global { "globalpath-selected" } else { "newpath" }, json!({ "path": path_str }));
    Ok(json!({ "ok": true, "path": path_str, "settings": updated }))
}

#[tauri::command]
fn open_path(target: String) -> Result<(), String> {
    if target.trim().is_empty() {
        return Err("路径为空".into());
    }
    Command::new("explorer.exe")
        .arg(&target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") && !url.starts_with("mailto:") {
        return Err("仅支持打开 http/https/mailto 链接".into());
    }
    let mut cmd = Command::new("cmd.exe");
    cmd.args(["/C", "start", "", &url]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn window_start_drag(window: Window) -> Result<(), String> {
    window.start_dragging().map_err(|e| e.to_string())
}

#[tauri::command]
fn window_toggle_maximize(window: Window) -> Result<bool, String> {
    let is_max = window.is_maximized().map_err(|e| e.to_string())?;
    if is_max {
        window.unmaximize().map_err(|e| e.to_string())?;
    } else {
        window.maximize().map_err(|e| e.to_string())?;
    }
    let next = !is_max;
    let _ = window.emit("window-state", json!({ "maximized": next, "fullscreen": false }));
    Ok(next)
}

#[tauri::command]
fn window_toggle_fullscreen(window: Window) -> Result<bool, String> {
    let is_fs = window.is_fullscreen().map_err(|e| e.to_string())?;
    let next = !is_fs;
    window.set_fullscreen(next).map_err(|e| e.to_string())?;
    let _ = window.emit("window-state", json!({ "fullscreen": next, "maximized": false }));
    Ok(next)
}

#[tauri::command]
fn window_minimize(window: Window) -> Result<(), String> {
    window.minimize().map_err(|e| e.to_string())
}

#[tauri::command]
fn window_close(window: Window) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    logger::info("app", "TFX Launcher 2.1.4 starting");
    tauri::Builder::default()
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::DragDrop(ev) = event {
                match ev {
                    tauri::DragDropEvent::Enter { paths, .. } => {
                        let _ = window.emit(
                            "tfx-drag-state",
                            json!({ "state": "enter", "count": paths.len() }),
                        );
                    }
                    tauri::DragDropEvent::Leave => {
                        let _ = window.emit("tfx-drag-state", json!({ "state": "leave" }));
                    }
                    tauri::DragDropEvent::Drop { paths, .. } => {
                        let str_paths: Vec<String> = paths
                            .iter()
                            .map(|p| p.to_string_lossy().into_owned())
                            .collect();
                        logger::info("dragdrop", &format!("Dropped {} path(s)", str_paths.len()));
                        let _ = window.emit(
                            "tfx-drag-state",
                            json!({ "state": "drop", "paths": str_paths }),
                        );
                    }
                    _ => {}
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            load_settings,
            save_settings,
            restore_default_settings,
            check_game_processes,
            get_servers,
            get_direct_servers,
            ping_direct_servers,
            get_mods,
            set_mod_state,
            remove_mod,
            fetch_thunderstore,
            install_from_url,
            check_update,
            clear_download_cache,
            northstar_client_status,
            vanilla_client_status,
            dds_protection_status,
            dds_protection_set,
            launch_game,
            install_northstar_client,
            install_vanilla_client,
            icepick_status,
            icepick_select,
            icepick_toggle,
            icepick_remove,
            weapon_library_list,
            skin_import_select,
            skin_import_inspect,
            skin_import_clear,
            skin_import_install,
            weapon_library_restore,
            ea_status,
            ea_login,
            ea_refresh,
            ea_repair,
            ea_diagnostics,
            ea_switch_account,
            ea_logout,
            log_client_event,
            open_logs_folder,
            r1delta_status,
            r1delta_select,
            r1delta_addons_list,
            r1delta_addons_toggle,
            r1delta_addons_remove,
            r1delta_launch,
            pick_game_directory,
            open_path,
            open_external,
            window_start_drag,
            window_toggle_maximize,
            window_toggle_fullscreen,
            window_minimize,
            window_close,
        ])
        .run(tauri::generate_context!())
        .expect("error while running TFX Launcher 3.0");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn win32_process_snapshot_is_fast_and_ok() {
        let snap = process::snapshot();
        assert!(snap.ok, "Win32 Toolhelp32 snapshot must succeed");
        assert!(snap.elapsed_ms < 500, "Native Win32 scan must be fast, got {}ms", snap.elapsed_ms);
    }

    #[test]
    fn settings_defaults_are_coherent() {
        let d = settings::default_settings();
        assert_eq!(d["prototypeTheme"], "airwave");
        assert_eq!(d["uiLanguage"], "zh-CN");
        assert_eq!(d["northstarRegion"], "cn");
        assert_eq!(d["independentServerMods"], false);
    }

    #[test]
    fn profile_resolution_handles_custom_profile_arg() {
        let conf = json!({ "nsargs": "-novid -profile=CustomProfile" });
        let p = settings::resolve_profile_dir(&PathBuf::from(r"D:\Games\Titanfall2"), &conf, false);
        assert!(p.ends_with("CustomProfile"));
        let official = settings::resolve_profile_dir(&PathBuf::from(r"D:\Games\Titanfall2"), &conf, true);
        assert!(official.ends_with("R2Titanfall"));
    }

    #[test]
    fn stale_custom_profile_arg_falls_back_to_r2northstar_when_switching_dirs() {
        use std::fs;
        let base = std::env::temp_dir().join(format!("tfx_prof_fallback_{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let dir_a = base.join("GameA");
        let dir_b = base.join("GameB");
        fs::create_dir_all(dir_a.join("BB112").join("mods").join("Northstar.Client")).unwrap();
        fs::create_dir_all(dir_a.join("R2Northstar").join("mods").join("Northstar.Client")).unwrap();
        fs::create_dir_all(dir_b.join("BB112").join("mods")).unwrap(); // stale empty BB112 without Northstar.Client
        fs::create_dir_all(dir_b.join("R2Northstar").join("mods").join("Northstar.Client")).unwrap();

        let conf = json!({ "nsargs": "-profile=BB112 -novid" });
        assert!(settings::resolve_profile_dir(&dir_a, &conf, false).ends_with("BB112"));
        assert!(settings::resolve_profile_dir(&dir_b, &conf, false).ends_with("R2Northstar"));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn weapon_library_returns_valid_catalog() {
        let list = arsenal::weapon_library_list();
        assert_eq!(list["ok"], true);
        assert!(list["weapons"].as_array().map(|a| a.len() >= 10).unwrap_or(false));
    }

    #[test]
    fn core_mods_cannot_be_removed() {
        let err = mods::remove_mod("Northstar.Client").unwrap_err();
        assert!(err.contains("核心"));
    }

    #[test]
    fn launch_args_match_cn_global_and_vanilla_mods() {
        let cn = launch::build_launch_args("-novid +ns_masterserver_hostname https://northstar.tf", "northstar", "cn", false);
        assert!(cn.contains(&"+ns_masterserver_hostname".to_string()));
        assert!(cn.contains(&"https://nscn.wolf109909.top".to_string()));
        assert!(!cn.contains(&"https://northstar.tf".to_string()));
        assert!(cn.contains(&"-noallocconsole".to_string()));

        let global = launch::build_launch_args("-novid", "northstar", "global", false);
        assert!(global.contains(&"https://northstar.tf".to_string()));
        assert!(global.contains(&"-noallocconsole".to_string()));

        let vm = launch::build_launch_args("-novid +ns_masterserver_hostname https://northstar.tf", "vanilla", "cn", true);
        assert!(vm.contains(&"-northstar".to_string()));
        assert!(vm.contains(&"-vanilla".to_string()));
        assert!(vm.contains(&"-profile=R2Titanfall".to_string()));
        assert!(vm.contains(&"-noallocconsole".to_string()));
        assert!(!vm.contains(&"+ns_masterserver_hostname".to_string()));

        // Ensure private-match +map and QA flags are stripped in CN, Global, and Vanilla modes.
        let dirty = "-multiple -novid +sv_cheats 1 +ns_auth_allow_insecure 1 +ns_report_server_to_masterserver 0 +map mp_forwardbase_kodai";
        for (mode, reg, vm_flag) in [("northstar", "cn", false), ("northstar", "global", false), ("vanilla", "cn", true), ("vanilla", "cn", false)] {
            let built = launch::build_launch_args(dirty, mode, reg, vm_flag);
            assert!(!built.iter().any(|a| a == "+map" || a == "mp_forwardbase_kodai"), "mode={mode} reg={reg} must strip +map");
            assert!(!built.iter().any(|a| a.starts_with("+ns_auth_allow_insecure") || a.starts_with("+ns_report_server_to_masterserver")));
        }
    }

    #[test]
    fn channel_detection_distinguishes_cn_and_global() {
        let base = std::env::temp_dir().join(format!("tfx-ch-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let cn_root = base.join("cn");
        std::fs::create_dir_all(cn_root.join("R2Northstar")).unwrap();
        std::fs::write(cn_root.join("Northstar.dll"), b"cn").unwrap();
        std::fs::write(cn_root.join("launcher.dll"), b"cn").unwrap();
        assert_eq!(launch::detect_installed_channel(&cn_root).map(|(c, _)| c), Some("cn"));

        let gl_root = base.join("global");
        std::fs::create_dir_all(gl_root.join("R2Northstar")).unwrap();
        std::fs::write(gl_root.join("R2Northstar").join("Northstar.dll"), b"gl").unwrap();
        assert_eq!(launch::detect_installed_channel(&gl_root).map(|(c, _)| c), Some("global"));

        // Strict disk readiness check for CN, EN and Vanilla+ (catches manual deletion)
        let strict_cn = base.join("strict_cn");
        for sub in ["Northstar.Client", "Northstar.Custom", "Northstar.CustomServers"] {
            let d = strict_cn.join("R2Northstar").join("mods").join(sub);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("mod.json"), b"{}").unwrap();
        }
        std::fs::write(strict_cn.join("Titanfall2.exe"), b"exe").unwrap();
        std::fs::write(strict_cn.join("NorthstarLauncher.exe"), b"ns").unwrap();
        std::fs::write(strict_cn.join("Northstar.dll"), b"cn").unwrap();
        std::fs::write(strict_cn.join("launcher.dll"), b"cn").unwrap();
        assert!(launch::is_channel_ready_on_disk(&strict_cn, "cn"));
        assert!(!launch::is_channel_ready_on_disk(&strict_cn, "global"));
        // Deleting Northstar.dll must immediately invalidate CN readiness even if mods remain
        std::fs::remove_file(strict_cn.join("Northstar.dll")).unwrap();
        assert!(!launch::is_channel_ready_on_disk(&strict_cn, "cn"));
        assert_eq!(launch::detect_installed_channel(&strict_cn), None);

        let strict_en = base.join("strict_en");
        for sub in ["Northstar.Client", "Northstar.Custom", "Northstar.CustomServers"] {
            let d = strict_en.join("R2Northstar").join("mods").join(sub);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("mod.json"), b"{}").unwrap();
        }
        std::fs::create_dir_all(strict_en.join("bin").join("x64_retail")).unwrap();
        std::fs::write(strict_en.join("Titanfall2.exe"), b"exe").unwrap();
        std::fs::write(strict_en.join("NorthstarLauncher.exe"), b"ns").unwrap();
        std::fs::write(strict_en.join("R2Northstar").join("Northstar.dll"), b"en").unwrap();
        std::fs::write(strict_en.join("bin").join("x64_retail").join("wsock32.dll"), b"ws").unwrap();
        assert!(launch::is_channel_ready_on_disk(&strict_en, "global"));
        // Deleting wsock32.dll must immediately invalidate EN readiness
        std::fs::remove_file(strict_en.join("bin").join("x64_retail").join("wsock32.dll")).unwrap();
        assert!(!launch::is_channel_ready_on_disk(&strict_en, "global"));

        let strict_vp = base.join("strict_vp");
        std::fs::create_dir_all(strict_vp.join("R2Titanfall").join("mods").join("NP.VanillaPlus")).unwrap();
        std::fs::create_dir_all(strict_vp.join("bin").join("x64_retail")).unwrap();
        std::fs::write(strict_vp.join("Titanfall2.exe"), b"exe").unwrap();
        std::fs::write(strict_vp.join("R2Titanfall").join("Northstar.dll"), b"vp").unwrap();
        std::fs::write(strict_vp.join("bin").join("x64_retail").join("wsock32.dll"), b"ws").unwrap();
        std::fs::write(strict_vp.join("R2Titanfall").join("mods").join("NP.VanillaPlus").join("mod.json"), b"{}").unwrap();
        assert!(installer::is_vanilla_plus_installed(&strict_vp));
        // Deleting NP.VanillaPlus or R2Titanfall/Northstar.dll must invalidate Vanilla+
        std::fs::remove_file(strict_vp.join("R2Titanfall").join("Northstar.dll")).unwrap();
        assert!(!installer::is_vanilla_plus_installed(&strict_vp));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn ea_crypto_and_lsx_handshake_work() {
        let challenge = ea_crypto::make_challenge_response(ea_crypto::START_KEY);
        assert!(ea_crypto::check_challenge_response(&challenge));
        let seed = ea_crypto::seed_from_challenge(&challenge);
        let encrypted = ea_crypto::encrypt_lsx("<LSX><Request id=\"1\" /></LSX>", seed);
        assert_eq!(ea_crypto::decrypt_lsx(&encrypted, seed), "<LSX><Request id=\"1\" /></LSX>");
        assert!(!ea_crypto::rtp_handshake_code().is_empty());
        assert!(ea_crypto::create_pc_sign().contains('.'));
    }

    #[tokio::test]
    async fn ea_diagnostics_returns_wrapped_payload() {
        let res = ea::diagnostics().await;
        assert_eq!(res["ok"], true);
        assert!(res["diagnostics"]["view"]["checks"].as_array().map(|a| a.len() == 6).unwrap_or(false));
    }

    #[test]
    fn lsx_holder_classification_distinguishes_external_emulator_from_official_ea() {
        assert_eq!(ea_lsx::classify_lsx_holders(&[]), ea_lsx::LsxPortOwner::None);
        assert_eq!(
            ea_lsx::classify_lsx_holders(&[(1234, "EABackgroundService.exe".to_string())]),
            ea_lsx::LsxPortOwner::OfficialEa("EABackgroundService.exe".to_string())
        );
        assert_eq!(
            ea_lsx::classify_lsx_holders(&[(5678, "EA-Emulator.exe".to_string())]),
            ea_lsx::LsxPortOwner::ExternalEmulator("EA-Emulator.exe".to_string())
        );
        assert_eq!(
            ea_lsx::classify_lsx_holders(&[(9999, "python.exe".to_string())]),
            ea_lsx::LsxPortOwner::ExternalEmulator("python.exe".to_string())
        );
        assert!(process::is_external_ea_emulator_image("EA-Emulator.exe"));
        assert!(process::is_external_ea_emulator_image("FakeOrigin.exe"));
        assert!(process::is_external_ea_emulator_image("lsx.exe"));
        assert!(!process::is_external_ea_emulator_image("EADesktop.exe"));
        assert!(!process::is_external_ea_emulator_image("explorer.exe"));
    }

    #[test]
    fn origin_startup_suppression_prevents_ea_conflict_for_all_emulator_modes() {
        // 1. Built-in EA emulator ON -> always suppress
        assert_eq!(
            launch::resolve_origin_startup_suppression(true, &ea_lsx::LsxPortOwner::SelfBuiltin, false, None),
            Some("builtin-ea-emulator".to_string())
        );
        // 2. Built-in OFF, external EA emulator on port 3216 -> suppress so NorthstarLauncher won't open EA App
        assert_eq!(
            launch::resolve_origin_startup_suppression(
                false,
                &ea_lsx::LsxPortOwner::ExternalEmulator("EAEmulator.exe".to_string()),
                false,
                None
            ),
            Some("external-lsx:EAEmulator.exe".to_string())
        );
        // 3. Built-in OFF, external EA emulator process running -> suppress
        assert_eq!(
            launch::resolve_origin_startup_suppression(false, &ea_lsx::LsxPortOwner::None, false, Some("EA-Emulator.exe")),
            Some("external-emulator-process:EA-Emulator.exe".to_string())
        );
        // 4. Built-in OFF, official EA App already running -> suppress redundant spawn
        assert_eq!(
            launch::resolve_origin_startup_suppression(false, &ea_lsx::LsxPortOwner::None, true, None),
            Some("official-ea-already-running".to_string())
        );
        // 5. Neither EA App nor any emulator running -> allow normal startup
        assert_eq!(
            launch::resolve_origin_startup_suppression(false, &ea_lsx::LsxPortOwner::None, false, None),
            None
        );

        // Verify exact case-sensitive "-noOriginStartup" flag injection for both northstar and vanilla
        let mut ns_args = vec!["-multiple".to_string()];
        launch::apply_ea_launch_flags(&mut ns_args, "northstar", false, true);
        assert!(ns_args.contains(&"-noOriginStartup".to_string()));
        assert!(!ns_args.contains(&"-northstar".to_string()));

        let mut vanilla_emu_args = vec!["-multiple".to_string()];
        launch::apply_ea_launch_flags(&mut vanilla_emu_args, "vanilla", true, true);
        assert!(vanilla_emu_args.contains(&"-noOriginStartup".to_string()));
        assert!(!vanilla_emu_args.contains(&"-northstar".to_string()));

        let mut ns_emu_args = vec!["-multiple".to_string()];
        launch::apply_ea_launch_flags(&mut ns_emu_args, "northstar", true, true);
        assert!(ns_emu_args.contains(&"-northstar".to_string()));
        assert!(ns_emu_args.contains(&"-noOriginStartup".to_string()));
    }

    #[test]
    fn direct_connect_nut_uses_cn_1_17_7_and_global_1_31_apis_respectively() {
        let cn_nut = launch::build_direct_connect_nut(false, Some("1.2.3.4:37015"), Some("abc123"), &[]);
        assert!(!cn_nut.contains("NSGetGameServers"), "CN 1.17.7 does not define NSGetGameServers");
        assert!(!cn_nut.contains("ServerInfo"), "CN 1.17.7 does not define ServerInfo");
        assert!(cn_nut.contains("NSGetServerID( i )"));
        assert!(cn_nut.contains("NSGetServerName( i )"));
        assert!(cn_nut.contains("NSTryAuthWithServer( i, \"\" )"));
        assert!(cn_nut.contains("srvId == \"abc123\""));

        let gl_nut = launch::build_direct_connect_nut(true, Some("1.2.3.4:37015"), Some("xyz789"), &[]);
        assert!(gl_nut.contains("NSGetGameServers()"));
        assert!(gl_nut.contains("srv.id == \"xyz789\""));
        assert!(gl_nut.contains("NSTryAuthWithServer( srv.index, \"\" )"));

        // Disk inspection overrides region when CN 1.17.7 scripts are actually installed
        let tmp = std::env::temp_dir().join(format!("tfx-dc-api-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        let ui_dir = tmp.join("R2Northstar").join("mods").join("Northstar.Client").join("mod").join("scripts").join("vscripts").join("ui");
        std::fs::create_dir_all(&ui_dir).unwrap();
        std::fs::write(ui_dir.join("menu_ns_serverbrowser.nut"), "tempServer.serverName = NSGetServerName( i )").unwrap();
        assert!(!launch::detect_has_ns_get_game_servers(&tmp, &tmp.join("R2Northstar"), "global"));
        std::fs::write(ui_dir.join("menu_ns_serverbrowser.nut"), "array<ServerInfo> s = NSGetGameServers()").unwrap();
        assert!(launch::detect_has_ns_get_game_servers(&tmp, &tmp.join("R2Northstar"), "cn"));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn northstar_launch_never_silently_falls_back_to_vanilla() {
        let base = std::env::temp_dir().join(format!("tfx-ns-guard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);

        // 1. CN 1.17.7 + eaEmulator=true MUST still launch NorthstarLauncher.exe (not Titanfall2.exe)
        let cn_root = base.join("cn_root");
        std::fs::create_dir_all(cn_root.join("R2Northstar").join("mods").join("Northstar.Client")).unwrap();
        std::fs::create_dir_all(cn_root.join("R2Titanfall")).unwrap();
        std::fs::write(cn_root.join("Northstar.dll"), b"cn").unwrap();
        std::fs::write(cn_root.join("launcher.dll"), b"cn").unwrap();
        std::fs::write(cn_root.join("R2Titanfall").join("Northstar.dll"), b"vp").unwrap();
        assert!(!launch::uses_wsock_proxy_layout(&cn_root));
        assert_eq!(launch::resolve_launch_executable(&cn_root, "northstar", true), "NorthstarLauncher.exe");
        assert_eq!(launch::resolve_launch_executable(&cn_root, "northstar", false), "NorthstarLauncher.exe");

        // 2. Global 1.31.x proxy layout + eaEmulator=true uses Titanfall2.exe with -northstar
        let gl_root = base.join("gl_root");
        std::fs::create_dir_all(gl_root.join("R2Northstar")).unwrap();
        std::fs::create_dir_all(gl_root.join("bin").join("x64_retail")).unwrap();
        std::fs::write(gl_root.join("R2Northstar").join("Northstar.dll"), b"gl").unwrap();
        std::fs::write(gl_root.join("bin").join("x64_retail").join("wsock32.dll"), b"ws").unwrap();
        assert!(launch::uses_wsock_proxy_layout(&gl_root));
        assert_eq!(launch::resolve_launch_executable(&gl_root, "northstar", true), "Titanfall2.exe");
        assert_eq!(launch::resolve_launch_executable(&gl_root, "northstar", false), "NorthstarLauncher.exe");

        // 3. -profile=R2Titanfall in nsargs must NEVER be used for Northstar even if R2Titanfall/Northstar.dll exists
        let conf_vp_prof = json!({ "nsargs": "-profile=R2Titanfall -novid" });
        assert!(settings::resolve_profile_dir(&cn_root, &conf_vp_prof, false).ends_with("R2Northstar"));
        assert!(settings::resolve_profile_dir(&cn_root, &conf_vp_prof, true).ends_with("R2Titanfall"));

        // 4. ensure_northstar_core_mods_enabled flattens versioned JSON on CN, re-enables core mods, disables VanillaPlus
        let cn_prof = cn_root.join("R2Northstar");
        std::fs::write(
            cn_prof.join("enabledmods.json"),
            r#"{"Version":1,"Northstar.Client":{"1.31.16":false},"Northstar.Custom":{"1.31.16":false},"VanillaPlus":{"2.5.1":true},"MyMod":{"1.0.0":true}}"#,
        )
        .unwrap();
        launch::ensure_northstar_core_mods_enabled(&cn_prof, true);
        let repaired: Value = serde_json::from_str(&std::fs::read_to_string(cn_prof.join("enabledmods.json")).unwrap()).unwrap();
        assert!(repaired.get("Version").is_none());
        assert_eq!(repaired["Northstar.Client"], json!(true));
        assert_eq!(repaired["Northstar.Custom"], json!(true));
        assert_eq!(repaired["Northstar.CustomServers"], json!(true));
        assert_eq!(repaired["VanillaPlus"], json!(false));
        assert_eq!(repaired["MyMod"], json!(true));

        // 5. build_launch_args strips -vanilla, -nostubs, and -northstar=0 in northstar mode
        let built = launch::build_launch_args("-vanilla -nostubs -northstar=0 -novid", "northstar", "cn", false);
        assert!(!built.iter().any(|a| a.eq_ignore_ascii_case("-vanilla") || a.eq_ignore_ascii_case("-nostubs") || a.eq_ignore_ascii_case("-northstar=0")));
        assert!(built.contains(&"-novid".to_string()));

        let _ = std::fs::remove_dir_all(&base);
    }
}
