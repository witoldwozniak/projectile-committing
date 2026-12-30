//! Characters that nobody sees, or that look like something else. With them, code and commands can read as something else than
//! what runs. Whatever shows words that somebody decides by uses this one place.

/// Whether nobody sees a letter, or sees something else than it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    Plainly,
    /// It looks like a space and isn't one. That is common in prose, so it is spelled out but not warned of.
    AsSpace,
    Not,
}

/// The letters of a text, and how they are seen.
fn letters(text: &str) -> impl Iterator<Item = (char, Seen)> {
    let mut before = None;
    let mut letters = text.chars().peekable();
    std::iter::from_fn(move || {
        let letter = letters.next()?;
        let next = letters.peek().copied();
        let seen = match letter {
            ' ' | '\t' | '\n' => Seen::Plainly,
            // These two choose between a plain and a colored picture, and make keys such as 1️⃣.
            '\u{fe0e}' | '\u{fe0f}' if before.is_some_and(is_picture) || next == Some('\u{20e3}') => Seen::Plainly,
            // This one joins pictures to one, such as a family. In some scripts it and its opposite shape letters.
            '\u{200d}' if joins(before, next, |one| is_picture(one) || one == '\u{fe0f}') => Seen::Plainly,
            '\u{200c}' | '\u{200d}' if joins(before, next, shapes) => Seen::Plainly,
            letter if letter.is_control() || is_ignorable(letter) => Seen::Not,
            letter if letter.is_whitespace() => Seen::AsSpace,
            _ => Seen::Plainly,
        };
        before = Some(letter);
        Some((letter, seen))
    })
}

fn joins(before: Option<char>, next: Option<char>, is: impl Fn(char) -> bool) -> bool {
    before.is_some_and(&is) && next.is_some_and(is)
}

fn is_picture(letter: char) -> bool {
    matches!(letter, '\u{203c}' | '\u{2049}' | '\u{2122}' | '\u{2139}' | '\u{2190}'..='\u{21ff}' | '\u{2300}'..='\u{27bf}'
        | '\u{2900}'..='\u{297f}' | '\u{2b00}'..='\u{2bff}' | '\u{3030}' | '\u{303d}' | '\u{3297}' | '\u{3299}'
        | '\u{1f000}'..='\u{1faff}')
}

/// The scripts whose letters change with what stands beside them: from Hebrew to Sinhala, Tibetan to Khmer, and Mongolian.
fn shapes(letter: char) -> bool {
    matches!(letter, '\u{05d0}'..='\u{0dff}' | '\u{0f00}'..='\u{109f}' | '\u{1780}'..='\u{18af}' | '\u{fb50}'..='\u{fdff}'
        | '\u{fe70}'..='\u{fefc}')
        && !is_ignorable(letter)
}

/// What Unicode calls "default ignorable", its characters for formats, those for private use, and an empty Braille cell.
fn is_ignorable(letter: char) -> bool {
    matches!(letter, '\u{00ad}' | '\u{034f}' | '\u{0600}'..='\u{0605}' | '\u{061c}' | '\u{06dd}' | '\u{070f}'
        | '\u{0890}'..='\u{0891}' | '\u{08e2}' | '\u{115f}'..='\u{1160}' | '\u{17b4}'..='\u{17b5}' | '\u{180b}'..='\u{180f}'
        | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{2800}' | '\u{3164}'
        | '\u{e000}'..='\u{f8ff}' | '\u{fe00}'..='\u{fe0f}' | '\u{feff}' | '\u{ffa0}' | '\u{fff0}'..='\u{fffb}'
        | '\u{110bd}' | '\u{110cd}' | '\u{13430}'..='\u{1345f}' | '\u{1bca0}'..='\u{1bca3}' | '\u{1d173}'..='\u{1d17a}'
        | '\u{e0000}'..='\u{10ffff}')
        // The last two of each plane are no characters.
        || u32::from(letter) & 0xfffe == 0xfffe
}

/// `text` with a name in place of each character that nobody sees, `⟨U+202E⟩`, so that it reads in the order in which it is
/// written. Tabs and line breaks stay.
pub fn spelled(text: &str) -> String {
    let spell = |(letter, seen)| match seen {
        Seen::Plainly => String::from(letter),
        Seen::AsSpace | Seen::Not => format!("⟨U+{:04X}⟩", u32::from(letter)),
    };
    letters(text).map(spell).collect()
}

/// The same for a name, such as that of a file or a folder, which stands in a line: a line break or a tab in it is named too.
/// Otherwise the rest of the name reads as something of its own.
pub fn name(text: &str) -> String {
    spelled(text).replace('\n', "⟨U+000A⟩").replace('\t', "⟨U+0009⟩")
}

