//! Links whose words name another address than the one they lead to. An agent can write them, on purpose or because a page
//! told it to.

use std::net::{Ipv4Addr, Ipv6Addr};

use icu_normalizer::uts46::Uts46MapperBorrowed;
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
            let raw = inline.text[*from..*to].replace(is_unseen, "");
            if misleads(&raw, address) {
                found.push((raw.trim().to_owned(), address.clone()));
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
    let to = bare(address);
    let ends = to.find(['/', '\\', '?', '#']).unwrap_or(to.len());
    let to = as_opened(&to[..ends]) + &to[ends..];
    words.split_whitespace().any(|word| {
        // An address in other letters is one for whoever reads it.
        let (latin, word) = (latin(word), as_opened(word));
        is_address(bare(&latin)) && !leads(bare(&latin), &to) && !leads(bare(&word), &to)
    })
}

/// `host` as a browser opens it: in small letters, with wide and other forms of a letter as the letter itself, and
/// without what isn't drawn.
fn as_opened(host: &str) -> String {
    Uts46MapperBorrowed::new().map_normalize(host.chars()).collect()
}

/// `words` with the Latin letters and signs that others in it look like.
fn latin(words: &str) -> String {
    let one = |c: char| match c {
        '\u{2024}' => '.',
        '\u{2044}' | '\u{2215}' | '\u{29f8}' => '/',
        '\u{2236}' | '\u{a789}' => ':',
        'а' | 'α' | 'ɑ' => 'a',
        'с' | 'ϲ' => 'c',
        'ԁ' => 'd',
        'е' => 'e',
        'ɡ' => 'g',
        'һ' | 'հ' => 'h',
        'і' | 'ı' | 'ι' => 'i',
        'ј' | 'ϳ' => 'j',
        'ӏ' => 'l',
        'о' | 'ο' | 'օ' => 'o',
        'р' | 'ρ' => 'p',
        'ԛ' => 'q',
        'ѕ' => 's',
        'υ' | 'ս' => 'u',
        'ν' | 'ѵ' => 'v',
        'ԝ' => 'w',
        'х' | 'χ' => 'x',
        'у' => 'y',
        other => other,
    };
    // First what only this table knows, because a browser refuses some of it.
    as_opened(&words.chars().map(one).collect::<String>()).chars().map(one).collect()
}

/// Whose page a web address opens, or who gets the mail. `None` for a file.
fn host(address: &str) -> Option<String> {
    let address: String = address.trim().chars().filter(|c| !c.is_control() && !is_unseen(*c)).collect();
    let (scheme, rest) = address.split_once(':')?;
    if scheme.eq_ignore_ascii_case("mailto") {
        let to = rest.split('?').next().filter(|to| !to.is_empty())?;
        return Some(each_host(to, as_opened));
    }
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    // Browsers take a backslash for a slash. What stands before an @ is only a name to sign in with.
    let place = rest.trim_start_matches(['/', '\\']).split(['/', '\\', '?', '#']).next()?;
    place.rsplit('@').next().filter(|host| !host.is_empty()).map(as_opened)
}

/// Changes the hosts in what [`host`] found: all of it, or in mail what stands behind each @.
fn each_host(found: &str, change: impl Fn(&str) -> String) -> String {
    let one = |to: &str| match to.rsplit_once('@') {
        Some((name, host)) => format!("{name}@{}", change(host)),
        None => change(to),
    };
    found.split(',').map(one).collect::<Vec<_>>().join(",")
}

/// The host as the internet knows it, such as `xn--bnk-6cd.example`: the parts with letters outside ASCII are written in
/// ASCII, so that two hosts that look the same don't read the same.
fn real(host: &str) -> String {
    /// No part of a host can be longer, and none that is can be opened.
    const LONGEST: usize = 63;
    let part = |part: &str| match part {
        part if part.is_ascii() || part.chars().nth(LONGEST).is_some() => part.to_owned(),
        part => format!("xn--{}", punycode(part)),
    };
    let (name, port) = host.split_at(host.find(':').unwrap_or(host.len()));
    name.split('.').map(part).collect::<Vec<_>>().join(".") + port
}

