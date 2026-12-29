//! Tells whether a text looks like a secret, to warn before it is stored where everybody can read it. It can be wrong both
//! ways, so it only warns.

/// How the keys of common services begin.
const BEGINNINGS: &[&str] = &[
    "ghp_",
    "gho_",
    "gsk_",
    "ghu_",
    "ghs_",
    "ghr_",
    "github_pat_",
    "glpat-",
    "sk-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "pst_",
    "pat_",
    "xoxb-",
    "xoxp-",
    "xapp-",
    "AKIA",
    "ASIA",
    "AIza",
    "ya29.",
    "npm_",
    "pypi-",
    "hf_",
    "-----BEGIN",
    "eyJ",
];
const NAMES: &[&str] = &[
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "PASSPHRASE",
    "APIKEY",
    "API_KEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
    "CREDENTIAL",
];

/// Whether the variable `name` with `value` looks like one.
pub fn variable(name: &str, value: &str) -> bool {
    let named = NAMES.iter().any(|part| name.to_uppercase().contains(part));
    // Such as `TOKEN_FILE=~/token`: it says where, and not what.
    let points = value.starts_with(['/', '~', '.', '$']) || value.contains("://");
    (named && !value.is_empty() && !points) || text(value)
}

/// Whether one stands somewhere in a command or a value.
pub fn text(text: &str) -> bool {
    // A sign-in within an address: `https://name:password@host`.
    let address = text.split("://").skip(1).any(|rest| {
        let host = rest.split(['/', ' ', '?']).next().unwrap_or_default();
        host.split_once('@').is_some_and(|(who, _)| who.contains(':') && !who.contains(['$', '{']))
    });
    let words = text.split(|c: char| c.is_whitespace() || "=:'\"`,;()".contains(c));
    address || words.into_iter().any(word)
}

fn word(word: &str) -> bool {
    if BEGINNINGS.iter().any(|start| word.starts_with(start) && word.len() >= start.len() + 6) || word == "-----BEGIN" {
        return true;
    }
    // Long, without order, and nothing that a person would write.
    let plain = word.len() >= 24 && word.chars().all(|c| c.is_ascii_alphanumeric() || "+_-".contains(c));
    let kinds = [char::is_lowercase as fn(char) -> bool, char::is_uppercase, char::is_numeric];
    plain && kinds.iter().filter(|kind| word.chars().any(**kind)).count() == 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_looks_like_a_secret_is_told_from_what_does_not() {
        for (name, value) in [
            ("GH_TOKEN", "anything"),
            ("DB_PASSWORD", "hunter2"),
            ("X", concat!("ghp_", "0123456789abcdef")),
            ("URL", "postgres://me:hunter2@localhost/db"),
            ("X", "Zm9vYmFyYmF6cXV4MTIzNDU2Nzg5"),
        ] {
            assert!(variable(name, value), "{name}={value}");
        }
        for (name, value) in [
            ("EDITOR", "true"),
            ("LAMPS", "2"),
            ("TOKEN_FILE", "~/token"),
            ("SECRET_URL", "https://example.com/a"),
            ("PATH_TO", "/home/me/Projects/2026/Lighthouse-Keeper"),
            ("NAME", "a-long-name-of-a-branch-that-somebody-chose"),
            ("GH_TOKEN", ""),
            ("COMMIT", "5ec427afd68cea983da03c2b1291dacd92022b7e"),
        ] {
            assert!(!variable(name, value), "{name}={value}");
        }
        assert!(text(concat!("curl -H 'Authorization: Bearer sk-", "abcdefgh' x")));
        assert!(!text("bun install --frozen-lockfile && just setup"));
        assert!(!text("git clone https://$USER:$TOKEN@example.com/a"));
    }
}
