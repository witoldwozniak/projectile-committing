//! Whether a text surely stops in the middle of a sentence, by the words in `unfinished.json`. The model that hears the end
//! of a sentence goes by the melody, and takes some pauses for the end. The period that Hex writes says nothing: it stood
//! after 74 of 90 Polish pieces of sentences.
//!
//! In doubt a sentence is finished. Then nobody waits, and if they do go on, it is joined.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// For each language the words that hardly any sentence ends with.
static ENDS: LazyLock<BTreeMap<String, BTreeSet<String>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../unfinished.json")).expect("unfinished.json is part of the program")
});

/// What people answer in full, in small letters. They are finished whatever the melody says.
static ANSWERS: LazyLock<BTreeMap<String, BTreeSet<String>>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../finished.json")).expect("finished.json is part of the program")
});

/// How something begins that can give an agent leave. Whoever says it may add a condition: "Yes … but not on main."
static LEAVE: LazyLock<BTreeMap<String, BTreeSet<String>>> =
    LazyLock::new(|| serde_json::from_str(include_str!("../leave.json")).expect("leave.json is part of the program"));

/// Whether this can give leave for something, so that nobody may be cut off after it.
pub fn gives_leave(text: &str) -> bool {
    let plain = text.to_lowercase().replace('\u{2019}', "'");
    let first = plain.split(|c: char| !c.is_alphanumeric() && c != '\'').find(|word| !word.is_empty());
    !is_finished(text) && first.is_some_and(|first| LEAVE.values().any(|all| all.contains(first)))
}

/// Whether this is surely all that somebody wanted to say, by the list in `finished.json`. It has only what does no harm
/// when more was to come, so nothing that says yes or lets an agent begin. And it is only for whole texts. Most
/// sentences that could be finished are the beginning of a longer one: "I lifted the heavy table."
pub fn is_finished(text: &str) -> bool {
    let text = text.trim();
    if text.ends_with("...") || text.ends_with(['…', ',', '-', '–']) {
        return false;
    }
    let plain = text.to_lowercase().replace('\u{2019}', "'");
    let words = plain.split(|c: char| !c.is_alphanumeric() && c != '\'').filter(|word| !word.is_empty());
    let said = words.collect::<Vec<_>>().join(" ");
    ANSWERS.values().any(|all| all.contains(&said))
}

