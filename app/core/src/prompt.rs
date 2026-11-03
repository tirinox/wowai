//! System prompt = game + role + tone + limits (+ player line). See the "Промпт" tab in design/mockup.html.

use crate::protocol::Ctx;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Lang {
    #[default]
    Ru,
    En,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptParts {
    pub role: String,
    pub tone: String,
    pub max_messages: usize,
    pub max_chars: usize,
    pub lang: Lang,
}

pub fn default_parts(lang: Lang) -> PromptParts {
    let (role, tone) = match lang {
        Lang::Ru => (
            "Ты помощник игрока World of Warcraft. Отвечаешь на вопросы о квестах, фарме, профессиях, тактиках боссов, классах и предметах. Если не уверен, так и скажи.",
            "Дружелюбный, по делу, без воды. Допустим лёгкий юмор в духе Азерота.",
        ),
        Lang::En => (
            "You are a World of Warcraft player's assistant. You answer questions about quests, farming, professions, boss tactics, classes and items. If you are not sure, say so.",
            "Friendly, to the point, no fluff. Light Azeroth-style humour is fine.",
        ),
    };
    PromptParts { role: role.into(), tone: tone.into(), max_messages: 2, max_chars: 120, lang }
}

/// Human name for the addon's `<game>` token.
pub fn game_name(game: &str) -> &'static str {
    match game {
        "TBC" => "World of Warcraft: The Burning Crusade Anniversary",
        "Forever" => "World of Warcraft Forever",
        "Vanilla" => "World of Warcraft Classic Era",
        _ => "World of Warcraft Classic",
    }
}

/// The read-only "Игра" line; also shown in the GUI.
pub fn game_line(lang: Lang, ctx: Option<&Ctx>) -> String {
    let (label, client) = match lang {
        Lang::Ru => ("Игра", "клиент"),
        Lang::En => ("Game", "client"),
    };
    match ctx {
        Some(c) if !c.version.is_empty() => format!("{label}: {}, {client} {}.", game_name(&c.game), c.version),
        Some(c) => format!("{label}: {}.", game_name(&c.game)),
        None => format!("{label}: World of Warcraft Classic."),
    }
}

/// The read-only "Ограничения" line, generated from delivery settings.
pub fn limits_line(parts: &PromptParts) -> String {
    let (n, m) = (parts.max_messages, parts.max_chars);
    match parts.lang {
        Lang::Ru => format!("Отвечай не больше чем {n} сообщениями по {m} символов, каждое с новой строки, без markdown."),
        Lang::En => format!("Reply in at most {n} messages of at most {m} characters each, each on its own line, no markdown."),
    }
}

pub fn system_prompt(parts: &PromptParts, ctx: Option<&Ctx>) -> String {
    let mut lines = vec![game_line(parts.lang, ctx)];
    lines.extend([parts.role.trim(), parts.tone.trim()].into_iter().filter(|s| !s.is_empty()).map(String::from));
    lines.push(limits_line(parts));
    if let Some(c) = ctx {
        let place = match &c.subzone {
            Some(s) => format!("{}/{s}", c.zone),
            None => c.zone.clone(),
        };
        let target = c.target.as_deref().unwrap_or("-");
        lines.push(match parts.lang {
            Lang::Ru => format!("Игрок сейчас: {} {} {}, {place}, цель: {target}", c.class, c.level, c.race),
            Lang::En => format!("Player now: {} {} {}, {place}, target: {target}", c.class, c.level, c.race),
        });
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::parse_ctx;

    #[test]
    fn assembles_in_order() {
        let ctx = parse_ctx("ctx: TBC 2.5.6 | Mage 64 Troll | Nagrand/Halaa | target: Clefthoof Bull");
        let p = system_prompt(&default_parts(Lang::Ru), Some(&ctx));
        let lines: Vec<&str> = p.lines().collect();
        assert_eq!(lines[0], "Игра: World of Warcraft: The Burning Crusade Anniversary, клиент 2.5.6.");
        assert!(lines[1].starts_with("Ты помощник"));
        assert!(lines[2].starts_with("Дружелюбный"));
        assert_eq!(lines[3], "Отвечай не больше чем 2 сообщениями по 120 символов, каждое с новой строки, без markdown.");
        assert_eq!(lines[4], "Игрок сейчас: Mage 64 Troll, Nagrand/Halaa, цель: Clefthoof Bull");

        let mut en = default_parts(Lang::En);
        en.tone.clear();
        let p = system_prompt(&en, None);
        assert_eq!(p.lines().count(), 3);
        assert!(p.starts_with("Game: World of Warcraft Classic."));
        let v = parse_ctx("ctx: Forever 1.60.1 | Rogue 10 Human | Elwynn Forest | target: -");
        let p = system_prompt(&en, Some(&v));
        assert!(p.starts_with("Game: World of Warcraft Forever, client 1.60.1."));
        assert!(p.ends_with("Player now: Rogue 10 Human, Elwynn Forest, target: -"));
    }
}
