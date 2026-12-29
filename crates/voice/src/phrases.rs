//! What the program says in its own words, from `phrases.json`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;
use voice_wire::{Doing, Reading};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Phrases {
    on_screen: String,
    more: String,
    check: String,
    too_long: String,
    send: String,
    not_sent: String,
    /// All that counts as an answer to "Should I send it?". Whatever else is said is a message of its own.
    yes: Vec<String>,
    no: Vec<String>,
    approval: String,
    question: String,
    doing: BTreeMap<Doing, String>,
}

static PHRASES: LazyLock<BTreeMap<String, Phrases>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../phrases.json")).expect("phrases.json is part of the program")
});

/// The phrases for `language`, or the English ones, with the language that they are in.
fn phrases(language: &str) -> (&'static str, &'static Phrases) {
    let (language, phrases) =
        PHRASES.get_key_value(language).or(PHRASES.get_key_value("en")).expect("English is there");
    (language, phrases)
}

pub fn on_screen(language: &str) -> (&'static str, String) {
    let (language, phrases) = phrases(language);
    (language, phrases.on_screen.clone())
}

/// The user's words whose beginning may be missing, and the question whether to send them.
pub fn check(language: &str, words: &str) -> (&'static str, String, String) {
    let (language, phrases) = phrases(language);
    (language, phrases.check.replace("{}", words), phrases.send.clone())
}

pub fn too_long(language: &str) -> (&'static str, String) {
    let (language, phrases) = phrases(language);
    (language, phrases.too_long.clone())
}

pub fn not_sent(language: &str) -> (&'static str, String) {
    let (language, phrases) = phrases(language);
    (language, phrases.not_sent.clone())
}

/// Whether this says yes or no to that question, in any of the languages, and nothing more.
pub fn answer(text: &str) -> Option<bool> {
    let plain = text.to_lowercase().replace('\u{2019}', "'");
    let words: Vec<&str> =
        plain.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|word| !word.is_empty()).collect();
    let said = words.join(" ");
    PHRASES.values().find_map(|phrases| {
        let is = |all: &[String]| all.contains(&said);
        if is(&phrases.no) { Some(false) } else { is(&phrases.yes).then_some(true) }
    })
}

pub fn doing(language: &str, doing: Doing) -> (&'static str, String) {
    let (language, phrases) = phrases(language);
    (language, phrases.doing.get(&doing).expect("the test checks that each is there").clone())
}

pub fn reading(language: &str, what: &Reading) -> (&'static str, String) {
    let (language, phrases) = phrases(language);
    let (mut text, cut) = match what {
        Reading::Approval { of, cut } => (phrases.approval.replace("{}", of), *cut),
        Reading::Question { text, cut } => (phrases.question.replace("{}", text), *cut),
    };
    if cut {
        text = format!("{text}. {}", phrases.more);
    }
    (language, text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_every_phrase() {
        for (language, phrases) in &*PHRASES {
            for one in Doing::ALL {
                assert!(phrases.doing.contains_key(&one), "{language}: {one:?}");
            }
            assert!(phrases.approval.contains("{}") && phrases.question.contains("{}"), "{language}");
        }
        for (said, expected) in [
            ("Yes, send it.", Some(true)),
            ("Tak, wyślij.", Some(true)),
            ("No, don\u{2019}t send it.", Some(false)),
            ("Nie, nie wysyłaj tego!", Some(false)),
            ("Yes, but only the first test.", None),
            ("Yes, delete it.", None),
            ("", None),
        ] {
            assert_eq!(answer(said), expected, "{said}");
        }
        let cut = Reading::Approval { of: "cargo publish".into(), cut: true };
        assert!(reading("en", &cut).1.ends_with("cargo publish. There is more of it on the screen."));
        assert_eq!(doing("de", Doing::Running), ("en", "I'm running a command.".into()));
    }
}
