//! Pixel frame codec per PROTOCOL.md §1. Byte layout:
//! `"WA" seq flags len payload[len] crc8(seq,flags,len,payload)`.
//! On screen every byte is two nibbles and every cell carries three nibbles (one per channel,
//! value `n * 17`), so colour-managed capture (macOS P3 → sRGB round trip) can be off by ±8
//! and still decode.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAGIC: [u8; 2] = *b"WA";
const FLAG_EDITBOX: u8 = 1 << 3;
const FLAG_HEARTBEAT: u8 = 1 << 4;
const FLAG_MORE: u8 = 1 << 5;
const FLAG_RESERVED: u8 = 0b1100_0000;
const MAX_PARTS: usize = 4;
/// Nibble step on screen: channel value = nibble * 17, decoded with ±8 tolerance.
pub const NIBBLE_STEP: u8 = 17;
/// Longest frame is 6 + 255 bytes = 522 nibbles = 174 cells; the addon allocates 176.
pub const MAX_CELLS: usize = 176;
/// The strip may sit below the top edge (macOS puts UIParent under the notch); the decoder
/// scans this many physical rows down for it.
pub const SCAN_ROWS: usize = 160;

/// CRC-8/ATM: poly 0x07, init 0, no reflection, no xorout.
pub fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0u8;
    for &b in data {
        crc ^= b;
        for _ in 0..8 {
            crc = if crc & 0x80 != 0 { (crc << 1) ^ 0x07 } else { crc << 1 };
        }
    }
    crc
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Channel {
    Quiet,
    Say,
    Yell,
    Party,
    Raid,
}

impl Channel {
    pub fn letter(self) -> char {
        match self {
            Channel::Quiet => 'Q',
            Channel::Say => 'S',
            Channel::Yell => 'Y',
            Channel::Party => 'P',
            Channel::Raid => 'R',
        }
    }

