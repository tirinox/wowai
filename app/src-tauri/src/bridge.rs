//! The only file that touches wowai-core. Every fn exists twice with the same signature:
//! `feature = "core"` calls the real crate, the stub returns the example data from
//! design/mockup.html so the shell runs before core lands.
//! Data crosses to the UI as serde_json::Value, so the UI only depends on core's serde shape.

use serde_json::{json, Value};
use std::path::Path;

pub use imp::*;

/// Addon sources for install. ponytail: dev-tree path, bundle as a Tauri resource for release.
#[allow(dead_code)]
pub const ADDON_SRC: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../addon/WowAI");

#[cfg(feature = "core")]
mod imp {
    use super::*;
    use std::time::Instant;
    use wowai_core::{chat, config, history, llm, prompt, protocol, wow};

    pub type Msg = protocol::Message;

    #[derive(Default)]
    pub struct Decoder {
        asm: protocol::Assembler,
        last_seq: Option<u8>,
        editbox_open: bool,
        last_frame: Option<Instant>,
    }

    impl Decoder {
        /// One captured frame in, a complete message out (if the assembler finished one).
        pub fn feed(&mut self, rgb: &[u8], w: usize, h: usize) -> Option<Msg> {
            let frame = protocol::read_strip(rgb, w, h)?;
            self.last_frame = Some(Instant::now());
            self.last_seq = Some(frame.seq);
            self.editbox_open = frame.editbox_open();
            self.asm.feed(&frame)
        }
        /// (heartbeat_age_ms, last_seq, editbox_open)
        pub fn status(&self) -> (Option<u64>, Option<u8>, bool) {
            (self.last_frame.map(|t| t.elapsed().as_millis() as u64), self.last_seq, self.editbox_open)
        }
    }

    fn err(e: impl std::fmt::Display) -> String {
        e.to_string()
    }

    /// Message isn't Serialize in core; this is the shape of the `wowai://message` event.
    pub fn msg_json(m: &Msg) -> Value {
        json!({"channel": m.channel, "text": m.text, "ctx": m.ctx.as_ref().map(|c| json!({
            "game": c.game, "version": c.version, "class": c.class, "level": c.level, "race": c.race,
            "zone": c.zone, "subzone": c.subzone, "target": c.target, "name": c.name,
            "game_line": prompt::game_line(prompt::Lang::Ru, Some(c)),
        }))})
    }

    pub fn default_install_dir() -> String {
        wow::default_install_dir().display().to_string()
    }

    pub fn flavors(dir: &Path) -> Vec<Value> {
        wow::find_flavors(dir)
            .into_iter()
            .map(|f| {
                let (addon, version) = match wow::addon_status(&f.dir) {
                    wow::AddonStatus::Installed { version } => ("installed", Some(version)),
                    wow::AddonStatus::NotInstalled => ("not_installed", None),
                    wow::AddonStatus::Unknown => ("unknown", None),
                };
                json!({"dir": f.dir, "folder": f.folder, "name": f.name, "client_version": f.client_version,
                       "toc": f.toc_suffix, "addon": addon, "addon_version": version})
            })
            .collect()
    }

    pub fn install_addon(flavor_dir: &Path) -> Result<(), String> {
        wow::install_addon(Path::new(ADDON_SRC), flavor_dir).map_err(err)
    }

    pub fn uninstall_addon(flavor_dir: &Path) -> Result<(), String> {
        wow::uninstall_addon(flavor_dir).map_err(err)
    }

    /// Config as JSON plus "api_key" from the keychain.
    pub fn load_config(path: &Path) -> Value {
        let mut v = serde_json::to_value(config::load(path)).unwrap_or_default();
        v["api_key"] = json!(config::load_api_key().unwrap_or_default());
        v
    }

