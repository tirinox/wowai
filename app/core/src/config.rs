//! Settings JSON in the app data dir; API key in the OS keychain (or a 0600 file as fallback).

use crate::llm::{find_cli, Backend};
use crate::prompt::{default_parts, Lang, PromptParts};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BackendKind {
    #[default]
    Http,
    ClaudeCli,
    CodexCli,
}

/// Where the answer goes: lines into the game chat, or the companion's overlay window over WoW.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DeliveryMode {
    #[default]
    Chat,
    Overlay,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Delivery {
    pub mode: DeliveryMode,
    pub max_messages: usize,
    pub max_chars: usize,
    pub delay_ms: u64,
    pub echo_question: bool,
    /// WoW binding the addon listens on (`/ai key`), e.g. `SHIFT-F12`; the companion presses it.
    pub key: String,
}

impl Default for Delivery {
    fn default() -> Self {
        Delivery { mode: DeliveryMode::Chat, max_messages: 2, max_chars: 120, delay_ms: 600, echo_question: false, key: "SHIFT-F12".into() }
    }
}

/// Every field has a default, so old/partial files load fine. No API key here (see below).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// None → `wow::default_install_dir()`.
    pub install_dir: Option<PathBuf>,
    pub backend: BackendKind,
    /// Preset name from `llm::PRESETS`, or anything else for "Другой…".
    pub preset: String,
    pub base_url: String,
    pub model: String,
    /// None → `llm::find_cli`.
    pub claude_path: Option<PathBuf>,
    pub codex_path: Option<PathBuf>,
    pub role: String,
    pub tone: String,
    pub delivery: Delivery,
    pub lang: Lang,
    /// Q/A turns from history passed to the LLM as context.
    pub history_limit: usize,
}

impl Default for Config {
    fn default() -> Self {
        let p = default_parts(Lang::Ru);
        Config {
            install_dir: None,
            backend: BackendKind::Http,
            preset: "OpenRouter".into(),
            base_url: "https://openrouter.ai/api/v1".into(),
            model: String::new(),
            claude_path: None,
            codex_path: None,
            role: p.role,
            tone: p.tone,
            delivery: Delivery::default(),
            lang: Lang::Ru,
            history_limit: 6,
        }
    }
}

impl Config {
    pub fn prompt_parts(&self) -> PromptParts {
        PromptParts {
            role: self.role.clone(),
            tone: self.tone.clone(),
            max_messages: self.delivery.max_messages,
            max_chars: self.delivery.max_chars,
            lang: self.lang,
        }
    }

    /// A missing CLI resolves to the bare name, so `ask` fails with a readable spawn error.
    pub fn backend(&self, api_key: &str) -> Backend {
        let cli = |p: &Option<PathBuf>, name: &str| {
            p.clone().or_else(|| find_cli(name)).unwrap_or_else(|| PathBuf::from(name))
        };
        match self.backend {
            BackendKind::Http => Backend::Http {
                base_url: self.base_url.clone(),
                api_key: api_key.to_string(),
                model: self.model.clone(),
            },
            BackendKind::ClaudeCli => Backend::ClaudeCli { path: cli(&self.claude_path, "claude") },
            BackendKind::CodexCli => Backend::CodexCli { path: cli(&self.codex_path, "codex") },
        }
    }
}

/// Missing or corrupt → defaults.
pub fn load(path: &Path) -> Config {
    fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// Write-then-rename so a crash never leaves half a file.
pub fn save(path: &Path, cfg: &Config) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, serde_json::to_string_pretty(cfg).map_err(io::Error::other)?)?;
    fs::rename(tmp, path)
}

// ---- API key ----
// Primary: OS keychain via `keyring` (service "wowai", user "api_key"), cargo feature `keyring`.
// Fallback for the shell when the keychain is unavailable (save_api_key errs, or the feature is
// off): `api_key_file(config_path)`, a plain file next to the config with 0600 perms.

const KEYRING_SERVICE: &str = "wowai";
const KEYRING_USER: &str = "api_key";

#[cfg(feature = "keyring")]
pub fn load_api_key() -> Option<String> {
    keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()?.get_password().ok().filter(|k| !k.is_empty())
}

/// Empty key deletes the stored one.
#[cfg(feature = "keyring")]
pub fn save_api_key(key: &str) -> Result<(), String> {
    let e = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).map_err(|e| e.to_string())?;
    let r = if key.is_empty() {
        match e.delete_credential() {
            Err(keyring::Error::NoEntry) => Ok(()),
            r => r,
        }
    } else {
        e.set_password(key)
    };
    r.map_err(|e| e.to_string())
}

#[cfg(not(feature = "keyring"))]
pub fn load_api_key() -> Option<String> {
    let _ = (KEYRING_SERVICE, KEYRING_USER);
    None
}

#[cfg(not(feature = "keyring"))]
pub fn save_api_key(_key: &str) -> Result<(), String> {
    Err("built without the keyring feature".into())
}

pub fn api_key_file(config_path: &Path) -> PathBuf {
    config_path.with_file_name("api_key")
}

pub fn load_api_key_file(config_path: &Path) -> Option<String> {
    let k = fs::read_to_string(api_key_file(config_path)).ok()?;
    Some(k.trim().to_string()).filter(|k| !k.is_empty())
}

/// 0600 on unix. Empty key removes the file.
pub fn save_api_key_file(config_path: &Path, key: &str) -> io::Result<()> {
    let path = api_key_file(config_path);
    if key.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        };
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
        opts.mode(0o600);
        // mode() only applies on create; tighten a pre-existing file before writing the secret.
        if path.exists() {
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        }
    }
    io::Write::write_all(&mut opts.open(&path)?, key.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_save_defaults() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("cfg/config.json");
        assert_eq!(load(&p), Config::default());
        let mut c = Config { backend: BackendKind::CodexCli, lang: Lang::En, ..Config::default() };
        c.delivery.max_messages = 4;
        c.delivery.mode = DeliveryMode::Overlay;
        save(&p, &c).unwrap();
        assert_eq!(load(&p), c);
        assert!(!fs::read_to_string(&p).unwrap().contains("api_key"));

        fs::write(&p, "{not json").unwrap();
        assert_eq!(load(&p), Config::default());
        fs::write(&p, r#"{"model":"x","delivery":{"delay_ms":100}}"#).unwrap();
        let c = load(&p);
        assert_eq!((c.model.as_str(), c.delivery.delay_ms, c.delivery.max_chars, c.history_limit), ("x", 100, 120, 6));
    }

    #[test]
    fn backend_and_parts() {
        let mut c = Config { model: "m".into(), ..Config::default() };
        assert_eq!(
            c.backend("k"),
            Backend::Http { base_url: "https://openrouter.ai/api/v1".into(), api_key: "k".into(), model: "m".into() }
        );
        c.backend = BackendKind::ClaudeCli;
        c.claude_path = Some("/x/claude".into());
        assert_eq!(c.backend(""), Backend::ClaudeCli { path: "/x/claude".into() });
        assert_eq!(c.prompt_parts().max_chars, 120);
    }

    #[test]
    fn key_file_fallback() {
        let d = tempfile::tempdir().unwrap();
        let cfg = d.path().join("config.json");
        assert_eq!(load_api_key_file(&cfg), None);
        save_api_key_file(&cfg, "sk-test").unwrap();
        assert_eq!(load_api_key_file(&cfg).as_deref(), Some("sk-test"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(api_key_file(&cfg)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        save_api_key_file(&cfg, "").unwrap();
        assert_eq!(load_api_key_file(&cfg), None);
    }
}
