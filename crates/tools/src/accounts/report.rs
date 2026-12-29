//! What a user can paste to somebody who helps, after a sign-in went wrong. It is put together here from names that are known
//! to be harmless. Only the words of the service come from elsewhere, and whatever in them looks like a key, a code or an
//! address is left out. A plain word stays, so the page shows all of it before it is copied.

/// How much of the service's words is kept.
const LONG: usize = 400;
const LEFT_OUT: &str = "[left out]";

/// `tried` is what was done, and `said` the words that came back.
pub(super) fn report(tried: &str, said: &str) -> String {
    let (app, system) = (env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    format!("Projectile Committing {app}, {system}, page \"Accounts\"\nTried: {tried}\nAnswer: {}", harmless(said))
}

/// These words without what looks like somebody's. It rather takes too much.
fn harmless(said: &str) -> String {
    let mut out = String::new();
    // Together, so that an address or a pair of a name and its value goes whole.
    for (at, word) in said.split_whitespace().enumerate() {
        if at > 0 {
            out.push(' ');
        }
        let ends = |c: char| "\"'`()[]{}<>,;:.!?".contains(c);
        let inside = word.trim_matches(ends);
        if is_harmless(inside) {
            out.push_str(word);
        } else {
            let (before, after) = word.split_once(inside).expect("it was cut out of it");
            out.extend([before, LEFT_OUT, after]);
        }
    }
    if let Some((end, _)) = out.char_indices().nth(LONG) {
        out.truncate(end);
        out.push('…');
    }
    out
}

fn is_harmless(word: &str) -> bool {
    let is_number = word.chars().all(|c| c.is_ascii_digit() || c == '.');
    // A one-time code can be all digits, and a status such as 401 is worth keeping.
    let number = is_number && word.len() <= 5 || word.split('.').count() == 3 && is_number;
    let plain = |c: char| c.is_ascii_alphabetic() || "-_'’".contains(c);
    // Codes to type in are written like `WDJB-MJHT`.
    let shouts = word.contains('-') && !word.contains(char::is_lowercase);
    number || word.len() <= 20 && word.chars().all(plain) && !shouts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_looks_secret_is_left_out_and_the_reason_stays() {
        for reason in [
            "Token exchange failed: 401 Unauthorized (invalid_grant).",
            "Claude Code 2.1.248 or newer isn't installed.",
            "ProviderAuthError: device-code expired, try again!",
        ] {
            assert_eq!(harmless(reason), reason);
        }
        for secret in [
            "sk-lamp-oil-4711",
            "WDJB-MJHT",
            "123456",
            "lampoillampoillampoillampoil",
            "someone@example.com",
            "/home/someone/.claude.json",
            "https://auth.example/cb?code=abc",
            "{\"access_token\":\"lamp\"}",
            "token=lamp",
            "user:lamp",
            "Zażółć",
        ] {
            for around in ["{}", "It failed ({}).", "key \"{}\", please"] {
                let said = harmless(&around.replace("{}", secret));
                let inside = secret.trim_matches(['{', '}', '"']);
                assert!(!said.contains(inside) && said.contains(LEFT_OUT), "{said}");
            }
        }
        assert!(harmless(&"long ".repeat(500)).chars().count() <= LONG + 1);
    }
}
