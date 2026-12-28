//! Whether a text stops in the middle of a sentence, by the words in `unfinished.json`. The model that hears the end of a
//! sentence goes by the melody, and takes some pauses for the end. The period that Hex writes says nothing: it stood after
//! 74 of 90 Polish pieces of sentences.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Words {
    /// Hardly a sentence ends with one of these.
    ends: BTreeSet<String>,
    /// A sentence that begins with one of these has a second part, after a comma.
    begins: BTreeSet<String>,
}

static WORDS: LazyLock<BTreeMap<String, Words>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../unfinished.json")).expect("unfinished.json is part of the program")
});

pub fn is_unfinished(text: &str, language: &str) -> bool {
    let text = text.trim().to_lowercase();
    if text.ends_with("...") || text.ends_with(['…', ',', '-', '–']) {
        return true;
    }
    let Some(known) = WORDS.get(language) else { return false };
    let is_letter = |c: char| c.is_alphanumeric() || c == '\'';
    // Only the last sentence can be unfinished.
    let mut sentences = text.split_inclusive(['.', '!', '?', ';']).filter(|part| part.contains(is_letter));
    let Some(last) = sentences.next_back() else { return false };
    let mut words = last.split(|c| !is_letter(c)).filter(|word| !word.is_empty());
    let first = words.next().expect("it has a letter");
    let end = words.next_back().unwrap_or(first);
    known.ends.contains(end) || (known.begins.contains(first) && !last.contains([',', '?']))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_stops_in_the_middle_is_known() {
        for (language, text, unfinished) in [
            ("pl", "Chciałbym, żebyś najpierw.", true),
            ("pl", "Jeśli serwer nie odpowiada przez 5 sekund.", true),
            ("pl", "Jeśli serwer nie odpowiada, spróbuj jeszcze raz.", false),
            ("pl", "Możesz otworzyć...", true),
            ("pl", "Kiedy to się skończy?", false),
            ("pl", "Nie podoba mi się ten kolor.", false),
            ("pl", "Uruchom testy. A potem poprawi i", true),
            ("pl", "Nie.", false),
            ("en", "Add a button to the", true),
            ("en", "If the server does not answer.", true),
            ("en", "Run the tests.", false),
            ("en", "Run the tests again and", true),
            ("de", "Und dann mit der", false),
            ("en", "", false),
            ("en", "...", true),
        ] {
            assert_eq!(is_unfinished(text, language), unfinished, "{text}");
        }
    }
}
