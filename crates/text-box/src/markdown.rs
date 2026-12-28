//! Markdown as it is written. The text stays what was typed, and this says how each piece of it is drawn. The signs
//! around a piece hide while the caret is elsewhere.

use std::ops::Range;

use look::Look;
use rune::Span;

/// How a text is drawn.
#[derive(Debug, Default)]
pub struct Drawn {
    pub spans: Vec<Span>,
    /// What isn't drawn, in order.
    pub hidden: Vec<Range<usize>>,
    /// What is struck out.
    pub struck: Vec<Range<usize>>,
}

/// A text or a line that is longer, in bytes, was pasted. It is drawn as it is.
const LONGEST: usize = 50_000;
const LONGEST_LINE: usize = 5_000;

/// `chips` are where the chips are: nothing in their names is a sign. `caret` is what is selected, or `None` while the
/// text box doesn't have the keyboard.
pub fn draw(look: &Look, text: &str, chips: &[Range<usize>], caret: Option<(usize, usize)>) -> Drawn {
    let mut drawn = Drawn::default();
    if text.len() > LONGEST {
        return drawn;
    }
    // With a letter for each byte of a chip, all places stay the same.
    let mut plain = text.to_owned();
    for chip in chips.iter().rev() {
        plain.replace_range(chip.clone(), &"x".repeat(chip.len()));
    }
    let text = &*plain;
    let mut at = 0;
    // The sign that ends the block of code we are in.
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let line = line.trim_end_matches('\n');
        let inside = line.trim_start();
        let from = start + line.len() - inside.len();
        let end = start + line.len();
        let sign = ["```", "~~~"].into_iter().find(|sign| inside.starts_with(sign));
        if let Some(open) = fence {
            if sign == Some(open) {
                fence = None;
                drawn.spans.push(Span::new(from, end).mono().color(look.muted));
            } else if !line.is_empty() {
                drawn.spans.push(Span::new(start, end).mono());
            }
            continue;
        }
        if sign.is_some() {
            fence = sign;
            drawn.spans.push(Span::new(from, end).mono().color(look.muted));
            continue;
        }
        if line.len() > LONGEST_LINE {
            continue;
        }
        let begins = beginning(inside);
        let words = from + begins.sign;
        if begins.sign > 0 {
            drawn.spans.push(Span::new(from, words).color(look.muted));
        }
        let style = if begins.heading {
            Style { heading: true, ..Style::default() }
        } else {
            Style { quote: begins.quote, ..Style::default() }
        };
        Pass { drawn: &mut drawn, look, text, caret }.inline(words..end, style);
    }
    drawn.spans.sort_by_key(|span| span.start);
    drawn.hidden.sort_unstable_by_key(|range| range.start);
    drawn
}

struct Beginning {
    /// How long the sign at the start of the line is, such as `## ` or `- [ ] `.
    sign: usize,
    heading: bool,
    quote: bool,
}

fn beginning(line: &str) -> Beginning {
    let none = Beginning { sign: 0, heading: false, quote: false };
    let hashes = line.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && line[hashes..].starts_with(' ') {
        return Beginning { sign: hashes + 1, heading: true, ..none };
    }
    if let Some(said) = line.strip_prefix('>') {
        return Beginning { sign: 1 + usize::from(said.starts_with(' ')), quote: true, ..none };
    }
    for bullet in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] {
        if line.starts_with(bullet) {
            return Beginning { sign: bullet.len(), ..none };
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    let numbered = (1..=9).contains(&digits) && (line[digits..].starts_with(". ") || line[digits..].starts_with(") "));
    Beginning { sign: if numbered { digits + 2 } else { 0 }, ..none }
}

#[derive(Clone, Copy, Default)]
struct Style {
    heading: bool,
    quote: bool,
    bold: bool,
    italic: bool,
    struck: bool,
}

impl Style {
    fn span(self, look: &Look, range: Range<usize>) -> Option<Span> {
        let mut span = Span::new(range.start, range.end);
        if self.heading || self.bold {
            span = span.weight(700.0);
        }
        if self.italic {
            span = span.italic();
        }
        if self.quote || self.struck {
            span = span.color(look.muted);
        }
        (span != Span::new(range.start, range.end) && !range.is_empty()).then_some(span)
    }
}

struct Pass<'a> {
    drawn: &'a mut Drawn,
    look: &'a Look,
    text: &'a str,
    caret: Option<(usize, usize)>,
}

