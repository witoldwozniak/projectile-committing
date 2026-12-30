//! Bounds for what somebody writes, so that all of it can be read and none of it covers something else.

use std::borrow::Cow;

use rune_kit::markdown::{Block, parse_cached};

/// How many cells of a table Rune draws before it only says how many more rows there are.
const CELLS: usize = 4096;
/// With fewer rows than this, Rune draws all of a table at once in either way.
const ROWS: usize = 32;

/// How deep quotes are drawn inside of each other. Each one takes some of the width.
const DEEPEST: usize = 6;

/// How many joined emoji stand together without a gap. The time to draw them grows with the square of their number.
const JOINED: usize = 100;

/// `source` as it is drawn: like [`plain`], and with no quote deeper than there is room for.
pub(crate) fn within(source: &str) -> Cow<'_, str> {
    bounded_by(&[look::unpiled, shallow, gapped], source)
}

/// Words that aren't Markdown as they are drawn: without marks that pile up on a letter, and with gaps that nobody sees in
/// endless rows of emoji.
pub(crate) fn plain(source: &str) -> String {
    bounded_by(&[look::unpiled, gapped], source).into_owned()
}

fn bounded_by<'a>(bounds: &[for<'b> fn(&'b str) -> Cow<'b, str>], source: &'a str) -> Cow<'a, str> {
    bounds.iter().fold(Cow::Borrowed(source), |source, bound| match source {
        Cow::Borrowed(source) => bound(source),
        Cow::Owned(source) => Cow::Owned(bound(&source).into_owned()),
    })
}

fn gapped(source: &str) -> Cow<'_, str> {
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

fn shallow(source: &str) -> Cow<'_, str> {
    if !source.lines().any(|line| quotes(line, usize::MAX).0 > DEEPEST) {
        return Cow::Borrowed(source);
    }
    // In code these signs are what somebody wrote, such as the marks of a merge.
    let mut code: Option<Fence> = None;
    let line = |line| {
        if let Some(fence) = &code {
            let (depth, said) = quotes(line, fence.depth);
            // Code also ends with the quote that it stands in.
            if depth == fence.depth {
                if fence.ends(said) {
                    code = None;
                }
                return bounded(line, depth, said);
            }
        }
        let (depth, said) = quotes(line, usize::MAX);
        code = Fence::begins(depth, said);
        bounded(line, depth, said)
    };
    let drawn: String = source.split_inclusive('\n').map(line).collect();
    // Markdown has more rules than these. Better lines without room than code that nobody wrote.
    if codes(source) == codes(&drawn) { Cow::Owned(drawn) } else { Cow::Borrowed(source) }
}

/// All code in `source`, as the parser reads it.
fn codes(source: &str) -> Vec<String> {
    fn find(blocks: &[Block], found: &mut Vec<String>) {
        for block in blocks {
            match block {
                Block::Code(code) | Block::Diff(code) => found.push(code.clone()),
                Block::Mermaid(_) => found.push(format!("{block:?}")),
                Block::List { items, .. } => items.iter().for_each(|item| find(item, found)),
                Block::Quote(blocks) => find(blocks, found),
                Block::Para(_) | Block::Heading(..) | Block::Rule | Block::Table(_) | Block::Image { .. } => {}
            }
        }
    }
    let mut found = Vec::new();
    find(&parse_cached(source), &mut found);
    found
}

/// `line`, which says `said` in `depth` quotes, with no more of them than there is room for.
fn bounded<'a>(line: &'a str, depth: usize, said: &str) -> Cow<'a, str> {
    if depth <= DEEPEST { Cow::Borrowed(line) } else { Cow::Owned("> ".repeat(DEEPEST) + said) }
}

/// The line that code begins with.
struct Fence {
    /// How many quotes it stands in.
    depth: usize,
    sign: char,
    count: usize,
}

impl Fence {
    fn begins(depth: usize, said: &str) -> Option<Fence> {
        // It can be the first line of an item of a list.
        let marker = |one: char| one.is_ascii_digit() || " -*+.)".contains(one);
        let said = said.trim_start_matches(marker);
        let sign = said.chars().next().filter(|sign| "`~".contains(*sign))?;
        let about = said.trim_start_matches(sign);
        let count = said.len() - about.len();
        // With such a sign behind them, they are code within a line.
        (count >= 3 && !(sign == '`' && about.contains('`'))).then_some(Fence { depth, sign, count })
    }

