//! Companion -> addon: clipboard + Enter, Cmd/Ctrl+V, Enter (PROTOCOL §2).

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

/// Put `line` on the clipboard, focus process `pid`, then Enter, paste, Enter with 50 ms gaps.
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

pub fn send_reply(pid: u32, lines: &[String], delay_ms: u64) -> Result<(), String> {
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            sleep(Duration::from_millis(delay_ms));
        }
        paste_line(pid, line)?;
    }
    Ok(())
}
