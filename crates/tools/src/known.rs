//! The tools that the app knows, and how far agents may go with each until the user says otherwise. The list is
//! `team/config/setups/known.json`, which the plugin for OpenCode reads too: it is what holds agents to it.

use std::sync::LazyLock;

use serde::Deserialize;
use types::{Reach, Setup};

#[derive(Clone, Debug, Deserialize)]
pub struct Known {
    pub name: String,
    pub about: String,
    pub start: Reach,
    /// What it changes is the whole computer.
    #[serde(default)]
    pub wide: bool,
    /// The oldest version that has what the app needs of it.
    pub oldest: Option<String>,
    /// What the user runs to sign in.
    pub sign_in: Option<String>,
    pub token: Option<Token>,
    looks: Vec<Look>,
    /// What is asked for however far agents may go, in words.
    pub always_says: Option<String>,
}

/// Where a tool has a token instead of the user's sign-in.
#[derive(Clone, Debug, Deserialize)]
pub struct Token {
    /// What helps when it is refused.
    pub renew: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
enum Look {
    Words(String),
    Within { words: String },
}

static KNOWN: LazyLock<Vec<Known>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../team/config/setups/known.json")).expect("a test reads it")
});

pub fn all() -> &'static [Known] {
    &KNOWN
}

pub fn of(name: &str) -> Option<&'static Known> {
    all().iter().find(|known| known.name == name)
}

/// How far agents may go with `name` when the setup doesn't say.
pub fn start(name: &str) -> Reach {
    of(name).map_or(Reach::AlwaysAsk, |known| known.start)
}

/// What holds agents when nobody set `name`: the plugin doesn't limit a tool that isn't known.
pub fn limit(name: &str) -> Reach {
    of(name).map_or(Reach::Freely, |known| known.start)
}

/// How far agents may go with `name` in a setup.
pub fn reach(setup: &Setup, name: &str) -> Reach {
    setup.tools.get(name).copied().unwrap_or_else(|| start(name))
}

/// The names of the known tools, and behind them those that the user added.
pub fn names(setup: &Setup) -> Vec<String> {
    let known = all().iter().map(|known| known.name.clone());
    known.chain(setup.tools.keys().filter(|name| of(name).is_none()).cloned()).collect()
}

impl Known {
    /// The commands that only look, for people.
    pub fn looks(&self) -> String {
        let words = self.looks.iter().map(|look| match look {
            Look::Words(words) | Look::Within { words } => words.as_str(),
        });
        words.filter(|words| !words.starts_with('-') || self.name == "just").collect::<Vec<_>>().join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changes_the_whole_computer_and_what_is_unknown_starts_with_always_ask() {
        assert!(all().iter().filter(|known| known.wide).all(|known| known.start == Reach::AlwaysAsk));
        assert_eq!(all().iter().filter(|known| known.wide).count(), 2);
        assert_eq!((start("lamp"), start("gh"), start("cf")), (Reach::AlwaysAsk, Reach::Freely, Reach::LookOnly));
        assert!(all().iter().all(|known| !known.looks().is_empty()));
    }
}
