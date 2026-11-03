# wowai-core

Pure logic for the WowAI companion: no Tauri, no screen capture, no key injection.
Byte-level truth is `../../PROTOCOL.md`; the "why" is `../../DESIGN.md`.

| Module | What |
|---|---|
| `protocol` | CRC-8, frame `encode`/`decode`, `read_strip` (RGB8 image → frame, cell 4 then 8), `Assembler` (multi-part, seq dedupe), `ctx:` line parsing |
| `chat` | `split_reply` (lines → ≤ N messages, ≤ M chars, ≤ 245 bytes), `airesp_line` |
| `prompt` | system prompt = game + role + tone + limits + player line; defaults from the mockup |
| `llm` | `ask` / `test_connection` / `list_models` for OpenAI-compatible HTTP, Claude Code CLI, Codex CLI; `find_cli`; `PRESETS` |
| `wow` | `find_flavors`, client version (Info.plist, `.build.info`), `addon_status`, `install_addon` / `uninstall_addon` |
| `history` | JSONL `append` / `read_all` / `clear`, UTC timestamps without a time crate |
| `config` | settings JSON `load` / `save`; API key in the OS keychain (feature `keyring`, on by default) or a 0600 `api_key` file next to the config |

All calls are blocking; run LLM calls off the UI thread.

## Stage guard

Until the addon is audited by hand, `wow::install_addon` and `wow::uninstall_addon` refuse
(`PermissionDenied`) any target under the default install dir
(`/Applications/World of Warcraft`, `C:\Program Files (x86)\World of Warcraft`) unless
`WOWAI_ALLOW_REAL_INSTALL` is set. This holds in every build profile. Tests only read the real
install (and skip if it's absent); everything that writes uses temp dirs.

## Test

```
cd app/core && cargo test -p wowai-core
```
Tests run offline: HTTP goes to a loopback mock, CLIs are fake `#!/bin/sh` scripts, the keychain
is never touched.
