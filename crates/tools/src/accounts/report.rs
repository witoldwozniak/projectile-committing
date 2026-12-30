//! What a user can paste to somebody who helps, after a sign-in went wrong. It is put together here from names that are known
//! to be harmless. Only the words of the service come from elsewhere, and whatever in them looks like a key, a code or an
//! address is left out. A plain word stays, so the page shows all of it before it is copied.

/// How much of the service's words is kept.
const LONG: usize = 400;
const LEFT_OUT: &str = "[left out]";

/// `tried` is what was done, and `said` the words that came back.
pub(super) fn report(tried: &str, said: &str) -> String {
    let (app, system) = (env!("CARGO_PKG_VERSION"), std::env::consts::OS);
    format!("Projectile Committing {app}, {system}, page \"AI providers\"\nTried: {tried}\nAnswer: {}", harmless(said))
}

/// These words without what looks like somebody's. It rather takes too much.
fn harmless(said: &str) -> String {
    let mut out = String::new();
    // Together, so that an address or a pair of a name and its value goes whole.
    let all: Vec<&str> = said.split_whitespace().collect();
    // A code can be written in two parts, such as `123 456` or `WDJB MJHT`.
    let part = |word: &&str| {
        let inside = word.trim_matches(|c: char| !c.is_alphanumeric());
        let all = |is: fn(&char) -> bool| inside.len() >= 3 && inside.chars().all(|c| is(&c));
        (all(char::is_ascii_digit), all(char::is_ascii_uppercase))
    };
    let pair = |one: Option<&&str>, two: Option<&&str>| {
        let ((digits, capitals), (more, others)) = (one.map_or((false, false), part), two.map_or((false, false), part));
        digits && more || capitals && others
    };
    for (at, word) in all.iter().copied().enumerate() {
        let parted =
            pair(at.checked_sub(1).and_then(|at| all.get(at)), all.get(at)) || pair(all.get(at), all.get(at + 1));
        if at > 0 {
            out.push(' ');
        }
        let ends = |c: char| "\"'`()[]{}<>,;:.!?".contains(c);
        let inside = word.trim_matches(ends);
        if inside.is_empty() || is_harmless(inside) && !parted && !crate::secretish::text(inside) {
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
    let shouts = word.contains('-') && word.contains(char::is_uppercase) && !word.contains(char::is_lowercase);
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
            "HTTP 401 - ACCESS denied, status 403",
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
            "123 456",
            "WDJB MJHT",
            "gsk_lampoil",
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
