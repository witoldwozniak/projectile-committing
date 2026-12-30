//! Marks that pile up on a letter. Enough of them paint over everything above and below, also over what somebody else said.

use std::borrow::Cow;

/// How many marks can stand on a letter. In Hindi and its relatives a letter really has up to four.
const MARKS: usize = 4;

/// `text` without the marks that no letter really has. What was said can still be copied as it is from its source.
pub fn unpiled(text: &str) -> Cow<'_, str> {
    // The first marks have two bytes, and most texts have none.
    if text.is_ascii() || !letters(text).any(|(_, stays)| !stays) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(letters(text).filter_map(|(letter, stays)| stays.then_some(letter)).collect())
}

/// The letters of a text, and whether each one stays.
fn letters(text: &str) -> impl Iterator<Item = (char, bool)> {
    let mut marks = 0;
    text.chars().map(move |letter| {
        marks = match letter {
            letter if is_mark(letter) => marks + 1,
            // They have no width, so what follows still stands on the same letter.
            '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' => marks,
            _ => 0,
        };
        (letter, marks <= MARKS || !is_mark(letter))
    })
}

/// Marks that are drawn over or under the letter before them. They are those of the scripts that people write to agents in,
/// and those that go with any letter. Rust's own library doesn't know them.
fn is_mark(letter: char) -> bool {
    matches!(letter, '\u{300}'..='\u{36f}' | '\u{483}'..='\u{489}' | '\u{591}'..='\u{5c7}' | '\u{610}'..='\u{61a}'
        | '\u{64b}'..='\u{65f}' | '\u{670}' | '\u{6d6}'..='\u{6ed}' | '\u{900}'..='\u{903}' | '\u{93a}'..='\u{93c}'
        | '\u{93e}'..='\u{94f}' | '\u{951}'..='\u{957}' | '\u{e31}' | '\u{e34}'..='\u{e3a}' | '\u{e47}'..='\u{e4e}'
        | '\u{eb1}' | '\u{eb4}'..='\u{ebc}' | '\u{ec8}'..='\u{ece}' | '\u{f71}'..='\u{f84}' | '\u{1ab0}'..='\u{1aff}'
        | '\u{1cd0}'..='\u{1ce8}' | '\u{1dc0}'..='\u{1dff}' | '\u{20d0}'..='\u{20ff}' | '\u{302a}'..='\u{302f}'
        | '\u{3099}'..='\u{309a}' | '\u{a8e0}'..='\u{a8f1}' | '\u{fe20}'..='\u{fe2f}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_dont_pile_up() {
        for mark in ['\u{301}', '\u{489}', '\u{e47}', '\u{20dd}', '\u{1ab0}'] {
            for between in ["", "\u{200b}", "\u{200d}", "\u{fe0f}"] {
                let piled = format!("Z{}algo", format!("{mark}{between}").repeat(180));
                let left = unpiled(&piled);
                assert_eq!(left.chars().filter(|letter| *letter == mark).count(), MARKS, "{mark:?} {between:?}");
                assert!(left.starts_with('Z') && left.ends_with("algo"));
            }
        }
    }

    #[test]
    fn what_people_write_stays_as_it_is() {
        for text in [
            "plain",
            "zażółć gęślą jaźń",
            "Tie\u{302}\u{301}ng Vie\u{323}\u{302}t",
            "שָׁלוֹם",
            "مُحَمَّدٌ",
            "क्षत्रिय हिन्दी",
            "ที่นี่",
            "1\u{fe0f}\u{20e3} 👩\u{200d}🚀",
            "が ぱ",
        ] {
            assert!(matches!(unpiled(text), Cow::Borrowed(same) if same == text), "{text}");
        }
    }
}