    pub fn from_code(code: u8) -> Option<Channel> {
        Some(match code {
            0 => Channel::Quiet,
            1 => Channel::Say,
            2 => Channel::Yell,
            3 => Channel::Party,
            4 => Channel::Raid,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub seq: u8,
    pub flags: u8,
    pub payload: Vec<u8>,
}

impl Frame {
    /// Unknown codes 5..7 fall back to Quiet: never post somewhere the player didn't pick.
    pub fn channel(&self) -> Channel {
        Channel::from_code(self.flags & 0b111).unwrap_or(Channel::Quiet)
    }
    pub fn editbox_open(&self) -> bool {
        self.flags & FLAG_EDITBOX != 0
    }
    pub fn heartbeat(&self) -> bool {
        self.flags & FLAG_HEARTBEAT != 0
    }
    pub fn more(&self) -> bool {
        self.flags & FLAG_MORE != 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    Truncated,
    BadMagic,
    /// Reserved bits 6-7 set. Also what a wrong cell-size guess looks like (flags read as 'W').
    BadFlags,
    BadCrc { expected: u8, got: u8 },
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for DecodeError {}

/// Panics if payload > 255 bytes: callers split first (that's the addon's job, this is for tests/simulator).
pub fn encode(frame: &Frame) -> Vec<u8> {
    let len = u8::try_from(frame.payload.len()).expect("payload > 255 bytes");
    let mut out = MAGIC.to_vec();
    out.extend([frame.seq, frame.flags, len]);
    out.extend(&frame.payload);
    out.push(crc8(&out[2..]));
    out
}

/// Trailing bytes after the crc (cell padding) are ignored.
pub fn decode(bytes: &[u8]) -> Result<Frame, DecodeError> {
    if bytes.len() < 6 {
        return Err(DecodeError::Truncated);
    }
    if bytes[..2] != MAGIC {
        return Err(DecodeError::BadMagic);
    }
    let len = bytes[4] as usize;
    if bytes.len() < 6 + len {
        return Err(DecodeError::Truncated);
    }
    let (expected, got) = (crc8(&bytes[2..5 + len]), bytes[5 + len]);
    if expected != got {
        return Err(DecodeError::BadCrc { expected, got });
    }
    if bytes[3] & FLAG_RESERVED != 0 {
        return Err(DecodeError::BadFlags);
    }
    Ok(Frame { seq: bytes[2], flags: bytes[3], payload: bytes[5..5 + len].to_vec() })
}

/// Frame bytes → cell colours, as the addon paints them: two nibbles per byte, three per cell,
/// last cell padded with zeros.
pub fn cells(bytes: &[u8]) -> Vec<[u8; 3]> {
    let nibbles: Vec<u8> = bytes.iter().flat_map(|b| [b >> 4, b & 15]).collect();
    nibbles
        .chunks(3)
        .map(|c| [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)].map(|n| n * NIBBLE_STEP))
        .collect()
}

fn nibble(v: u8) -> u8 {
    ((v as u16 + NIBBLE_STEP as u16 / 2) / NIBBLE_STEP as u16).min(15) as u8
}

/// Reads the strip from a tightly packed RGB8 image whose left edge is the strip's left edge.
/// Tries cell size 4 then 8 (PROTOCOL §1.4) and every vertical offset up to `SCAN_ROWS`;
/// returns `(cell, top_row, frame)` for the first valid frame.
pub fn find_strip(rgb: &[u8], width: usize, height: usize) -> Option<(usize, usize, Frame)> {
    if rgb.len() < width * height * 3 {
        return None;
    }
    for cell in [4usize, 8] {
        for top in 0..height.min(SCAN_ROWS).saturating_sub(cell - 1) {
            let y = top + cell / 2;
            let cell_nibbles = |i: usize| -> Option<[u8; 3]> {
                let x = cell / 2 + i * cell;
                if x >= width {
                    return None;
                }
                let p = (y * width + x) * 3;
                Some([nibble(rgb[p]), nibble(rgb[p + 1]), nibble(rgb[p + 2])])
            };
            // Magic "WA" = nibbles 5 7 4 1: cell 0 and the first nibble of cell 1.
            let Some(c0) = cell_nibbles(0) else { break };
            if c0 != [5, 7, 4] {
                continue;
            }
            let Some(c1) = cell_nibbles(1) else { break };
            if c1[0] != 1 {
                continue;
            }
            let mut nib: Vec<u8> = Vec::with_capacity(MAX_CELLS * 3);
            nib.extend(c0);
            nib.extend(c1);
            let read_to = |nib: &mut Vec<u8>, n_cells: usize| -> Option<()> {
                for i in nib.len() / 3..n_cells {
                    nib.extend(cell_nibbles(i)?);
                }
                Some(())
            };
            // len is byte 4 = nibbles 8,9 → need cells 2 and 3.
            if read_to(&mut nib, 4).is_none() {
                break;
            }
            let len = (nib[8] << 4 | nib[9]) as usize;
            let total_cells = (2 * (6 + len)).div_ceil(3);
            if read_to(&mut nib, total_cells).is_none() {
                break;
            }
            let bytes: Vec<u8> = nib.chunks(2).map(|p| p[0] << 4 | *p.get(1).unwrap_or(&0)).collect();
            if let Ok(frame) = decode(&bytes) {
                return Some((cell, top, frame));
            }
        }
    }
    None
}

/// `find_strip` without the geometry.
pub fn read_strip(rgb: &[u8], width: usize, height: usize) -> Option<Frame> {
    find_strip(rgb, width, height).map(|(_, _, f)| f)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ctx {
    pub game: String,
    pub version: String,
    pub class: String,
    pub level: u32,
    pub race: String,
    pub zone: String,
    pub subzone: Option<String>,
    pub target: Option<String>,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub channel: Channel,
    pub ctx: Option<Ctx>,
    pub text: String,
}

/// Parses `ctx: <game> <ver> | <Class> <level> <Race> | <Zone>/<SubZone> | target: <name> | name: <player>`.
/// Tolerant: whatever is missing comes back empty/0/None.
pub fn parse_ctx(line: &str) -> Ctx {
    let line = line.trim().strip_prefix("ctx:").unwrap_or(line).trim();
    let mut parts = line.splitn(5, '|').map(str::trim);
    let (game, version) = split_first_word(parts.next().unwrap_or(""));

    // Class and race can be multi-word ("Ночной эльф"); the level is the first numeric token.
    let who: Vec<&str> = parts.next().unwrap_or("").split_whitespace().collect();
    let lvl_at = who.iter().position(|w| w.parse::<u32>().is_ok());
    let (class, level, race) = match lvl_at {
        Some(i) => (who[..i].join(" "), who[i].parse().unwrap_or(0), who[i + 1..].join(" ")),
        None => (who.join(" "), 0, String::new()),
    };

    let place = parts.next().unwrap_or("");
    let (zone, subzone) = match place.split_once('/') {
        Some((z, s)) => (z.trim().to_string(), s.trim().to_string()),
        None => (place.to_string(), String::new()),
    };
    let subzone = (!subzone.is_empty() && subzone != zone).then_some(subzone);

    let target = parts.next().unwrap_or("");
    let target = target.strip_prefix("target:").unwrap_or(target).trim();
    let target = (!target.is_empty() && target != "-").then(|| target.to_string());

    let name = parts.next().unwrap_or("");
    let name = name.strip_prefix("name:").unwrap_or(name).trim();
    let name = (!name.is_empty() && name != "-").then(|| name.to_string());

    Ctx { game, version, class, level, race, zone, subzone, target, name }
}

fn split_first_word(s: &str) -> (String, String) {
    match s.split_once(char::is_whitespace) {
        Some((a, b)) => (a.to_string(), b.trim().to_string()),
        None => (s.to_string(), String::new()),
    }
}

fn parse_message(channel: Channel, payload: &[u8]) -> Message {
    let s = String::from_utf8_lossy(payload);
    match s.strip_prefix("ctx:") {
        Some(_) => {
            let (first, rest) = s.split_once('\n').unwrap_or((&s, ""));
            Message { channel, ctx: Some(parse_ctx(first)), text: rest.trim().to_string() }
        }
        None => Message { channel, ctx: None, text: s.trim().to_string() },
    }
}

/// Glues multi-part messages. Feed every decoded frame (at 10 Hz the same frame repeats; that's fine).
#[derive(Debug, Default)]
pub struct Assembler {
    last_seq: Option<u8>,
    pending: Vec<u8>,
    parts: usize,
}

impl Assembler {
    pub fn new() -> Self {
        Self::default()
    }

    // ponytail: the first content frame seen after startup is processed even if it's a stale
    // question still on screen; add a "prime on first frame" flag if that bites.
    pub fn feed(&mut self, frame: &Frame) -> Option<Message> {
        if frame.heartbeat() || self.last_seq == Some(frame.seq) {
            return None;
        }
        let consecutive = self.last_seq.map(|s| s.wrapping_add(1)) == Some(frame.seq);
        self.last_seq = Some(frame.seq);
        if !consecutive || self.parts >= MAX_PARTS {
            // A gap means we missed a part: drop the broken message, start over from this frame.
            self.pending.clear();
            self.parts = 0;
        }
        self.pending.extend(&frame.payload);
        self.parts += 1;
        if frame.more() {
            return None;
        }
        let msg = parse_message(frame.channel(), &self.pending);
        self.pending.clear();
        self.parts = 0;
        Some(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(seq: u8, flags: u8, p: &str) -> Frame {
        Frame { seq, flags, payload: p.as_bytes().to_vec() }
    }

    /// Paints a frame as a strip `cell` px per cell starting `top` rows down in an image
    /// `rows` px tall, `extra` junk px to the right.
    fn paint(frame: &Frame, cell: usize, top: usize, rows: usize, extra: usize) -> (Vec<u8>, usize) {
        let cells = cells(&encode(frame));
        let w = cells.len() * cell + extra;
        let mut img = vec![0x11u8; w * rows * 3];
        for y in top..(top + cell).min(rows) {
            for (i, c) in cells.iter().enumerate() {
                for x in i * cell..(i + 1) * cell {
                    img[(y * w + x) * 3..][..3].copy_from_slice(c);
                }
            }
        }
        (img, w)
    }

    #[test]
    fn crc_vector() {
        assert_eq!(crc8(b"123456789"), 0xF4);
    }

    #[test]
    fn roundtrip_and_errors() {
        let fr = f(7, 3 | FLAG_EDITBOX, "привет");
        let mut b = encode(&fr);
        assert_eq!(b.len(), 6 + "привет".len());
        assert_eq!(decode(&b).unwrap(), fr);
        b.extend([0, 0]); // cell padding is fine
        assert_eq!(decode(&b).unwrap(), fr);
        assert_eq!(fr.channel(), Channel::Party);
        assert!(fr.editbox_open() && !fr.heartbeat() && !fr.more());

        assert_eq!(decode(&b[..8]), Err(DecodeError::Truncated));
        assert_eq!(decode(b"WA"), Err(DecodeError::Truncated));
        let mut bad = b.clone();
        bad[0] = b'X';
        assert_eq!(decode(&bad), Err(DecodeError::BadMagic));
        let mut bad = b.clone();
        bad[6] ^= 1;
        assert!(matches!(decode(&bad), Err(DecodeError::BadCrc { .. })));
        assert_eq!(decode(&encode(&f(1, 0x40, ""))), Err(DecodeError::BadFlags));
    }

    #[test]
    fn cells_are_nibbles() {
        // "WA" seq=1 flags=0x10 len=0 crc=0x3c → 5 7 4 1 0 1 1 0 0 0 3 c
        let c = cells(&encode(&f(1, FLAG_HEARTBEAT, "")));
        assert_eq!(c, vec![[85, 119, 68], [17, 0, 17], [17, 0, 0], [0, 51, 204]]);
        assert_eq!(cells(&[0xff]), vec![[255, 255, 0]]);
        assert_eq!(nibble(0), 0);
        assert_eq!(nibble(8), 0);
        assert_eq!(nibble(9), 1);
        assert_eq!(nibble(255), 15);
        assert_eq!(nibble(247), 15);
    }

    #[test]
    fn strip_both_cell_sizes_and_offsets() {
        let fr = f(200, 1, "ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand/Halaa | target: -\nгде фармить?");
        for cell in [4, 8] {
            for top in [0, 1, 64, SCAN_ROWS - cell] {
                let (img, w) = paint(&fr, cell, top, SCAN_ROWS, 13);
                let (c, t, f) = find_strip(&img, w, SCAN_ROWS).expect("found");
                // The first centre row inside the strip wins, so `t` is within half a cell of `top`.
                assert!(c == cell && f == fr && t <= top && top < t + cell, "cell {cell} top {top}: got {c} {t}");
            }
        }
        let hb = f(9, FLAG_HEARTBEAT, "");
        let (img, w) = paint(&hb, 8, 0, 8, 0);
        assert_eq!(read_strip(&img, w, 8), Some(hb));
        // Below the scan range, no strip, too narrow, too short.
        let (img, w) = paint(&fr, 4, SCAN_ROWS, SCAN_ROWS + 4, 0);
        assert_eq!(read_strip(&img, w, SCAN_ROWS + 4), None);
        assert_eq!(read_strip(&vec![85; 300 * 8 * 3], 300, 8), None);
        let (img, w) = paint(&fr, 4, 0, 4, 0);
        let crop: Vec<u8> = img.chunks(w * 3).flat_map(|r| r[..(w - 4) * 3].to_vec()).collect();
        assert_eq!(read_strip(&crop, w - 4, 4), None);
        assert_eq!(read_strip(&[], 0, 0), None);
    }

    #[test]
    fn strip_survives_colour_noise() {
        // Every channel off by up to ±8 (what a P3→sRGB round trip leaves) still decodes.
        let fr = f(3, 2 | FLAG_MORE, &"x".repeat(255));
        let (mut img, w) = paint(&fr, 4, 2, 8, 0);
        for (i, v) in img.iter_mut().enumerate() {
            let d = (i % 17) as i16 - 8;
            *v = (*v as i16 + d).clamp(0, 255) as u8;
        }
        assert_eq!(read_strip(&img, w, 8), Some(fr));
    }

    #[test]
    fn assembler() {
        let mut a = Assembler::new();
        assert_eq!(a.feed(&f(254, 1 | FLAG_MORE, "ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand | target: -\nhel")), None);
        assert_eq!(a.feed(&f(254, 1 | FLAG_MORE, "dup")), None); // repeat ignored
        assert_eq!(a.feed(&f(255, 1 | FLAG_MORE, "lo ")), None);
        let m = a.feed(&f(0, 1, "world")).unwrap(); // seq wraps
        assert_eq!(m.text, "hello world");
        assert_eq!(m.channel, Channel::Say);
        assert_eq!(m.ctx.unwrap().zone, "Nagrand");
        assert_eq!(a.feed(&f(0, FLAG_HEARTBEAT, "")), None);
        assert_eq!(a.feed(&f(0, 0, "world")), None); // same seq again

        // Gap: part 2 missed, so the orphan first part is dropped.
        assert_eq!(a.feed(&f(1, FLAG_MORE, "lost ")), None);
        let m = a.feed(&f(3, 0, "fresh")).unwrap();
        assert_eq!((m.text.as_str(), m.ctx, m.channel), ("fresh", None, Channel::Quiet));
    }

    #[test]
    fn ctx_parsing() {
        let c = parse_ctx("ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand/Halaa | target: Clefthoof Bull | name: Tirinox");
        assert_eq!(
            c,
            Ctx {
                game: "TBC".into(),
                version: "2.5.6".into(),
                class: "Mage".into(),
                level: 64,
                race: "Troll".into(),
                zone: "Nagrand".into(),
                subzone: Some("Halaa".into()),
                target: Some("Clefthoof Bull".into()),
                name: Some("Tirinox".into()),
            }
        );
        let c = parse_ctx("ctx: Forever 1.60.1 | Охотник 12 Ночной эльф | Тельдрассил/Тельдрассил | target: -");
        assert_eq!((c.class.as_str(), c.level, c.race.as_str()), ("Охотник", 12, "Ночной эльф"));
        assert_eq!((c.subzone, c.target, c.name), (None, None, None));
        let c = parse_ctx("ctx: garbage");
        assert_eq!((c.game.as_str(), c.level, c.zone.as_str()), ("garbage", 0, ""));
    }
}
