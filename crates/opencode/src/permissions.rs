//! What an agent may do without asking, as OpenCode's rules. They come on top of the agent's own, and the last one that
//! fits decides.

use serde_json::{Value, json};
use types::agents::PermissionMode;

/// The action of the rules that OpenCode's desktop adds to a session while it lends it a browser. They aren't ours.
const BROWSER: &str = "browser";

const ALL: &str = "*";

/// Rules as action, resource and effect.
type Rules = &'static [(&'static str, &'static str, &'static str)];

/// An agent's question to the person needs no approval of its own.
const ASK_FIRST: Rules = &[(ALL, ALL, "ask"), ("question", ALL, "allow")];

/// Looks and edits inside the project's folder. Another folder is an action of its own, `external_directory`. Files with
/// secrets ask, as OpenCode's own rules have it.
const ACCEPT_EDITS: Rules = &[
    (ALL, ALL, "ask"),
    ("question", ALL, "allow"),
    ("read", ALL, "allow"),
    ("read", "*.env", "ask"),
    ("read", "*.env.*", "ask"),
    ("read", "*.env.example", "allow"),
    ("glob", ALL, "allow"),
    ("grep", ALL, "allow"),
    ("edit", ALL, "allow"),
];

const FULL_ACCESS: Rules = &[(ALL, ALL, "allow")];

const MODES: [(PermissionMode, Rules); 3] = [
    (PermissionMode::AskFirst, ASK_FIRST),
    (PermissionMode::AcceptEdits, ACCEPT_EDITS),
    (PermissionMode::FullAccess, FULL_ACCESS),
];

/// The rules of `mode`.
pub fn rules(mode: PermissionMode) -> Vec<Value> {
    let (_, rules) = MODES.iter().find(|(known, _)| *known == mode).expect("every mode has rules");
    rules.iter().map(|(action, resource, effect)| rule(action, resource, effect)).collect()
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": effect})
}

fn is_browser(rule: &Value) -> bool {
    rule["action"] == BROWSER
}

/// The rules of `mode` in place of those that the session `info` has now.
pub fn replaced(info: &Value, mode: PermissionMode) -> Vec<Value> {
    let kept = info["permissions"].as_array().into_iter().flatten().filter(|rule| is_browser(rule)).cloned();
    rules(mode).into_iter().chain(kept).collect()
}

/// The mode of the session `info`. `None` for one without rules, or with rules that aren't of a mode.
pub fn mode(info: &Value) -> Option<PermissionMode> {
    let own: Vec<Value> = info["permissions"].as_array()?.iter().filter(|rule| !is_browser(rule)).cloned().collect();
    MODES.iter().map(|(mode, _)| *mode).find(|mode| rules(*mode) == own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_is_known_again_by_its_rules() {
        for (mode, _) in MODES {
            let mut info = json!({"permissions": [rule(BROWSER, ALL, "allow"), rule("shell", ALL, "deny")]});
            info["permissions"] = replaced(&info, mode).into();
            assert_eq!(super::mode(&info), Some(mode));
            assert!(info["permissions"].as_array().unwrap().iter().any(is_browser), "the browser stays lent");
        }
        assert_eq!(mode(&json!({})), None);
        assert_eq!(mode(&json!({"permissions": [rule("shell", ALL, "deny")]})), None);
    }
}