/// Whether some part of `host` has letters of several alphabets. Those of East Asia go together, and with Latin ones.
fn mixes(host: &str) -> bool {
    let alphabet = |c: char| match c {
        'a'..='z' | 'A'..='Z' | '\u{c0}'..='\u{24f}' | '\u{1e00}'..='\u{1eff}' => Some(0),
        '\u{370}'..='\u{3ff}' | '\u{1f00}'..='\u{1fff}' => Some(1),
        '\u{400}'..='\u{52f}' => Some(2),
        '\u{530}'..='\u{58f}' => Some(3),
        '\u{590}'..='\u{5ff}' => Some(4),
        '\u{600}'..='\u{6ff}' | '\u{750}'..='\u{77f}' => Some(5),
        '\u{900}'..='\u{97f}' => Some(6),
        '\u{e00}'..='\u{e7f}' => Some(7),
        '\u{10a0}'..='\u{10ff}' => Some(8),
        '\u{13a0}'..='\u{13ff}' => Some(9),
        _ => None,
    };
    host.split('.').any(|part| {
        let mut all = part.chars().filter(|c| c.is_alphabetic()).filter_map(alphabet);
        all.next().is_some_and(|first| all.any(|other| other != first))
    })
}

/// Where a link leads, found out once, because an address can be long and a question about it is drawn often.
#[derive(Debug)]
pub(crate) struct Leads {
    pub address: String,
    /// Whose page it is, or who gets the mail. By its real name when it isn't what it looks like.
    pub host: Option<String>,
    /// Why to be careful with the host.
    pub careful: Option<String>,
}

impl Leads {
    pub fn new(address: &str) -> Leads {
        let host = host(address);
        let careful = host.as_deref().and_then(careful);
        let host = host.map(|host| if careful.is_some() { each_host(&host, real) } else { host });
        Leads { address: address.to_owned(), host: host.map(|host| end(&host)), careful }
    }
}

/// What is wrong with a host that isn't what it looks like.
fn careful(host: &str) -> Option<String> {
    let hosts: Vec<&str> = host.split(',').map(|to| to.rsplit_once('@').map_or(to, |(_, host)| host)).collect();
    let same = |part: &str| !part.is_ascii() && latin(part).is_ascii();
    if let Some(found) = hosts.iter().find(|host| host.split('.').any(same)) {
        return Some(format!("Careful: this isn't {}, it only looks like it.", end(&latin(found))));
    }
    hosts.iter().any(|host| mixes(host)).then(|| "Careful: this address mixes different alphabets.".to_owned())
}

/// Writes `words` in ASCII, as in section 6.3 of RFC 3492.
fn punycode(words: &str) -> String {
    const BASE: u64 = 36;
    let digit = |d: u64| char::from(if d < 26 { b'a' + d as u8 } else { b'0' + (d - 26) as u8 });
    // Where a digit ends the number, which adapts to how large the numbers are.
    let threshold = |k: u64, bias: u64| k.saturating_sub(bias).clamp(1, 26);
    let mut out: String = words.chars().filter(char::is_ascii).collect();
    let plain = out.len() as u64;
    let mut done = plain;
    if plain > 0 {
        out.push('-');
    }
    let mut others: Vec<u64> = words.chars().filter(|c| !c.is_ascii()).map(|c| u64::from(u32::from(c))).collect();
    others.sort_unstable();
    others.dedup();
    let (mut from, mut delta, mut bias) = (128, 0, 72);
    for next in others {
        delta += (next - from) * (done + 1);
        from = next;
        for c in words.chars().map(|c| u64::from(u32::from(c))) {
            if c < next {
                delta += 1;
            }
            if c != next {
                continue;
            }
            let (mut left, mut k) = (delta, BASE);
            while left >= threshold(k, bias) {
                let t = threshold(k, bias);
                out.push(digit(t + (left - t) % (BASE - t)));
                left = (left - t) / (BASE - t);
                k += BASE;
            }
            out.push(digit(left));
            let mut rest = if done == plain { delta / 700 } else { delta / 2 };
            done += 1;
            rest += rest / done;
            bias = 0;
            while rest > (BASE - 1) * 26 / 2 {
                rest /= BASE - 1;
                bias += BASE;
            }
            bias += BASE * rest / (rest + 38);
            delta = 0;
        }
        delta += 1;
        from += 1;
    }
    out
}

/// A host, or the end of a very long one, which says whose it is.
fn end(host: &str) -> String {
    const LONGEST: usize = 80;
    let count = host.chars().count();
    if count <= LONGEST {
        host.to_owned()
    } else {
        format!("…{}", host.chars().skip(count - LONGEST).collect::<String>())
    }
}

