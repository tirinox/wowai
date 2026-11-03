//! Probe: find the WoW window, save capture.png (sRGB), locate and decode the strip (PROTOCOL §1.4).
//! Usage: probe_capture [out_dir] [wait_s]   (read-only: never writes to the game folder or sends input)
//! With `wait_s` it keeps polling at 10 Hz, printing every new seq, until a frame with a payload
//! shows up or the time runs out: type `/ai <question>` in the game while it waits.

use wowai_lib::capture::{capture_rgb, find_wow_window};

fn main() {
    let out = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    println!("permissions: {}", wowai_lib::commands::get_macos_permissions());
    let Some(w) = find_wow_window() else {
        eprintln!("no window with \"Warcraft\" in app name or title (game not running, or Screen Recording not granted)");
        std::process::exit(1);
    };
    println!("app_name: {:?}\ntitle:    {:?}\nwindow:   {}x{} (logical)", w.app_name, w.title, w.width, w.height);
    let Some((rgb, iw, ih)) = capture_rgb(&w) else {
        eprintln!("capture failed (Screen Recording permission?)");
        std::process::exit(2);
    };
    println!("capture:  {iw}x{ih} px, scale {:.2}", iw as f64 / w.width as f64);
    std::fs::create_dir_all(&out).expect("create out dir");
    let path = out.join("capture.png");
    xcap::image::RgbImage::from_raw(iw as u32, ih as u32, rgb.clone()).unwrap().save(&path).unwrap();
    println!("saved:    {}", path.display());
    #[cfg(feature = "core")]
    match wowai_core::protocol::find_strip(&rgb, iw, ih) {
        Some((cell, top, f)) => {
            let cells: Vec<String> = (0..8)
                .map(|i| {
                    let o = ((top + cell / 2) * iw + cell / 2 + i * cell) * 3;
                    format!("{:02x}{:02x}{:02x}", rgb[o], rgb[o + 1], rgb[o + 2])
                })
                .collect();
            println!("strip:    cell {cell} px, top row {top}, first cells {}", cells.join(" "));
            println!(
                "frame:    seq {} flags 0x{:02x} heartbeat {} editbox {} len {}",
                f.seq, f.flags, f.heartbeat(), f.editbox_open(), f.payload.len()
            );
            if !f.payload.is_empty() {
                println!("payload:  {:?}", String::from_utf8_lossy(&f.payload));
            }
        }
        None => println!("strip:    not found in the top {} rows", wowai_core::protocol::SCAN_ROWS.min(ih)),
    }
    #[cfg(not(feature = "core"))]
    println!("strip:    (build with the core feature to decode)");

    #[cfg(feature = "core")]
    if let Some(wait_s) = std::env::args().nth(2).and_then(|a| a.parse::<u64>().ok()) {
        println!("waiting {wait_s} s for a frame with a payload (type /ai <question> in the game)...");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(wait_s);
        let mut asm = wowai_core::protocol::Assembler::new();
        let mut last_seq = None;
        while std::time::Instant::now() < deadline {
            if let Some((rgb, iw, ih)) = capture_rgb(&w) {
                if let Some(f) = wowai_core::protocol::read_strip(&rgb, iw, ih) {
                    if last_seq != Some(f.seq) {
                        last_seq = Some(f.seq);
                        println!("frame:    seq {} flags 0x{:02x} len {}", f.seq, f.flags, f.payload.len());
                    }
                    if let Some(m) = asm.feed(&f) {
                        println!("message:  channel {:?} ctx {:?}\ntext:     {:?}", m.channel, m.ctx, m.text);
                        return;
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        println!("timed out, no message");
    }
}
