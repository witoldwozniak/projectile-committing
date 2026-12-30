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

/// `source` as it is drawn: without marks that pile up on a letter, with no quote deeper than there is room for, and with
/// gaps that nobody sees in endless rows of emoji.
pub(crate) fn within(source: &str) -> Cow<'_, str> {
    [look::unpiled, shallow, gapped].into_iter().fold(Cow::Borrowed(source), |source, bound| match source {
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
    if !source.lines().any(|line| quotes(line).0 > DEEPEST) {
        return Cow::Borrowed(source);
    }
    // In code these signs are what somebody wrote, such as the marks of a merge.
    let mut code: Option<&str> = None;
    let line = |line| {
        let (depth, said) = quotes(line);
        let fence = ["```", "~~~"].into_iter().find(|fence| said.trim_start().starts_with(fence));
        let was = code;
        code = match (code, fence) {
            (None, fence) => fence,
            (Some(open), Some(fence)) if open == fence => None,
            (open, _) => open,
        };
        if was.is_some() && code.is_some() || depth <= DEEPEST {
            return Cow::Borrowed(line);
        }
        Cow::Owned("> ".repeat(DEEPEST) + said)
    };
    Cow::Owned(source.split_inclusive('\n').map(line).collect())
}

/// How many quotes `line` stands in, and what it says there.
fn quotes(line: &str) -> (usize, &str) {
    let (mut depth, mut said) = (0, line);
    // Four spaces would begin code.
    while let Some(inner) = said.trim_start_matches(' ').strip_prefix('>').filter(|_| !said.starts_with("    ")) {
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
    fn endless_joined_emoji_get_gaps_between_them_and_nothing_else_does() {
        for one in ["👩‍👩‍👧‍👦", "🇵🇱", "👦🏽", "❤\u{fe0f}‍🔥", "👩‍👩‍👧‍👦🏽🇵🇱😂"]
        {
            for around in ["", "a", "🇵🇱"] {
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
