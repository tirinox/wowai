-- Minimal WoW API for running the addon under stock Lua 5.3+.
local S = { chat = {}, sent = {}, timers = {}, textures = {}, frames = {}, active = nil, raid = false, group = false }

bit = {
  band = function(a, b) return a & b end,
  bor = function(a, ...) for _, b in ipairs({ ... }) do a = a | b end return a end,
  bxor = function(a, b) return a ~ b end,
  lshift = function(a, n) return a << n end,
  rshift = function(a, n) return a >> n end,
}

local function region()
  local r = { shown = true, scripts = {}, events = {} }
  function r:SetFrameStrata(s) self.strata = s end
  function r:SetFrameLevel(l) self.level = l end
  function r:SetPoint(...) self.point = { ... } end
  function r:SetSize(w, h) self.w, self.h = w, h end
  function r:Show() self.shown = true end
  function r:Hide() self.shown = false end
  function r:GetEffectiveScale() return 0.75 end
  function r:SetScript(name, fn) self.scripts[name] = fn end
  function r:RegisterEvent(e) self.events[e] = true end
  function r:SetColorTexture(cr, cg, cb, a) self.color = { cr, cg, cb, a } end
  function r:CreateTexture() local t = region(); S.textures[#S.textures + 1] = t; return t end
  return r
end

function CreateFrame() local f = region(); S.frames[#S.frames + 1] = f; return f end
UIParent = region()
function GetPhysicalScreenSize() return 2560, 1440 end
SlashCmdList = {}
DEFAULT_CHAT_FRAME = { AddMessage = function(_, text) S.chat[#S.chat + 1] = text end }
function SendChatMessage(text, chatType) S.sent[#S.sent + 1] = { text, chatType } end
C_Timer = { After = function(sec, fn) S.timers[#S.timers + 1] = { sec, fn } end }
function ChatEdit_GetActiveWindow() return S.active end
function IsInRaid() return S.raid end
function IsInGroup() return S.group end
WOW_PROJECT_BURNING_CRUSADE_CLASSIC = 5
WOW_PROJECT_ID = 5
function GetBuildInfo() return "2.5.6", "70577", "Oct 1 2026", 20506 end
function UnitClass() return "Mage", "MAGE", 8 end
function UnitLevel() return 64 end
function UnitRace() return "Troll", "Troll", 8 end
function GetZoneText() return "Nagrand" end
function GetSubZoneText() return "Halaa" end
function UnitName(unit) if unit == "player" then return "Tirinox" end return S.target end

-- Run the oldest pending timer; returns its delay.
function S.tick()
  local t = table.remove(S.timers, 1)
  t[2]()
  return t[1]
end

-- Bytes currently painted on the strip: nibbles (channel/17) paired back into bytes; a lone
-- padding nibble at the end is dropped.
function S.screen()
  local n, b = {}, {}
  for _, t in ipairs(S.textures) do
    if t.shown and t.color then
      for i = 1, 3 do n[#n + 1] = math.floor(t.color[i] * 255 / 17 + 0.5) end
    end
  end
  for i = 1, #n - 1, 2 do b[#b + 1] = n[i] * 16 + n[i + 1] end
  return b
end

return S
