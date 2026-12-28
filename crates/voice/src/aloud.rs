//! How a sentence is read aloud: signs become words, from `symbols.json`. The rule is that nothing is left out in silence.
//! What has no sure meaning is named for what it is, such as "slash", because the user would act on what they heard.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Signs {
    words: BTreeMap<String, String>,
    minus: String,
    dash: String,
    times: String,
    /// Between the two ends of a range, such as "2020 – 2024".
    to: String,
    /// Between numbers that are no time, such as "16:9".
    colon: String,
    exclamation: String,
    /// What is counted. In front of it, "10 000" is surely one number.
    units: Vec<String>,
    /// Where numbers are written with spaces, as in Polish, any word is counted except for these.
    #[serde(default)]
    not_counted: Option<Vec<String>>,
    about: String,
    not: String,
    dollar: String,
    number: String,
    emoji: String,
    link: String,
    done: String,
    open: String,
}

static SIGNS: LazyLock<BTreeMap<String, Signs>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../symbols.json")).expect("symbols.json is part of the program")
});

pub fn say(text: &str, language: &str) -> String {
    let signs = SIGNS.get(language).or(SIGNS.get("en")).expect("English is there");
    let text = match text.strip_prefix("[x] ").or(text.strip_prefix("[X] ")) {
        Some(rest) => format!("{} {rest}", signs.done),
        None => text.strip_prefix("[ ] ").map_or(text.to_owned(), |rest| format!("{} {rest}", signs.open)),
    };
    let text = whole_numbers(&text, signs);
    let words: Vec<&str> = text.split_whitespace().collect();
    // A sign on its own can stand between two numbers.
    let said = words.iter().enumerate().map(|(at, word)| {
        let (before, after) = (at.checked_sub(1).map_or("", |at| words[at]), words.get(at + 1).copied().unwrap_or(""));
        let between = is_number(before) && is_number(after);
        match *word {
            "*" if is_product(before, after) => signs.times.clone(),
            "–" if between && rises(before, after) => signs.to.clone(),
            "-" | "–" if between => signs.minus.clone(),
            word => in_words(word, signs),
        }
    });
    said.collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_number(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
}

/// Whether a star between these two multiplies: one is a number, and the other one too, or a single letter, or in
/// brackets.
fn is_product(before: &str, after: &str) -> bool {
    let letter = |word: &str| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        word.chars().count() == 1 && word.chars().all(char::is_alphabetic)
    };
    let (first, second) = (is_number(before), is_number(after));
    (first || second)
        && (first || letter(before) || before.ends_with(')'))
        && (second || letter(after) || after.starts_with('('))
}

/// Whether the second number isn't smaller, as in a range.
fn rises(before: &str, after: &str) -> bool {
    let number = |word: &str| word.split(|c: char| !c.is_ascii_digit()).next().unwrap_or_default().parse::<u64>();
    matches!((number(before), number(after)), (Ok(before), Ok(after)) if before <= after)
}

/// The spaces that keep the parts of a number together, and never two numbers.
pub const JOINS: [char; 3] = ['\u{a0}', '\u{202f}', '\u{2009}'];

/// "10000 zł" for "10 000 zł". Between "200 404" there can be two numbers, so it is one only if it ends in three zeros,
/// if something is counted, or if the space doesn't allow a new line.
fn whole_numbers(text: &str, signs: &Signs) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let new = !out.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '.' | ',' | ':' | '/' | '-' | '_'));
        if new && let Some((number, left)) = whole_number(rest, signs) {
            out.push_str(&number);
            rest = left;
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn whole_number<'a>(text: &'a str, signs: &Signs) -> Option<(String, &'a str)> {
    let digits = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
    let first = digits(text);
    if !(1..=3).contains(&first) || text.starts_with('0') {
        return None;
    }
    let (mut number, mut rest) = (text[..first].to_owned(), &text[first..]);
    let mut joined = true;
    while let Some(space) = rest.chars().next().filter(|c| *c == ' ' || JOINS.contains(c)) {
        let more = &rest[space.len_utf8()..];
        if digits(more) != 3 || more[3..].starts_with(char::is_alphabetic) {
            break;
        }
        joined &= space != ' ';
        number.push_str(&more[..3]);
        rest = &more[3..];
    }
    if number.len() == first {
        return None;
    }
    let next = rest.split_whitespace().next().unwrap_or_default().trim_end_matches(['.', ',', ';', ':', '!', '?', ')']);
    let word = next.chars().next().is_some_and(char::is_alphabetic);
    let counted = signs.units.iter().any(|unit| unit == next)
        || signs.not_counted.as_ref().is_some_and(|others| word && !others.contains(&next.to_lowercase()));
    (joined || number.ends_with("000") || counted).then_some((number, rest))
}

