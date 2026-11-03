//! Turning an LLM answer into chat-sized lines and the paste payload (PROTOCOL §2).

use crate::protocol::Channel;

/// SendChatMessage takes at most 255 bytes.
pub const CHAT_MAX_BYTES: usize = 255;

/// One chat message per non-empty line; long lines wrapped on words to `max_chars` chars
/// and `CHAT_MAX_BYTES` bytes (never cutting a char); at most `max_messages` pieces.
pub fn split_reply(answer: &str, max_messages: usize, max_chars: usize) -> Vec<String> {
    let max_chars = max_chars.max(1);
    let fits = |s: &str| s.chars().count() <= max_chars && s.len() <= CHAT_MAX_BYTES;
    let mut out = Vec::new();
    for line in answer.lines() {
        let mut cur = String::new();
        for word in clean(line).split_whitespace() {
            let cand = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
            if fits(&cand) {
                cur = cand;
                continue;
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            // The word alone may still not fit: hard-split it by chars.
            for ch in word.chars() {
                cur.push(ch);
                if !fits(&cur) {
                    cur.pop();
                    out.push(std::mem::take(&mut cur));
                    cur.push(ch);
                }
            }
        }
        if !cur.is_empty() {
            out.push(cur);
        }
        if out.len() >= max_messages {
            break;
        }
    }
    out.truncate(max_messages);
    out
}

/// Strips markdown the model sneaks in anyway: leading bullets/headers/quotes, bold, backticks.
fn clean(line: &str) -> String {
    let l = line.trim().trim_start_matches(['*', '•', '#', '>', '`']).trim_start();
    let l = l.strip_prefix("- ").unwrap_or(l);
    l.replace("**", "").replace('`', "").trim().to_string()
}

/// What gets pasted into the addon's input box: channel letter, then one line per message.
pub fn reply_payload(channel: Channel, lines: &[String]) -> String {
    let mut out = format!("{}\n", channel.letter());
    for l in lines {
        out.push_str(&l.replace(['\r', '\n'], " "));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_lines_and_strips_markdown() {
        let a = "\n- **Огненные** элементали в Shadowmoon\n\n* `Hand of Gul'dan`\n# Третья\n";
        assert_eq!(split_reply(a, 5, 120), ["Огненные элементали в Shadowmoon", "Hand of Gul'dan", "Третья"]);
        assert_eq!(split_reply(a, 2, 120).len(), 2);
        assert!(split_reply("  \n\n", 3, 120).is_empty());
    }

    #[test]
    fn wraps_on_words_and_bytes() {
        let parts = split_reply("one two three four five", 10, 9);
        assert_eq!(parts, ["one two", "three", "four five"]);
        // A single word longer than the limit is hard-split.
        assert_eq!(split_reply("abcdefghij", 10, 4), ["abcd", "efgh", "ij"]);
        // 200 Cyrillic chars = 400 bytes > 255: the byte cap wins over max_chars and no char is cut.
        let long = "я".repeat(200);
        let parts = split_reply(&long, 10, 250);
        assert_eq!(parts.len(), 2);
        assert!(parts.iter().all(|p| p.len() <= CHAT_MAX_BYTES));
        assert_eq!(parts.concat(), long);
    }

    #[test]
    fn payload() {
        assert_eq!(reply_payload(Channel::Party, &["a\nb".into(), "c".into()]), "P\na b\nc\n");
        assert_eq!(reply_payload(Channel::Quiet, &[]), "Q\n");
    }
}