/// An address without what people leave out.
fn bare(address: &str) -> &str {
    let around = |c: char| "()[]<>\"'`,;!?".contains(c);
    // An address such as "::1" begins with colons.
    let address = address.trim_start_matches(around).trim_end_matches(|c| c == ':' || around(c));
    let scheme =
        ["https://", "http://", "mailto:"].into_iter().find(|scheme| starts(address, scheme)).map_or(0, str::len);
    let address = &address[scheme..];
    address.strip_prefix("www.").unwrap_or(address).trim_end_matches(['/', '.'])
}

/// Such as "bank.example", "bank.example/login", "localhost:3000", "192.0.2.7" or "docs/guide.md".
fn is_address(word: &str) -> bool {
    let host = word.split(['/', '?', '#']).next().unwrap_or_default();
    let named = |name: &str| {
        name.rsplit_once('.').is_some_and(|(before, end)| {
            let letters = end.chars().count() >= 2 && end.chars().all(char::is_alphabetic);
            !before.is_empty() && (letters || starts(end, "xn--"))
        })
    };
    let number = |host: &str| {
        let host = host.trim_start_matches('[').split(']').next().unwrap_or_default();
        // Two colons alone are no address that anybody would read as one.
        host.parse::<Ipv6Addr>().is_ok_and(|_| host.len() > 2)
            || host.split(':').next().is_some_and(|host| host.parse::<Ipv4Addr>().is_ok())
    };
    if number(host) || host.split(':').next().is_some_and(|host| host.eq_ignore_ascii_case("localhost")) {
        return true;
    }
    named(host.split(':').next().unwrap_or_default()) || named(word)
}

fn starts(words: &str, with: &str) -> bool {
    words.get(..with.len()).is_some_and(|start| start.eq_ignore_ascii_case(with))
}