/// Whether this is a time, such as `9:05` or `10:30:00`, and not the shape of a screen or a result.
fn is_time(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_ascii_digit());
    let below = |part: &str, most: u32| part.parse::<u32>().is_ok_and(|number| number < most);
    word.split(['-', '–']).all(|time| {
        let mut parts = time.split(':');
        parts.next().is_some_and(|hour| hour.len() <= 2 && below(hour, 24))
            && parts.all(|part| part.len() == 2 && below(part, 60))
    })
}

fn in_words(word: &str, signs: &Signs) -> String {
    if let Some(at) = word.find("https://").or(word.find("http://")) {
        let (before, address) = word.split_at(at);
        let end = address.trim_end_matches(['.', ',', ')', ';', ':', '!', '?', '>', '"', '\'']).len();
        let (address, after) = address.split_at(end);
        // The whole address stands on the screen, and this says that it was one.
        let host = address.split("//").nth(1).unwrap_or_default().split(['/', '?', '#']).next().unwrap_or_default();
        return format!("{}{} {}{after}", in_words(before, signs), signs.link, host.trim_start_matches("www."));
    }
    let word = file_name(word);
    let mut out = String::new();
    let mut rest = &*word;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        let (before, next) = (word[..word.len() - rest.len()].chars().next_back(), after.chars().next());
        let digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let letter = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let begins = before.is_none_or(|before| !before.is_alphanumeric());
        let (said, length): (&str, usize) = if let Some((sign, said)) = two_or_one(rest, signs) {
            match sign {
                "*" if is_product(operand_before(&word[..word.len() - rest.len()]), operand_after(after)) => {
                    (&signs.times, 1)
                }
                "~" if begins && digit(next) => (&signs.about, 1),
                "#" if begins && digit(next) => (&signs.number, 1),
                // `used_up` is read as two words, and one at an end is part of the name.
                "_" if letter(before) && letter(next) => (" ", 1),
                "_" => (said, rest.len() - rest.trim_start_matches('_').len()),
                sign => (said, sign.len()),
            }
        } else if c == '!' && after.starts_with("important") {
            // CSS, where it means the opposite of "not important".
            (&signs.exclamation, 1)
        } else if c == ':' && digit(before) && digit(next) && !is_time(&word) {
            (&signs.colon, 1)
        } else if c == '–' && digit(before) && digit(next) {
            let range = rises(last_number(&word[..word.len() - rest.len()]), after);
            (if range { &signs.to } else { &signs.dash }, c.len_utf8())
        } else if c == '!' && begins && letter(next) {
            (&signs.not, 1)
        } else if c == '-' && begins && digit(next) {
            (&signs.minus, 1)
        } else if c == '-'
            && begins
            && (letter(next) || next == Some('-'))
            && before.is_none_or(|before| before == '-' || before == '(')
        {
            (&signs.dash, 1)
        } else if c == '$' && !digit(next) {
            (&signs.dollar, 1)
        } else if matches!(u32::from(c), 0xFE00..=0xFE0F | 0x200D) {
            ("", c.len_utf8())
        } else if is_picture(c) {
            (&signs.emoji, c.len_utf8())
        } else {
            out.push(c);
            rest = after;
            continue;
        };
        out.push(' ');
        out.push_str(said);
        out.push(' ');
        rest = &rest[length..];
    }
    // Punctuation belongs to the word before it.
    let mut joined = String::new();
    for part in out.split_whitespace() {
        if !joined.is_empty() && !part.chars().all(|c| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | '"' | '”'))
        {
            joined.push(' ');
        }
        joined.push_str(part);
    }
    joined
}

/// What stands right before a sign within a word: a number, a name or a closing bracket.
fn operand_before(text: &str) -> &str {
    if text.ends_with(')') {
        return ")";
    }
    let begin = text.char_indices().rev().find(|(_, c)| !c.is_alphanumeric() && *c != '.' && *c != '_');
    &text[begin.map_or(0, |(at, c)| at + c.len_utf8())..]
}

fn operand_after(text: &str) -> &str {
    if text.starts_with('(') {
        return "(";
    }
    &text[..text.find(|c: char| !c.is_alphanumeric() && c != '.' && c != '_').unwrap_or(text.len())]
}

