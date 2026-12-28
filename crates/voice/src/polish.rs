//! What Polish voices need: numbers as words, and English words written the way a Pole says them, because these voices
//! read "pull request" by Polish rules. Which words is in `polish.json`.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Words {
    /// What Polish adds to a foreign word, such as "commita" and "commitów".
    endings: Vec<String>,
    respelled: BTreeMap<String, String>,
    units: BTreeMap<String, String>,
}

static WORDS: LazyLock<Words> =
    LazyLock::new(|| serde_json::from_str(include_str!("../polish.json")).expect("polish.json is part of the program"));

pub fn prepare(text: &str, respell: bool) -> String {
    let text = if respell { self::respell(text) } else { text.to_owned() };
    say_numbers(&text)
}

/// Replaces the words in the list, with or without an ending.
fn respell(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let new_word = !out.ends_with(char::is_alphanumeric);
        if new_word && let Some((said, length)) = known(rest) {
            out.push_str(&said);
            rest = &rest[length..];
            continue;
        }
        let first = rest.chars().next().expect("it isn't empty");
        out.push(first);
        rest = &rest[first.len_utf8()..];
    }
    out
}

/// The longest word of the list that this begins with: how it is said, and its length here.
fn known(text: &str) -> Option<(String, usize)> {
    let mut found: Option<(String, usize)> = None;
    for (word, said) in &WORDS.respelled {
        // Names of letters only as they are written, because "ci" and "id" are also something else.
        let letters = word.chars().all(char::is_uppercase);
        let Some(begin) = text.get(..word.len()) else { continue };
        let same = if letters { begin == word } else { begin.eq_ignore_ascii_case(word) };
        if !same || found.as_ref().is_some_and(|(_, length)| *length >= word.len()) {
            continue;
        }
        let rest = &text[word.len()..];
        let end = rest.find(|c: char| !c.is_alphabetic() && c != '\'' && c != '’').unwrap_or(rest.len());
        let ending = rest[..end].trim_start_matches(['\'', '’']);
        if ending.is_empty() {
            found = Some((said.clone(), word.len()));
        } else if WORDS.endings.iter().any(|known| known == ending) {
            found = Some((format!("{said}{ending}"), word.len() + end));
        }
    }
    found.or_else(|| without_silent_letter(text))
}

/// "merga" for "merge", "cachu" for "cache".
fn without_silent_letter(text: &str) -> Option<(String, usize)> {
    let end = text.find(|c: char| !c.is_alphabetic()).unwrap_or(text.len());
    let word = text[..end].to_lowercase();
    WORDS.respelled.iter().find_map(|(known, said)| {
        let ending = word.strip_prefix(known.strip_suffix('e')?)?;
        WORDS.endings.iter().any(|one| one == ending).then(|| (format!("{said}{ending}"), end))
    })
}

fn say_numbers(text: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for word in text.split(' ') {
        let begin = word.len() - word.trim_start_matches(['(', '"', '„', '-']).len();
        let end = word.trim_end_matches(['.', ',', ':', ';', '!', '?', ')', '"', '”']).len().max(begin);
        let (before, middle, after) = (&word[..begin], &word[begin..end], &word[end..]);
        let follows_number = out.last().is_some_and(|last| last.ends_with('\u{1}'));
        let said = if follows_number && let Some(unit) = WORDS.units.get(middle) {
            unit.clone()
        } else if let Some(said) = number(middle) {
            // Marked, so that a unit after it is known as one.
            if after.is_empty() { format!("{said}\u{1}") } else { said }
        } else {
            middle.to_owned()
        };
        out.push(format!("{before}{said}{after}"));
    }
    out.join(" ").replace('\u{1}', "")
}

/// `12`, `3,5`, `10:30`, `1.2.3` and `95%`. Anything else stays as it is.
fn number(text: &str) -> Option<String> {
    let digits = text.find(|c: char| !c.is_ascii_digit() && !matches!(c, ',' | '.' | ':')).unwrap_or(text.len());
    let (number, unit) = text.split_at(digits);
    if !number.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let unit = match unit {
        "" => String::new(),
        unit => format!(" {}", WORDS.units.get(unit)?),
    };
    let parts: Vec<&str> = number.split([',', '.', ':']).collect();
    let said = match parts[..] {
        [whole] => digits_or_words(whole)?,
        [hour, minutes] if number.contains(':') => {
            let hour: usize = hour.parse().ok().filter(|hour| *hour < 24)?;
            let minutes: u64 = minutes.parse().ok().filter(|minutes| *minutes < 60)?;
            let minutes = if minutes == 0 { String::new() } else { format!(" {}", cardinal(minutes)) };
            format!("{}{minutes}", HOURS[hour])
        }
        [whole, part] => format!("{} przecinek {}", digits_or_words(whole)?, digits_or_words(part)?),
        _ if number.contains([':', ',']) => return None,
        // A version.
        _ => parts.iter().map(|part| digits_or_words(part)).collect::<Option<Vec<_>>>()?.join(" kropka "),
    };
    Some(said + &unit)
}

