//! Where a link in a PDF really leads. The file can come from anywhere, so what stands on a link proves nothing: the
//! person sees the real address, and is asked when the text names another one.

use crate::wire::{Link, To, Wants};

/// Where an address leads that may be followed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Leads {
    /// To this host on the web. `hides`: the address has something before its host that looks like another one, or the
    /// host has letters that can look like others.
    Web {
        host: String,
        hides: bool,
    },
    Mail,
    /// To a file of the project.
    File,
}

/// Where `address` leads in something that is in `in_file`, or `None` when it isn't followed.
pub fn leads(address: &str, in_file: &str) -> Option<Leads> {
    // Programs disagree on what these mean, and some turn the text around them.
    let odd = |c: char| {
        c.is_control()
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    if address.is_empty() || address.contains(odd) || address.trim() != address {
        return None;
    }
    let scheme = address.split_once(':').map(|(scheme, rest)| (scheme.to_ascii_lowercase(), rest));
    match scheme {
        Some((scheme, rest)) if scheme == "http" || scheme == "https" => {
            let (host, hides) = host(rest.strip_prefix("//")?)?;
            Some(Leads::Web { host, hides })
        }
        Some((scheme, to)) if scheme == "mailto" => (!to.is_empty()).then_some(Leads::Mail),
        Some(_) => None,
        None => stays(address, in_file).then_some(Leads::File),
    }
}

/// The host of what comes after `https://`, and whether it is easily taken for another.
fn host(rest: &str) -> Option<(String, bool)> {
    // Browsers take a backslash for a slash.
    let authority = rest.split(['/', '\\', '?', '#']).next()?;
    let (before, host) = authority.rsplit_once('@').map_or((None, authority), |(before, host)| (Some(before), host));
    let host = match host.rsplit_once(':') {
        Some((host, port)) if port.bytes().all(|byte| byte.is_ascii_digit()) => host,
        _ => host,
    };
    let host = host.trim_end_matches('.').to_lowercase();
    let good = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':');
    if host.is_empty() || !host.chars().all(good) {
        return None;
    }
    let hides = before.is_some() || !host.is_ascii() || host.split('.').any(|part| part.starts_with("xn--"));
    Some((host, hides))
}

/// Whether the path `to`, as it stands in the file `in_file` of the project, stays in the project.
fn stays(to: &str, in_file: &str) -> bool {
    let path = to.split(['#', '?']).next().unwrap_or_default();
    // What `%2e%2e%2f` stands for counts too.
    let Some(path) = decoded(path) else { return false };
    if path.starts_with(['/', '~']) || path.contains(['\\', ':', '\0']) {
        return false;
    }
    let folders = in_file.split('/').filter(|part| !part.is_empty()).count().saturating_sub(1);
    let left = path.split('/').try_fold(folders, |deep, part| match part {
        "" | "." => Some(deep),
        ".." => deep.checked_sub(1),
        _ => Some(deep + 1),
    });
    left.is_some()
}

/// A host, or the end of a very long one, which says whose it is. The same rule holds in the chat.
fn end(host: &str) -> String {
    const LONGEST: usize = 80;
    let count = host.chars().count();
    let last = || host.chars().skip(count - LONGEST).collect::<String>();
    if count <= LONGEST { host.to_owned() } else { format!("…{}", last()) }
}

fn decoded(path: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(path.len());
    let mut rest = path.bytes();
    while let Some(byte) = rest.next() {
        let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
        bytes.push(if byte == b'%' { (digit(rest.next())? * 16 + digit(rest.next())?) as u8 } else { byte });
    }
    String::from_utf8(bytes).ok()
}

/// The host that `words` seem to name, when they look like an address.
fn named(words: &str) -> Option<String> {
    words.split_whitespace().find_map(|word| {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric());
        let lower = word.to_lowercase();
        let rest = ["https://", "http://"].iter().find_map(|scheme| lower.strip_prefix(scheme));
        // One with an @ and no scheme is an address of mail.
        if rest.is_none() && word.contains('@') {
            return None;
        }
        let (host, _) = host(rest.unwrap_or(&lower))?;
        // "handbook.pdf" and "3.14" look like hosts too, so without a scheme it needs one of the common ends or "www.".
        let ends =
            ["com", "org", "net", "eu", "pl", "de", "uk", "fr", "io", "dev", "app", "gov", "edu", "info", "bank"];
        let common = host.rsplit_once('.').is_some_and(|(_, end)| ends.contains(&end));
        (rest.is_some() || common || host.starts_with("www.")).then_some(host)
    })
}

/// What to ask before a link is followed, unless it leads where it seems to.
pub fn doubt(words: &str, leads: &Leads) -> Option<String> {
    let bare = |host: &str| host.strip_prefix("www.").unwrap_or(host).to_owned();
    let named = named(words);
    match (leads, named) {
        (Leads::Web { host, .. }, Some(named)) if bare(&named) != bare(host) => {
            Some(format!("The text says {}, but this link leads to {}.", end(&named), end(host)))
        }
        (Leads::Web { host, hides: true }, _) => {
            Some(format!("This address is written so that it can be taken for another. It leads to {}.", end(host)))
        }
        (Leads::Web { .. }, _) => None,
        (Leads::Mail, Some(named)) => Some(format!("The text says {}, but this link writes a mail.", end(&named))),
        (Leads::File, Some(named)) => Some(format!("The text says {}, but this link leads to a file.", end(&named))),
        (Leads::Mail | Leads::File, None) => None,
    }
}

