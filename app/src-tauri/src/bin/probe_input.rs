//! Probe: paste a harmless line into the app named on the command line (Enter, Cmd+V, Enter).
//! Usage: probe_input <app name> [line]. Refuses anything containing "Warcraft" (stage guard).

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(app) = args.next() else {
        eprintln!("usage: probe_input <app name> [line]");
        std::process::exit(2);
    };
    if app.to_lowercase().contains("warcraft") {
        eprintln!("refusing: no keystrokes to WoW at this stage");
        std::process::exit(3);
    }
    let line = args.next().unwrap_or_else(|| "wowai probe_input: hello".into());
    match wowai_lib::input::paste_line(&app, &line) {
        Ok(()) => println!("pasted into {app:?}: {line:?}"),
        Err(e) => {
            eprintln!("failed: {e}");
            std::process::exit(1);
        }
    }
}
