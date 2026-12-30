//! What somebody else wrote, as it can be drawn: it covers nothing else and doesn't hold up the window.

use std::borrow::Cow;

use crate::unpiled;

/// How many joined emoji stand together without a gap. The time to draw them grows with the square of their number.
const JOINED: usize = 100;

/// Words that aren't Markdown as they are drawn: without marks that pile up on a letter, and with gaps that nobody sees in
/// endless rows of emoji.
pub fn plain(source: &str) -> String {
    gapped(&unpiled(source)).into_owned()
}

/// `source` with those gaps.
pub fn gapped(source: &str) -> Cow<'_, str> {
    if source.is_ascii() || source.chars().filter(|letter| joins(*letter)).count() <= JOINED {
        return Cow::Borrowed(source);
    }
    let mut gapped = String::with_capacity(source.len());
    let (mut joined, mut flags, mut before) = (0, 0, ' ');
    for letter in source.chars() {
        // Two of these make one flag.
        flags = if is_half_a_flag(letter) { flags + 1 } else { 0 };
        let begins = matches!(letter, '\u{2600}'..='\u{27bf}' | '\u{1f000}'..='\u{1faff}') && !is_skin(letter);
        if joined >= JOINED && begins && before != '\u{200d}' && (flags == 0 || flags % 2 == 1) {
            gapped.push('\u{200b}');
            joined = 0;
        }
        if letter.is_whitespace() {
            joined = 0;
        }
        joined += usize::from(joins(letter));
        gapped.push(letter);
        before = letter;
    }
    Cow::Owned(gapped)
}

/// Whether `letter` makes one picture of several.
fn joins(letter: char) -> bool {
    letter == '\u{200d}' || is_skin(letter) || is_half_a_flag(letter)
}

fn is_skin(letter: char) -> bool {
    matches!(letter, '\u{1f3fb}'..='\u{1f3ff}')
}

fn is_half_a_flag(letter: char) -> bool {
    matches!(letter, '\u{1f1e6}'..='\u{1f1ff}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endless_joined_emoji_get_gaps_between_them_and_nothing_else_does() {
        for one in ["👩‍👩‍👧‍👦", "🇵🇱", "👦🏽", "❤\u{fe0f}‍🔥", "👩‍👩‍👧‍👦🏽🇵🇱😂"]
        {
            // With a skin tone before it, the hundredth sign is in the middle of a flag.
            for around in ["", "a", "🇵🇱", "👦🏽"] {
                let row = around.to_owned() + &one.repeat(1000);
                let drawn = gapped(&row);
                let parts: Vec<&str> = drawn.split('\u{200b}').collect();
                assert!(parts.len() > 5, "{one}");
                assert_eq!(parts.concat(), row);
                for part in parts {
                    assert!(part.chars().filter(|letter| joins(*letter)).count() <= JOINED + 5);
                    assert!(part.chars().filter(|letter| is_half_a_flag(*letter)).count() % 2 == 0, "{part}");
                    assert!(
                        !part.starts_with(['\u{200d}', '\u{fe0f}'])
                            && !part.starts_with(is_skin)
                            && !part.ends_with('\u{200d}')
                    );
                }
            }
        }
        for same in ["😂".repeat(5000), "👩‍👩‍👧‍👦 🇵🇱 👦🏽 ".repeat(500), "क्\u{200d}ष".repeat(500), "漢字".repeat(5000)]
        {
            assert_eq!(gapped(&same), same);
        }
    }
}
