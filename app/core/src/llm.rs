//! LLM backends: OpenAI-compatible HTTP, Claude Code CLI, Codex CLI. All blocking; call from a thread.

use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, fmt, fs, thread};

const HTTP_TIMEOUT: Duration = Duration::from_secs(60);
const CLI_TIMEOUT: Duration = Duration::from_secs(120);
const PROBE_QUESTION: &str = "Reply with exactly: OK";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Backend {
    Http { base_url: String, api_key: String, model: String },
    ClaudeCli { path: PathBuf },
    CodexCli { path: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeResult {
    pub model: String,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmError {
    /// Non-2xx reply; body is the first ~300 chars, shown to the user as is.
    Http { status: u16, body: String },
    /// DNS, connect, TLS, timeout.
    Transport(String),
    /// Reply arrived but not in the expected shape.
    Parse(String),
    /// Binary missing / not executable / killed on timeout.
    Spawn(String),
    /// CLI ran and failed.
    Cli { code: Option<i32>, stderr: String },
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            LlmError::Http { status, body } => write!(f, "HTTP {status}: {body}"),
            LlmError::Transport(e) => write!(f, "connection error: {e}"),
            LlmError::Parse(e) => write!(f, "unexpected reply: {e}"),
            LlmError::Spawn(e) => write!(f, "cannot run CLI: {e}"),
            LlmError::Cli { code, stderr } => write!(f, "CLI exited with {code:?}: {stderr}"),
        }
    }
}
impl std::error::Error for LlmError {}

fn snippet(s: &str) -> String {
    s.trim().chars().take(300).collect()
}

pub fn ask(backend: &Backend, system: &str, history: &[Turn], question: &str) -> Result<String, LlmError> {
    match backend {
        Backend::Http { base_url, api_key, model } => {
            chat_http(base_url, api_key, model, system, history, question).map(|(text, _)| text)
        }
        Backend::ClaudeCli { path } => run_cli(path, &claude_args(&fold_prompt(system, history, question)))
            .and_then(|out| parse_claude(&out)),
        Backend::CodexCli { path } => run_cli(path, &codex_args(&fold_prompt(system, history, question)))
            .map(|out| last_paragraph(&out)),
    }
}

pub fn test_connection(backend: &Backend) -> Result<ProbeResult, LlmError> {
    let start = Instant::now();
    let model = match backend {
        Backend::Http { base_url, api_key, model } => {
            chat_http(base_url, api_key, model, "", &[], PROBE_QUESTION)?.1.unwrap_or_else(|| model.clone())
        }
        Backend::ClaudeCli { .. } => ask(backend, "", &[], PROBE_QUESTION).map(|_| "claude-cli".to_string())?,
        Backend::CodexCli { .. } => ask(backend, "", &[], PROBE_QUESTION).map(|_| "codex-cli".to_string())?,
    };
    Ok(ProbeResult { model, latency_ms: start.elapsed().as_millis() as u64 })
}

pub fn list_models(base_url: &str, api_key: &str) -> Result<Vec<String>, LlmError> {
    let req = with_auth(ureq::get(&format!("{}/models", base_url.trim_end_matches('/'))), api_key);
    let v = send(req.timeout(Duration::from_secs(15)), None)?;
    let data = v["data"].as_array().ok_or_else(|| LlmError::Parse("no data[] in /models".into()))?;
    Ok(data.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
}

// ---- HTTP ----

/// Returns (content, model reported by the server).
fn chat_http(
    base_url: &str,
    api_key: &str,
    model: &str,
    system: &str,
    history: &[Turn],
    question: &str,
) -> Result<(String, Option<String>), LlmError> {
    let mut messages = Vec::new();
    if !system.is_empty() {
        messages.push(json!({"role": "system", "content": system}));
    }
    for t in history {
        messages.push(json!({"role": "user", "content": t.question}));
        messages.push(json!({"role": "assistant", "content": t.answer}));
    }
    messages.push(json!({"role": "user", "content": question}));

    let url = format!("{}/chat/completions", base_url.trim_end_matches('/'));
    let req = with_auth(ureq::post(&url), api_key).timeout(HTTP_TIMEOUT);
    let v = send(req, Some(json!({"model": model, "messages": messages})))?;
    let text = v["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| LlmError::Parse(snippet(&v.to_string())))?;
    Ok((text.trim().to_string(), v["model"].as_str().map(String::from)))
}

fn with_auth(req: ureq::Request, api_key: &str) -> ureq::Request {
    if api_key.is_empty() {
        req
    } else {
        req.set("Authorization", &format!("Bearer {api_key}"))
    }
}

fn send(req: ureq::Request, body: Option<Value>) -> Result<Value, LlmError> {
    let res = match body {
        Some(b) => req.send_json(b),
        None => req.call(),
    };
    match res {
        Ok(r) => {
            let text = r.into_string().map_err(|e| LlmError::Transport(e.to_string()))?;
            serde_json::from_str(&text).map_err(|_| LlmError::Parse(snippet(&text)))
        }
        Err(ureq::Error::Status(status, r)) => {
            Err(LlmError::Http { status, body: snippet(&r.into_string().unwrap_or_default()) })
        }
        Err(e) => Err(LlmError::Transport(e.to_string())),
    }
}

// ---- CLI ----

// Best-effort flags, all in one place. Verify against `claude --help` / `codex exec --help`
// of the installed versions before relying on them.
// - claude: one-shot print mode, JSON envelope with `.result`; WebSearch pre-approved so it
//   doesn't stall waiting for a permission prompt nobody will answer.
// - codex: `exec` is the non-interactive mode; final message goes to stdout.
//   ponytail: no web search flag for codex yet (`--search` placement differs by version).
fn claude_args(prompt: &str) -> Vec<String> {
    ["-p", prompt, "--output-format", "json", "--allowedTools", "WebSearch"].map(String::from).to_vec()
}
fn codex_args(prompt: &str) -> Vec<String> {
    ["exec", prompt].map(String::from).to_vec()
}

/// History travels inside the prompt text: same for every backend, no session ids.
fn fold_prompt(system: &str, history: &[Turn], question: &str) -> String {
    let mut p = String::new();
    if !system.is_empty() {
        p += system;
        p += "\n\n";
    }
    if !history.is_empty() {
        p += "Previous conversation:\n";
        for t in history {
            p += &format!("Q: {}\nA: {}\n", t.question, t.answer);
        }
        p += "\n";
    }
    p += "Question: ";
    p += question;
    p
}

/// `.result` of the JSON envelope; raw stdout if it isn't JSON (older versions / text mode).
fn parse_claude(stdout: &str) -> Result<String, LlmError> {
    let Ok(v) = serde_json::from_str::<Value>(stdout) else {
        return Ok(stdout.trim().to_string());
    };
    let text = v["result"].as_str().unwrap_or(stdout).trim().to_string();
    if v["is_error"] == true {
        return Err(LlmError::Cli { code: None, stderr: snippet(&text) });
    }
    Ok(text)
}

fn last_paragraph(stdout: &str) -> String {
    stdout.split("\n\n").map(str::trim).filter(|p| !p.is_empty()).last().unwrap_or("").to_string()
}

fn run_cli(path: &Path, args: &[String]) -> Result<String, LlmError> {
    // Finder-launched apps get a bare PATH, and both CLIs are node scripts (`#!/usr/bin/env node`).
    let mut path_var = path.parent().map(|p| vec![p.to_path_buf()]).unwrap_or_default();
    path_var.extend(search_dirs());
    let mut child = Command::new(path)
        .args(args)
        .env("PATH", env::join_paths(path_var).unwrap_or_default())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| LlmError::Spawn(format!("{}: {e}", path.display())))?;

    let drain = |r: Option<Box<dyn Read + Send>>| {
        thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut r) = r {
                let _ = r.read_to_string(&mut s);
            }
            s
        })
    };
    let out = drain(child.stdout.take().map(|r| Box::new(r) as _));
    let err = drain(child.stderr.take().map(|r| Box::new(r) as _));

    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().map_err(|e| LlmError::Spawn(e.to_string()))? {
            break s;
        }
        if start.elapsed() > CLI_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return Err(LlmError::Spawn(format!("timed out after {}s", CLI_TIMEOUT.as_secs())));
        }
        thread::sleep(Duration::from_millis(50));
    };
    let (out, err) = (out.join().unwrap_or_default(), err.join().unwrap_or_default());
    if !status.success() {
        return Err(LlmError::Cli { code: status.code(), stderr: snippet(if err.trim().is_empty() { &out } else { &err }) });
    }
    Ok(out)
}

