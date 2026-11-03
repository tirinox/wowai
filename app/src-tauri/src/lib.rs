pub mod bridge;
pub mod capture;
pub mod commands;
pub mod input;
pub mod overlay;

use std::sync::Mutex;
use tauri::Manager;

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&dir)?;
            app.manage(Mutex::new(commands::AppState {
                send_enabled: false,
                status: Default::default(),
                config_path: dir.join("config.json"),
                history_path: dir.join("history.jsonl"),
            }));
            capture::spawn(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_config,
            commands::save_config,
            commands::get_flavors,
            commands::pick_install_dir,
            commands::install_addon,
            commands::uninstall_addon,
            commands::test_provider,
            commands::list_models,
            commands::get_presets,
            commands::find_cli,
            commands::get_default_prompt,
            commands::get_history,
            commands::clear_history,
            commands::get_status,
            commands::set_send_enabled,
            commands::get_macos_permissions,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use serde_json::{Map, Value};
    use std::collections::BTreeSet;

    fn ui(path: &str) -> String {
        std::fs::read_to_string(format!("{}/../ui/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap()
    }

    fn keys(path: &str) -> BTreeSet<String> {
        let m: Map<String, Value> = serde_json::from_str(&ui(path)).unwrap();
        assert!(m.values().all(Value::is_string), "{path}: values must be strings");
        m.keys().cloned().collect()
    }

    #[test]
    fn i18n_files_parse_and_match() {
        let (ru, en) = (keys("i18n/ru.json"), keys("i18n/en.json"));
        assert_eq!(ru, en, "ru/en key sets differ");
        // every data-i18n* key used by index.html exists
        let html = ui("index.html");
        for part in html.split("data-i18n").skip(1) {
            let key = part.split('"').nth(1).unwrap();
            assert!(ru.contains(key), "index.html uses missing key {key}");
        }
        // and every literal t('key') / t('key', …) in main.js
        let js = ui("main.js");
        for part in js.split("t('").skip(1) {
            let (key, rest) = part.split_once('\'').unwrap();
            let looks_like_key = key.contains('.') && key.chars().all(|c| c.is_ascii_lowercase() || c == '_' || c == '.');
            if looks_like_key && (rest.starts_with(')') || rest.starts_with(',')) {
                assert!(ru.contains(key), "main.js uses missing key {key}");
            }
        }
    }
}
