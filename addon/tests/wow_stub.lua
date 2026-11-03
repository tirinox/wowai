-- Minimal WoW API for running the addon under stock Lua 5.3+.
local S = { chat = {}, sent = {}, timers = {}, textures = {}, frames = {}, active = nil, raid = false, group = false,
  bindings = {}, combat = false, locale = "enUS", focus = nil }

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
  function r:CreateFontString() local t = region(); function t:SetText(x) self.text = x end; return t end
  function r:SetAlpha(a) self.alpha = a end
  -- EditBox
  r.text = ""
  function r:SetMultiLine() end
  function r:SetAutoFocus() end
  function r:SetMaxLetters() end
  function r:SetFontObject() end
  function r:EnableMouse() end
  function r:SetText(t) self.text = t; if self.scripts.OnTextChanged then self.scripts.OnTextChanged(self, false) end end
  function r:GetText() return self.text end
  function r:SetFocus() S.focus = self end
  function r:ClearFocus() if S.focus == self then S.focus = nil end end
  function r:HasFocus() return S.focus == self end
  -- Button
  function r:Click() self.scripts.OnClick(self, "LeftButton") end
  return r
end

function CreateFrame(_, name) local f = region(); S.frames[#S.frames + 1] = f; if name then _G[name] = f end; return f end
UIParent = region()
ChatFontNormal = {}
function GetLocale() return S.locale end
function strtrim(s) return (s:gsub("^%s+", ""):gsub("%s+$", "")) end
function InCombatLockdown() return S.combat end
function ClearOverrideBindings(owner) S.bindings[owner] = nil end
function SetOverrideBindingClick(owner, _, key, button) S.bindings[owner] = { key, button } end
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

-- A user paste into an EditBox: text lands, OnTextChanged fires with userInput = true.
function S.paste(box, text)
  box.text = text
  box.scripts.OnTextChanged(box, true)
end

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
