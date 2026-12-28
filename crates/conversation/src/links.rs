//! Links whose words name another address than the one they lead to. An agent can write them, on purpose or because a page
//! told it to.

use rune_kit::markdown::{Block, Inline, parse_cached};

/// The links in `source` that look like an address and lead somewhere else: what they say, and where they lead.
pub(crate) fn disguised(source: &str) -> Vec<(String, String)> {
    // Only these have words of their own, and most messages have none.
    if !source.contains("](") && !source.contains("]:") {
        return Vec::new();
    }
    let mut found = Vec::new();
    parse_cached(source).iter().for_each(|block| look(block, &mut found));
    found
}

fn look(block: &Block, found: &mut Vec<(String, String)>) {
    let mut inline = |inline: &Inline| {
        for (from, to, address) in &inline.links {
            let words = inline.text[*from..*to].replace(is_unseen, "");
            if misleads(&words, address) {
                found.push((words.trim().to_owned(), address.clone()));
            }
        }
    };
    match block {
        Block::Para(text) | Block::Heading(_, text) => inline(text),
        Block::Table(table) => table.head.iter().chain(table.rows.iter().flatten()).for_each(inline),
        Block::List { items, .. } => items.iter().flatten().for_each(|block| look(block, found)),
        Block::Quote(blocks) => blocks.iter().for_each(|block| look(block, found)),
        Block::Code(_) | Block::Rule | Block::Diff(_) | Block::Mermaid(_) | Block::Image { .. } => {}
    }
}

/// Letters that aren't drawn, or only as a narrow gap.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202f}' | '\u{2060}'..='\u{2064}' | '\u{feff}')
}

/// Whether some word looks like an address, and the link doesn't lead there.
fn misleads(words: &str, address: &str) -> bool {
    words.split_whitespace().map(bare).any(|word| is_address(word) && !leads(word, bare(address)))
}

/// An address without what people leave out.
fn bare(address: &str) -> &str {
    let address = address.trim_matches(|c: char| "()[]<>\"'`,;:!?".contains(c));
    let start = |known: &str| address.get(..known.len()).is_some_and(|start| start.eq_ignore_ascii_case(known));
    let scheme = ["https://", "http://", "mailto:"].into_iter().find(|scheme| start(scheme)).map_or(0, str::len);
    let address = &address[scheme..];
    address.strip_prefix("www.").unwrap_or(address).trim_end_matches(['/', '.'])
}

/// Such as "bank.example", "bank.example/login" or "docs/guide.md".
fn is_address(word: &str) -> bool {
    let host = word.split(['/', '?', '#']).next().unwrap_or_default();
    let named = |name: &str| {
        name.rsplit_once('.').is_some_and(|(before, end)| {
            !before.is_empty() && end.chars().count() >= 2 && end.chars().all(char::is_alphabetic)
        })
    };
    named(host.split(':').next().unwrap_or_default()) || named(word)
}

/// Whether `address` is `word`, or something in it.
fn leads(word: &str, address: &str) -> bool {
    let (word, address) = (word.to_lowercase(), address.to_lowercase());
    // A file can be named without its folder, and with a place in it.
    let file = !address.contains("://") && address.ends_with(&format!("/{word}"));
    let inside = address.strip_prefix(&word).is_some_and(|rest| rest.is_empty() || rest.starts_with(['/', '?', '#']));
    inside || file && address.split('/').next().is_some_and(|host| !is_address(host))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_that_names_another_address_is_found() {
        for bad in [
            "[https://bank.example](https://evil.example/x)",
            "[bank.example](https://bank.example.evil.example)",
            "[https://bank.example](https://bank.example@evil.example)",
            "- see **[www.bank.example/login](http://evil.example)**",
            "| a |\n|---|\n| [bank.example](https://evil.example) |",
            "[Sign in at bank.example now](https://evil.example)",
            "[docs/guide.md](docs/other.md)",
            "[guide.md](https://evil.example/guide.md)",
            "[ba\u{200b}nk.example](https://evil.example)",
        ] {
            assert_eq!(disguised(bad).len(), 1, "{bad}");
        }
    }

    #[test]
    fn an_honest_link_is_left_alone() {
        for good in [
            "[the web](https://example.com)",
            "[https://example.com](https://example.com/)",
            "[example.com](https://www.example.com/a?b=c)",
            "[Example.com/a](https://example.com/a#b)",
            "[guide.md](docs/guide.md)",
            "[docs/guide.md](docs/guide.md#lamps)",
            "[version 2.0](https://example.com/2.0)",
            "https://example.com",
            "`[bank.example](https://evil.example)`",
        ] {
            assert_eq!(disguised(good), [], "{good}");
        }
    }
}
