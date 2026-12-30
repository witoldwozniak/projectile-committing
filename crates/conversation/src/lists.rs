//! Lists in what somebody writes, with none deeper than there is room for.

use std::borrow::Cow;

use crate::bounds::{DEEPEST, Fence, codes};

/// An item of a list, in columns.
struct Item {
    /// Where its sign is drawn.
    sign: usize,
    /// Where its words begin.
    words: usize,
    /// How much further left they are drawn.
    left: usize,
}

/// `source` with the items of lists that are too deep beside those of the deepest list that there is room for.
pub(crate) fn level(source: &str) -> Cow<'_, str> {
    let is_deep = |line: &str| {
        let (indent, said) = indented(line);
        (indent >= 2 * DEEPEST || signs(said) > DEEPEST) && sign(said).is_some()
    };
    if !source.lines().any(is_deep) {
        return Cow::Borrowed(source);
    }
    let mut items: Vec<Item> = Vec::new();
    let mut code: Option<Fence> = None;
    let mut drawn = String::with_capacity(source.len());
    for line in source.split_inclusive('\n') {
        let (indent, said) = indented(line);
        if said.trim().is_empty() {
            drawn.push_str(line);
            continue;
        }
        let known = items.len();
        while items.last().is_some_and(|item| item.words > indent) {
            items.pop();
        }
        // Code also ends with the item that it stands in.
        if let Some(fence) = code.take().filter(|_| known == items.len()) {
            code = (!fence.ends(said)).then_some(fence);
            goes_on(&mut drawn, indent, items.last(), said);
            continue;
        }
        let (mut at, mut rest, mut begun) = (indent, said, false);
        let begins = items.last().map_or(0, |item| item.words);
        // Four columns more would be code, and a line of only such signs is a line across.
        while (begun || at < begins + 4)
            && !is_rule(said)
            && let Some(long) = sign(rest)
        {
            let gap = indented(&rest[long..]).0;
            let words = at + long + if (1..=4).contains(&gap) { gap } else { 1 };
            let deepest = items.get(DEEPEST - 1).map(|item| (item.sign, item.words - item.left));
            if let Some((_, drawn_at)) = deepest.filter(|_| begun) {
                // In the same line, the sign only goes.
                items.push(Item { sign: 0, words, left: words - drawn_at });
            } else {
                let sign = deepest.map_or(at - items.last().map_or(0, |item| item.left), |(sign, _)| sign);
                if !begun {
                    spaces(&mut drawn, sign);
                }
                drawn.push_str(&rest[..long]);
                spaces(&mut drawn, words - at - long);
                items.push(Item { sign, words, left: at - sign });
            }
            (begun, at) = (true, words);
            rest = rest[long..].trim_start_matches([' ', '\t']);
            // With a wider gap, the words are code.
            if gap > 4 {
                spaces(&mut drawn, gap - 1);
                break;
            }
        }
        code = Fence::begins(0, rest);
        if begun {
            drawn.push_str(rest);
        } else {
            goes_on(&mut drawn, indent, items.last(), said);
        }
    }
    // Markdown has more rules than these. Better lists without room than code that nobody wrote.
    if codes(source) == codes(&drawn) { Cow::Owned(drawn) } else { Cow::Borrowed(source) }
}

/// Writes a line that `item` goes on with.
fn goes_on(drawn: &mut String, indent: usize, item: Option<&Item>, said: &str) {
    spaces(drawn, indent - item.map_or(0, |item| item.left));
    drawn.push_str(said);
}

fn spaces(drawn: &mut String, count: usize) {
    drawn.extend(std::iter::repeat_n(' ', count));
}

/// How many columns stand before the words of `line`, and those.
fn indented(line: &str) -> (usize, &str) {
    let said = line.trim_start_matches([' ', '\t']);
    let gap = line[..line.len() - said.len()].chars();
    (gap.fold(0, |at, one| if one == '\t' { at / 4 * 4 + 4 } else { at + 1 }), said)
}

/// How long the sign of an item is that `said` begins with.
fn sign(said: &str) -> Option<usize> {
    let digits = said.bytes().take_while(u8::is_ascii_digit).count();
    let ends = if digits == 0 { "-*+" } else { ".)" };
    let long = digits + 1;
    let is_sign = digits <= 9 && said[digits..].starts_with(|one| ends.contains(one));
    (is_sign && (said.len() == long || said[long..].starts_with([' ', '\t', '\r', '\n']))).then_some(long)
}

/// How many items begin in this one line.
fn signs(mut said: &str) -> usize {
    let mut count = 0;
    while let Some(long) = sign(said) {
        said = said[long..].trim_start_matches([' ', '\t']);
        count += 1;
    }
    count
}

fn is_rule(said: &str) -> bool {
    let mut signs = said.chars().filter(|one| !one.is_whitespace());
    let first = signs.next().filter(|one| "-*".contains(*one));
    first.is_some_and(|first| said.matches(first).count() >= 3 && signs.all(|one| one == first))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bounds::within;
    use rune_kit::markdown::{Block, parse_cached};

    /// How deep the lists in `source` go, and all words in it.
    fn lists(source: &str) -> (usize, String) {
        fn look(blocks: &[Block], deep: usize, found: &mut (usize, String)) {
            for block in blocks {
                match block {
                    Block::List { items, .. } => {
                        found.0 = found.0.max(deep + 1);
                        items.iter().for_each(|item| look(item, deep + 1, found));
                    }
                    Block::Para(words) => found.1 += &format!("{} ", words.text),
                    Block::Code(code) => found.1 += &format!("[{code}] "),
                    Block::Quote(blocks) => look(blocks, deep, found),
                    _ => {}
                }
            }
        }
        let mut found = (0, String::new());
        look(&parse_cached(source), 0, &mut found);
        found
    }

    #[test]
    fn lists_go_only_as_deep_as_there_is_room() {
        let nested = |sign: &str, step: usize, deep: usize| -> String {
            (0..deep).map(|at| format!("{}{sign} level {at}\n", " ".repeat(at * step))).collect()
        };
        let ind = " ".repeat(40);
        for text in [
            nested("-", 2, 30),
            nested("1.", 3, 30),
            nested("*", 4, 12),
            format!("{}- back\n\nAnd on.", nested("-", 2, 30)),
            format!("{}\n{ind}more words\n", nested("-", 2, 20)),
            format!("{}\n{ind}```rs\n{ind}  let a = 1;\n{ind}```\n", nested("-", 2, 20)),
            format!("{}words", "- ".repeat(40)),
            (0..14).map(|at| format!("{}- level {at}\n", "\t".repeat(at))).collect(),
        ] {
            let ((deep, said), (now, still)) = (lists(&text), lists(&within(&text)));
            assert!(deep > DEEPEST && now == DEEPEST, "{deep} became {now}:\n{}", within(&text));
            assert_eq!(still, said, "{}", within(&text));
        }
        for same in [
            nested("-", 2, DEEPEST),
            format!("```\n{}```", nested("-", 2, 30)),
            "- - - - - - - - - -".into(),
            format!("Words\n{}- no item", " ".repeat(20)),
        ] {
            assert_eq!(lists(&within(&same)), lists(&same), "{}", within(&same));
        }
    }
}
