//! Companion -> addon (PROTOCOL §2): the addon's key (focus), one paste of the whole reply (the addon
//! sends the first line as it lands), then the key once per remaining line.

use enigo::{Direction::*, Enigo, Key, Keyboard, Settings};
use std::{thread::sleep, time::Duration};

// V as a physical key: Key::Unicode('v') breaks when the active layout is Russian.
#[cfg(target_os = "macos")]
const PASTE: (Key, Key) = (Key::Meta, Key::Other(0x09)); // kVK_ANSI_V
#[cfg(target_os = "windows")]
const PASTE: (Key, Key) = (Key::Control, Key::V);
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const PASTE: (Key, Key) = (Key::Control, Key::Unicode('v'));

fn e(err: impl std::fmt::Display) -> String {
    err.to_string()
}

/// Bring process `pid` to the front. macOS: the process name WoW reports ("Wow") is not the
/// bundle name ("World of Warcraft"), so the bundle is derived from the executable path and
/// opened with LaunchServices (`open <bundle>`: no Apple Events, no TCC Automation prompt).
fn activate(pid: u32) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let out = Command::new("ps").args(["-o", "comm=", "-p", &pid.to_string()]).output().map_err(e)?;
        let exe = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let (bundle, _) = exe.rsplit_once("/Contents/MacOS/").ok_or(format!("pid {pid}: {exe:?} is not inside an .app bundle"))?;
        let ok = Command::new("open").arg(bundle).status().map_err(e)?.success();
        if !ok {
            return Err(format!("open {bundle:?} failed"));
        }
        // ponytail: fixed wait for the app to come forward; poll NSWorkspace.frontmostApplication if it misses
        sleep(Duration::from_millis(250));
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        // ponytail: Windows needs SetForegroundWindow on the WoW HWND; until then refuse rather than type into whatever is focused
        Err(format!("activating pid {pid} is not implemented on this OS yet"))
    }
}

/// WoW binding name → (modifiers, key): `SHIFT-F12`, `CTRL-ALT-F9`, `ALT-X`, `F11`. F1–F20 (enigo's range).
pub fn parse_key(spec: &str) -> Result<(Vec<Key>, Key), String> {
    let mut mods = Vec::new();
    let mut parts: Vec<&str> = spec.trim().split('-').collect();
    let last = parts.pop().ok_or("empty key")?.to_uppercase();
    for m in parts {
        mods.push(match m.to_uppercase().as_str() {
            "SHIFT" => Key::Shift,
            "CTRL" => Key::Control,
            "ALT" => Key::Alt,
            other => return Err(format!("unknown modifier {other:?} in {spec:?}")),
        });
    }
    let key = match last.strip_prefix('F').and_then(|n| n.parse::<u8>().ok()) {
        Some(n @ 1..=20) => F_KEYS[n as usize - 1],
        _ if last == "ESCAPE" => Key::Escape,
        _ => {
            let mut chars = last.chars();
            match (chars.next(), chars.next()) {
                (Some(c), None) if c.is_ascii_alphanumeric() => Key::Unicode(c.to_ascii_lowercase()),
                _ => return Err(format!("unsupported key {last:?} in {spec:?} (F1-F20 or one letter/digit)")),
            }
        }
    };
    Ok((mods, key))
}

const F_KEYS: [Key; 20] = [
    Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10,
    Key::F11, Key::F12, Key::F13, Key::F14, Key::F15, Key::F16, Key::F17, Key::F18, Key::F19, Key::F20,
];

fn chord(k: &mut Enigo, (mods, key): &(Vec<Key>, Key)) -> Result<(), String> {
    for m in mods {
        k.key(*m, Press).map_err(e)?;
    }
    k.key(*key, Click).map_err(e)?;
    for m in mods.iter().rev() {
        k.key(*m, Release).map_err(e)?;
    }
    Ok(())
}

/// Focus the game and press the addon's key once (ack: "got your question").
pub fn press_key(pid: u32, key_spec: &str) -> Result<(), String> {
    let key = parse_key(key_spec)?;
    activate(pid)?;
    let mut k = Enigo::new(&Settings::default()).map_err(e)?;
    chord(&mut k, &key)
}

/// Deliver a whole reply: clipboard ← payload, key (focus), paste (the addon sends line 1 on
/// arrival), then key per extra line with `delay_ms` between, each a hardware event for SAY/YELL.
pub fn send_reply(pid: u32, key_spec: &str, payload: &str, lines: usize, delay_ms: u64) -> Result<(), String> {
    let key = parse_key(key_spec)?;
    arboard::Clipboard::new().map_err(e)?.set_text(payload).map_err(e)?;
    activate(pid)?;
    let mut k = Enigo::new(&Settings::default()).map_err(e)?; // macOS: needs Accessibility, prompts once
    let gap = || sleep(Duration::from_millis(50));
    chord(&mut k, &key)?;
    gap();
    k.key(PASTE.0, Press).map_err(e)?;
    k.key(PASTE.1, Click).map_err(e)?;
    k.key(PASTE.0, Release).map_err(e)?;
    for _ in 1..lines {
        sleep(Duration::from_millis(delay_ms));
        chord(&mut k, &key)?;
    }
    Ok(())
}

/// Clipboard ← text, focus process `pid`, Cmd/Ctrl+V and nothing else (diagnostics).
pub fn paste_only(pid: u32, text: &str) -> Result<(), String> {
    arboard::Clipboard::new().map_err(e)?.set_text(text).map_err(e)?;
    activate(pid)?;
    let mut k = Enigo::new(&Settings::default()).map_err(e)?;
    k.key(PASTE.0, Press).map_err(e)?;
    k.key(PASTE.1, Click).map_err(e)?;
    k.key(PASTE.0, Release).map_err(e)
}

/// Put `line` on the clipboard, focus process `pid`, then Enter, paste, Enter with 50 ms gaps
/// (manual `/airesp` path, probe_input).
pub fn paste_line(pid: u32, line: &str) -> Result<(), String> {
    arboard::Clipboard::new().map_err(e)?.set_text(line).map_err(e)?;
    activate(pid)?;
    let mut k = Enigo::new(&Settings::default()).map_err(e)?; // macOS: needs Accessibility, prompts once
    let gap = || sleep(Duration::from_millis(50));
    k.key(Key::Return, Click).map_err(e)?;
    gap();
    k.key(PASTE.0, Press).map_err(e)?;
    k.key(PASTE.1, Click).map_err(e)?;
    k.key(PASTE.0, Release).map_err(e)?;
    gap();
    k.key(Key::Return, Click).map_err(e)?;
    Ok(())
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_specs() {
        assert_eq!(parse_key("SHIFT-F12").unwrap(), (vec![Key::Shift], Key::F12));
        assert_eq!(parse_key("ctrl-alt-f9").unwrap(), (vec![Key::Control, Key::Alt], Key::F9));
        assert_eq!(parse_key("ALT-X").unwrap(), (vec![Key::Alt], Key::Unicode('x')));
        assert_eq!(parse_key("F1").unwrap(), (vec![], Key::F1));
        assert!(parse_key("META-F1").is_err());
        assert!(parse_key("SHIFT-F21").is_err());
        assert!(parse_key("SHIFT-ENTER").is_err());
    }
}
