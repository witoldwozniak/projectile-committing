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

/// The text of a file, or `None` when it is something else. A sign that no text has can get into one by a paste or a program,
/// so a few of them don't matter: whoever can't open their file any more can't take the sign out either.
pub fn text(bytes: &[u8]) -> Option<&str> {
    let text = std::str::from_utf8(bytes).ok()?;
    let odd = text.bytes().filter(|byte| *byte < b' ' && !b"\t\n\r\x0c\x1b".contains(byte)).count();
    (odd <= 1 + text.len() / 100).then_some(text)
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
    fn many_lines_are_named_in_short() {
        assert_eq!((named(&[3]), named(&[3, 8])), ("line 3".into(), "lines 3, 8".into()));
        assert_eq!(named(&(1..=9).collect::<Vec<_>>()), "lines 1, 2, 3, 4, 5, 6 and 3 more");
    }
}
