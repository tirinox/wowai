-- Pure frame codec, see PROTOCOL.md §1. No WoW API calls here except the `bit` library.
local _, ns = ...
local band, bxor, lshift, rshift = bit.band, bit.bxor, bit.lshift, bit.rshift

local C = {
  CONT = 0x20, HEARTBEAT = 0x10, EDITBOX = 0x08,
  CHANNELS = { SAY = 1, YELL = 2, PARTY = 3, RAID = 4, RAID_WARNING = 4 },
}
ns.Codec = C

-- CRC-8/ATM: poly 0x07, init 0, no reflection, no xorout.
function C.crc8(bytes)
  local crc = 0
  for i = 1, #bytes do
    crc = bxor(crc, bytes[i])
    for _ = 1, 8 do
      if band(crc, 0x80) ~= 0 then
        crc = band(bxor(lshift(crc, 1), 0x07), 0xFF)
      else
        crc = band(lshift(crc, 1), 0xFF)
      end
    end
  end
  return crc
end

-- magic, seq, flags, len, payload, crc8 over [seq .. payload]
function C.frame(seq, flags, payload)
  local b = { 0x57, 0x41, seq, flags, #payload }
  for i = 1, #payload do b[#b + 1] = payload:byte(i) end
  local body = {}
  for i = 3, #b do body[#body + 1] = b[i] end
  b[#b + 1] = C.crc8(body)
  return b
end

-- ponytail: splits on raw bytes and drops everything past 4*255; a UTF-8 char can straddle
-- parts (fine, the companion joins before decoding) but one cut at the 1020-byte cap is lost.
function C.split(msg)
  local parts, max = {}, math.min(#msg, 4 * 255)
  for i = 1, max, 255 do parts[#parts + 1] = msg:sub(i, math.min(i + 254, max)) end
  if #parts == 0 then parts[1] = "" end
  return parts
end

-- One cell = three nibbles (one per channel, value n*17), so a colour error of ±8 per channel
-- (macOS colour management) still decodes. Two cells carry three bytes.
C.NIBBLE_STEP = 17
function C.cells(bytes)
  local n = {}
  for i = 1, #bytes do
    n[#n + 1] = rshift(bytes[i], 4)
    n[#n + 1] = band(bytes[i], 15)
  end
  local cells = {}
  for i = 1, #n, 3 do
    cells[#cells + 1] = { n[i] * 17, (n[i + 1] or 0) * 17, (n[i + 2] or 0) * 17 }
  end
  return cells
end

function C.channel(chatType)
  return C.CHANNELS[chatType] or 1
end

function C.ctx(game, ver, class, level, race, zone, subzone, target, name)
  local where = (subzone and subzone ~= "") and (zone .. "/" .. subzone) or zone
  if not target or target == "" then target = "-" end
  return string.format("ctx: %s %s | %s %s %s | %s | target: %s | name: %s\n",
    game, ver, class, tostring(level), race, where, target, name or "-")
end

return C
