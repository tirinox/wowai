# WowAI companion (Tauri 2)

```
app/
  core/        wowai-core: protocol, LLM, prompt, config, history, addon install (no Tauri)
  src-tauri/   desktop shell: window capture, key input, Tauri commands
  ui/          index.html + main.js + i18n/{ru,en}.json, plain static files (no bundler)
```

## Run

```sh
cd app
npx @tauri-apps/cli@2 dev                         # real wowai-core (default feature)
npx @tauri-apps/cli@2 dev -- --no-default-features # UI with mockup stubs, core not compiled in
cargo test --workspace                            # core + shell tests; addon: lua ../addon/tests/run.lua
cargo test -p wowai                          # shell tests (i18n keys, RGBA->RGB, status JSON)
```

Probes (macOS asks the launching terminal for Screen Recording / Accessibility):

```sh
cargo run -p wowai --bin probe_capture -- /tmp/out 60   # finds the WoW window, saves capture.png (sRGB), decodes the strip, waits 60 s for a /ai question
cargo run -p wowai --bin probe_input -- TextEdit        # pastes a test line (pid or process name; WoW's process is "Wow")
cargo run -p wowai --bin probe_input -- 42728 "/airesp Q hi"             # manual one-line path (pid of the game)
cargo run -p wowai --bin probe_input -- 42728 --ack SHIFT-F12             # press the addon key: indicator -> thinking
cargo run -p wowai --bin probe_input -- 42728 --reply SHIFT-F12 Q "line 1" "line 2"  # v2 delivery: key, paste, key per line
```

## Feature flag `core`

Everything that calls wowai-core lives in `src-tauri/src/bridge.rs`, twice: `#[cfg(feature = "core")]`
calls the crate, the stub returns the example data from `design/mockup.html`. Flipping the
default is one line in `src-tauri/Cargo.toml`: `default = ["core"]`.

Without `core` the window search is still real (status shows the actual WoW window), but
heartbeat/seq are the mockup's fixed values and no message is ever decoded.

## Stage guards

- **Sending is off.** Replies are pasted into WoW only when "Отправлять ответы в игру" is ticked
  (`AppState.send_enabled`, default `false`, reset to `false` on every page load).
- The stub install (no `core` feature) is a sleep.
