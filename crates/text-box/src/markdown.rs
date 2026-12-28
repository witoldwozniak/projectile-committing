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
}

/// `caret` is what is selected, or `None` while the text box doesn't have the keyboard.
pub fn draw(look: &Look, text: &str, caret: Option<(usize, usize)>) -> Drawn {
    let mut drawn = Drawn::default();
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
        inline(&mut drawn, look, text, words..end, style, caret);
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

/// Draws what stands in `range`, with `style` from what is around it.
fn inline(
    drawn: &mut Drawn,
    look: &Look,
    text: &str,
    range: Range<usize>,
    style: Style,
    caret: Option<(usize, usize)>,
) {
    let (mut at, mut plain) = (range.start, range.start);
    while at < range.end {
        let rest = &text[at..range.end];
        let Some(piece) = piece(text, at, range.end) else {
            // A sign after a backslash is only itself.
            let mut chars = rest.chars();
            let first = chars.next().expect("the rest isn't empty");
            at += first.len_utf8();
            at += if first == '\\' { chars.next().map_or(0, char::len_utf8) } else { 0 };
            continue;
        };
        drawn.spans.extend(style.span(look, plain..at));
        let (whole, inner) = (at..piece.end, at + piece.before..piece.end - piece.after);
        let signs = [whole.start..inner.start, inner.end..whole.end];
        if caret.is_some_and(|(from, to)| from <= whole.end && whole.start <= to) {
            drawn.spans.extend(signs.map(|sign| Span::new(sign.start, sign.end).color(look.muted)));
        } else {
            drawn.hidden.extend(signs);
        }
        match piece.kind {
            Kind::Code => {
                let mut span = Span::new(inner.start, inner.end).mono();
                (span.bg, span.bg_pad) = (Some(look.selected), 2.0);
                drawn.spans.push(span);
            }
            Kind::Link => {
                let mut span = Span::new(inner.start, inner.end).color(look.link);
                span.underline = Some(look.link);
                drawn.spans.push(span);
            }
            Kind::Bold => inline(drawn, look, text, inner, Style { bold: true, ..style }, caret),
            Kind::Italic => inline(drawn, look, text, inner, Style { italic: true, ..style }, caret),
            Kind::Struck => inline(drawn, look, text, inner, Style { struck: true, ..style }, caret),
        }
        (at, plain) = (piece.end, piece.end);
    }
    drawn.spans.extend(style.span(look, plain..range.end));
}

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

/// The piece that starts at `at` and ends before `end`, when one does.
fn piece(text: &str, at: usize, end: usize) -> Option<Piece> {
    let rest = &text[at..end];
    let around = |kind: Kind, sign: &str| {
        let inner = rest.strip_prefix(sign)?;
        let last = sign.chars().next().expect("no sign is empty");
        // The signs hug the words, and one that is doubled is another sign.
        if inner.starts_with([' ', last]) {
            return None;
        }
        let mut from = 0;
        while let Some(found) = inner[from..].find(sign).map(|found| found + from) {
            let doubled = inner[found + sign.len()..].starts_with(last) && !matches!(kind, Kind::Code);
            if found > 0 && !inner[..found].ends_with([' ', '\\']) && !doubled {
                return Some(Piece { kind, before: sign.len(), after: sign.len(), end: at + found + 2 * sign.len() });
            }
            from = found + sign.len() + inner[found + sign.len()..].bytes().take_while(|b| *b == last as u8).count();
        }
        None
    };
    // An underscore inside a name, such as snake_case, isn't one.
    let begins = !text[..at].ends_with(char::is_alphanumeric);
    let word_ends = |piece: &Piece| !text[piece.end..end].starts_with(char::is_alphanumeric);
    match rest.chars().next()? {
        '`' => around(Kind::Code, "`"),
        '*' => around(Kind::Bold, "**").or_else(|| around(Kind::Italic, "*")),
        '_' if begins => around(Kind::Bold, "__").or_else(|| around(Kind::Italic, "_")).filter(word_ends),
        '~' => around(Kind::Struck, "~~"),
        '[' => {
            let words = rest.find("](").filter(|words| *words > 1)?;
            let address = &rest[words + 2..];
            let close = address.find(')').filter(|close| *close > 0 && !address[..*close].contains([' ', '[']))?;
            Some(Piece { kind: Kind::Link, before: 1, after: close + 3, end: at + words + close + 3 })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left of `text` when what is hidden isn't drawn.
    fn seen(text: &str, caret: Option<(usize, usize)>) -> String {
        let mut left = text.to_owned();
        let hidden = draw(&Look::dark(), text, caret).hidden;
        hidden.into_iter().rev().for_each(|range| left.replace_range(range, ""));
        left
    }

    fn styled(text: &str, words: &str) -> Span {
        let at = text.find(words).unwrap() as u32;
        let spans = draw(&Look::dark(), text, None).spans;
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
                let drawn = draw(&Look::dark(), &text, caret);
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
}