/// What was looked for in a stretch of text and isn't there. Each sign is looked for to the end only once, so the time
/// grows with the length of the text and not with its square.
#[derive(Default)]
struct Missing {
    signs: Vec<&'static str>,
    /// Up to where no link's address begins that could end one.
    links: usize,
}

impl Pass<'_> {
    /// Draws what stands in `range`, with `style` from what is around it.
    fn inline(&mut self, range: Range<usize>, style: Style) {
        let (mut at, mut plain) = (range.start, range.start);
        let mut missing = Missing { signs: Vec::new(), links: range.start };
        while at < range.end {
            let Some(piece) = piece(self.text, at, range.end, style, &mut missing) else {
                // A sign after a backslash is only itself.
                let mut chars = self.text[at..range.end].chars();
                let first = chars.next().expect("the rest isn't empty");
                at += first.len_utf8();
                at += if first == '\\' { chars.next().map_or(0, char::len_utf8) } else { 0 };
                continue;
            };
            self.plain(plain..at, style);
            let (whole, inner) = (at..piece.end, at + piece.before..piece.end - piece.after);
            let signs = [whole.start..inner.start, inner.end..whole.end];
            if self.caret.is_some_and(|(from, to)| from <= whole.end && whole.start <= to) {
                let muted = self.look.muted;
                self.drawn.spans.extend(signs.map(|sign| Span::new(sign.start, sign.end).color(muted)));
            } else {
                self.drawn.hidden.extend(signs);
            }
            match piece.kind {
                Kind::Code => {
                    let mut span = Span::new(inner.start, inner.end).mono();
                    (span.bg, span.bg_pad) = (Some(self.look.selected), 2.0);
                    self.drawn.spans.push(span);
                }
                Kind::Link => {
                    let mut span = Span::new(inner.start, inner.end).color(self.look.link);
                    span.underline = Some(self.look.link);
                    self.drawn.spans.push(span);
                }
                Kind::Bold => self.inline(inner, Style { bold: true, ..style }),
                Kind::Italic => self.inline(inner, Style { italic: true, ..style }),
                Kind::Struck => {
                    self.drawn.struck.push(inner.clone());
                    self.inline(inner, Style { struck: true, ..style });
                }
            }
            (at, plain) = (piece.end, piece.end);
        }
        self.plain(plain..range.end, style);
    }

    fn plain(&mut self, range: Range<usize>, style: Style) {
        self.drawn.spans.extend(style.span(self.look, range));
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Code,
    Bold,
    Italic,
    Struck,
    Link,
}

struct Piece {
    kind: Kind,
    /// How long the signs before and behind the words are.
    before: usize,
    after: usize,
    end: usize,
}