/// The number or the time at the end.
fn last_number(text: &str) -> &str {
    &text[text.trim_end_matches(|c: char| c.is_ascii_digit() || c == ':').len()..]
}

fn two_or_one<'a>(rest: &'a str, signs: &'a Signs) -> Option<(&'a str, &'a str)> {
    let first = rest.chars().next()?.len_utf8();
    let second = rest[first..].chars().next().map(|c| first + c.len_utf8());
    second.into_iter().chain([first]).find_map(|end| {
        let (sign, said) = signs.words.get_key_value(&rest[..end])?;
        Some((sign.as_str(), said.as_str()))
    })
}

/// Of a path that surely leads to a file, the folders stay on the screen: "lib.rs" for `crates/voice/src/lib.rs`. A date,
/// a fraction or a choice such as `read/write` is none.
fn file_name(word: &str) -> String {
    let begin = word.len() - word.trim_start_matches(['(', '"', '\'', '„']).len();
    let end = word.trim_end_matches(['.', ',', ':', ';', '!', '?', ')', '"', '\'', '”']).len().max(begin);
    let path = &word[begin..end];
    let is_file = path.rsplit_once('/').is_some_and(|(folders, name)| {
        let named = name.rsplit_once('.').is_some_and(|(name, kind)| {
            name.contains(|c: char| c.is_ascii_alphabetic())
                && (1..=6).contains(&kind.len())
                && kind.starts_with(|c: char| c.is_ascii_alphabetic())
                && kind.chars().all(|c| c.is_ascii_alphanumeric())
        });
        named && !folders.contains(['*', '<', '>', '=']) && !folders.is_empty()
    });
    if !is_file {
        return word.to_owned();
    }
    let name = path.rsplit('/').next().expect("it has a slash");
    format!("{}{name}{}", &word[..begin], &word[end..])
}