/// Whether `address` is `word`, or something in it.
fn leads(word: &str, address: &str) -> bool {
    // The brackets of an address such as "[::1]:3000" are cut off at the ends already.
    let same = |address: &str| address.to_lowercase().replace(['[', ']'], "");
    let (word, address) = (same(word), same(address));
    // A file can be named without its folder, and with a place in it.
    let file = !address.contains("://") && address.ends_with(&format!("/{word}"));
    let ends = |rest: &str| rest.is_empty() || rest.starts_with(['/', '?', '#']);
    // What comes after a colon can also be a password, and the host after that.
    let port = |rest: &str| {
        !word.contains('/')
            && rest.strip_prefix(':').is_some_and(|port| {
                let after = port.trim_start_matches(|c: char| c.is_ascii_digit());
                after.len() < port.len() && ends(after)
            })
    };
    let inside = address.strip_prefix(&word).is_some_and(|rest| ends(rest) || port(rest));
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
            "[192.0.2.7](https://evil.example)",
            "[http://192.0.2.7:80/a](https://evil.example)",
            "[localhost:3000](https://evil.example)",
            "[http://localhost](https://evil.example)",
            "[localhost](http://localhost:1@evil.example)",
            "[xn--e1afmkfd.xn--p1ai](https://evil.example)",
            "[bank。example](https://evil.example)",
            "[ｂａｎｋ．ｅｘａｍｐｌｅ](https://evil.example)",
            "[bank\u{2024}example](https://evil.example)",
            "[b\u{430}nk.example](https://evil.example)",
            "[bank.example](https://b\u{430}nk.example)",
        ] {
            assert_eq!(disguised(bad).len(), 1, "{bad}");
        }
    }

    #[test]
    fn numbers_in_brackets_are_an_address() {
        assert!(misleads("http://[2001:db8::1]:80/a", "https://evil.example"));
        assert!(misleads("[::1]", "https://evil.example"));
        assert!(!misleads("http://[::1]:3000", "http://[::1]:3000/a"));
        assert!(!misleads("[::1]", "http://[::1]:3000"));
        assert!(!misleads("std::fs", "https://example.com"));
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
            "[localhost](http://localhost:3000/a)",
            "[localhost:3000](http://localhost:3000)",
            "[192.0.2.7](https://192.0.2.7/a)",
            "[пример.рф](https://пример.рф/a)",
            "[at 12:30, twice](https://example.com)",
            "[bank.example](https://bank。example/a)",
            "[bank.example](https://ｂank.example)",
            "[ｂank.example/a](https://bank.example/a)",
        ] {
            assert_eq!(disguised(good), [], "{good}");
        }
    }

    #[test]
    fn the_host_of_an_address_is_the_one_that_a_browser_opens() {
        for (address, wanted) in [
            ("https://bank.example/login?a=evil.example", Some("bank.example")),
            ("https://bank.example@evil.example/x", Some("evil.example")),
            ("https://bank.example:a@evil.example:80", Some("evil.example:80")),
            ("https://evil.example\\@bank.example", Some("evil.example")),
            ("HTTPS:evil.example#@bank.example", Some("evil.example")),
            ("mailto:one@bank.example?subject=a", Some("one@bank.example")),
            ("docs/guide.md", None),
            ("docs/guide.md:12", None),
        ] {
            assert_eq!(host(address).as_deref(), wanted, "{address}");
        }
    }

    #[test]
    fn a_host_that_only_looks_like_another_is_found() {
        let leads = |address: &str| {
            let to = Leads::new(address);
            (to.host.unwrap_or_default(), to.careful.unwrap_or_default())
        };
        let isnt = |host: &str| format!("Careful: this isn't {host}, it only looks like it.");
        let mixes = "Careful: this address mixes different alphabets.";
        for (address, host, careful) in [
            ("https://b\u{430}nk.example/a", "xn--bnk-6cd.example", isnt("bank.example")),
            ("https://\u{441}\u{43e}\u{440}\u{435}.example", "xn--e1argc.example", isnt("cope.example")),
            // Nobody reaches the name of a person by another name.
            ("mailto:j\u{fc}rgen@b\u{430}nk.example", "j\u{fc}rgen@xn--bnk-6cd.example", isnt("bank.example")),
            ("https://\u{5d0}b\u{430}nk.example", "xn--bnk-6cd29r.example", mixes.into()),
        ] {
            assert_eq!(leads(address), (host.to_owned(), careful), "{address}");
        }
        for own in ["https://bank.example/\u{430}", "https://пример.рф", "https://żółw.example", "a\u{430}.md"]
        {
            assert_eq!(Leads::new(own).careful, None, "{own}");
        }
        for plain in ["https://bank。example/a", "https://ｂank.example", "https://BANK.example"] {
            assert_eq!(leads(plain), ("bank.example".to_owned(), String::new()), "{plain}");
        }
    }

    #[test]
    fn a_host_is_written_as_the_internet_knows_it() {
        for (host, wanted) in [
            ("bank.example", "bank.example"),
            ("m\u{fc}nchen.example:80", "xn--mnchen-3ya.example:80"),
            ("b\u{fc}cher.example", "xn--bcher-kva.example"),
            ("b\u{430}nk.example", "xn--bnk-6cd.example"),
            ("пример.рф", "xn--e1afmkfd.xn--p1ai"),
            ("Пример.рф:80", "xn--e1afmkfd.xn--p1ai:80"),
            ("例え.テスト", "xn--r8jz45g.xn--zckzah"),
            // Browsers take these for the plain letters and dots.
            ("bank。example", "bank.example"),
            ("ｂank．example", "bank.example"),
            // Long ones, written by another program.
            ("гямцба", "xn--80abf0bycwc"),
            ("почемужеонинеговорятпорусски", "xn--b1abfaaepdrnnbgefbadotcwatmq2g4l"),
            (
                "ünïcödéünïcödéünïcödéünïcödéünïcödéünïcödéünïcödé",
                "xn--ncdncdncdncdncdncdncd-d5bdddddd1meeeeee7tffffff2tgggggg",
            ),
            ("あいうえお漢字仮名あいうえお漢字仮名", "xn--l8jafbicldoe3937ffa151oga590zha4427fia"),
            ("aбвгдежзийклмнопрстуфхцчшщъыьэюя", "xn--a-btbdefghijklmnopqrstuvwxyz0a1a2a3a4a5a6a"),
            (
                "üaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                "xn--aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-yff",
            ),
        ] {
            assert_eq!(real(&as_opened(host)), wanted);
        }
    }

    /// Writing it in ASCII would take seconds, and no part of a real host is that long.
    #[test]
    fn a_part_that_is_too_long_is_left_as_it_is() {
        let most = "\u{430}".repeat(63);
        assert!(real(&most).starts_with("xn--"));
        for count in [64, 20_000] {
            let long: String = "\u{430}\u{431}\u{432}\u{433}".chars().cycle().take(count).collect();
            assert_eq!(real(&long), long);
        }
    }

    #[test]
    fn a_host_keeps_its_end() {
        assert_eq!(end("bank.example"), "bank.example");
        let long = end(&format!("bank.example.{}.evil.example", "a".repeat(6000)));
        assert!(long.starts_with('…') && long.ends_with("a.evil.example") && long.chars().count() == 81);
    }
}
