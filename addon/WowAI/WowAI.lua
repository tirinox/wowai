-- WoW side: pixel strip, /ai, /ai!, /airesp, companion input box + status indicator. Protocol: PROTOCOL.md.
local addonName, ns = ...
local Codec = ns.Codec
local bor = bit.bor
local MAX_CELLS = 176 -- ceil(2 * (6 + 255) / 3) = 174 cells for the longest frame, rounded up
local DEFAULT_KEY = "SHIFT-F12"
local ACK_TIMEOUT, REPLY_TIMEOUT = 5, 120

local seq = 0
local cur = { seq = 0, flags = Codec.HEARTBEAT, payload = "" } -- frame on screen, without the editbox bit
local editOpen = false
local gen = 0 -- bumps on every new /ai so a stale timer chain stops

local L = GetLocale() == "ruRU" and {
  sending = "отправляю вопрос…", sent = "жду компаньона…", thinking = "думает…",
  answering = "отвечает %d/%d", noack = "компаньон не отвечает (запущен? отправка включена?)",
  noreply = "ответ так и не пришёл", mode = "режим: ", key = "клавиша: ",
  help1 = "/ai <вопрос>  спросить (режим %s, клавиша %s)",
  help2 = "/ai! <вопрос>  разово громко;  /ai loud | /ai quiet  режим;  /ai key <КЛАВИША>",
} or {
  sending = "sending…", sent = "waiting for companion…", thinking = "thinking…",
  answering = "answering %d/%d", noack = "companion not responding (running? sending enabled?)",
  noreply = "no answer arrived", mode = "mode: ", key = "key: ",
  help1 = "/ai <question>  ask (mode %s, key %s)",
  help2 = "/ai! <question>  ask loud once;  /ai loud | /ai quiet  set mode;  /ai key <KEY>",
}

local strip = CreateFrame("Frame", nil, UIParent)
strip:SetFrameStrata("TOOLTIP")
strip:SetFrameLevel(10000)
strip:SetPoint("TOPLEFT", UIParent, "TOPLEFT", 0, 0)

local cells = {}
for i = 1, MAX_CELLS do
  cells[i] = strip:CreateTexture(nil, "OVERLAY")
end

-- PixelUtil.SetSize snaps a size given in UI units, it does not take pixels, so 4 px is computed
-- directly: one physical pixel = 768/physH UI units at effective scale 1.
local function layout()
  local _, physH = GetPhysicalScreenSize()
  local u = 4 * (768 / physH) / strip:GetEffectiveScale()
  strip:SetSize(u * MAX_CELLS, u)
  for i = 1, MAX_CELLS do
    cells[i]:SetSize(u, u)
    cells[i]:SetPoint("TOPLEFT", strip, "TOPLEFT", (i - 1) * u, 0)
  end
end

local function render()
  local flags = editOpen and bor(cur.flags, Codec.EDITBOX) or cur.flags
  local colors = Codec.cells(Codec.frame(cur.seq, flags, cur.payload))
  for i = 1, MAX_CELLS do
    local c = colors[i]
    if c then
      cells[i]:SetColorTexture(c[1] / 255, c[2] / 255, c[3] / 255, 1)
      cells[i]:Show()
    else
      cells[i]:Hide()
    end
  end
end

local function show(s, flags, payload)
  cur.seq, cur.flags, cur.payload = s, flags, payload
  render()
end

local function chat(text)
  DEFAULT_CHAT_FRAME:AddMessage("|cff33ff99[AI]|r " .. text)
end

-- Status indicator: one line under the top edge. state: nil | sending | sent | thinking | answering | error
local ind = CreateFrame("Frame", "WowAIStatus", UIParent)
ind:SetFrameStrata("HIGH")
ind:SetSize(400, 20)
ind:SetPoint("TOP", UIParent, "TOP", 0, -60)
ind:Hide()
local indText = ind:CreateFontString(nil, "OVERLAY", "GameFontNormal")
indText:SetPoint("CENTER")
local SPIN = { "◐", "◓", "◑", "◒" }
local state, stateAt, stateText, stateTimeout = nil, 0, "", nil

local function setState(s, text, timeout)
  state, stateAt, stateText, stateTimeout = s, 0, text or "", timeout
  if s then ind:Show() else ind:Hide() end
end
ns.setState = setState

local function fail(text)
  chat(text)
  setState("error", text, 4)
end

ind:SetScript("OnUpdate", function(_, dt)
  stateAt = stateAt + dt
  if stateTimeout and stateAt > stateTimeout then
    if state == "sent" then return fail(L.noack) end
    if state == "thinking" then return fail(L.noreply) end
    return setState(nil)
  end
  local spin = (state == "sent" or state == "thinking") and (SPIN[math.floor(stateAt * 4) % 4 + 1] .. " ") or ""
  local secs = state == "thinking" and string.format(" %ds", math.floor(stateAt)) or ""
  indText:SetText("|cff33ff99WowAI|r " .. spin .. stateText .. secs)
end)

