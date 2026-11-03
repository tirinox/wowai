//! Probe: drive a running app the way replies reach WoW. With a name, the first `pgrep -x` match is used.
//!   probe_input <pid | name> [line]                      Enter, Cmd+V, Enter  (manual /airesp path)
//!   probe_input <pid | name> --ack <KEY>                  press the addon's key once
//!   probe_input <pid | name> --paste <text>               clipboard + Cmd+V only (no keys)
//!   probe_input <pid | name> --reply <KEY> <C> <line>...  key, paste "<C>\n<lines>", key per line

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
    let first = args.next().unwrap_or_else(|| "wowai probe_input: hello".into());
    let result = match first.as_str() {
        "--ack" => {
            let key = args.next().expect("--ack <KEY>");
            wowai_lib::input::press_key(pid, &key).map(|_| format!("pressed {key} in pid {pid} ({app})"))
        }
        "--paste" => {
            let text = args.next().expect("--paste <text>");
            wowai_lib::input::paste_only(pid, &text).map(|_| format!("pasted (no keys) into pid {pid} ({app})"))
        }
        "--reply" => {
            let key = args.next().expect("--reply <KEY> <C> <line>...");
            let channel = args.next().expect("channel letter");
            let lines: Vec<String> = args.collect();
            let payload = format!("{channel}\n{}\n", lines.join("\n"));
            wowai_lib::input::send_reply(pid, &key, &payload, lines.len(), 600)
                .map(|_| format!("delivered {} line(s) via {key} to pid {pid} ({app})", lines.len()))
        }
        _ => wowai_lib::input::paste_line(pid, &first).map(|_| format!("pasted into pid {pid} ({app}): {first:?}")),
    };
    match result {
        Ok(m) => println!("{m}"),
        Err(e) => {
            eprintln!("failed: {e}");
            std::process::exit(1);
        }
    }
}