    pub fn save_config(path: &Path, mut v: Value) -> Result<(), String> {
        let key = v.as_object_mut().and_then(|o| o.remove("api_key"));
        if let Some(k) = key.as_ref().and_then(Value::as_str).filter(|k| !k.is_empty()) {
            config::save_api_key(k).map_err(err)?;
        }
        let cfg: config::Config = serde_json::from_value(v).map_err(err)?;
        config::save(path, &cfg).map_err(err)
    }

    /// UI config JSON (core Config + "api_key") -> Backend.
    fn backend(cfg: &Value) -> Result<llm::Backend, String> {
        let c: config::Config = serde_json::from_value(cfg.clone()).map_err(err)?;
        Ok(c.backend(cfg["api_key"].as_str().unwrap_or_default()))
    }

    pub fn presets() -> Vec<Value> {
        llm::PRESETS
            .iter()
            .map(|p| json!({"name": p.name, "base_url": p.base_url, "signup_url": p.signup_url,
                            "key_url": p.key_url, "needs_key": p.needs_key}))
            .collect()
    }

    pub fn test_provider(cfg: &Value) -> Result<Value, String> {
        let r = llm::test_connection(&backend(cfg)?).map_err(err)?;
        Ok(json!({"model": r.model, "latency_ms": r.latency_ms}))
    }

    pub fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
        llm::list_models(base_url, api_key).map_err(err)
    }

    pub fn find_cli(name: &str) -> Option<String> {
        llm::find_cli(name).map(|p| p.display().to_string())
    }

    pub fn default_prompt(lang: &str) -> Value {
        let p = prompt::default_parts(if lang == "en" { prompt::Lang::En } else { prompt::Lang::Ru });
        json!({"role": p.role, "tone": p.tone})
    }

    pub fn history(path: &Path) -> Vec<Value> {
        history::read_all(path).iter().filter_map(|e| serde_json::to_value(e).ok()).collect()
    }

    pub fn clear_history(path: &Path) -> Result<(), String> {
        history::clear(path).map_err(err)
    }

    /// The addon's key binding from config (what `ack` and `send_reply` press).
    pub fn delivery_key(cfg_path: &Path) -> String {
        config::load(cfg_path).delivery.key
    }

    pub fn overlay_mode(cfg_path: &Path) -> bool {
        config::load(cfg_path).delivery.mode == config::DeliveryMode::Overlay
    }

    /// Message -> LLM -> history entry -> chat lines + paste payload. Returns (lines, payload, delay_ms).
    pub fn answer(cfg_path: &Path, hist_path: &Path, msg: &Msg) -> Result<(Vec<String>, String, u64), String> {
        let cfg = config::load(cfg_path);
        let backend = cfg.backend(&config::load_api_key().unwrap_or_default());
        let system = prompt::system_prompt(&cfg.prompt_parts(), msg.ctx.as_ref());
        let past = history::read_all(hist_path);
        let skip = past.len().saturating_sub(cfg.history_limit);
        let turns: Vec<llm::Turn> = past[skip..]
            .iter()
            .map(|e| llm::Turn { question: e.question.clone(), answer: e.answer.clone() })
            .collect();
        let t = Instant::now();
        let reply = llm::ask(&backend, &system, &turns, &msg.text).map_err(err)?;
        let ms = t.elapsed().as_millis() as u64;
        history::append(hist_path, &history::Entry {
            ts: history::now_ts(),
            character: msg.ctx.as_ref().and_then(|c| c.name.clone()).unwrap_or_default(),
            channel: msg.channel,
            question: msg.text.clone(),
            answer: reply.clone(),
            model: cfg.model.clone(),
            latency_ms: ms,
        })
        .map_err(err)?;
        let d = &cfg.delivery;
        let mut parts = chat::split_reply(&reply, d.max_messages, d.max_chars);
        if d.echo_question && msg.channel != protocol::Channel::Quiet {
            parts.insert(0, format!("[AI] Q: {}", msg.text));
        }
        let payload = chat::reply_payload(msg.channel, &parts);
        Ok((parts, payload, d.delay_ms))
    }
}