    /// Whether code that begins with this ends with `said`: at least as many signs, and nothing behind them.
    fn ends(&self, said: &str) -> bool {
        let said = said.trim();
        said.len() >= self.count && said.chars().all(|sign| sign == self.sign)
    }
}

/// How many quotes `line` stands in, up to `most`, and what it says there.
fn quotes(line: &str, most: usize) -> (usize, &str) {
    let (mut depth, mut said) = (0, line);
    // Four spaces would begin code.
    while depth < most
        && !said.starts_with("    ")
        && let Some(inner) = said.trim_start_matches(' ').strip_prefix('>')
    {
        (depth, said) = (depth + 1, inner.strip_prefix(' ').unwrap_or(inner));
    }
    (depth, said)
}

/// Whether some table in `source` would lose its last rows.
pub(crate) fn is_cut(source: &str) -> bool {
    // Most messages have no table, or a short one.
    source.contains('|') && source.lines().count() > ROWS && parse_cached(source).iter().any(is_long)
}

fn is_long(block: &Block) -> bool {
    match block {
        Block::Table(table) => table.rows.len() > ROWS && table.rows.len() * table.head.len() > CELLS,
        Block::List { items, .. } => items.iter().flatten().any(is_long),
        Block::Quote(blocks) => blocks.iter().any(is_long),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_go_only_as_deep_as_there_is_room() {
        for (deep, drawn) in [
            (format!("{} words\nmore", ">".repeat(60)), format!("{}words\nmore", "> ".repeat(DEEPEST))),
            (format!("{}words", "> ".repeat(60)), format!("{}words", "> ".repeat(DEEPEST))),
            (format!("a\n\n   {}\n\nb", ">".repeat(9)), format!("a\n\n{}\n\nb", "> ".repeat(DEEPEST))),
        ] {
            assert_eq!(within(&deep), drawn);
        }
        let merge = format!("{} theirs", ">".repeat(9));
        for same in [
            format!("{}words", "> ".repeat(DEEPEST)),
            format!("```\n{merge}\n```"),
            format!("> ~~~\n> ```\n> {merge}\n> ~~~"),
            format!("    {merge}"),
            "a > b >> c >>>>>>>> d".into(),
        ] {
            assert_eq!(within(&same), same);
        }
        // After the code they are quotes again.
        assert_eq!(
            within(&format!("```\n{merge}\n```\n{merge}")),
            format!("```\n{merge}\n```\n{}theirs", "> ".repeat(DEEPEST))
        );
    }
    #[test]
    fn code_reads_as_it_was_written() {
        let merge = ">>>>>>>>> theirs";
        for text in [
            format!("````md\n```\n{merge}\n```\n{merge}\n````"),
            format!("```\na\n``` not an end\n{merge}\n```"),
            format!("- ```\n  {merge}\n  ```"),
            format!("> ```\n> > ```\n> {merge}\n> ```"),
        ] {
            assert_eq!(within(&text), text);
        }
        let parts = [
            "```",
            "````",
            "~~~",
            "``` rs",
            "``` a ```",
            "```diff",
            "```mermaid",
            "> ",
            ">",
            ">>>>>>>>> ",
            "- ",
            "1. ",
            "  ",
            "    ",
            "words",
            "",
        ];
        let mut seed = 7_u64;
        let mut any = |most: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % most
        };
        let mut bounded = 0;
        for _ in 0..20_000 {
            let lines = (0..2 + any(7)).map(|_| (0..1 + any(3)).map(|_| parts[any(parts.len())]).collect::<String>());
            let text = lines.collect::<Vec<_>>().join("\n");
            let drawn = within(&text);
            assert_eq!(codes(&drawn), codes(&text), "{text}\n\nis drawn as\n\n{drawn}");
            bounded += usize::from(drawn != text);
        }
        assert!(bounded > 1000, "only {bounded} were too deep");
    }

    #[test]
    fn endless_joined_emoji_get_gaps_between_them_and_nothing_else_does() {
        for one in ["👩‍👩‍👧‍👦", "🇵🇱", "👦🏽", "❤\u{fe0f}‍🔥", "👩‍👩‍👧‍👦🏽🇵🇱😂"]
        {
            // With a skin tone before it, the hundredth sign is in the middle of a flag.
            for around in ["", "a", "🇵🇱", "👦🏽"] {
                let row = around.to_owned() + &one.repeat(1000);
                let drawn = within(&row);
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
            assert_eq!(within(&same), same);
        }
    }
}
