//! Pixel frame codec per PROTOCOL.md §1. Byte layout:
//! `"WA" seq flags len payload[len] crc8(seq,flags,len,payload)`.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAGIC: [u8; 2] = *b"WA";
const FLAG_EDITBOX: u8 = 1 << 3;
const FLAG_HEARTBEAT: u8 = 1 << 4;
const FLAG_MORE: u8 = 1 << 5;
const FLAG_RESERVED: u8 = 0b1100_0000;
const MAX_PARTS: usize = 4;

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

/// Reads the strip from a tightly packed RGB8 image (top-left = strip origin).
/// Tries cell size 4 then 8 (PROTOCOL §1.4); the first size that yields a valid frame wins.
pub fn read_strip(rgb: &[u8], width: usize, height: usize) -> Option<Frame> {
    [4usize, 8].into_iter().find_map(|cell| {
        let y = cell / 2;
        if y >= height || rgb.len() < width * height * 3 {
            return None;
        }
        let cell_bytes = |i: usize| -> Option<[u8; 3]> {
            let x = cell / 2 + i * cell;
            if x >= width {
                return None;
            }
            let p = (y * width + x) * 3;
            Some([rgb[p], rgb[p + 1], rgb[p + 2]])
        };
        let mut bytes: Vec<u8> = Vec::with_capacity(264);
        for i in 0..2 {
            bytes.extend(cell_bytes(i)?);
        }
        if bytes[..2] != MAGIC {
            return None;
        }
        let total = 6 + bytes[4] as usize;
        for i in 2..total.div_ceil(3) {
            bytes.extend(cell_bytes(i)?);
        }
        decode(&bytes).ok()
    })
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

    /// Paints a frame as a strip `cell` px per cell, `rows` px tall, `extra` junk px to the right.
    fn paint(frame: &Frame, cell: usize, rows: usize, extra: usize) -> (Vec<u8>, usize) {
        let mut bytes = encode(frame);
        while !bytes.len().is_multiple_of(3) {
            bytes.push(0);
        }
        let w = bytes.len() / 3 * cell + extra;
        let mut img = vec![0x11u8; w * rows * 3];
        for y in 0..rows {
            for (i, c) in bytes.chunks(3).enumerate() {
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
    fn strip_both_cell_sizes() {
        let fr = f(200, 1, "ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand/Halaa | target: -\nгде фармить?");
        for cell in [4, 8] {
            let (img, w) = paint(&fr, cell, cell, 13);
            assert_eq!(read_strip(&img, w, cell), Some(fr.clone()), "cell {cell}");
        }
        let hb = f(9, FLAG_HEARTBEAT, "");
        let (img, w) = paint(&hb, 8, 8, 0);
        assert_eq!(read_strip(&img, w, 8), Some(hb));
        // No strip, too narrow, too short.
        assert_eq!(read_strip(&vec![0x57; 300 * 8 * 3], 300, 8), None);
        let (img, w) = paint(&fr, 4, 4, 0);
        let crop: Vec<u8> = img.chunks(w * 3).flat_map(|r| r[..(w - 4) * 3].to_vec()).collect();
        assert_eq!(read_strip(&crop, w - 4, 4), None);
        assert_eq!(read_strip(&[], 0, 0), None);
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
