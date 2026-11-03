//! Tauri commands the UI invokes. Slow ones are async so they run off the main thread.

use crate::{bridge, capture::Status};
use serde_json::{json, Value};
use std::{path::PathBuf, sync::Mutex};
use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;

pub struct AppState {
    /// Stage guard: replies are pasted into WoW only when the user ticks the checkbox. Default false.
    pub send_enabled: bool,
    pub status: Status,
    pub config_path: PathBuf,
    pub history_path: PathBuf,
}

type St<'a> = State<'a, Mutex<AppState>>;

fn paths(s: &St) -> (PathBuf, PathBuf) {
    let s = s.lock().unwrap();
    (s.config_path.clone(), s.history_path.clone())
}

#[tauri::command]
pub fn get_config(state: St) -> Value {
    bridge::load_config(&paths(&state).0)
}

#[tauri::command]
pub fn save_config(state: St, config: Value) -> Result<(), String> {
    bridge::save_config(&paths(&state).0, config)
}

/// Empty `dir` means the platform default. Returns {dir, flavors:[...]}.
#[tauri::command]
pub async fn get_flavors(dir: String) -> Value {
    let dir = if dir.is_empty() { bridge::default_install_dir() } else { dir };
    let flavors = bridge::flavors(std::path::Path::new(&dir));
    json!({"dir": dir, "flavors": flavors})
}

#[tauri::command]
pub async fn pick_install_dir(app: AppHandle) -> Option<String> {
    app.dialog().file().blocking_pick_folder().map(|p| p.to_string())
}

#[tauri::command]
pub async fn install_addon(flavor_dir: String) -> Result<(), String> {
    bridge::install_addon(flavor_dir.as_ref())
}

#[tauri::command]
pub async fn uninstall_addon(flavor_dir: String) -> Result<(), String> {
    bridge::uninstall_addon(flavor_dir.as_ref())
}

#[tauri::command]
pub async fn test_provider(config: Value) -> Result<Value, String> {
    bridge::test_provider(&config)
}

#[tauri::command]
pub async fn list_models(base_url: String, api_key: String) -> Result<Vec<String>, String> {
    bridge::list_models(&base_url, &api_key)
}

#[tauri::command]
pub fn get_presets() -> Vec<Value> {
    bridge::presets()
}

#[tauri::command]
pub fn find_cli(name: String) -> Option<String> {
    bridge::find_cli(&name)
}

#[tauri::command]
pub fn get_default_prompt(lang: String) -> Value {
    bridge::default_prompt(&lang)
}

#[tauri::command]
pub fn get_history(state: St) -> Vec<Value> {
    bridge::history(&paths(&state).1)
}

#[tauri::command]
pub fn clear_history(state: St) -> Result<(), String> {
    bridge::clear_history(&paths(&state).1)
}

#[tauri::command]
pub fn get_status(state: St) -> Status {
    state.lock().unwrap().status.clone()
}

#[tauri::command]
pub fn set_send_enabled(state: St, enabled: bool) {
    state.lock().unwrap().send_enabled = enabled;
}

#[cfg(target_os = "macos")]
mod mac {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        pub fn CGPreflightScreenCaptureAccess() -> bool;
    }
    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        pub fn AXIsProcessTrusted() -> bool;
    }
}

/// {screen_recording, accessibility}: "granted" | "denied" | "unknown" (non-macOS).
/// Checks the calling process; under `tauri dev` macOS attributes it to the terminal.
#[tauri::command]
pub fn get_macos_permissions() -> Value {
    #[cfg(target_os = "macos")]
    {
        let s = |b: bool| if b { "granted" } else { "denied" };
        // Preflight only: neither call shows a prompt.
        unsafe { json!({"screen_recording": s(mac::CGPreflightScreenCaptureAccess()), "accessibility": s(mac::AXIsProcessTrusted())}) }
    }
    #[cfg(not(target_os = "macos"))]
    json!({"screen_recording": "unknown", "accessibility": "unknown"})
}