pub fn is_unfinished(text: &str, language: &str) -> bool {
    let text = text.trim();
    if text.ends_with("...") || text.ends_with(['…', ',', '-', '–']) {
        return true;
    }
    let Some(known) = ENDS.get(language) else { return false };
    if text.ends_with(['?', '!']) {
        return false;
    }
    let is_letter = |c: char| c.is_alphanumeric() || c == '\'';
    // Only the last sentence can be unfinished.
    let mut sentences = text.split_inclusive(['.', '!', '?', ';']).filter(|part| part.contains(is_letter));
    let Some(last) = sentences.next_back() else { return false };
    let words: Vec<&str> = last.split(|c| !is_letter(c)).filter(|word| !word.is_empty()).collect();
    // One word alone is an answer.
    let [_, .., end] = words[..] else { return false };
    // Such as "option A".
    let is_name = end.chars().all(char::is_uppercase);
    !is_name && known.contains(&end.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_stops_in_the_middle_is_known() {
        for (language, text, unfinished) in [
            ("pl", "Chciałbym, żebyś.", true),
            ("pl", "Wezmę wariant A.", false),
            ("pl", "Bo.", false),
            ("pl", "Jeśli serwer nie odpowiada, spróbuj jeszcze raz.", false),
            ("pl", "Możesz otworzyć...", true),
            ("pl", "Kiedy to się skończy?", false),
            ("pl", "Nie podoba mi się ten kolor.", false),
            ("pl", "Uruchom testy. A potem popraw i", true),
            ("pl", "Nie.", false),
            ("en", "Add a button to the", true),
            ("en", "If you have time.", false),
            ("en", "I'll take plan A.", false),
            ("en", "Run the tests.", false),
            ("en", "Run the tests again and", true),
            ("de", "Und dann mit der", false),
            ("en", "", false),
            ("en", "...", true),
        ] {
            assert_eq!(is_unfinished(text, language), unfinished, "{text}");
        }
    }

    /// None of these may wait, because the user has finished.
    const FINISHED: [(&str, &[&str]); 2] = [
        (
            "en",
            &[
                "Yes.",
                "No.",
                "Thanks.",
                "Thank you very much.",
                "Yes, please.",
                "Yes, you can.",
                "No, you can't.",
                "I think so.",
                "I think it should.",
                "I don't think so.",
                "Not yet.",
                "Not now.",
                "Once more.",
                "After lunch.",
                "Before the release.",
                "What is it for?",
                "Where is it from?",
                "Who is it?",
                "Is it done yet?",
                "Go on.",
                "Go ahead.",
                "Do it.",
                "Do that.",
                "Try again.",
                "Stop there.",
                "Leave it as it is.",
                "That's all.",
                "That's it.",
                "That's what I meant.",
                "I see.",
                "I don't know.",
                "I don't want to.",
                "I'd rather not.",
                "I'd love to.",
                "Wait a while.",
                "Tell me when.",
                "Show me how.",
                "Log in.",
                "Turn it on.",
                "Turn it off.",
                "Let it be.",
                "Never mind.",
                "All of them.",
                "None of them.",
                "Both.",
                "The first one.",
                "The one I asked for.",
                "Only this one.",
                "Run it.",
                "Run the tests again.",
                "Looks good to me.",
                "Sounds good.",
                "It depends.",
                "It is what it is.",
                "As soon as possible.",
                "If you have time.",
                "Because it is too slow.",
                "So do I.",
                "Neither do I.",
                "I will.",
                "You must.",
                "Whatever you like.",
                "Take plan A.",
                "Good night.",
                "See you tomorrow.",
            ],
        ),
        (
            "pl",
            &[
                "Tak.",
                "Nie.",
                "Dziękuję.",
                "Dziękuję bardzo.",
                "Proszę bardzo.",
                "Nie trzeba.",
                "Nie można.",
                "Być może.",
                "Tak, chcę.",
                "Nie chcę.",
                "Tak, możesz.",
                "Nie wiem.",
                "Nie wiem który.",
                "Nie wiem kiedy.",
                "Chyba tak.",
                "Raczej nie.",
                "Jeszcze nie.",
                "Jeszcze raz.",
                "Już.",
                "Już jest.",
                "Gdzie to jest?",
                "Ile ich jest?",
                "Co to było?",
                "Po co to?",
                "Kto to zrobił?",
                "Zostaw to.",
                "Zostaw tak, jak jest.",
                "Zrób to.",
                "Zrób to najpierw.",
                "Nie rób tego.",
                "Nie ruszaj tego.",
                "Spróbuj jeszcze.",
                "Zatrzymaj się.",
                "Poczekaj chwilę.",
                "Pokaż mi.",
                "Pokaż mi to.",
                "Powiedz mi jak.",
                "Cofnij to.",
                "Usuń go.",
                "Uruchom testy.",
                "Uruchom je ponownie.",
                "Wystarczy.",
                "To wszystko.",
                "To tyle.",
                "To mój.",
                "Wezmę ten.",
                "Wybieram pierwszy.",
                "Weź wariant A.",
                "Obie.",
                "Żaden.",
                "Tylko ten.",
                "Jestem za.",
                "Zgadzam się.",
                "Zgoda.",
                "Dobrze.",
                "Dobra robota.",
                "Świetnie.",
                "Nic z tego.",
                "Nieważne.",
                "Jak chcesz.",
                "Jeśli chcesz.",
                "Bo jest za wolny.",
                "Po obiedzie.",
                "Przed wydaniem.",
                "Tak będzie lepiej.",
                "Lepiej będzie.",
                "Do jutra.",
                "Dobranoc.",
            ],
        ),
    ];

    #[test]
    fn answers_are_finished_only_as_a_whole() {
        for (language, all) in &*ANSWERS {
            assert!(all.iter().all(|text| is_finished(text) && !is_unfinished(text, language)), "{language}");
        }
        for (text, finished) in [
            ("Not yet.", true),
            ("Zostaw tak, jak jest.", true),
            ("Don\u{2019}t do that!", true),
            ("Not yet, but tomorrow.", false),
            ("Not yet...", false),
            ("I think so.", false),
            ("Go ahead.", false),
            ("Tak, wyślij.", false),
            ("Podniosłem ciężki stół.", false),
            ("", false),
        ] {
            assert_eq!(is_finished(text), finished, "{text}");
        }
    }

    #[test]
    fn what_can_give_leave_is_known() {
        for text in [
            "Yes.",
            "Yes, delete it.",
            "Go ahead.",
            "Of course.",
            "Sounds good.",
            "Tak, możesz.",
            "Zrób to teraz.",
            "Jasne.",
        ] {
            assert!(gives_leave(text) && !is_finished(text), "{text}");
        }
        for text in [
            "No.",
            "Not yet.",
            "Of course not.",
            "I don't know.",
            "Nie trzeba.",
            "Chyba nie.",
            "The table is heavy.",
            "",
        ] {
            assert!(!gives_leave(text), "{text}");
        }
    }

    #[test]
    fn nobody_who_has_finished_waits() {
        for (language, all) in FINISHED {
            assert!(all.len() >= 60);
            let wait: Vec<_> = all.iter().filter(|text| is_unfinished(text, language)).collect();
            assert!(wait.is_empty(), "{language}: {wait:?}");
        }
    }
}