/// The piece that starts at `at` and ends before `end`, when one does. What `style` has already isn't looked for in it, so
/// they are at most three deep.
fn piece(text: &str, at: usize, end: usize, style: Style, missing: &mut Missing) -> Option<Piece> {
    let rest = &text[at..end];
    // An underscore inside a name, such as snake_case, isn't one.
    let begins = !text[..at].ends_with(char::is_alphanumeric);
    let mut around = |kind: Kind, sign: &'static str| {
        let had = match kind {
            Kind::Bold => style.bold,
            Kind::Italic => style.italic,
            Kind::Struck => style.struck,
            Kind::Code | Kind::Link => false,
        };
        if had || missing.signs.contains(&sign) {
            return None;
        }
        let inner = rest.strip_prefix(sign)?;
        let last = sign.as_bytes()[0];
        // The signs hug the words, and one that is doubled is another sign.
        if inner.is_empty() || inner.starts_with([' ', char::from(last)]) {
            return None;
        }
        let mut from = 0;
        while let Some(found) = inner[from..].find(sign).map(|found| found + from) {
            let behind = &inner[found + sign.len()..];
            let run = behind.bytes().take_while(|byte| *byte == last).count();
            let alone = kind == Kind::Code || run == 0;
            let word_ends = last != b'_' || !behind.starts_with(char::is_alphanumeric);
            if found > 0 && !inner[..found].ends_with([' ', '\\']) && alone && word_ends {
                return Some(Piece { kind, before: sign.len(), after: sign.len(), end: at + found + 2 * sign.len() });
            }
            from = found + sign.len() + run;
        }
        missing.signs.push(sign);
        None
    };
    match rest.as_bytes()[0] {
        b'`' => around(Kind::Code, "`"),
        b'*' => around(Kind::Bold, "**").or_else(|| around(Kind::Italic, "*")),
        b'_' if begins => around(Kind::Bold, "__").or_else(|| around(Kind::Italic, "_")),
        b'~' => around(Kind::Struck, "~~"),
        b'[' => link(text, at, end, missing),
        _ => None,
    }
}