fn is_picture(c: char) -> bool {
    matches!(u32::from(c), 0x2190..=0x21FF | 0x2300..=0x23FF | 0x2500..=0x27BF | 0x2B00..=0x2BFF | 0x1F000..=0x1FAFF)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spoken::Sentences;

    /// What the agent wrote, and what is heard in English and in Polish.
    const TABLE: &[(&str, &str, &str)] = &[
        ("2*3*4", "2 times 3 times 4", "2 razy 3 razy 4"),
        ("2 * 3", "2 times 3", "2 razy 3"),
        ("5 * x * 3", "5 times x times 3", "5 razy x razy 3"),
        ("5*x*3 and 2*(a+1)", "5 times x times 3 and 2 times (a plus 1)", "5 razy x razy 3 and 2 razy (a plus 1)"),
        ("a 5 * hotel", "a 5 star hotel", "a 5 gwiazdka hotel"),
        ("2020 – 2024", "2020 to 2024", "2020 do 2024"),
        ("2020–2024, 5–10 min", "2020 to 2024, 5 to 10 min", "2020 do 2024, 5 do 10 min"),
        ("7 – 2, 7 − 2", "7 minus 2, 7 minus 2", "7 minus 2, 7 minus 2"),
        ("10 000 zł", "10000 zł", "10000 zł"),
        ("12 500 zł, 1 250 000 rows", "12500 zł, 1250000 rows", "12500 zł, 1250000 rows"),
        ("12\u{a0}500 lines", "12500 lines", "12500 lines"),
        ("3 100 osób, 12 345 plików", "3 100 osób, 12 345 plików", "3100 osób, 12345 plików"),
        ("200 404 i 500", "200 404 i 500", "200 404 i 500"),
        ("codes 200 404", "codes 200 404", "codes 200 404"),
        ("16:9, at 16:30", "16 colon 9, at 16:30", "16 dwukropek 9, at 16:30"),
        ("9:50–10:30 or 3–2", "9:50 to 10:30 or 3 dash 2", "9:50 do 10:30 or 3 myślnik 2"),
        (
            "Vec<a> and Option<i>",
            "Vec less than a greater than and Option less than i greater than",
            "Vec mniejsze niż a większe niż and Option mniejsze niż i większe niż",
        ),
        ("`Vec<a>`", "Vec less than a greater than", "Vec mniejsze niż a większe niż"),
        ("very<b>bold</b> and <i>this</i>", "verybold and this", "verybold and this"),
        ("`!important`", "exclamation mark important", "wykrzyknik important"),
        ("*.rs", "star .rs", "gwiazdka .rs"),
        ("12/28/2026", "12 slash 28 slash 2026", "12 ukośnik 28 ukośnik 2026"),
        ("read/write/execute", "read slash write slash execute", "read ukośnik write ukośnik execute"),
        ("30 → 5", "30 arrow 5", "30 strzałka 5"),
        ("~5 s", "about 5 s", "około 5 s"),
        ("a <b and c> d", "a less than b and c greater than d", "a mniejsze niż b and c większe niż d"),
        ("[x] tests", "Done: tests", "Zrobione: tests"),
        ("[ ] docs", "Not done: docs", "Do zrobienia: docs"),
        ("- [x] tests\n- [ ] docs", "Done: tests|Not done: docs", "Zrobione: tests|Do zrobienia: docs"),
        ("x != 5", "x is not equal to 5", "x jest różne od 5"),
        ("!done", "not done", "nie done"),
        ("n >= 10", "n is at least 10", "n to co najmniej 10"),
        ("-5 and 7 - 2", "minus 5 and 7 minus 2", "minus 5 and 7 minus 2"),
        ("`--force`", "dash dash force", "myślnik myślnik force"),
        ("`rm -rf`", "rm dash rf", "rm myślnik rf"),
        ("a well-known word", "a well-known word", "a well-known word"),
        ("`_private`", "underscore private", "podkreślenie private"),
        ("`Store::used_up()`", "Store used up", "Store used up"),
        ("✅ tests, ❌ docs", "check mark tests, cross mark docs", "haczyk tests, krzyżyk docs"),
        ("👎 for #12", "thumbs down for number 12", "kciuk w dół for numer 12"),
        ("$HOME costs $5", "dollar HOME costs $5", "dolar HOME costs $5"),
        ("see crates/voice/src/lib.rs.", "see lib.rs.", "see lib.rs."),
        ("in /usr/bin", "in slash usr slash bin", "in ukośnik usr ukośnik bin"),
        ("at https://www.example.com/a?b=c.", "at link to example.com.", "at link do example.com."),
        ("a | b", "a bar b", "a kreska pionowa b"),
        ("a&b && c", "a and b and c", "a i b i c"),
        ("C++ and C#", "C plus plus and C hash", "C plus plus and C krzyżyk"),
        ("`a*b`", "a star b", "a gwiazdka b"),
        ("**Do not** delete _it_.", "Do not delete it.", "Do not delete it."),
        ("**One. Two.** Three.", "One. Two.|Three.", "One. Two.|Three."),
        ("**Note:** it works. Good.", "Note:|it works.|Good.", "Note:|it works.|Good."),
        ("*note. Two.", "star note. Two.", "gwiazdka note. Two."),
        ("***All*** of it", "All of it", "All of it"),
        ("Do ~~not~~ delete it.", "Do delete it.", "Do delete it."),
        ("Keep ~~one. Two.~~ three.", "Keep three.", "Keep three."),
        ("two ~~ tildes", "two tilde tilde tildes", "two tylda tylda tildes"),
        ("![A chart of times](a.png) says", "A chart of times says", "A chart of times says"),
        ("<br>new<br/> line", "new line", "new line"),
        ("1. first\n2. second", "1, first|2, second", "1, first|2, second"),
        ("2026. That was it.", "2026, That was it.", "2026, That was it."),
    ];

    #[test]
    fn nothing_is_left_out_or_turned_around() {
        for (written, english, polish) in TABLE {
            let mut sentences = Sentences::default();
            let mut all = sentences.write(written);
            all.extend(sentences.end());
            for (language, heard) in [("en", english), ("pl", polish)] {
                let said: Vec<String> = all.iter().map(|sentence| say(sentence, language)).collect();
                assert_eq!(said.join("|"), *heard, "{written} in {language}");
            }
        }
    }

    #[test]
    fn every_sign_is_named_in_both_languages() {
        let [english, polish] = ["en", "pl"].map(|language| SIGNS[language].words.keys().collect::<Vec<_>>());
        assert_eq!(english, polish);
    }

    #[test]
    fn any_letters_can_be_said() {
        for text in [
            "",
            " ",
            "*",
            "**",
            "_",
            "-",
            "--",
            "/",
            "//",
            "https://",
            "http:// x",
            "[x]",
            "!",
            "ż/ó.ł",
            "🎉🎉",
            "a/.b",
            "'/'",
        ] {
            say(text, "en");
        }
        assert_eq!(say("Look 🎉", "en"), "Look emoji");
    }
}