#[cfg(not(feature = "core"))]
mod imp {
    use super::*;
    use std::sync::Mutex;

    pub type Msg = Value;

    pub fn msg_json(m: &Msg) -> Value {
        m.clone()
    }

    #[derive(Default)]
    pub struct Decoder {}

    impl Decoder {
        pub fn feed(&mut self, _rgb: &[u8], _w: usize, _h: usize) -> Option<Msg> {
            None
        }
        /// Mockup: "heartbeat 2 с назад · seq 41".
        pub fn status(&self) -> (Option<u64>, Option<u8>, bool) {
            (Some(2000), Some(41), false)
        }
    }

    // In-memory only, so the stub never writes a config file core would later misread.
    static CONFIG: Mutex<Option<Value>> = Mutex::new(None);

    pub fn default_install_dir() -> String {
        "/Applications/World of Warcraft".into()
    }

    pub fn flavors(_dir: &Path) -> Vec<Value> {
        vec![
            json!({"dir": "/Applications/World of Warcraft/_anniversary_", "folder": "_anniversary_",
                   "name": "The Burning Crusade Anniversary", "client_version": "2.5.6.70577", "toc": "20506",
                   "addon": "installed", "addon_version": "0.1.0"}),
            json!({"dir": "/Applications/World of Warcraft/_forever_", "folder": "_forever_",
                   "name": "World of Warcraft Forever", "client_version": "1.60.1.70707", "toc": "16001?",
                   "addon": "not_installed", "addon_version": null}),
        ]
    }

    pub fn install_addon(_flavor_dir: &Path) -> Result<(), String> {
        std::thread::sleep(std::time::Duration::from_millis(400));
        Ok(())
    }

    pub fn uninstall_addon(flavor_dir: &Path) -> Result<(), String> {
        install_addon(flavor_dir)
    }

    pub fn load_config(_path: &Path) -> Value {
        CONFIG.lock().unwrap().get_or_insert_with(|| json!({
            // Same serde shape as wowai_core::config::Config.
            "install_dir": null,
            "backend": "Http",
            "preset": "OpenRouter",
            "base_url": "https://openrouter.ai/api/v1",
            "model": "anthropic/claude-sonnet-5.5",
            "claude_path": null,
            "codex_path": null,
            "role": "Ты помощник игрока World of Warcraft. Отвечаешь на вопросы о квестах, фарме, профессиях, тактиках боссов, классах и предметах. Если не уверен, так и скажи.",
            "tone": "Дружелюбный, по делу, без воды. Допустим лёгкий юмор в духе Азерота.",
            "delivery": {"mode": "Chat", "max_messages": 2, "max_chars": 120, "delay_ms": 600, "echo_question": false},
            "lang": "Ru",
            "history_limit": 6,
            "api_key": "sk-or-v1-example"
        })).clone()
    }

    pub fn save_config(_path: &Path, v: Value) -> Result<(), String> {
        *CONFIG.lock().unwrap() = Some(v);
        Ok(())
    }

    pub fn presets() -> Vec<Value> {
        [
            ("OpenRouter", "https://openrouter.ai/api/v1", "https://openrouter.ai/", "https://openrouter.ai/keys", true),
            ("OpenAI", "https://api.openai.com/v1", "https://platform.openai.com/signup", "https://platform.openai.com/api-keys", true),
            ("Anthropic", "https://api.anthropic.com/v1", "https://console.anthropic.com/", "https://console.anthropic.com/settings/keys", true),
            ("Groq", "https://api.groq.com/openai/v1", "https://console.groq.com/", "https://console.groq.com/keys", true),
            ("DeepSeek", "https://api.deepseek.com/v1", "https://platform.deepseek.com/", "https://platform.deepseek.com/api_keys", true),
            ("Google Gemini", "https://generativelanguage.googleapis.com/v1beta/openai", "https://aistudio.google.com/", "https://aistudio.google.com/apikey", true),
            ("Mistral", "https://api.mistral.ai/v1", "https://console.mistral.ai/", "https://console.mistral.ai/api-keys", true),
            ("Ollama", "http://localhost:11434/v1", "https://ollama.com/download", "", false),
            ("LM Studio", "http://localhost:1234/v1", "https://lmstudio.ai/", "", false),
        ]
        .iter()
        .map(|(name, base_url, signup_url, key_url, needs_key)| {
            json!({"name": name, "base_url": base_url, "signup_url": signup_url, "key_url": key_url, "needs_key": needs_key})
        })
        .collect()
    }