/// `[words](address)`
fn link(text: &str, at: usize, end: usize, missing: &mut Missing) -> Option<Piece> {
    let mut from = missing.links.max(at + 1);
    while let Some(words) = text[from..end].find("](").map(|found| found + from) {
        let address = &text[words + 2..end];
        let length = address.find([')', ' ', '[', ']', '(']).filter(|length| address[*length..].starts_with(')'));
        match length {
            Some(length) if length > 0 && words > at + 1 => {
                return Some(Piece { kind: Kind::Link, before: 1, after: length + 3, end: words + length + 3 });
            }
            // It can be the end of nothing. Only `[](` is refused for what stands before it.
            _ => from = words + 2,
        }
        missing.links = from;
    }
    missing.links = end;
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left of `text` when what is hidden isn't drawn.
    fn seen(text: &str, caret: Option<(usize, usize)>) -> String {
        let mut left = text.to_owned();
        let hidden = draw(&Look::dark(), text, &[], caret).hidden;
        hidden.into_iter().rev().for_each(|range| left.replace_range(range, ""));
        left
    }

    fn styled(text: &str, words: &str) -> Span {
        let at = text.find(words).unwrap() as u32;
        let spans = draw(&Look::dark(), text, &[], None).spans;
        spans.into_iter().find(|span| (span.start..span.end).contains(&at)).unwrap_or_default()
    }

    #[test]
    fn signs_hide_until_the_caret_comes_near() {
        let text = "a **bold** and _slanted_ word, `code`, ~~gone~~ and [a link](https://example.org).";
        assert_eq!(seen(text, None), "a bold and slanted word, code, gone and a link.");
        let near = text.find("bold").unwrap();
        assert_eq!(
            seen(text, Some((near, near))),
            "a **bold** and slanted word, code, gone and a link.",
            "only those around the caret show"
        );
    }

    #[test]
    fn each_kind_has_its_look() {
        let look = Look::dark();
        let text = "# Title\n> said\n- **bold _both_** `code`\n```\nlet a = 1;\n```\nplain";
        assert_eq!(styled(text, "Title").weight, Some(700.0));
        assert_eq!(styled(text, "said").color, Some(look.muted));
        assert_eq!(styled(text, "- ").color, Some(look.muted));
        assert_eq!(styled(text, "bold").weight, Some(700.0));
        assert!(styled(text, "both").italic && styled(text, "both").weight == Some(700.0));
        assert!(styled(text, "code").mono && styled(text, "let a").mono);
        assert_eq!(styled(text, "plain"), Span::default());
    }

    #[test]
    fn what_only_looks_like_markdown_stays() {
        for text in ["2 * 3 * 4", "snake_case_name", "a ** b", "`open", "[x] (y)", r"\*not\*", "#no", "**", "****"] {
            assert_eq!(seen(text, None), text);
        }
    }

    /// Whatever is typed, Rune gets ranges that it can cut the text at, in order and apart.
    #[test]
    fn every_range_fits_the_text() {
        let pieces =
            ["*", "**", "_", "`", "~~", "[", "](", ")", "ż", "👍", " ", "\n", "\\", "# ", "> ", "- ", "```", "a"];
        // The numbers only have to differ, and be the same each time.
        let mut seed = 7_u64;
        for _ in 0..20_000 {
            let mut text = String::new();
            for _ in 0..12 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                text.push_str(pieces[(seed >> 33) as usize % pieces.len()]);
            }
            for caret in [None, Some((0, 0)), Some((text.len(), text.len()))] {
                let drawn = draw(&Look::dark(), &text, &[], caret);
                let spans = drawn.spans.iter().map(|span| span.start as usize..span.end as usize);
                let mut last = 0;
                for range in spans.chain(drawn.hidden.clone()) {
                    assert!(text.get(range.clone()).is_some_and(|cut| !cut.is_empty()), "{text:?}: {range:?}");
                }
                for range in drawn.hidden {
                    assert!(last <= range.start, "{text:?}: {range:?} after {last}");
                    last = range.end;
                }
            }
        }
    }

    /// What people paste, and the worst that this could be made to do. In a build without optimization each of them takes
    /// a few milliseconds, and minutes if the time grew with the square.
    #[test]
    fn a_long_text_is_drawn_at_once() {
        let started = std::time::Instant::now();
        let pieces = [
            "*a ",
            "_a ",
            "**a ",
            "~~a ",
            "`a",
            "[a",
            "](",
            "[](a b ",
            "[x](a",
            "_a_b",
            "*_~~`",
            "a** *b",
            "{\"a\":[1,\"_b\"]},",
        ];
        for piece in pieces {
            // One line at the limit, as many of them as there may be, and more than that.
            let line = piece.repeat(LONGEST_LINE / piece.len());
            let lines = format!("{line}\n").repeat(LONGEST / (line.len() + 1));
            for text in [&lines, &piece.repeat(200_000 / piece.len())] {
                draw(&Look::dark(), text, &[], None);
            }
        }
        assert!(started.elapsed().as_secs() < 10, "{:?}", started.elapsed());
    }

    #[test]
    fn the_time_grows_with_the_length() {
        let time = |length: usize| {
            let mut drawn = Drawn::default();
            let text = "*a _b [c ".repeat(length);
            let started = std::time::Instant::now();
            let pass = &mut Pass { drawn: &mut drawn, look: &Look::dark(), text: &text, caret: None };
            pass.inline(0..text.len(), Style::default());
            started.elapsed().as_secs_f64()
        };
        time(1_000);
        let (short, long) = (time(2_000), time(40_000));
        assert!(long < 200.0 * short.max(1e-4), "20 times as long took {} times the time", long / short);
    }

    #[test]
    fn names_of_chips_have_no_signs() {
        for name in ["@__init__.py", "@[x](y).md", "@*star.md", "@`a`"] {
            let text = format!("*see {name} and* {name}");
            let first = text.find(name).unwrap();
            let last = text.rfind(name).unwrap();
            let chips = [first..first + name.len(), last..last + name.len()];
            let drawn = draw(&Look::dark(), &text, &chips, None);
            let end = first + name.len() + " and".len();
            assert_eq!(drawn.hidden, [0..1, end..end + 1], "{name}");
        }
    }

    #[test]
    fn what_is_struck_out_is_struck() {
        let text = "a ~~gone _too_~~ b";
        assert_eq!(draw(&Look::dark(), text, &[], None).struck.first(), Some(&(4..14)));
    }
}
