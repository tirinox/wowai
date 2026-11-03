# WowAI addon

In-game half of WowAI. Wire format: `../PROTOCOL.md`.

| File | What |
|---|---|
| `WowAI/WowAI_TBC.toc` | TBC Anniversary (Interface 20506) |
| `WowAI/WowAI_Vanilla.toc` | WoW Forever, Interface 16001 (unverified) |
| `WowAI/WowAI_Camelot.toc` | same as Vanilla; Forever's flavor suffix appears to be `_Camelot` (GTFO, Details ship one) |
| `WowAI/Codec.lua` | pure Lua: crc8, frame bytes, splitting, cells, channel map, ctx line |
| `WowAI/WowAI.lua` | pixel strip, `/ai`, `/ai!`, `/ai loud`, `/ai quiet`, `/airesp` |
| `tests/run.lua`, `tests/wow_stub.lua` | plain-Lua tests against a minimal WoW API stub |

## Tests

    lua addon/tests/run.lua

Needs Lua 5.3+ (`brew install lua`); the stub maps WoW's `bit` library to native operators.

## Manual install

Copy `addon/WowAI` to `/Applications/World of Warcraft/<flavor>/Interface/AddOns/WowAI`
(`_anniversary_` or `_forever_`), then `/reload` or relog.