/// Where CLIs usually live besides PATH (in this order).
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = env::var_os("PATH").map(|p| env::split_paths(&p).collect()).unwrap_or_default();
    let home = env::var_os("HOME").or_else(|| env::var_os("USERPROFILE")).map(PathBuf::from);
    if let Some(h) = &home {
        dirs.push(h.join(".local/bin"));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from));
    if let Some(h) = &home {
        dirs.push(h.join(".npm-global/bin"));
        if let Ok(rd) = fs::read_dir(h.join(".nvm/versions/node")) {
            let mut nvm: Vec<PathBuf> = rd.flatten().map(|e| e.path().join("bin")).collect();
            nvm.sort();
            nvm.reverse(); // newest-looking version first
            dirs.extend(nvm);
        }
    }
    dirs
}

// ponytail: on Windows the npm shims are `claude.cmd`; add PATHEXT handling when Windows lands.
pub fn find_cli(name: &str) -> Option<PathBuf> {
    search_dirs().into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}

pub struct Preset {
    pub name: &'static str,
    pub base_url: &'static str,
    pub signup_url: &'static str,
    pub key_url: &'static str,
    pub needs_key: bool,
}

// URLs to re-check before release (DESIGN.md).
pub const PRESETS: &[Preset] = &[
    Preset { name: "OpenRouter", base_url: "https://openrouter.ai/api/v1", signup_url: "https://openrouter.ai/", key_url: "https://openrouter.ai/keys", needs_key: true },
    Preset { name: "OpenAI", base_url: "https://api.openai.com/v1", signup_url: "https://platform.openai.com/signup", key_url: "https://platform.openai.com/api-keys", needs_key: true },
    Preset { name: "Anthropic", base_url: "https://api.anthropic.com/v1", signup_url: "https://console.anthropic.com/", key_url: "https://console.anthropic.com/settings/keys", needs_key: true },
    Preset { name: "Groq", base_url: "https://api.groq.com/openai/v1", signup_url: "https://console.groq.com/", key_url: "https://console.groq.com/keys", needs_key: true },
    Preset { name: "DeepSeek", base_url: "https://api.deepseek.com/v1", signup_url: "https://platform.deepseek.com/", key_url: "https://platform.deepseek.com/api_keys", needs_key: true },
    Preset { name: "Google Gemini", base_url: "https://generativelanguage.googleapis.com/v1beta/openai", signup_url: "https://aistudio.google.com/", key_url: "https://aistudio.google.com/apikey", needs_key: true },
    Preset { name: "Mistral", base_url: "https://api.mistral.ai/v1", signup_url: "https://console.mistral.ai/", key_url: "https://console.mistral.ai/api-keys", needs_key: true },
    Preset { name: "Ollama", base_url: "http://localhost:11434/v1", signup_url: "https://ollama.com/download", key_url: "", needs_key: false },
    Preset { name: "LM Studio", base_url: "http://localhost:1234/v1", signup_url: "https://lmstudio.ai/", key_url: "", needs_key: false },
];

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use std::net::TcpListener;

    /// One-shot loopback HTTP server: replies `status` + `body`, hands back the raw request.
    fn mock(status: u16, body: &'static str) -> (String, thread::JoinHandle<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1/", l.local_addr().unwrap());
        let h = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = s.read(&mut chunk).unwrap();
                if n == 0 {
                    break;
                }
                buf.extend(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text
                        .lines()
                        .find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse().unwrap()))
                        .unwrap_or(0usize);
                    if buf.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            write!(s, "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            String::from_utf8_lossy(&buf).to_string()
        });
        (url, h)
    }

    fn http(url: &str, key: &str) -> Backend {
        Backend::Http { base_url: url.into(), api_key: key.into(), model: "m1".into() }
    }

    #[test]
    fn http_ask_sends_history_and_auth() {
        let (url, h) = mock(200, r#"{"model":"m1-2026","choices":[{"message":{"role":"assistant","content":" Привет \n"}}]}"#);
        let hist = [Turn { question: "q0".into(), answer: "a0".into() }];
        assert_eq!(ask(&http(&url, "sk-1"), "SYS", &hist, "q1").unwrap(), "Привет");
        let req = h.join().unwrap();
        assert!(req.starts_with("POST /v1/chat/completions "), "{req}");
        assert!(req.to_ascii_lowercase().contains("authorization: bearer sk-1"));
        let body: Value = serde_json::from_str(&req[req.find("\r\n\r\n").unwrap() + 4..]).unwrap();
        let roles: Vec<&str> = body["messages"].as_array().unwrap().iter().map(|m| m["role"].as_str().unwrap()).collect();
        assert_eq!(roles, ["system", "user", "assistant", "user"]);
        assert_eq!(body["model"], "m1");
    }

    #[test]
    fn http_probe_and_no_auth_without_key() {
        let (url, h) = mock(200, r#"{"model":"m1-2026","choices":[{"message":{"content":"OK"}}]}"#);
        let p = test_connection(&http(&url, "")).unwrap();
        assert_eq!(p.model, "m1-2026");
        let req = h.join().unwrap();
        assert!(!req.to_ascii_lowercase().contains("authorization"));
        assert!(req.contains(PROBE_QUESTION));
    }

    #[test]
    fn http_error_status() {
        let (url, h) = mock(401, r#"{"error":{"message":"bad key"}}"#);
        match ask(&http(&url, "x"), "", &[], "q") {
            Err(LlmError::Http { status: 401, body }) => assert!(body.contains("bad key")),
            other => panic!("{other:?}"),
        }
        h.join().unwrap();
        let (url, h) = mock(200, r#"{"choices":[]}"#);
        assert!(matches!(ask(&http(&url, "x"), "", &[], "q"), Err(LlmError::Parse(_))));
        h.join().unwrap();
    }

    #[test]
    fn models() {
        let (url, h) = mock(200, r#"{"data":[{"id":"a"},{"id":"b"}]}"#);
        assert_eq!(list_models(&url, "k").unwrap(), ["a", "b"]);
        let req = h.join().unwrap();
        assert!(req.starts_with("GET /v1/models "));
        assert!(req.to_ascii_lowercase().contains("authorization: bearer k"));
    }

    fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let p = dir.join(name);
        fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn cli_backends() {
        let d = tempfile::tempdir().unwrap();
        let claude = script(
            d.path(),
            "claude",
            r#"[ "$1" = -p ] || exit 3
printf '%s' "$2" > "$0.prompt"
printf '%s\n' '{"type":"result","is_error":false,"result":"Nagrand\nHalaa"}'"#,
        );
        let hist = [Turn { question: "q0".into(), answer: "a0".into() }];
        let b = Backend::ClaudeCli { path: claude };
        assert_eq!(ask(&b, "SYS", &hist, "where?").unwrap(), "Nagrand\nHalaa");
        let sent = fs::read_to_string(d.path().join("claude.prompt")).unwrap();
        assert_eq!(sent, "SYS\n\nPrevious conversation:\nQ: q0\nA: a0\n\nQuestion: where?");
        assert_eq!(test_connection(&b).unwrap().model, "claude-cli");

        let raw = script(d.path(), "claude-raw", "echo plain text");
        assert_eq!(ask(&Backend::ClaudeCli { path: raw }, "", &[], "q").unwrap(), "plain text");

        let codex = script(d.path(), "codex", r#"[ "$1" = exec ] || exit 3
printf 'thinking...\n\nline one\nline two\n\n\n'"#);
        assert_eq!(ask(&Backend::CodexCli { path: codex }, "", &[], "q").unwrap(), "line one\nline two");

        let bad = script(d.path(), "bad", "echo nope >&2; exit 2");
        assert_eq!(
            ask(&Backend::CodexCli { path: bad }, "", &[], "q"),
            Err(LlmError::Cli { code: Some(2), stderr: "nope".into() })
        );
        let missing = Backend::ClaudeCli { path: d.path().join("nope") };
        assert!(matches!(ask(&missing, "", &[], "q"), Err(LlmError::Spawn(_))));
    }

    #[test]
    fn presets_sane() {
        assert_eq!(PRESETS.len(), 9);
        assert!(PRESETS.iter().all(|p| !p.base_url.ends_with('/') && p.needs_key == !p.key_url.is_empty()));
    }
}
