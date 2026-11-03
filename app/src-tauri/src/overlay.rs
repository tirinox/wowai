//! Answer overlay: the transparent, click-through "overlay" window (tauri.conf.json) parked over the
//! WoW window. No keystrokes into the game; ui/overlay.html draws the text and fades it out.

use crate::capture;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager, Position, Size};

const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 260.0;

/// Show `lines` (or `error`) for `question`, centred near the top of the WoW window.
/// ponytail: sits above windowed / borderless WoW; a native macOS fullscreen Space needs
/// NSWindowCollectionBehaviorFullScreenAuxiliary + a higher window level if that ever matters.
pub fn show(app: &AppHandle, question: &str, lines: &[String], error: Option<&str>) {
    let Some(win) = app.get_webview_window("overlay") else { return };
    if let Some(w) = capture::find_wow_window() {
        let (x, y) = (w.window.x().unwrap_or(0) as f64, w.window.y().unwrap_or(0) as f64);
        let at = (x + (w.width as f64 - WIDTH).max(0.0) / 2.0, y + w.height as f64 * 0.15);
        // xcap reports points on macOS, physical pixels elsewhere.
        let (pos, size) = if cfg!(target_os = "macos") {
            (Position::Logical(at.into()), Size::Logical((WIDTH, HEIGHT).into()))
        } else {
            (Position::Physical((at.0 as i32, at.1 as i32).into()), Size::Physical((WIDTH as u32, HEIGHT as u32).into()))
        };
        let _ = win.set_size(size);
        let _ = win.set_position(pos);
    }
    let _ = win.set_ignore_cursor_events(true);
    let _ = win.emit("wowai://overlay", json!({"question": question, "lines": lines, "error": error}));
    let _ = win.show();
}
