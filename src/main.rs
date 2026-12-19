#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fortnite;
mod tweaks;

#[tauri::command]
fn list_tweaks() -> Vec<tweaks::TweakInfo> {
    tweaks::list_tweaks()
}

#[tauri::command]
fn apply_tweak(id: String, enable: bool) -> Result<String, String> {
    tweaks::apply_tweak(&id, enable)?;
    Ok(format!(
        "Твик {id} {}",
        if enable {
            "применён"
        } else {
            "сброшен"
        }
    ))
}

#[tauri::command]
fn apply_all(enable: bool, include_risky: bool) -> Vec<tweaks::TweakResult> {
    tweaks::apply_all(enable, include_risky)
}

#[tauri::command]
fn is_admin() -> bool {
    tweaks::is_admin()
}

#[tauri::command]
fn restart_explorer() -> Result<String, String> {
    tweaks::restart_explorer()?;
    Ok("Проводник перезапущен".to_string())
}

#[tauri::command]
fn create_restore_point() -> Result<String, String> {
    tweaks::create_restore_point()
}

// ---------------------------------------------------------------------------
// Fortnite: профили текстур и FPS
// ---------------------------------------------------------------------------

#[tauri::command]
fn fortnite_detect() -> fortnite::FortniteInfo {
    fortnite::detect()
}

#[tauri::command]
fn fortnite_profiles() -> Vec<fortnite::ProfileInfo> {
    fortnite::profiles()
}

#[tauri::command]
fn fortnite_settings() -> Vec<fortnite::SettingRow> {
    fortnite::settings()
}

#[tauri::command]
fn fortnite_backups() -> Vec<fortnite::BackupInfo> {
    fortnite::backups()
}

#[tauri::command]
fn fortnite_apply_profile(id: String) -> Result<String, String> {
    fortnite::apply_profile(&id)
}

#[tauri::command]
fn fortnite_restore() -> Result<String, String> {
    fortnite::restore()
}

fn main() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![
            list_tweaks,
            apply_tweak,
            apply_all,
            is_admin,
            restart_explorer,
            create_restore_point,
            fortnite_detect,
            fortnite_profiles,
            fortnite_settings,
            fortnite_backups,
            fortnite_apply_profile,
            fortnite_restore,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
