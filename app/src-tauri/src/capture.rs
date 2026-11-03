//! Find the WoW window, grab it, feed the pixel strip to the decoder (PROTOCOL §1).

use crate::{bridge, commands::AppState, input, overlay};
use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager};
use xcap::image::RgbaImage;

pub struct WowWindow {
    pub window: xcap::Window,
    pub pid: u32,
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
            let (width, height, pid) = (w.width().ok()?, w.height().ok()?, w.pid().ok()?);
            let hit = app_name.contains("Warcraft") || title.contains("Warcraft");
            (hit && !w.is_minimized().unwrap_or(false) && width * height > 0)
                .then_some(WowWindow { window: w, pid, app_name, title, width, height })
        })
        .max_by_key(|w| w.width * w.height)
}

/// Rows kept for the decoder: `wowai_core::protocol::SCAN_ROWS` (160) plus one 8 px cell.
pub const KEEP_ROWS: usize = 168;

/// Packed RGB8 (w*h*3) of the whole window, in captured (physical, Retina-scaled) pixels.
pub fn capture_rgb(w: &WowWindow) -> Option<(Vec<u8>, usize, usize)> {
    let img = grab(w)?;
    let (iw, ih) = (img.width() as usize, img.height() as usize);
    Some((to_rgb(&img, ih), iw, ih))
}

/// Window pixels in sRGB. xcap hands back the raw framebuffer bytes, which on a P3 Mac display
/// are P3 values (sRGB red 255,0,0 arrives as 234,51,35), so on macOS the grab goes through a
/// CoreGraphics sRGB bitmap context instead; elsewhere xcap is used as is.
pub fn grab(w: &WowWindow) -> Option<RgbaImage> {
    #[cfg(target_os = "macos")]
    {
        macos::capture_srgb(w.window.id().ok()?)
    }
    #[cfg(not(target_os = "macos"))]
    {
        w.window.capture_image().ok()
    }
}

#[cfg(target_os = "macos")]
#[allow(deprecated)] // CGWindowListCreateImage + ByteOrder32Big: what xcap itself uses; ScreenCaptureKit is the heavier replacement
pub mod macos {
    use super::RgbaImage;
    use objc2_core_foundation::{CGPoint, CGRect, CGSize};
    use objc2_core_graphics::{
        kCGColorSpaceSRGB, CGBitmapContextCreate, CGBitmapInfo, CGColorSpace, CGContext, CGImage,
        CGImageAlphaInfo, CGWindowImageOption, CGWindowListCreateImage, CGWindowListOption,
    };

    /// CGRectNull: "use the window's own bounds".
    fn null_rect() -> CGRect {
        CGRect::new(CGPoint::new(f64::INFINITY, f64::INFINITY), CGSize::new(0.0, 0.0))
    }

    fn window_image(window_id: u32) -> Option<objc2_core_foundation::CFRetained<CGImage>> {
        CGWindowListCreateImage(null_rect(), CGWindowListOption::OptionIncludingWindow, window_id, CGWindowImageOption::Default)
    }

    /// The window drawn into an sRGB RGBA8 bitmap; CoreGraphics does the colour conversion.
    pub fn capture_srgb(window_id: u32) -> Option<RgbaImage> {
        let img = window_image(window_id)?;
        let (w, h) = (CGImage::width(Some(&img)), CGImage::height(Some(&img)));
        if w == 0 || h == 0 {
            return None;
        }
        let srgb = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }))?;
        let mut buf = vec![0u8; w * h * 4];
        let info = CGImageAlphaInfo::PremultipliedLast.0 | CGBitmapInfo::ByteOrder32Big.bits();
        // SAFETY: buf outlives ctx (dropped below) and is exactly w*h*4 bytes with stride w*4.
        let ctx = unsafe { CGBitmapContextCreate(buf.as_mut_ptr().cast(), w, h, 8, w * 4, Some(&srgb), info) }?;
        CGContext::draw_image(Some(&ctx), CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(w as f64, h as f64)), Some(&img));
        drop(ctx);
        RgbaImage::from_raw(w as u32, h as u32, buf)
    }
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
                match grab(w) {
                    // ponytail: grabs the whole window then keeps KEEP_ROWS rows; capture a sub-rect if CPU shows up in profiles
                    Some(img) => {
                        let rgb = to_rgb(&img, KEEP_ROWS);
                        let (iw, ih) = (img.width() as usize, (img.height() as usize).min(KEEP_ROWS));
                        if let Some(msg) = dec.feed(&rgb, iw, ih) {
                            let _ = app.emit("wowai://message", bridge::msg_json(&msg));
                            deliver(app.clone(), msg, w.pid);
                        }
                    }
                    None => win = None, // closed or permission lost; re-find next second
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

/// Ack the question (addon shows "thinking…"), ask the LLM off the capture thread, then either paste
/// the reply into WoW chat or show it in the overlay window. Keystrokes only if the user enabled sending.
fn deliver(app: AppHandle, msg: bridge::Msg, pid: u32) {
    std::thread::spawn(move || {
        let (cfg, hist, send) = {
            let s = app.state::<Mutex<AppState>>();
            let s = s.lock().unwrap();
            (s.config_path.clone(), s.history_path.clone(), s.send_enabled)
        };
        let key = bridge::delivery_key(&cfg);
        // PROTOCOL §2.1: don't type while the player is typing. ponytail: 30 s cap, then give up.
        let wait_for_closed_editbox = || {
            for _ in 0..300 {
                if !app.state::<Mutex<AppState>>().lock().unwrap().status.editbox_open {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        };
        if send {
            wait_for_closed_editbox();
            if let Err(e) = input::press_key(pid, &key) {
                eprintln!("ack failed: {e}");
            }
        }
        let result = bridge::answer(&cfg, &hist, &msg);
        let send = send && app.state::<Mutex<AppState>>().lock().unwrap().send_enabled;
        let to_overlay = bridge::overlay_mode(&cfg);
        if to_overlay {
            let q = bridge::msg_json(&msg)["text"].as_str().unwrap_or_default().to_string();
            match &result {
                Ok((lines, ..)) => overlay::show(&app, &q, lines, None),
                Err(e) => overlay::show(&app, &q, &[], Some(e)),
            }
        }
        let sent = match &result {
            // Overlay: one key press, no paste; the addon reads it as "done" and hides its indicator.
            _ if to_overlay && send => {
                wait_for_closed_editbox();
                input::press_key(pid, &key).and(result.as_ref().map(|_| false).map_err(Clone::clone))
            }
            Ok((lines, payload, delay_ms)) if send && !to_overlay && !lines.is_empty() => {
                wait_for_closed_editbox();
                input::send_reply(pid, &key, payload, lines.len(), *delay_ms).map(|_| true)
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
