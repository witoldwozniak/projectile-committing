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

/// After words that weren't sent, because their beginning may be missing.
pub fn check(language: &str) -> (&'static str, String) {
    let (language, phrases) = phrases(language);
    (language, phrases.check.clone())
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
        let cut = Reading::Approval { of: "cargo publish".into(), cut: true };
        assert!(reading("en", &cut).1.ends_with("cargo publish. There is more of it on the screen."));
        assert_eq!(doing("de", Doing::Running), ("en", "I'm running a command.".into()));
    }
}
