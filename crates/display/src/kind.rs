//! What shows a file, by its name and its content.

use types::Attachment;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Markdown,
    /// Comma or tab between the cells.
    Table(char),
    Picture,
    /// A web page of the project.
    Page,
    /// Another part of the app draws it: [`crate::DisplayHost::draws`].
    Another,
    /// Any other text, with colors for its language.
    Text,
    /// Nothing here can show it.
    Other,
}

impl Kind {
    /// Whether it has a formatted view besides its text.
    pub fn formats(self) -> bool {
        matches!(self, Kind::Markdown | Kind::Table(_) | Kind::Picture | Kind::Page | Kind::Another)
    }
}

/// `text` is the content when it is text.
pub fn of(path: &str, text: Option<&str>) -> Kind {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    match (end, text) {
        ("png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "svg", _) => Kind::Picture,
        ("md" | "markdown", Some(_)) => Kind::Markdown,
        ("csv", Some(_)) => Kind::Table(','),
        ("tsv", Some(_)) => Kind::Table('\t'),
        ("html" | "htm", Some(_)) => Kind::Page,
        (_, Some(_)) => Kind::Text,
        (_, None) => Kind::Other,
    }
}

/// Whether nobody sees a letter, or sees something else than it is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Seen {
    Plainly,
    /// It looks like a space and isn't one. That is common in prose, so it is spelled out but not warned of.
    AsSpace,
    Not,
}

/// The letters of a line, and how they are seen.
fn letters(line: &str) -> impl Iterator<Item = (char, Seen)> {
    let mut before = None;
    let mut letters = line.chars().peekable();
    std::iter::from_fn(move || {
        let letter = letters.next()?;
        let next = letters.peek().copied();
        let seen = match letter {
            ' ' | '\t' => Seen::Plainly,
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

/// A line with a name in place of each character that nobody sees, so that it reads in the order in which it is written.
pub fn spelled(line: &str) -> String {
    let spell = |(letter, seen)| match seen {
        Seen::Plainly => String::from(letter),
        Seen::AsSpace | Seen::Not => format!("⟨U+{:04X}⟩", u32::from(letter)),
    };
    letters(line).map(spell).collect()
}

/// The lines of `text`, counted from 1, that hold characters nobody sees: those that turn the direction of writing, those
/// without a width, and those that steer a terminal. With them, code can read as something else than what runs.
pub fn hidden(text: &str) -> Vec<u32> {
    let odd = |line: &str| letters(line).any(|(_, seen)| seen == Seen::Not);
    // A mark at the very start only says how the file is written.
    let lines =
        text.strip_prefix('\u{feff}').unwrap_or(text).split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line));
    lines.zip(1..).filter(|(line, _)| odd(line)).map(|(_, at)| at).collect()
}

/// "line 3", or "lines 3, 8 and 4 more".
pub fn named(lines: &[u32]) -> String {
    let first: Vec<String> = lines.iter().take(6).map(u32::to_string).collect();
    let more = if lines.len() > 6 { format!(" and {} more", lines.len() - 6) } else { String::new() };
    format!("{} {}{more}", if lines.len() == 1 { "line" } else { "lines" }, first.join(", "))
}

/// The bytes of `file`. `None`: its content isn't here or isn't base64.
pub fn bytes(file: &Attachment) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    let (mut held, mut bits) = (0_u32, 0);
    for byte in file.data.as_ref()?.bytes().take_while(|byte| *byte != b'=') {
        let six = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        (held, bits) = (held << 6 | u32::from(six), bits + 6);
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    Some(bytes)
}

/// The same the other way.
pub fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for three in bytes.chunks(3) {
        let held = (0..3).fold(0_u32, |held, at| held << 8 | u32::from(*three.get(at).unwrap_or(&0)));
        for at in 0..4 {
            let letter = LETTERS[(held >> (18 - 6 * at) & 63) as usize];
            text.push(if at <= three.len() { char::from(letter) } else { '=' });
        }
    }
    text
}

/// The rows of a table with `between` between the cells. A cell in quotes can hold anything, also the end of a line.
pub fn rows(text: &str, between: char) -> Vec<Vec<String>> {
    let (mut rows, mut row, mut cell) = (Vec::new(), Vec::new(), String::new());
    let (mut quoted, mut letters) = (false, text.chars().peekable());
    while let Some(letter) = letters.next() {
        match letter {
            '"' if quoted && letters.peek() == Some(&'"') => {
                letters.next();
                cell.push('"');
            }
            '"' if quoted || cell.is_empty() => quoted = !quoted,
            '\r' if !quoted && letters.peek() == Some(&'\n') => {}
            '\n' if !quoted => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            letter if letter == between && !quoted => row.push(std::mem::take(&mut cell)),
            letter => cell.push(letter),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn base64_goes_both_ways() {
        assert_eq!(base64(b"lamp"), "bGFtcA==");
        for length in 0..70_u8 {
            let some: Vec<u8> = (0..length).map(|at| at.wrapping_mul(83)).collect();
            let file = Attachment { data: Some(base64(&some)), ..Attachment::default() };
            assert_eq!(bytes(&file), Some(some));
        }
        assert_eq!(bytes(&Attachment { data: Some("no base64!".into()), ..Attachment::default() }), None);
    }

    #[test]
    fn a_table_keeps_what_is_in_quotes() {
        let text = "room,\"what, exactly\"\r\nfirst,\"a \"\"big\"\"\nlamp\"\nsecond,";
        assert_eq!(rows(text, ','), [["room", "what, exactly"], ["first", "a \"big\"\nlamp"], ["second", ""]]);
        assert_eq!(rows("a\tb\n", '\t'), [["a", "b"]]);
        assert!(rows("", ',').is_empty());
    }

    #[test]
    fn a_name_decides_what_shows_a_file() {
        for (path, kind) in [
            ("docs/guide.MD", Kind::Markdown),
            ("rooms.csv", Kind::Table(',')),
            ("page.html", Kind::Page),
            ("src/lamp.rs", Kind::Text),
            ("Makefile", Kind::Text),
            ("map.svg", Kind::Picture),
        ] {
            assert_eq!(of(path, Some("")), kind, "{path}");
        }
        assert_eq!(of("lamp.blend", None), Kind::Other);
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
        assert_eq!((named(&[3]), named(&[3, 8])), ("line 3".into(), "lines 3, 8".into()));
        assert_eq!(named(&(1..=9).collect::<Vec<_>>()), "lines 1, 2, 3, 4, 5, 6 and 3 more");
    }
}
