-- lua addon/tests/run.lua
local dir = (arg and arg[0] or ""):match("^(.*[/\\])") or "./"
local S = dofile(dir .. "wow_stub.lua")
local ns = {}
for _, f in ipairs({ "Codec.lua", "WowAI.lua" }) do
  assert(loadfile(dir .. "../WowAI/" .. f))("WowAI", ns)
end
local C = ns.Codec
local strip = S.frames[1]
local status, input, keyBtn = WowAIStatus, WowAIInput, WowAIKey
local function press() keyBtn:Click() end
local function tickUi(dt) status.scripts.OnUpdate(status, dt) end
local slash = function(cmd, msg, editBox) SlashCmdList[cmd](msg, editBox) end
local function editBox(chatType) return { GetAttribute = function(_, k) return k == "chatType" and chatType or nil end } end

local passed = 0
local function test(name, fn) fn(); passed = passed + 1; print("ok  " .. name) end
local function eq(a, b, what) assert(a == b, (what or "") .. ": expected " .. tostring(b) .. ", got " .. tostring(a)) end
local function bytes(s) return { s:byte(1, -1) } end

-- Decode what is on the strip; asserts magic and crc.
local function onScreen()
  local b = S.screen()
  eq(b[1], 0x57, "magic0"); eq(b[2], 0x41, "magic1")
  local len = b[5]
  local payload = {}
  for i = 6, 5 + len do payload[#payload + 1] = string.char(b[i]) end
  local body = {}
  for i = 3, 5 + len do body[#body + 1] = b[i] end
  eq(b[6 + len], C.crc8(body), "crc")
  return { seq = b[3], flags = b[4], payload = table.concat(payload) }
end

strip.scripts.OnEvent(strip, "ADDON_LOADED", "WowAI")

test("crc8 check vector", function() eq(C.crc8(bytes("123456789")), 0xF4) end)

test("frame bytes for 'hi'", function()
  local f = C.frame(1, 0, "hi")
  eq(table.concat(f, ","), table.concat({ 0x57, 0x41, 1, 0, 2, 0x68, 0x69, 0xF1 }, ","))
end)

test("cells are nibbles * 17, padded with zeros", function()
  -- 57 41 01 00 02 68 69 F1 -> 16 nibbles -> 6 cells
  local c = C.cells(C.frame(1, 0, "hi"))
  eq(#c, 6)
  eq(table.concat(c[1], ","), "85,119,68"); eq(table.concat(c[2], ","), "17,0,17")
  eq(table.concat(c[5], ","), "102,153,255"); eq(table.concat(c[6], ","), "17,0,0")
end)

test("split 600 bytes into 3 parts, cap at 4", function()
  local p = C.split(string.rep("x", 600))
  eq(#p, 3); eq(#p[1], 255); eq(#p[2], 255); eq(#p[3], 90)
  eq(#C.split(string.rep("x", 2000)), 4)
end)

test("chatType mapping", function()
  local want = { SAY = 1, YELL = 2, PARTY = 3, RAID = 4, RAID_WARNING = 4, GUILD = 1, WHISPER = 1, CHANNEL = 1 }
  for k, v in pairs(want) do eq(C.channel(k), v, k) end
  eq(C.channel(nil), 1, "nil")
end)

test("ctx line", function()
  eq(C.ctx("TBC", "2.5.6", "Mage", 64, "Troll", "Nagrand", "Halaa", "Clefthoof Bull", "Tirinox"),
    "ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand/Halaa | target: Clefthoof Bull | name: Tirinox\n")
  eq(C.ctx("Vanilla", "1.60.1", "Mage", 1, "Troll", "Durotar", "", nil),
    "ctx: Vanilla 1.60.1 | Mage 1 Troll | Durotar | target: - | name: -\n")
end)

test("strip geometry and initial heartbeat", function()
  eq(strip.strata, "TOOLTIP"); eq(strip.level, 10000)
  -- 4 px * 768/1440 / 0.75
  assert(math.abs(S.textures[1].w - 4 * 768 / 1440 / 0.75) < 1e-9)
  local f = onScreen()
  eq(f.seq, 0); eq(f.flags, 0x10); eq(f.payload, "")
end)

test("/ai loud persists mode, /ai quiet restores", function()
  slash("WOWAI", " loud ")
  eq(WowAIDB.mode, "loud")
  slash("WOWAI", "quiet")
  eq(WowAIDB.mode, "quiet")
  slash("WOWAI", "")
  assert(S.chat[#S.chat]:find("quiet") or S.chat[#S.chat - 1]:find("quiet"), "help shows mode")
end)

test("/ai quiet question: ctx + text, channel 0, then heartbeat; indicator sending -> sent", function()
  S.target = { name = "Clefthoof Bull", level = 66, rank = "elite", type = "Beast", enemy = true, hp = 4, max = 5 }
  local n = #S.chat
  slash("WOWAI", "where is Halaa?", editBox("PARTY"))
  assert(S.chat[n + 1]:find("> where is Halaa?", 1, true), "question echoed in chat")
  local f = onScreen()
  eq(f.seq, 1); eq(f.flags, 0)
  eq(f.payload, "ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand/Halaa | target: Clefthoof Bull (66 elite Beast, hostile, 80%) | name: Tirinox\nwhere is Halaa?")
  assert(status.shown, "indicator shown while sending")
  eq(S.tick(), 3.0, "last part held 3 s")
  f = onScreen()
  eq(f.seq, 1); eq(f.flags, 0x10); eq(f.payload, "")
  eq(#S.timers, 0)
end)

test("indicator: sent -> ack (key press) -> thinking; timeouts report in chat", function()
  tickUi(0.1)
  assert(status.shown, "waiting for companion")
  press() -- companion ack: focuses the box and moves to thinking
  assert(S.focus == input, "box focused for a paste")
  eq(S.tick(), 0.5, "focus released after 0.5 s if nothing came")
  assert(S.focus == nil, "focus released")
  tickUi(130)
  assert(S.chat[#S.chat]:find("no answer"), "reply timeout reported: " .. S.chat[#S.chat])
  tickUi(5)
  assert(not status.shown, "hidden after error")
  -- no ack at all
  slash("WOWAI", "ping")
  S.tick()
  tickUi(6)
  assert(S.chat[#S.chat]:find("not responding"), "ack timeout reported")
  tickUi(5)
  assert(not status.shown)
end)

test("early ack while the last part is still on screen sticks as thinking", function()
  slash("WOWAI", "early")
  press() -- ack during "sending"
  eq(S.tick(), 3.0) -- playback ends: must not fall back to "sent"
  eq(S.tick(), 0.5) -- focus timer from the ack
  tickUi(6)
  assert(status.shown and not S.chat[#S.chat]:find("not responding"), "still thinking, no false timeout")
  tickUi(130); tickUi(5) -- let it time out and hide
end)

test("overlay mode: second key press while thinking hides the indicator, no timeout", function()
  slash("WOWAI", "overlay")
  S.tick(); press() -- ack
  eq(S.tick(), 0.5)
  tickUi(1); assert(status.shown, "thinking")
  local n = #S.chat
  press() -- answer is in the companion's overlay
  assert(not status.shown, "indicator hidden")
  eq(S.tick(), 0.5)
  tickUi(130)
  eq(#S.chat, n, "no timeout error")
end)

test("key focuses, paste P + 2 lines sends first (PARTY) at once, key sends second, box cleared", function()
  S.group = true
  press() -- focus
  assert(S.focus == input)
  S.paste(input, "P\nfirst line\nsecond line\n")
  eq(S.sent[#S.sent][1], "first line"); eq(S.sent[#S.sent][2], "PARTY")
  eq(input:GetText(), ""); assert(S.focus == nil, "focus cleared right after the paste")
  assert(status.shown, "answering 1/2 shown")
  press()
  eq(S.sent[#S.sent][1], "second line")
  tickUi(0.1)
  assert(not status.shown, "indicator hidden when done")
  eq(S.tick(), 0.5) -- the focus timer from the first press: box stays empty and unfocused
  eq(input:GetText(), ""); assert(S.focus == nil)
  S.group = false
end)

test("paste: Q goes to local chat; junk without channel letter is dropped; timer clears a stale box", function()
  local n = #S.chat
  S.paste(input, "q\nquiet reply")
  eq(S.chat[n + 1], "|cff33ff99[AI]|r quiet reply")
  S.paste(input, "no letter here")
  eq(#S.chat, n + 1); eq(input:GetText(), "")
  press()
  input.text = "junk nobody consumed"
  eq(S.tick(), 0.5)
  eq(input:GetText(), ""); assert(S.focus == nil, "stale text and focus dropped")
end)

test("/ai key rebinds; /ии alias; default binding set on login", function()
  eq(SLASH_WOWAI2, "/ии"); eq(SLASH_WOWAIBANG2, "/ии!")
  strip.scripts.OnEvent(strip, "PLAYER_LOGIN")
  eq(S.bindings[strip][1], "SHIFT-F12"); eq(S.bindings[strip][2], "WowAIKey")
  slash("WOWAI", "key ctrl-shift-f11")
  eq(WowAIDB.key, "CTRL-SHIFT-F11"); eq(S.bindings[strip][1], "CTRL-SHIFT-F11")
  S.combat = true
  slash("WOWAI", "key SHIFT-F12")
  eq(S.bindings[strip][1], "CTRL-SHIFT-F11", "not rebound in combat")
  assert(S.chat[#S.chat]:find("after combat"))
  S.combat = false
  strip.scripts.OnEvent(strip, "PLAYER_REGEN_ENABLED")
  eq(S.bindings[strip][1], "SHIFT-F12")
end)

test("/ai! uses editbox chatType once", function()
  slash("WOWAIBANG", "pull?", editBox("PARTY"))
  eq(onScreen().flags, 3)
  eq(WowAIDB.mode, "quiet")
  S.tick()
  slash("WOWAI", "again", editBox("PARTY"))
  eq(onScreen().flags, 0)
  S.tick()
end)

test("loud mode RAID_WARNING -> 4", function()
  WowAIDB.mode = "loud"
  slash("WOWAI", "x", editBox("RAID_WARNING"))
  eq(onScreen().flags, 4)
  S.tick()
  WowAIDB.mode = "quiet"
end)

test("long question: 3 parts, seq+1 each, bit 5 on all but last, then heartbeat", function()
  local seq0 = onScreen().seq
  local ctx = C.ctx("TBC", "2.5.6", "Mage", 64, "Troll", "Nagrand", "Halaa", "Clefthoof Bull (66 elite Beast, hostile, 80%)", "Tirinox")
  slash("WOWAIBANG", string.rep("y", 600 - #ctx), editBox("YELL"))
  local f = onScreen(); eq(f.seq, (seq0 + 1) % 256); eq(f.flags, 0x22); eq(#f.payload, 255)
  eq(S.tick(), 1.0)
  f = onScreen(); eq(f.seq, (seq0 + 2) % 256); eq(f.flags, 0x22); eq(#f.payload, 255)
  eq(S.tick(), 1.0)
  f = onScreen(); eq(f.seq, (seq0 + 3) % 256); eq(f.flags, 0x02); eq(#f.payload, 90)
  eq(S.tick(), 3.0)
  f = onScreen(); eq(f.seq, (seq0 + 3) % 256); eq(f.flags, 0x10)
  eq(WowAIDB.seq, f.seq, "seq persisted")
end)

test("seq wraps 255 -> 0", function()
  -- reload with a saved seq of 255
  WowAIDB.seq = 255
  strip.scripts.OnEvent(strip, "ADDON_LOADED", "WowAI")
  slash("WOWAI", "wrap")
  eq(onScreen().seq, 0)
  S.tick()
end)

test("editbox open sets bit 3 and re-renders", function()
  S.active = {}
  strip.scripts.OnUpdate(strip, 0.15)
  local f = onScreen(); eq(f.flags, 0x18)
  S.active = nil
  strip.scripts.OnUpdate(strip, 0.15)
  eq(onScreen().flags, 0x10)
end)

test("/airesp Q prints locally", function()
  local n, m = #S.chat, #S.sent
  slash("WOWAIRESP", "Q hello there")
  eq(S.chat[n + 1], "|cff33ff99[AI]|r hello there"); eq(#S.sent, m)
end)

test("/airesp S and Y send", function()
  local m = #S.sent
  slash("WOWAIRESP", "S hi"); slash("WOWAIRESP", "y loud hi")
  eq(S.sent[m + 1][2], "SAY"); eq(S.sent[m + 2][1], "loud hi"); eq(S.sent[m + 2][2], "YELL")
end)

test("/airesp P without group falls back to local print", function()
  local n, s = #S.chat, #S.sent
  slash("WOWAIRESP", "P party text")
  eq(#S.sent, s); eq(S.chat[n + 1], "|cff33ff99[AI]|r party text")
end)

test("/airesp R without raid goes to PARTY", function()
  S.group = true
  slash("WOWAIRESP", "R raid text")
  eq(S.sent[#S.sent][1], "raid text"); eq(S.sent[#S.sent][2], "PARTY")
  S.raid = true
  slash("WOWAIRESP", "R raid text")
  eq(S.sent[#S.sent][2], "RAID")
end)

test("target info: player, skull level, neutral, dead, none", function()
  S.target = { name = "Thrall", level = 64, player = true, race = "Orc", class = "Warrior", friend = true, hp = 100, max = 100 }
  slash("WOWAI", "hi")
  assert(onScreen().payload:find("target: Thrall (64 Orc Warrior, friendly, 100%) |", 1, true), onScreen().payload)
  S.target = { name = "Gruul", level = -1, rank = "worldboss", type = "Giant", dead = true, hp = 0, max = 0 }
  slash("WOWAI", "hi")
  assert(onScreen().payload:find("target: Gruul (?? boss Giant, neutral, dead) |", 1, true), onScreen().payload)
  S.target = nil
  slash("WOWAI", "hi")
  assert(onScreen().payload:find("target: - |", 1, true), onScreen().payload)
  while #S.timers > 0 do S.tick() end
end)

print(passed .. " tests passed")