fn digits_or_words(digits: &str) -> Option<String> {
    let zeros = digits.len() - digits.trim_start_matches('0').len();
    if digits.is_empty() || digits.len() > 12 {
        return None;
    }
    if zeros > 0 && digits.len() > 1 {
        return Some(digits.bytes().map(|digit| cardinal(u64::from(digit - b'0'))).collect::<Vec<_>>().join(" "));
    }
    Some(cardinal(digits.parse().ok()?))
}

const SMALL: [&str; 20] = [
    "zero",
    "jeden",
    "dwa",
    "trzy",
    "cztery",
    "pięć",
    "sześć",
    "siedem",
    "osiem",
    "dziewięć",
    "dziesięć",
    "jedenaście",
    "dwanaście",
    "trzynaście",
    "czternaście",
    "piętnaście",
    "szesnaście",
    "siedemnaście",
    "osiemnaście",
    "dziewiętnaście",
];
const TENS: [&str; 10] = [
    "",
    "",
    "dwadzieścia",
    "trzydzieści",
    "czterdzieści",
    "pięćdziesiąt",
    "sześćdziesiąt",
    "siedemdziesiąt",
    "osiemdziesiąt",
    "dziewięćdziesiąt",
];
const HUNDREDS: [&str; 10] =
    ["", "sto", "dwieście", "trzysta", "czterysta", "pięćset", "sześćset", "siedemset", "osiemset", "dziewięćset"];
const HOURS: [&str; 24] = [
    "zero",
    "pierwsza",
    "druga",
    "trzecia",
    "czwarta",
    "piąta",
    "szósta",
    "siódma",
    "ósma",
    "dziewiąta",
    "dziesiąta",
    "jedenasta",
    "dwunasta",
    "trzynasta",
    "czternasta",
    "piętnasta",
    "szesnasta",
    "siedemnasta",
    "osiemnasta",
    "dziewiętnasta",
    "dwudziesta",
    "dwudziesta pierwsza",
    "dwudziesta druga",
    "dwudziesta trzecia",
];

fn cardinal(number: u64) -> String {
    if number == 0 {
        return SMALL[0].into();
    }
    let mut words: Vec<String> = Vec::new();
    let scales = [
        (1_000_000_000, ["miliard", "miliardy", "miliardów"]),
        (1_000_000, ["milion", "miliony", "milionów"]),
        (1000, ["tysiąc", "tysiące", "tysięcy"]),
        (1, ["", "", ""]),
    ];
    let mut rest = number;
    for (size, names) in scales {
        let count = rest / size;
        rest %= size;
        if count == 0 {
            continue;
        }
        if size == 1 || count > 1 {
            words.extend(below_thousand(count as usize));
        }
        let name = match (count, count % 10, count % 100) {
            (1, ..) => names[0],
            (_, 2..=4, tens) if !(12..=14).contains(&tens) => names[1],
            _ => names[2],
        };
        words.push(name.into());
    }
    words.retain(|word| !word.is_empty());
    words.join(" ")
}

fn below_thousand(number: usize) -> Vec<String> {
    assert!(number < 1000, "bigger ones are split before");
    let mut words = vec![HUNDREDS[number / 100]];
    match number % 100 {
        0 => {}
        small @ 1..20 => words.push(SMALL[small]),
        more => {
            words.push(TENS[more / 10]);
            if more % 10 > 0 {
                words.push(SMALL[more % 10]);
            }
        }
    }
    words.into_iter().map(str::to_owned).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_words() {
        for (written, said) in [
            ("Trwało to 12 minut.", "Trwało to dwanaście minut."),
            (
                "Zostało 95% i 3,5 s, razem 1022 MB.",
                "Zostało dziewięćdziesiąt pięć procent i trzy przecinek pięć sekund, razem tysiąc dwadzieścia dwa megabajtów.",
            ),
            ("O 10:30 albo 8:00.", "O dziesiąta trzydzieści albo ósma."),
            ("Wersja 1.2.13, limit 2000000.", "Wersja jeden kropka dwa kropka trzynaście, limit dwa miliony."),
            ("Plik x86 i 3d zostają.", "Plik x86 i 3d zostają."),
            ("Kod 007.", "Kod zero zero siedem."),
        ] {
            assert_eq!(prepare(written, false), said);
        }
        assert_eq!(cardinal(25_112), "dwadzieścia pięć tysięcy sto dwanaście");
        assert_eq!(cardinal(1_000), "tysiąc");
    }

    #[test]
    fn english_words_keep_their_polish_endings() {
        for (written, said) in [
            ("Otworzyłem pull requesta.", "Otworzyłem pul rikłesta."),
            ("Dwa commity na branchu.", "Dwa komity na branczu."),
            ("Po merge'u sprawdzę cache.", "Po merdżu sprawdzę kesz."),
            ("Przed merdżem, po releasie i release'ów", "Przed merdżem, po rilisie i rilisów"),
            ("Test w CI, a nie ci ludzie.", "Test w si-aj, a nie ci ludzie."),
            ("Budget i debugger zostają.", "Budget i debugger zostają."),
        ] {
            assert_eq!(respell(written), said);
        }
    }

    #[test]
    fn nothing_breaks_on_any_letters() {
        for text in ["", " ", "ąę", "żółć pull", "„pull request”", "12ą", "1.", "1,,2", ":", "9999999999999999999999"]
        {
            prepare(text, true);
        }
    }
}
