//! Find the WoW window, grab it, feed the pixel strip to the decoder (PROTOCOL §1).

use crate::{bridge, commands::AppState, input};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use xcap::image::RgbaImage;

pub struct WowWindow {
    pub window: xcap::Window,
    pub app_name: String,
    pub title: String,
    pub width: u32,
    pub height: u32,
}

#[derive(Serialize, Clone, Default, Debug, PartialEq)]
pub struct Status {
    pub window_found: bool,
    /// "World of Warcraft Classic · 2560×1440" for the UI meta line.
    pub window: Option<String>,
    pub heartbeat_age_ms: Option<u64>,
    pub last_seq: Option<u8>,
    pub editbox_open: bool,
}

/// Largest visible window whose app name or title contains "Warcraft".
pub fn find_wow_window() -> Option<WowWindow> {
    xcap::Window::all()
        .ok()?
        .into_iter()
        .filter_map(|w| {
            let app_name = w.app_name().unwrap_or_default();
            let title = w.title().unwrap_or_default();
            let (width, height) = (w.width().ok()?, w.height().ok()?);
            let hit = app_name.contains("Warcraft") || title.contains("Warcraft");
            (hit && !w.is_minimized().unwrap_or(false) && width * height > 0)
                .then_some(WowWindow { window: w, app_name, title, width, height })
        })
        .max_by_key(|w| w.width * w.height)
}

/// Packed RGB8 (w*h*3) of the whole window, in captured (physical, Retina-scaled) pixels.
pub fn capture_rgb(w: &WowWindow) -> Option<(Vec<u8>, usize, usize)> {
    let img = w.window.capture_image().ok()?;
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    Some((to_rgb(&img, ih), iw, ih))
}

/// Drop alpha from the first `rows` rows.
pub fn to_rgb(img: &RgbaImage, rows: usize) -> Vec<u8> {
    let rows = rows.min(img.height() as usize);
    let n = rows * img.width() as usize;
    img.as_raw().chunks_exact(4).take(n).flat_map(|p| [p[0], p[1], p[2]]).collect()
}

/// 10 Hz capture loop, status event every second. Runs for the app's lifetime.
pub fn spawn(app: AppHandle) {
    std::thread::spawn(move || {
        let mut dec = bridge::Decoder::default();
        let mut win: Option<WowWindow> = None;
        let mut last_status = Instant::now() - Duration::from_secs(1);
        loop {
            let tick = Instant::now();
            if win.is_none() && last_status.elapsed() >= Duration::from_secs(1) {
                win = find_wow_window(); // re-scan at 1 Hz, Window::all() is not free
            }
            if let Some(w) = &win {
                match w.window.capture_image() {
                    // ponytail: grabs the whole window then keeps 16 rows (enough for 8 px cells); capture a sub-rect if CPU shows up in profiles
                    Ok(img) => {
                        let rgb = to_rgb(&img, 16);
                        let (iw, ih) = (img.width() as usize, img.height().min(16) as usize);
                        if let Some(msg) = dec.feed(&rgb, iw, ih) {
                            let _ = app.emit("wowai://message", bridge::msg_json(&msg));
                            deliver(app.clone(), msg, w.app_name.clone());
                        }
                    }
                    Err(_) => win = None, // closed or permission lost; re-find next second
                }
            }
            if last_status.elapsed() >= Duration::from_secs(1) {
                last_status = Instant::now();
                let (heartbeat_age_ms, last_seq, editbox_open) = dec.status();
                let status = Status {
                    window_found: win.is_some(),
                    window: win.as_ref().map(|w| format!("{} · {}×{}", w.app_name, w.width, w.height)),
                    heartbeat_age_ms,
                    last_seq,
                    editbox_open,
                };
                app.state::<Mutex<AppState>>().lock().unwrap().status = status.clone();
                let _ = app.emit("wowai://status", &status);
            }
            std::thread::sleep(Duration::from_millis(100).saturating_sub(tick.elapsed()));
        }
    });
}

/// Ask the LLM off the capture thread; paste into WoW only if the user enabled sending.
fn deliver(app: AppHandle, msg: bridge::Msg, target: String) {
    std::thread::spawn(move || {
        let (cfg, hist) = {
            let s = app.state::<Mutex<AppState>>();
            let s = s.lock().unwrap();
            (s.config_path.clone(), s.history_path.clone())
        };
        let result = bridge::answer(&cfg, &hist, &msg);
        let send = app.state::<Mutex<AppState>>().lock().unwrap().send_enabled; // stage guard, default false
        let sent = match &result {
            Ok((lines, delay_ms)) if send => {
                // PROTOCOL §2.1: don't paste while the player is typing. ponytail: 30 s cap, then give up.
                for _ in 0..300 {
                    if !app.state::<Mutex<AppState>>().lock().unwrap().status.editbox_open {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                input::send_reply(&target, lines, *delay_ms).map(|_| true)
            }
            Ok(_) => Ok(false),
            Err(e) => Err(e.clone()),
        };
        let _ = app.emit("wowai://reply", serde_json::json!({
            "lines": result.as_ref().map(|r| r.0.clone()).unwrap_or_default(),
            "sent": sent.as_ref().copied().unwrap_or(false),
            "error": sent.err(),
        }));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rgba_to_rgb_drops_alpha_and_limits_rows() {
        let img = RgbaImage::from_raw(2, 2, vec![1, 2, 3, 255, 4, 5, 6, 0, 7, 8, 9, 9, 10, 11, 12, 1]).unwrap();
        assert_eq!(to_rgb(&img, 99), vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]);
        assert_eq!(to_rgb(&img, 1), vec![1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn status_serialises_with_ui_field_names() {
        let s = Status { window_found: true, window: None, heartbeat_age_ms: Some(2000), last_seq: Some(41), editbox_open: false };
        assert_eq!(
            serde_json::to_value(&s).unwrap(),
            serde_json::json!({"window_found": true, "window": null, "heartbeat_age_ms": 2000, "last_seq": 41, "editbox_open": false})
        );
    }
}