pub fn wants(what: Wants) -> &'static str {
    match what {
        Wants::File => "open another file",
        Wants::Command => "use a command of a PDF program",
        Wants::Play => "play something",
        Wants::Layer => "show or hide a layer",
        Wants::Script => "run a script",
        Wants::Form => "send a form",
        Wants::Program => "start a program",
        Wants::Model => "turn a 3D model",
    }
}

/// Where a link leads, in words: the host first, because the rest of an address can be made to look like one.
pub fn target(to: &To) -> String {
    let (host, address) = parts(to);
    [Some(host), address].into_iter().flatten().collect::<Vec<_>>().join("  ·  ")
}

/// The same in two: what has to be seen whole, or else its end, and the address when that says more.
pub fn parts(to: &To) -> (String, Option<String>) {
    let words = match to {
        To::Page { page, .. } => format!("Page {}", page.saturating_add(1)),
        To::Before => "The page before".into(),
        To::Next => "The next page".into(),
        To::First => "The first page".into(),
        To::Last => "The last page".into(),
        To::Back => "Back".into(),
        To::Forward => "Forward".into(),
        To::Address(address) => match leads(address, "") {
            Some(Leads::Web { host, .. }) => return (end(&host), Some(address.clone())),
            // What it is made of can't be seen otherwise.
            _ => address.escape_debug().to_string(),
        },
        To::Other(what) => format!("Wants to {}, which isn't done here", wants(*what)),
    };
    (words, None)
}

/// What a screen reader says about a link.
pub fn says(link: &Link) -> String {
    format!("{}, leads to: {}", link.words, target(&link.to))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn web(host: &str, hides: bool) -> Option<Leads> {
        Some(Leads::Web { host: host.into(), hides })
    }

    #[test]
    fn an_address_leads_to_its_real_host() {
        for (address, wanted) in [
            ("https://bank.example", web("bank.example", false)),
            ("HTTPS://Bank.Example:8443/a@b?c#d", web("bank.example", false)),
            ("https://bank.example@evil.example/", web("evil.example", true)),
            ("https://bank.example:pass@evil.example/", web("evil.example", true)),
            // Browsers go to evil.example.
            (r"https://evil.example\@bank.example/", web("evil.example", false)),
            ("https://bank.example.evil.example/", web("bank.example.evil.example", false)),
            ("https://b\u{430}nk.example/", web("b\u{430}nk.example", true)),
            ("https://xn--bnk-7cd.example/", web("xn--bnk-7cd.example", true)),
            ("http://[::1]:80/", web("[::1]", false)),
            ("mailto:keeper@example.org", Some(Leads::Mail)),
        ] {
            assert_eq!(leads(address, "docs/a.pdf"), wanted, "{address}");
        }
    }

    #[test]
    fn what_could_do_harm_is_refused() {
        for address in [
            "",
            " https://example.org",
            "file:///etc/passwd",
            "FILE:docs/a.md",
            "javascript:alert(1)",
            "java\nscript:alert(1)",
            "data:text/html,hi",
            "vbscript:x",
            "//evil.example/share",
            r"\\evil.example\share",
            "/etc/passwd",
            "~/.ssh/id_rsa",
            "../../secrets.md",
            "%2e%2e/%2e%2e/secrets.md",
            "notes/../../../secrets.md",
            r"..\..\secrets.md",
            "C:/windows/system.ini",
            "https:example.org",
            "https://",
            "https:///path",
            "https://exam ple.org/",
            "https://example.org/\u{202e}fdp.exe",
        ] {
            assert_eq!(leads(address, "docs/a.pdf"), None, "{address:?}");
        }
    }

    #[test]
    fn files_of_the_project_are_followed() {
        for path in ["rooms.md", "../README.md", "a/../b.md#L3", "drawings/lamp%20room.svg"] {
            assert_eq!(leads(path, "docs/a.pdf"), Some(Leads::File), "{path}");
        }
        assert_eq!(leads("../README.md", "a.pdf"), None);
    }

    #[test]
    fn a_text_that_names_another_address_is_doubted() {
        let evil = |hides| Leads::Web { host: "evil.example".into(), hides };
        for words in ["https://bank.example", "Go to www.bank.com now", "(bank.com/login)", "HTTPS://BANK.EXAMPLE/x"] {
            assert!(doubt(words, &evil(false)).is_some(), "{words}");
        }
        for words in ["The tide tables", "handbook.pdf", "see 3.14", "https://evil.example/a", "www.evil.example", ""] {
            assert_eq!(doubt(words, &evil(false)), None, "{words}");
        }
        assert!(doubt("The tide tables", &evil(true)).is_some());
        assert!(doubt("https://bank.example", &Leads::File).is_some());
        assert_eq!(doubt("keeper@example.org", &Leads::Mail), None);
    }

    #[test]
    fn the_host_is_said_first() {
        let to = To::Address("https://bank.example@evil.example/".into());
        assert!(target(&to).starts_with("evil.example "));
        let long = format!("https://bank.example.{}.evil.example/", "a".repeat(300));
        let shown = target(&To::Address(long.clone()));
        let host = shown.split("  ·  ").next().unwrap();
        assert!(host.ends_with(".evil.example") && host.starts_with('…') && host.chars().count() == 81, "{host}");
        let asked = doubt("https://bank.example", &leads(&long, "").unwrap()).unwrap();
        assert!(asked.ends_with("a.evil.example."), "{asked}");
        assert!(target(&To::Address("a\u{202e}b".into())).contains("202e"));
    }
}
