-- WoW side: pixel strip, /ai, /ai!, /airesp. Protocol: PROTOCOL.md.
local addonName, ns = ...
local Codec = ns.Codec
local bor = bit.bor
local MAX_CELLS = 176 -- ceil(2 * (6 + 255) / 3) = 174 cells for the longest frame, rounded up

local seq = 0
local cur = { seq = 0, flags = Codec.HEARTBEAT, payload = "" } -- frame on screen, without the editbox bit
local editOpen = false
local gen = 0 -- bumps on every new /ai so a stale timer chain stops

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

-- Parts every 1 s, last one 3 s, then heartbeat with the same seq (PROTOCOL.md §1).
-- ponytail: a new /ai during playback abandons the old message mid-way; queue if that bites.
local function play(parts, channel)
  gen = gen + 1
  local my, i = gen, 0
  local function step()
    if my ~= gen then return end
    i = i + 1
    if i > #parts then return show(seq, Codec.HEARTBEAT, "") end
    seq = (seq + 1) % 256
    WowAIDB.seq = seq
    show(seq, i < #parts and bor(channel, Codec.CONT) or channel, parts[i])
    C_Timer.After(i < #parts and 1.0 or 3.0, step)
  end
  step()
end

local function ctxLine()
  local game = "Vanilla"
  if WOW_PROJECT_ID == WOW_PROJECT_BURNING_CRUSADE_CLASSIC then game = "TBC"
  elseif WOW_PROJECT_CAMELOT and WOW_PROJECT_ID == WOW_PROJECT_CAMELOT then game = "Forever" end
  return Codec.ctx(game, (GetBuildInfo()), (UnitClass("player")), UnitLevel("player"),
    (UnitRace("player")), GetZoneText() or "", GetSubZoneText(), UnitName("target"), (UnitName("player")))
end

local function chat(text)
  DEFAULT_CHAT_FRAME:AddMessage("|cff33ff99[AI]|r " .. text)
end

local function ask(question, loud, editBox)
  local channel = 0
  if loud then channel = Codec.channel(editBox and editBox:GetAttribute("chatType")) end
  play(Codec.split(ctxLine() .. question), channel)
end

SLASH_WOWAI1 = "/ai"
SlashCmdList.WOWAI = function(msg, editBox)
  msg = msg:match("^%s*(.-)%s*$")
  if msg == "loud" or msg == "quiet" then
    WowAIDB.mode = msg
    chat("mode: " .. msg)
  elseif msg == "" then
    chat("/ai <question>  ask (mode " .. WowAIDB.mode .. ")")
    chat("/ai! <question>  ask loud once;  /ai loud | /ai quiet  set mode")
  else
    ask(msg, WowAIDB.mode == "loud", editBox)
  end
end

SLASH_WOWAIBANG1 = "/ai!"
SlashCmdList.WOWAIBANG = function(msg, editBox)
  msg = msg:match("^%s*(.-)%s*$")
  if msg ~= "" then ask(msg, true, editBox) end
end

local RESP = { S = "SAY", Y = "YELL", P = "PARTY", R = "RAID" }

SLASH_WOWAIRESP1 = "/airesp"
SlashCmdList.WOWAIRESP = function(msg)
  local c, text = msg:match("^%s*(%a)%s+(.-)%s*$")
  if not c or text == "" then return end
  c = c:upper()
  if c == "R" and not IsInRaid() then c = "P" end
  if c == "P" and not IsInGroup() then c = "Q" end
  local chatType = RESP[c]
  if not chatType then return chat(text) end
  -- SendChatMessage moved to C_ChatInfo on newer clients; the global may be gone.
  local send = (C_ChatInfo and C_ChatInfo.SendChatMessage) or SendChatMessage
  send(text, chatType)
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
strip:RegisterEvent("UI_SCALE_CHANGED")
strip:RegisterEvent("DISPLAY_SIZE_CHANGED")
strip:SetScript("OnEvent", function(_, event, name)
  if event == "ADDON_LOADED" then
    if name ~= addonName then return end
    WowAIDB = WowAIDB or {}
    WowAIDB.mode = WowAIDB.mode or "quiet"
    -- seq survives /reload so the companion doesn't drop the next question as a repeat
    seq = WowAIDB.seq or 0
    show(seq, Codec.HEARTBEAT, "")
  end
  layout()
end)