-- Parts every 1 s, last one 3 s, then heartbeat with the same seq (PROTOCOL.md §1).
-- ponytail: a new /ai during playback abandons the old message mid-way; queue if that bites.
local function play(parts, channel)
  gen = gen + 1
  local my, i = gen, 0
  setState("sending", L.sending)
  local function step()
    if my ~= gen then return end
    i = i + 1
    if i > #parts then
      -- The companion usually acks while the last part is still on screen; don't undo that.
      if state == "sending" then setState("sent", L.sent, ACK_TIMEOUT) end
      return show(seq, Codec.HEARTBEAT, "")
    end
    seq = (seq + 1) % 256
    WowAIDB.seq = seq
    show(seq, i < #parts and bor(channel, Codec.CONT) or channel, parts[i])
    C_Timer.After(i < #parts and 1.0 or 3.0, step)
  end
  step()
end

-- "Clefthoof Bull (66 elite Beast, hostile, 80%)", "Thrall (64 Orc Warrior, friendly)"; nil without a target.
local RANK = { elite = "elite", rare = "rare", rareelite = "rare elite", worldboss = "boss" }
local function targetInfo()
  local name = UnitName("target")
  if not name then return nil end
  local lvl = UnitLevel("target")
  local d = { lvl and lvl > 0 and tostring(lvl) or "??" }
  d[#d + 1] = RANK[UnitClassification("target") or ""]
  if UnitIsPlayer("target") then
    d[#d + 1] = (UnitRace("target"))
    d[#d + 1] = (UnitClass("target"))
  else
    d[#d + 1] = UnitCreatureType("target")
  end
  local what = table.concat(d, " ")
  local mood = UnitIsEnemy("player", "target") and "hostile" or UnitIsFriend("player", "target") and "friendly" or "neutral"
  local hp, max = UnitHealth("target"), UnitHealthMax("target")
  local state = UnitIsDead("target") and "dead" or (max and max > 0) and math.floor(hp * 100 / max + 0.5) .. "%" or nil
  return string.format("%s (%s, %s%s)", name, what, mood, state and ", " .. state or "")
end

local function ctxLine()
  local game = "Vanilla"
  if WOW_PROJECT_ID == WOW_PROJECT_BURNING_CRUSADE_CLASSIC then game = "TBC"
  elseif WOW_PROJECT_CAMELOT and WOW_PROJECT_ID == WOW_PROJECT_CAMELOT then game = "Forever" end
  return Codec.ctx(game, (GetBuildInfo()), (UnitClass("player")), UnitLevel("player"),
    (UnitRace("player")), GetZoneText() or "", GetSubZoneText(), targetInfo(), (UnitName("player")))
end

local function ask(question, loud, editBox)
  local channel = 0
  if loud then channel = Codec.channel(editBox and editBox:GetAttribute("chatType")) end
  DEFAULT_CHAT_FRAME:AddMessage("|cff33ff99[AI]|r |cffaaaaaa> " .. question .. "|r") -- keep the question in the chat log
  play(Codec.split(ctxLine() .. question), channel)
end

-- Reply delivery: channel letter Q/S/Y/P/R + text. RAID without a raid → PARTY, PARTY without a group → local print.
local RESP = { S = "SAY", Y = "YELL", P = "PARTY", R = "RAID" }
local function say(c, text)
  if c == "R" and not IsInRaid() then c = "P" end
  if c == "P" and not IsInGroup() then c = "Q" end
  local chatType = RESP[c]
  if not chatType then return chat(text) end
  -- SendChatMessage moved to C_ChatInfo on newer clients; the global may be gone.
  local send = (C_ChatInfo and C_ChatInfo.SendChatMessage) or SendChatMessage
  send(text, chatType)
end

-- Companion → addon (PROTOCOL.md §2): a hidden multi-line EditBox the companion pastes the whole
-- reply into, driven by one key binding. Pressing the key: with queued lines → send the next one
-- (SAY/YELL need a hardware event per message); otherwise → ack + focus the box for the paste.
-- The paste itself is consumed in OnTextChanged (bindings are dead while an EditBox has focus, so
-- the key could never "consume" afterwards); focus is dropped 0.5 s after the key no matter what.
-- Measured on 2.5.6: a 1×1 box parked off-screen takes focus but silently drops the paste; an
-- on-screen box of real size with alpha 0 works. Mouse off so it never steals a click.
local input = CreateFrame("EditBox", "WowAIInput", UIParent)
input:SetMultiLine(true)
input:SetAutoFocus(false)
input:SetMaxLetters(8000)
input:SetFontObject(ChatFontNormal)
input:SetSize(300, 60)
input:SetPoint("TOP", UIParent, "TOP", 0, -100)
input:SetAlpha(0)
input:EnableMouse(false)
input:SetScript("OnEscapePressed", function(self) self:SetText(""); self:ClearFocus() end)

local queue = {} -- { letter, text }, one hardware event each
local total = 0

local function sendNext()
  local item = table.remove(queue, 1)
  say(item[1], item[2])
  if #queue > 0 then
    setState("answering", string.format(L.answering, total - #queue, total))
  else
    setState(nil)
  end
end

-- The paste arrives as one user edit: "<C>\n<line>\n<line>...". First line goes out inside this
-- hardware event, the rest wait for key presses.
input:SetScript("OnTextChanged", function(self, userInput)
  local text = self:GetText()
  if not userInput or strtrim(text) == "" then return end
  self:SetText("")
  self:ClearFocus()
  local c, body = text:match("^%s*(%a)%s*\n(.*)$")
  if not c then return end
  for line in body:gmatch("[^\r\n]+") do
    if strtrim(line) ~= "" then queue[#queue + 1] = { c:upper(), strtrim(line) } end
  end
  total = #queue
  if total > 0 then sendNext() end
end)

local function onKey()
  if #queue > 0 then return sendNext() end
  -- Ack / focus request from the companion (may come while the last part is still on screen).
  -- While thinking it means the answer is ready: chat mode pastes next, overlay mode stops here.
  if state == "thinking" then setState(nil)
  elseif state == "sending" or state == "sent" then setState("thinking", L.thinking, REPLY_TIMEOUT) end
  input:SetFocus()
  C_Timer.After(0.5, function() input:SetText(""); input:ClearFocus() end)
end

local keyButton = CreateFrame("Button", "WowAIKey", UIParent)
keyButton:SetScript("OnClick", onKey)

local function bindKey()
  if InCombatLockdown() then return false end
  ClearOverrideBindings(strip)
  SetOverrideBindingClick(strip, true, WowAIDB.key, "WowAIKey")
  return true
end

SLASH_WOWAI1 = "/ai"
SLASH_WOWAI2 = "/ии"
SlashCmdList.WOWAI = function(msg, editBox)
  msg = msg:match("^%s*(.-)%s*$")
  local key = msg:match("^key%s+(%S+)$")
  if msg == "loud" or msg == "quiet" then
    WowAIDB.mode = msg
    chat(L.mode .. msg)
  elseif key then
    WowAIDB.key = key:upper()
    chat(L.key .. WowAIDB.key .. (bindKey() and "" or " (after combat)"))
  elseif msg == "" then
    chat(string.format(L.help1, WowAIDB.mode, WowAIDB.key))
    chat(L.help2)
  else
    ask(msg, WowAIDB.mode == "loud", editBox)
  end
end

SLASH_WOWAIBANG1 = "/ai!"
SLASH_WOWAIBANG2 = "/ии!"
SlashCmdList.WOWAIBANG = function(msg, editBox)
  msg = msg:match("^%s*(.-)%s*$")
  if msg ~= "" then ask(msg, true, editBox) end
end

-- Manual / fallback path: one line per command, 245 bytes of text.
SLASH_WOWAIRESP1 = "/airesp"
SlashCmdList.WOWAIRESP = function(msg)
  local c, text = msg:match("^%s*(%a)%s+(.-)%s*$")
  if c and text ~= "" then say(c:upper(), text) end
end

-- Editbox open -> flag bit 3. Polled at 10 Hz: OnEditFocus hooks miss the extra chat frames' boxes.
local getActive = ChatEdit_GetActiveWindow or (ChatFrameUtil and ChatFrameUtil.GetActiveWindow)
local elapsed = 0
strip:SetScript("OnUpdate", function(_, dt)
  elapsed = elapsed + dt
  if elapsed < 0.1 then return end
  elapsed = 0
  local open = getActive ~= nil and getActive() ~= nil
  if open ~= editOpen then
    editOpen = open
    render()
  end
end)

strip:RegisterEvent("ADDON_LOADED")
strip:RegisterEvent("PLAYER_LOGIN")
strip:RegisterEvent("PLAYER_REGEN_ENABLED")
strip:RegisterEvent("UI_SCALE_CHANGED")
strip:RegisterEvent("DISPLAY_SIZE_CHANGED")
strip:SetScript("OnEvent", function(_, event, name)
  if event == "ADDON_LOADED" then
    if name ~= addonName then return end
    WowAIDB = WowAIDB or {}
    WowAIDB.mode = WowAIDB.mode or "quiet"
    WowAIDB.key = WowAIDB.key or DEFAULT_KEY
    -- seq survives /reload so the companion doesn't drop the next question as a repeat
    seq = WowAIDB.seq or 0
    show(seq, Codec.HEARTBEAT, "")
  elseif event == "PLAYER_LOGIN" or event == "PLAYER_REGEN_ENABLED" then
    bindKey()
  end
  layout()
end)