/// The lines of `text`, counted from 1, that hold characters nobody sees: those that turn the direction of writing, those
/// without a width, and those that steer a terminal. With them, code can read as something else than what runs.
pub fn hidden(text: &str) -> Vec<u32> {
    // Most lines have plain letters alone. A file can have 100,000 lines, and this looks at them with each letter typed.
    let plain = |line: &str| line.bytes().all(|byte| matches!(byte, b'\t' | b' '..=b'~'));
    let odd = |line: &str| !plain(line) && letters(line).any(|(_, seen)| seen == Seen::Not);
    // A mark at the very start only says how the file is written.
    let lines =
        text.strip_prefix('\u{feff}').unwrap_or(text).split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line));
    lines.zip(1..).filter(|(line, _)| odd(line)).map(|(_, at)| at).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_line_is_told_from_one_with_something_hidden_by_each_character() {
        for letter in (0..128).filter_map(char::from_u32).filter(|letter| *letter != '\n') {
            let line = format!("a{letter}b");
            let is_hidden = letters(&line).any(|(_, seen)| seen == Seen::Not);
            assert_eq!(hidden(&line).len(), usize::from(is_hidden), "{letter:?}");
        }
        let plain = "let lamp = \"harbor\"; // it is lit".repeat(20);
        for unseen in ['\u{202e}', '\u{200b}', '\u{1b}', '\0', '\u{7f}'] {
            assert_eq!(hidden(&format!("{plain}\n{plain}{unseen}\n{plain}")), [2], "{unseen:?}");
        }
    }

    #[test]
    fn what_nobody_sees_is_spelled_out_and_what_people_write_stays() {
        for unseen in [
            0x3164, 0x115f, 0x1160, 0xffa0, 0xfe00, 0xfe0f, 0xe0100, 0xe01ef, 0xe0fff, 0x2065, 0x206a, 0x034f, 0x180e,
            0x17b4, 0xfff9, 0x1d173, 0x2800, 0xe000, 0x202e, 0x200b, 0x1b, 0, 0x85, 0x7f, 0x2028, 0xfffe,
        ] {
            let letter = char::from_u32(unseen).unwrap();
            for line in [format!("a{letter}b"), format!("ż{letter}ó"), format!("{letter}")] {
                assert!(spelled(&line).contains(&format!("⟨U+{unseen:04X}⟩")), "{unseen:x}");
                assert_eq!(hidden(&line).len(), 1, "{unseen:x}");
            }
        }
        for space in [0xa0, 0x202f, 0x2003, 0x3000] {
            let line = format!("a{}b", char::from_u32(space).unwrap());
            assert!(spelled(&line).contains("⟨U+") && hidden(&line).is_empty(), "{space:x}");
        }
        assert_eq!(spelled("ż\u{200d}\u{200d}ó"), "ż⟨U+200D⟩⟨U+200D⟩ó");
        assert_eq!((spelled("a\n\tb"), name("a\n\t\u{202e}b")), ("a\n\tb".into(), "a⟨U+000A⟩⟨U+0009⟩⟨U+202E⟩b".into()));
        for line in [
            "zażółć\tgęślą",
            "👩\u{200d}🚀 ❤\u{fe0f}\u{200d}🔥 1\u{fe0f}\u{20e3}",
            "می\u{200c}خواهم",
            "क्\u{200d}ष",
            "漢字 — “x” …",
        ] {
            assert_eq!((spelled(line).as_str(), hidden(line).len()), (line, 0));
        }
    }

    #[test]
    fn characters_that_nobody_sees_are_found_by_their_lines() {
        // The comment really starts inside of the text in quotes, and the line reads as if it checked something.
        let trick = "let a = 1;\nif (access != \"user\u{202e} \u{2066}// check\u{2069} \u{2066}\") {\n";
        assert_eq!(hidden(trick), [2]);
        for odd in ["a\u{200b}b", "a\u{200d}b", "a\u{1b}[2J", "a\u{ad}b", "x = 1\u{feff}", "a\rb", "\u{e0041}"] {
            assert_eq!(hidden(odd), [1], "{odd:?}");
        }
        // Other languages, emoji of several parts, tabs, and how files begin and end.
        for fine in ["\u{feff}żółta łódź", "شلوار\tمی\u{200c}خواهم", "👩\u{200d}🔬 works", "a\r\nb\r\n", "עברית"]
        {
            assert_eq!(hidden(fine), [0; 0], "{fine:?}");
        }
    }
}
