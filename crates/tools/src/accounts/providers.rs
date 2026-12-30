//! How the providers and their ways in are called here. OpenCode has names for them that only make sense to whoever knows its
//! settings, such as "Claude Agent" or "Manually enter API Key". What isn't known here keeps its name.

use std::sync::LazyLock;

use serde::Deserialize;
use types::accounts::{Service, Way, WayKind};

use super::CLAUDE;

/// `team/config/setups/keys.json`, with which the plugin tries a key.
#[derive(Deserialize)]
struct Asks {
    service: String,
    get: String,
}

static KEYS: LazyLock<Vec<Asks>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../../team/config/setups/keys.json")).expect("a test reads it")
});

/// The page where one gets a key for a provider.
pub fn get_key(service: &str) -> Option<&'static str> {
    KEYS.iter().find(|one| one.service == service).map(|one| one.get.as_str())
}

/// What stands in the row of a provider.
pub struct Named {
    pub name: String,
    pub about: String,
}

pub fn shown(service: &Service) -> Named {
    let name = match service.id.as_str() {
        CLAUDE => "Claude".to_owned(),
        "google" => "Google Gemini".to_owned(),
        _ => service.name.clone(),
    };
    let about = if service.id == CLAUDE {
        "with your Claude subscription, through Claude Code".to_owned()
    } else {
        let ways: Vec<String> = sorted(service)
            .into_iter()
            .map(|(_, way)| named(service, way))
            .filter(|way| !way.old)
            .map(|way| small(&way.says))
            .collect();
        ways.join(", or ")
    };
    Named { name, about }
}

/// For the letters in the square: three begin with "Open", and would all have the same.
pub fn apart(name: &str) -> String {
    name.strip_prefix("Open")
        .filter(|rest| !rest.is_empty())
        .map_or_else(|| name.to_owned(), |rest| format!("Open {rest}"))
}

/// Inside of a sentence.
fn small(says: &str) -> String {
    says.strip_prefix("With ").map_or_else(|| says.to_owned(), |rest| format!("with {rest}"))
}

/// A way in, in words for a button.
pub struct Says {
    pub says: String,
    /// Another one took its place, so it isn't offered at first.
    pub old: bool,
}

pub fn named(service: &Service, way: &Way) -> Says {
    let label = way.label.trim();
    let new = label.strip_suffix("(legacy)").map(str::trim);
    let says = match (service.id.as_str(), way.kind) {
        (CLAUDE, WayKind::Elsewhere) => "With Claude Code",
        ("openai", WayKind::Browser) if new.is_none() && label.contains("ChatGPT") => "With your ChatGPT subscription",
        ("xai", WayKind::Browser) => "With your SuperGrok subscription",
        ("github-copilot", WayKind::Browser) => "With your GitHub Copilot subscription",
        ("opencode", WayKind::Browser) => "With your OpenCode account",
        ("opencode", WayKind::Key) => "With the API key of a service account",
        // The provider says already which one.
        (_, WayKind::Key) if label.to_lowercase().ends_with("api key") => "With an API key",
        _ => new.unwrap_or(label),
    };
    Says { says: says.to_owned(), old: new.is_some() }
}

/// The ways of a provider with their places: a subscription first, a key after it, and the old ones last.
pub fn sorted(service: &Service) -> Vec<(usize, &Way)> {
    let mut all: Vec<(usize, &Way)> = service.ways.iter().enumerate().collect();
    all.sort_by_key(|(_, way)| (named(service, way).old, way.kind == WayKind::Key));
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::services;

    #[test]
    fn no_name_is_one_that_only_opencode_knows() {
        for service in services() {
            let Named { name, about } = shown(&service);
            assert!(!about.is_empty(), "{name}");
            for raw in ["Agent", "Manually", "legacy", "Login"] {
                let ways: Vec<String> = service.ways.iter().map(|way| named(&service, way).says).collect();
                assert!(
                    ![&name, &about].iter().any(|one| one.contains(raw)) && !ways.join(" ").contains(raw),
                    "{name}: {about}: {ways:?}"
                );
            }
        }
    }

    #[test]
    fn a_subscription_comes_first_and_what_is_old_last() {
        let all = services();
        let openai = all.iter().find(|one| one.id == "openai").unwrap();
        let ways: Vec<(String, bool)> =
            sorted(openai).iter().map(|(_, way)| named(openai, way)).map(|way| (way.says, way.old)).collect();
        let wanted = [
            ("With your ChatGPT subscription", false),
            ("With an API key", false),
            ("Codex browser", true),
            ("Codex device code", true),
        ];
        assert_eq!(ways, wanted.map(|(says, old)| (says.to_owned(), old)));
        assert_eq!(shown(openai).about, "with your ChatGPT subscription, or with an API key");
    }

    #[test]
    fn whoever_needs_a_key_finds_the_page_for_it() {
        for service in ["anthropic", "openai", "google", "openrouter", "xai", "opencode"] {
            assert!(get_key(service).is_some_and(|page| page.starts_with("https://")), "{service}");
        }
        assert_eq!(get_key("lamps"), None);
    }
}