    pub fn test_provider(_cfg: &Value) -> Result<Value, String> {
        std::thread::sleep(std::time::Duration::from_millis(300));
        Ok(json!({"model": "claude-sonnet-5.5", "latency_ms": 1300}))
    }

    pub fn list_models(_base_url: &str, _api_key: &str) -> Result<Vec<String>, String> {
        Ok(vec!["anthropic/claude-sonnet-5.5".into(), "openai/gpt-5-mini".into(), "google/gemini-3-flash".into()])
    }

    pub fn find_cli(name: &str) -> Option<String> {
        Some(format!("/opt/homebrew/bin/{name}"))
    }

    pub fn default_prompt(lang: &str) -> Value {
        if lang == "en" {
            json!({"role": "You help a World of Warcraft player with quests, farming, professions, boss tactics, classes and items. If unsure, say so.",
                   "tone": "Friendly, to the point, no fluff. A little Azeroth-style humour is fine."})
        } else {
            json!({"role": "Ты помощник игрока World of Warcraft. Отвечаешь на вопросы о квестах, фарме, профессиях, тактиках боссов, классах и предметах. Если не уверен, так и скажи.",
                   "tone": "Дружелюбный, по делу, без воды. Допустим лёгкий юмор в духе Азерота."})
        }
    }

    pub fn history(_path: &Path) -> Vec<Value> {
        let row = |ts: &str, ch: &str, q: &str, a: &str, model: &str, ms: u64| {
            json!({"ts": ts, "character": "Tirinox", "channel": ch, "question": q, "answer": a, "model": model, "latency_ms": ms})
        };
        // Mockup rows; core's Entry serde shape (ts RFC 3339 UTC, channel enum name).
        vec![
            row("2026-11-03T11:02:00Z", "Quiet", "где фармить Primal Fire?", "Огненные элементали в Шадоумун Вэлли (Hand of Gul'dan) и Огненная пропасть…", "sonnet-5.5", 1800),
            row("2026-11-03T10:47:00Z", "Party", "тактика Attumen в Каражане", "Танк держит Мидниайт, оффтанк Аттумена, после 95% они сливаются…", "sonnet-5.5", 2400),
            row("2026-11-03T10:30:00Z", "Say", "сколько стоит эпик маунт 70", "Навык 5000 г, маунт 100 г, скидки по репутации до 20%.", "gpt-5-mini", 1100),
            row("2026-11-03T09:58:00Z", "Raid", "порядок боссов в Гиене?", "Hydross, Lurker, Leotheras, Fathom-Lord, Tidewalker, Vashj.", "sonnet-5.5", 1600),
        ]
    }

    pub fn clear_history(_path: &Path) -> Result<(), String> {
        Ok(())
    }

    pub fn delivery_key(_cfg_path: &Path) -> String {
        "SHIFT-F12".into()
    }

    pub fn overlay_mode(_cfg_path: &Path) -> bool {
        false
    }

    pub fn answer(_cfg_path: &Path, _hist_path: &Path, _msg: &Msg) -> Result<(Vec<String>, String, u64), String> {
        Err("wowai-core not compiled in (build with --features core)".into())
    }
}
