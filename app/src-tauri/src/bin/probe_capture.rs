//! Probe: find the WoW window, save capture.png, print the first 16 cells at cell size 4 and 8 (PROTOCOL §1.4).
//! Usage: probe_capture [out_dir]   (read-only: never writes to the game folder or sends input)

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
    for c in [4usize, 8] {
        let cells: Vec<String> = (0..16)
            .map(|i| {
                let (x, y) = (c / 2 + i * c, c / 2);
                let o = (y * iw + x) * 3;
                format!("{:02x}{:02x}{:02x}", rgb[o], rgb[o + 1], rgb[o + 2])
            })
            .collect();
        println!("cell {c}:   {}", cells.join(" "));
    }
}
