use super::{CmdResult, StringifyErr as _};
use crate::utils::dirs;
use clash_verge_ap::{ApConfig, ApEnvironmentMode, ApManager, ApStateSnapshot, SimulatedWifiEntry};

fn ap_manager() -> CmdResult<&'static ApManager> {
    let dir = dirs::app_home_dir().stringify_err()?;
    Ok(ApManager::global(&dir))
}

#[tauri::command]
#[specta::specta]
pub async fn ap_get_state() -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.snapshot())
        .await
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_save_config(config: ApConfig) -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.save_config(config))
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_rotate_identity(brand_id: Option<String>, country_code: Option<String>) -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.rotate_identity(brand_id, country_code))
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_scan_nearby() -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.scan_nearby())
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_set_env_mode(mode: ApEnvironmentMode, regenerate: bool) -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.set_env_mode(mode, regenerate))
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_clone_scanned_fingerprint(bssid: String) -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.clone_scanned_fingerprint(&bssid))
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_update_simulated_wifis(entries: Vec<SimulatedWifiEntry>) -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.update_simulated_wifis(entries))
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_start() -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.start_ap(0))
        .await
        .stringify_err()?
        .stringify_err()
}

#[tauri::command]
#[specta::specta]
pub async fn ap_stop() -> CmdResult<ApStateSnapshot> {
    let manager = ap_manager()?;
    tokio::task::spawn_blocking(move || manager.stop_ap())
        .await
        .stringify_err()?
        .stringify_err()
}
