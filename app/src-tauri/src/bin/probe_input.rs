//! Probe: paste a line into a running app (Enter, Cmd+V, Enter), the way replies reach WoW.
//! Usage: probe_input <pid | process name> [line]. With a name, the first `pgrep -x` match is used.

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(app) = args.next() else {
        eprintln!("usage: probe_input <pid | process name> [line]");
        std::process::exit(2);
    };
    let pid = match app.parse::<u32>() {
        Ok(pid) => pid,
        Err(_) => {
            let out = std::process::Command::new("pgrep").args(["-x", &app]).output().expect("pgrep");
            match String::from_utf8_lossy(&out.stdout).lines().next().and_then(|l| l.trim().parse().ok()) {
                Some(pid) => pid,
                None => {
                    eprintln!("no running process named {app:?}");
                    std::process::exit(3);
                }
            }
        }
    };
    let line = args.next().unwrap_or_else(|| "wowai probe_input: hello".into());
    match wowai_lib::input::paste_line(pid, &line) {
        Ok(()) => println!("pasted into pid {pid} ({app}): {line:?}"),
        Err(e) => {
            eprintln!("failed: {e}");
            std::process::exit(1);
        }
    }
}
