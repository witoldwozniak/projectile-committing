//! Where the phone finds this program, and what of a request shows that it came from our own page. A browser says in
//! `Host` and `Origin` which page asks, and no page can change that.

use std::net::SocketAddr;

/// An address that a phone opens, such as `https://computer.example.ts.net/committing/`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    /// The scheme and the host, as a browser sends it in `Origin`.
    pub origin: String,
    host: String,
    /// The folder of the page, with a slash at both ends.
    pub path: String,
}

fn is_loopback(host: &str) -> bool {
    let name = match host.rsplit_once(':') {
        Some((name, port)) if !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()) => name,
        _ => host,
    };
    ["127.0.0.1", "localhost", "[::1]"].contains(&name)
}

impl Address {
    pub fn parse(text: &str) -> Result<Address, String> {
        let wrong = |why: &str| format!("{text} can't be the phone's address: {why}");
        let text_lower = text.to_ascii_lowercase();
        let (scheme, rest) = text_lower.split_once("://").ok_or_else(|| wrong("it has to start with https://."))?;
        let (host, _) = rest.split_once('/').unwrap_or((rest, ""));
        // A path keeps its capital letters.
        let path = &text[scheme.len() + 3 + host.len()..];
        if !(scheme == "https" || scheme == "http" && is_loopback(host)) {
            return Err(wrong("it has to start with https://, because everything on the way could read it otherwise."));
        }
        let plain = |byte: u8, signs: &[u8]| byte.is_ascii_alphanumeric() || signs.contains(&byte);
        if host.is_empty() || !host.bytes().all(|byte| plain(byte, b".-:[]")) {
            return Err(wrong("the name of the computer isn't one."));
        }
        if !path.bytes().all(|byte| plain(byte, b"/-_.~")) || path.contains("..") || path.contains("//") {
            return Err(wrong("the path may only have letters, digits and - _ . ~ in it."));
        }
        // A browser leaves out the port that belongs to the scheme.
        let host = host.strip_suffix(if scheme == "https" { ":443" } else { ":80" }).unwrap_or(host);
        let path = format!("/{}/", path.trim_matches('/')).replace("//", "/");
        Ok(Address { origin: format!("{scheme}://{host}"), host: host.to_owned(), path })
    }

    pub fn url(&self) -> String {
        format!("{}{}", self.origin, self.path)
    }
}

/// Every address that this program answers under.
pub struct Addresses {
    /// Those that were named, then its own on this computer.
    all: Vec<Address>,
}

impl Addresses {
    pub fn new(named: Vec<Address>, listens: SocketAddr) -> Result<Addresses, String> {
        let own = ["127.0.0.1", "localhost"].map(|name| {
            let host = format!("{name}:{}", listens.port());
            Address { origin: format!("http://{host}"), host, path: "/".into() }
        });
        let all: Vec<Address> = named.into_iter().chain(own).collect();
        for (at, address) in all.iter().enumerate() {
            if all[..at].iter().any(|other| other.origin == address.origin) {
                return Err(format!("{} is there twice.", address.origin));
            }
        }
        Ok(Addresses { all })
    }

    /// The one to open on the phone.
    pub fn first(&self) -> &Address {
        &self.all[0]
    }

    /// Whether a request with this `Host` is meant for us. Another website can point its own name at 127.0.0.1, and
    /// then the browser counts it as that website. A server in front may put in the address that it calls us by.
    pub fn answers(&self, host: &str) -> bool {
        let host = host.to_ascii_lowercase();
        is_loopback(&host) || self.all.iter().any(|address| address.host == host)
    }

    /// The address whose page sent this `Origin`.
    pub fn of(&self, origin: &str) -> Option<&Address> {
        self.all.iter().find(|address| address.origin == origin)
    }

    /// The path as this program knows it. A server in front may leave the folder of the page in it or take it out.
    pub fn inside<'a>(&self, path: &'a str) -> &'a str {
        let folders = self.all.iter().filter(|address| address.path != "/");
        let inner = folders.filter_map(|address| path.strip_prefix(address.path.trim_end_matches('/')));
        inner.filter(|rest| rest.starts_with('/')).min_by_key(|rest| rest.len()).unwrap_or(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addresses(named: &[&str]) -> Addresses {
        let named = named.iter().map(|text| Address::parse(text).unwrap()).collect();
        Addresses::new(named, "127.0.0.1:4180".parse().unwrap()).unwrap()
    }

    #[test]
    fn an_address_is_encrypted_or_on_this_computer() {
        let url = |text: &str| Address::parse(text).map(|address| address.url());
        assert_eq!(url("https://Home.example:443/Committing"), Ok("https://home.example/Committing/".into()));
        assert_eq!(url("https://home.example:8443"), Ok("https://home.example:8443/".into()));
        assert_eq!(url("http://localhost:99/a/b/"), Ok("http://localhost:99/a/b/".into()));
        for wrong in [
            "http://home.example/",
            "http://localhost.example/",
            "http://127.0.0.1.example/",
            "home.example",
            "https://",
            "https://me@home.example/",
            "https://home.example/a?b",
            "https://home.example/a/../b",
        ] {
            assert!(url(wrong).is_err(), "{wrong}");
        }
        let twice = ["https://a.example/x", "https://a.example/y"].map(|text| Address::parse(text).unwrap());
        assert!(Addresses::new(twice.to_vec(), "127.0.0.1:1".parse().unwrap()).is_err());
    }

    #[test]
    fn only_our_own_names_and_pages_count() {
        let ours = addresses(&["https://home.example/committing/"]);
        for host in ["home.example", "Home.Example", "127.0.0.1:4180", "localhost", "[::1]:80"] {
            assert!(ours.answers(host), "{host}");
        }
        for host in ["evil.example", "home.example.evil.example", "home.example:81", "", "127.0.0.1.evil.example"] {
            assert!(!ours.answers(host), "{host}");
        }
        assert_eq!(ours.of("https://home.example").unwrap().path, "/committing/");
        assert_eq!(ours.of("http://127.0.0.1:4180").unwrap().path, "/");
        for origin in ["http://home.example", "https://home.example.evil.example", "null", "", "http://127.0.0.1:1"] {
            assert!(ours.of(origin).is_none(), "{origin}");
        }
    }

    #[test]
    fn the_folder_may_stay_in_the_path_or_not() {
        let ours = addresses(&["https://home.example/committing/"]);
        assert_eq!(ours.inside("/committing/api/event"), "/api/event");
        assert_eq!(ours.inside("/api/event"), "/api/event");
        assert_eq!(ours.inside("/committing/"), "/");
        assert_eq!(ours.inside("/committingx/"), "/committingx/");
    }
}
