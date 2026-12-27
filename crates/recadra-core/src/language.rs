//! The language of the user.
//!
//! Messages are written in English, and logs and reports keep them like that, so that others
//! can help with a problem. They are translated where they are shown. The user interface does
//! this on its own with the same list, see `ui/src/lib/text.ts`. [`said`] is for the rest:
//! what Windows shows, such as file dialogs, and the names of new things.

use std::collections::HashMap;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use ts_rs::TS;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum Language {
    #[default]
    En,
    Ru,
}

/// English messages and their translation. `{name}` stands for any text, and `{name*}` for
/// one that is in this list as well.
const MESSAGES: &str = include_str!("../../../ui/src/texts/messages.json");

static RUSSIAN: AtomicBool = AtomicBool::new(false);

/// Chooses the language of the program. Until then, it is English.
pub fn set_language(language: Language) {
    RUSSIAN.store(language == Language::Ru, Ordering::Relaxed);
}

/// A text in the language of the program.
pub fn said(english: &str) -> String {
    if RUSSIAN.load(Ordering::Relaxed) {
        TABLE.translate(english)
    } else {
        english.to_owned()
    }
}

static TABLE: LazyLock<Table> =
    LazyLock::new(|| Table::new(serde_json::from_str(MESSAGES).unwrap_or_default()));

struct Place {
    /// With braces, as in the translation.
    name: String,
    translated: bool,
}

struct Pattern {
    /// The words before, between and after the places.
    words: Vec<String>,
    places: Vec<Place>,
    translation: String,
}

struct Table {
    fixed: HashMap<String, String>,
    patterns: Vec<Pattern>,
}

impl Pattern {
    fn new(english: &str, translation: &str) -> Self {
        let (mut words, mut places) = (Vec::new(), Vec::new());
        let (mut so_far, mut rest) = (String::new(), english);
        while let Some((before, after)) = rest.split_once('{') {
            let name = after.split_once('}').filter(|(name, _)| {
                let name = name.strip_suffix('*').unwrap_or(name);
                !name.is_empty() && name.chars().all(char::is_alphanumeric)
            });
            so_far.push_str(before);
            let Some((name, after)) = name else {
                // The brace is a part of the message.
                so_far.push('{');
                rest = after;
                continue;
            };
            places.push(Place {
                name: format!("{{{}}}", name.trim_end_matches('*')),
                translated: name.ends_with('*'),
            });
            words.push(std::mem::take(&mut so_far));
            rest = after;
        }
        words.push(so_far + rest);
        Self {
            words,
            places,
            translation: translation.to_owned(),
        }
    }

    fn apply(&self, message: &str, table: &Table) -> Option<String> {
        let (first, others) = self.words.split_first()?;
        let (last, between) = others.split_last()?;
        let mut rest = message.strip_prefix(first.as_str())?;
        rest = rest.strip_suffix(last.as_str())?;
        let mut values = Vec::new();
        for words in between {
            let (value, after) = rest.split_once(words.as_str())?;
            values.push(value);
            rest = after;
        }
        values.push(rest);
        if values.iter().any(|value| value.is_empty()) {
            return None;
        }
        let mut text = self.translation.clone();
        for (place, value) in self.places.iter().zip(values) {
            let value = if place.translated {
                table.translate(value)
            } else {
                value.to_owned()
            };
            text = text.replace(&place.name, &value);
        }
        Some(text)
    }
}

impl Table {
    fn new(messages: HashMap<String, String>) -> Self {
        let (mut fixed, mut patterns) = (HashMap::new(), Vec::new());
        for (english, translation) in messages {
            let pattern = Pattern::new(&english, &translation);
            if pattern.places.is_empty() {
                fixed.insert(english, translation);
            } else {
                patterns.push(pattern);
            }
        }
        // The more words are the same, the better.
        patterns.sort_by_key(|p| usize::MAX - p.words.iter().map(String::len).sum::<usize>());
        Self { fixed, patterns }
    }

    fn find(&self, message: &str) -> Option<String> {
        let pattern = || self.patterns.iter().find_map(|p| p.apply(message, self));
        self.fixed.get(message).cloned().or_else(pattern)
    }

    /// Messages that are not in the list stay as they are, for example those of Windows.
    fn translate(&self, message: &str) -> String {
        if let Some(text) = self.find(message) {
            return text;
        }
        // Some consist of several, such as what has happened and why.
        let mut ends = message.match_indices(". ").map(|(at, _)| at + 1);
        let parts = ends.find_map(|end| {
            let (first, others) = message.split_at(end);
            Some((self.find(first)?, self.translate(others.trim_start())))
        });
        parts.map_or_else(|| message.to_owned(), |(a, b)| format!("{a} {b}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> Table {
        let list = [
            ("The disk is full.", "Диск заполнен."),
            ("The recording has ended.", "Запись остановлена."),
            ("The canvas size", "Размер холста"),
            (
                "{what*} must be between {min} and {max}.",
                "{what}: от {min} до {max}.",
            ),
            (
                "{name} was moved or deleted.",
                "Файл {name} перемещён или удалён.",
            ),
            (
                "The pattern has a \"}\" without a \"{\".",
                "Есть «}» без «{».",
            ),
            ("{address}: {problem*}", "{address}: {problem}"),
        ];
        Table::new(list.map(|(a, b)| (a.to_owned(), b.to_owned())).into())
    }

    #[test]
    fn messages_are_found_with_all_their_parts() {
        let table = table();
        for (english, russian) in [
            ("The disk is full.", "Диск заполнен."),
            (
                "a. b.mkv was moved or deleted.",
                "Файл a. b.mkv перемещён или удалён.",
            ),
            (
                "The canvas size must be between 32 and 7680.",
                "Размер холста: от 32 до 7680.",
            ),
            (
                "Sharpness must be between 0 and 1.",
                "Sharpness: от 0 до 1.",
            ),
            (
                "The pattern has a \"}\" without a \"{\".",
                "Есть «}» без «{».",
            ),
            (
                "The recording has ended. The disk is full.",
                "Запись остановлена. Диск заполнен.",
            ),
            (
                "rtmp://a/b: The disk is full.",
                "rtmp://a/b: Диск заполнен.",
            ),
        ] {
            assert_eq!(table.translate(english), russian);
        }
        for unknown in ["", "Access is denied.", "was moved or deleted.", ". . {"] {
            assert_eq!(table.translate(unknown), unknown);
        }
    }

    #[test]
    fn the_list_can_be_read() {
        let messages: HashMap<String, String> = serde_json::from_str(MESSAGES).unwrap();
        assert!(messages.len() > 300);
        assert_eq!(TABLE.translate("Track 3"), "Дорожка 3");
        // This is the only test here that depends on the language of the program.
        assert_eq!(said("Scene"), "Scene");
        set_language(Language::Ru);
        assert_eq!(said("Scene"), "Сцена");
        set_language(Language::En);
    }
}
