//! What an agent may do without asking, as OpenCode's rules. A session's rules stand behind those of its agent, which has
//! the ones of the server's settings too, and the last one that fits decides. So a mode alone would switch off everything
//! that the settings forbid. Each mode therefore repeats what is denied behind its own rules.

use serde_json::{Value, json};
use types::agents::PermissionMode;

/// The action of the rules that OpenCode's desktop adds to a session while it lends it a browser. They aren't ours.
const BROWSER: &str = "browser";

/// Where the mode stands in a session's metadata, which OpenCode keeps without looking inside. The rules alone can't
/// always say which mode they were made from.
const MODE: &str = "projectile-committing-mode";

/// The rule that ends what this app writes into a session. It denies something that nothing asks for. The denials behind
/// it are somebody else's, and stay. It isn't in the metadata, because writing that could undo what another window wrote.
const END: (&str, &str) = ("projectile-committing", "what comes after this is somebody else's");

/// Marks what [`adopted`] made.
const ADOPTED: &str = "adopted";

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

/// The rules of `mode` for an agent that has the rules `agents`.
pub fn rules(mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    let end = rule(END.0, END.1, "deny");
    own(mode).into_iter().chain(denied(mode, agents)).chain([end]).collect()
}

fn own(mode: PermissionMode) -> Vec<Value> {
    let (_, rules) = MODES.iter().find(|(known, _)| *known == mode).expect("every mode has rules");
    rules.iter().map(|(action, resource, effect)| rule(action, resource, effect)).collect()
}

/// Everything that `agents` deny. Where a later one makes an exception, the mode decides.
fn denied(mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    let is_pattern = |text: &str| text.contains(['*', '?']);
    let text = |rule: &Value, key: &str| rule[key].as_str().unwrap_or_default().to_owned();
    let mut all: Vec<Value> = Vec::new();
    for agents in agents {
        let (action, resource) = (text(agents, "action"), text(agents, "resource"));
        if agents["effect"] == "deny" {
            all.push(rule(&action, &resource, "deny"));
            continue;
        }
        if resource == ALL {
            // Nothing that was denied for this before counts any more.
            all.retain(|before| action != ALL && before["action"] != *action);
        }
        // Whether something may be denied that this is an exception to.
        let meets = |before: &Value| {
            let before = text(before, "action");
            before == action || is_pattern(&before) || is_pattern(&action)
        };
        if !all.iter().any(meets) {
            continue;
        }
        let of_action: Vec<Value> = own(mode).into_iter().filter(|rule| rule["action"] == *action).collect();
        if resource == ALL && !of_action.is_empty() {
            all.extend(of_action);
        } else {
            let allowed = |rule: &Value| rule["effect"] == "allow";
            let free = mode == PermissionMode::FullAccess || (!of_action.is_empty() && of_action.iter().all(allowed));
            all.push(rule(&action, &resource, if free { "allow" } else { "ask" }));
        }
    }
    all
}

/// The rules of `agent` on the server's list of a folder's agents. `None` stands for the agent that OpenCode takes by
/// itself, the first of the list. The error says why they aren't known.
pub fn of_agent(agents: &Value, agent: Option<&str>) -> Result<Vec<Value>, String> {
    let agents = agents.as_array().map_or(&[][..], Vec::as_slice);
    let found = match agent {
        Some(id) => agents.iter().find(|row| row["id"] == *id),
        None => agents.first(),
    };
    let found = found.ok_or_else(|| format!("the server names no agent {}", agent.unwrap_or("at all")))?;
    Ok(found["permissions"].as_array().ok_or("the server doesn't say what the agent may do")?.clone())
}

/// The mode that a session got from the one that made it, though nothing says so. OpenCode's tool with which an agent makes a
/// session hands on the rules of the agent's session without its metadata. `modes` are those that it can be.
pub fn inherited(created: &Value, modes: &[PermissionMode]) -> Option<PermissionMode> {
    if created["parentID"].is_string() || mode(created).is_some() {
        return None;
    }
    let rules: Vec<Value> =
        created["permissions"].as_array()?.iter().filter(|rule| !is_browser(rule)).cloned().collect();
    // One mode can begin like another, so the longest counts.
    modes.iter().copied().filter(|mode| rules.starts_with(&own(*mode))).max_by_key(|mode| own(*mode).len())
}

/// The same when nothing is known about who made it: then the session only looks like it.
pub fn looks_inherited(info: &Value) -> Option<PermissionMode> {
    inherited(info, &MODES.map(|(mode, _)| mode))
}

/// The session `created` with `mode` as its own. Its metadata isn't on the server yet.
pub fn adopted(created: &Value, mode: PermissionMode) -> Value {
    let mut adopted = created.clone();
    adopted["metadata"] = keep(created, mode);
    adopted[ADOPTED] = true.into();
    adopted
}

/// Whether [`adopted`] made it.
pub fn is_adopted(created: &Value) -> bool {
    created[ADOPTED] == true
}

/// The same for a session whose settings can't be read whole: `agents` are the rules that are known now, and what the
/// session denies already stays as well.
pub fn replaced_beside(info: &Value, mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    let mut all = replaced(info, mode, agents);
    let denied = denied_in(info).into_iter().filter(|rule| rule["effect"] == "deny");
    // Those of somebody else are there, so these are ours, and go once the settings can be read.
    let more: Vec<Value> = denied.filter(|rule| !all.contains(rule)).collect();
    let end = all.iter().position(is_end).expect("ours end with it");
    all.splice(end..end, more);
    all
}

/// What the session `info` denies apart from the mode's own rules: the denials that were known when they were written.
pub fn denied_in(info: &Value) -> Vec<Value> {
    let rules = info["permissions"].as_array().into_iter().flatten().filter(|rule| !is_browser(rule));
    let rules: Vec<Value> = rules.filter(|rule| !is_end(rule)).cloned().collect();
    match mode(info).map(own).and_then(|own| rules.strip_prefix(&own[..])) {
        Some(denied) => denied.to_vec(),
        // Somebody else wrote them.
        None => rules.into_iter().filter(|rule| rule["effect"] == "deny").collect(),
    }
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": effect})
}

fn is_end(rule: &Value) -> bool {
    rule["action"] == END.0
}

fn is_browser(rule: &Value) -> bool {
    rule["action"] == BROWSER
}

/// The rules of `mode`, for an agent that has the rules `agents`, in place of those that the session `info` has now.
pub fn replaced(info: &Value, mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    // Only what the browser was lent. That it's denied otherwise comes with the agent's rules each time.
    let lent = |rule: &&Value| is_browser(rule) && rule["effect"] != "deny";
    let lent = info["permissions"].as_array().into_iter().flatten().rfind(lent).cloned();
    let mut all = rules(mode, agents);
    let more: Vec<Value> = others(info).into_iter().filter(|rule| !all.contains(rule)).collect();
    all.extend(more.into_iter().chain(lent));
    all
}

/// The denials in the session `info` that somebody else added, such as another program that holds it tighter.
fn others(info: &Value) -> Vec<Value> {
    let rules = info["permissions"].as_array().map_or(&[][..], Vec::as_slice);
    let theirs = match rules.iter().rposition(is_end) {
        Some(end) => &rules[end + 1..],
        // Somebody put others in the place of ours.
        None => rules,
    };
    theirs.iter().filter(|rule| rule["effect"] == "deny" && !is_browser(rule)).cloned().collect()
}

/// The mode of the session `info`. `None` for one that this app never gave any. When it can't be read, it's the one that
/// allows the least.
pub fn mode(info: &Value) -> Option<PermissionMode> {
    let kept = &info["metadata"][MODE];
    (!kept.is_null()).then(|| serde_json::from_value(kept.clone()).unwrap_or(PermissionMode::AskFirst))
}

/// The metadata of the session `info` with `mode` in it.
pub fn keep(info: &Value, mode: PermissionMode) -> Value {
    let mut metadata = if info["metadata"].is_object() { info["metadata"].clone() } else { json!({}) };
    metadata[MODE] = serde_json::to_value(mode).expect("a mode is a word");
    metadata
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mode_is_known_again_whatever_its_rules_are() {
        for (mode, _) in MODES {
            let mut info = json!({"permissions": [rule(BROWSER, ALL, "allow"), rule("shell", ALL, "deny")]});
            let agents = [rule("*", "*", "allow"), rule("shell", "rm *", "deny")];
            info["permissions"] = replaced(&info, mode, &agents).into();
            info["metadata"] = keep(&json!({"metadata": {"theirs": 1}}), mode);
            assert_eq!((super::mode(&info), &info["metadata"]["theirs"]), (Some(mode), &json!(1)));
            assert!(info["permissions"].as_array().unwrap().iter().any(is_browser), "the browser stays lent");
        }
        assert_eq!(mode(&json!({})), None);
        assert_eq!(mode(&json!({"permissions": [rule(ALL, ALL, "allow")]})), None, "another program's");
        assert_eq!(mode(&json!({"metadata": {MODE: "of a later version"}})), Some(PermissionMode::AskFirst));
    }

    /// As OpenCode decides (`packages/core/src/permission/policy.ts`): the last rule that fits.
    fn decide(rules: &[Value], action: &str, resource: &str) -> String {
        fn fits(text: &[u8], pattern: &[u8]) -> bool {
            match pattern.split_first() {
                None => text.is_empty(),
                Some((b'*', rest)) => (0..=text.len()).any(|at| fits(&text[at..], rest)),
                Some((letter, rest)) => text.first() == Some(letter) && fits(&text[1..], rest),
            }
        }
        let fits = |text: &str, pattern: &Value| fits(text.as_bytes(), pattern.as_str().unwrap().as_bytes());
        let last = rules.iter().rfind(|rule| fits(action, &rule["action"]) && fits(resource, &rule["resource"]));
        last.map_or("ask", |rule| rule["effect"].as_str().unwrap()).to_owned()
    }

    /// Whatever rules an agent has: what they deny stays denied, and nothing is freer than the mode says.
    #[test]
    fn a_mode_keeps_what_the_agent_may_not() {
        // A small deterministic generator: no seed to report, the same cases on every run.
        let mut state = 0x2545_f491_u32;
        let mut pick = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % n
        };
        let actions = ["*", "shell", "read", "edit", "question", "re*"];
        let resources = ["*", "a*", "ab", "*.env", "b"];
        let mut denials = 0;
        for _ in 0..3000 {
            let agents: Vec<Value> = (0..pick(7))
                .map(|_| rule(actions[pick(6)], resources[pick(5)], ["allow", "deny", "ask", "deny"][pick(4)]))
                .collect();
            for (mode, _) in MODES {
                let whole: Vec<Value> = agents.iter().cloned().chain(rules(mode, &agents)).collect();
                for action in ["shell", "read", "edit", "question", "other"] {
                    for resource in ["ab", "abc", "b", "x.env", "z"] {
                        let (before, now) = (decide(&agents, action, resource), decide(&whole, action, resource));
                        let alone = decide(&own(mode), action, resource);
                        let told = format!("{mode:?} {action} {resource}: {agents:?}");
                        assert_eq!(now == "deny", before == "deny" && !agents.is_empty(), "{told}");
                        assert!(now == "deny" || now == alone || now == "ask", "{told}");
                        denials += usize::from(now == "deny");
                    }
                }
            }
        }
        assert!(denials > 1000, "{denials} denials");
    }

    #[test]
    fn the_rules_stay_as_many_however_often_they_are_written() {
        let agents = [rule("*", "*", "allow"), rule(BROWSER, ALL, "deny"), rule("shell", "rm *", "deny")];
        let mut info = json!({"permissions": [rule(BROWSER, ALL, "allow")]});
        info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
        let once = info["permissions"].clone();
        for _ in 0..5 {
            info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
        }
        assert_eq!(info["permissions"], once);
        assert_eq!(decide(once.as_array().unwrap(), BROWSER, "x"), "allow", "it stays lent");
        assert_eq!(denied_in(&info), [rule("shell", "rm *", "deny")]);
    }

    #[test]
    fn the_rules_stay_as_many_while_the_settings_can_not_be_read() {
        let agents = [rule("*", "*", "allow"), rule("shell", ALL, "deny"), rule("shell", "ls", "allow")];
        let more = [&agents[..], &[rule("edit", "locked", "deny")]].concat();
        for (mode, _) in MODES {
            let mut info = json!({"permissions": [rule(BROWSER, ALL, "allow")]});
            info["metadata"] = keep(&info, mode);
            info["permissions"] = replaced(&info, mode, &more).into();
            let before = info["permissions"].clone();
            for _ in 0..5 {
                // The server no longer says that the file is locked.
                info["permissions"] = replaced_beside(&info, mode, &agents).into();
                let rules = info["permissions"].as_array().unwrap();
                assert_eq!(rules.len(), before.as_array().unwrap().len(), "{mode:?}");
                assert_eq!(decide(rules, "edit", "locked"), "deny");
                assert_eq!(decide(rules, "shell", "ls"), decide(before.as_array().unwrap(), "shell", "ls"));
                assert_eq!(decide(rules, BROWSER, "x"), "allow");
            }
        }
    }

    /// Another program holds the session tighter, over and over, whatever the settings say meanwhile.
    #[test]
    fn what_somebody_else_denied_stays_and_what_the_settings_no_longer_deny_goes() {
        let (locked, theirs) = (rule("edit", "locked", "deny"), rule("shell", ALL, "deny"));
        let write = |info: &mut Value, mode, agents: &[Value]| {
            let rules = replaced(info, mode, agents);
            info["metadata"] = keep(info, mode);
            info["permissions"] = rules.into();
        };
        for (mode, _) in MODES {
            // It adds to the rules, or puts its own in their place.
            for whole in [false, true] {
                let mut info = json!({});
                write(&mut info, mode, std::slice::from_ref(&locked));
                if whole {
                    info["permissions"] = json!([rule(ALL, ALL, "ask"), theirs]);
                } else {
                    info["permissions"].as_array_mut().unwrap().push(theirs.clone());
                }
                for (next, _) in MODES {
                    write(&mut info, next, std::slice::from_ref(&locked));
                    let rules = info["permissions"].as_array().unwrap();
                    assert_eq!(
                        (decide(rules, "shell", "ls"), decide(rules, "edit", "locked")),
                        ("deny".into(), "deny".into())
                    );
                }
                write(&mut info, mode, &[]);
                let rules = info["permissions"].as_array().unwrap();
                assert_eq!(decide(rules, "shell", "ls"), "deny", "{mode:?}");
                assert_ne!(decide(rules, "edit", "locked"), "deny", "{mode:?}: the person took it out");
                assert_eq!(rules.len(), own(mode).len() + 2, "with the end of ours");
            }
        }
    }

    /// A thread begins with the rules of its parent, whose agent may do other things than its own.
    #[test]
    fn what_a_thread_got_from_its_parent_goes_when_its_own_rules_are_known() {
        let (parents, own, theirs) =
            (rule("shell", ALL, "deny"), rule("edit", "closed", "deny"), rule("grep", ALL, "deny"));
        for (mode, _) in MODES {
            let mut thread = json!({"parentID": "p", "metadata": keep(&Value::Null, mode)});
            thread["permissions"] = rules(mode, std::slice::from_ref(&parents)).into();
            thread["permissions"].as_array_mut().unwrap().push(theirs.clone());
            let own = std::slice::from_ref(&own);
            thread["permissions"] = replaced_beside(&thread, mode, own).into();
            let decides = |thread: &Value| {
                let rules = thread["permissions"].as_array().unwrap();
                [("shell", "ls"), ("edit", "closed"), ("grep", "x")].map(|(action, what)| decide(rules, action, what))
            };
            assert_eq!(decides(&thread), ["deny", "deny", "deny"], "{mode:?}: at first both hold");
            thread["permissions"] = replaced(&thread, mode, own).into();
            let [shell, edit, grep] = decides(&thread);
            assert_eq!((edit.as_str(), grep.as_str()), ("deny", "deny"), "{mode:?}");
            assert_ne!(shell, "deny", "{mode:?}: that was the parent's");
        }
    }

    #[test]
    fn a_session_that_an_agent_made_has_the_mode_of_its_maker() {
        use PermissionMode::{AcceptEdits, AskFirst, FullAccess};
        let agents = [rule("shell", "rm *", "deny")];
        for (mode, _) in MODES {
            let made = json!({"permissions": rules(mode, &agents)});
            assert_eq!(inherited(&made, &[AskFirst, AcceptEdits, FullAccess]), Some(mode));
            assert_eq!(super::mode(&adopted(&made, mode)), Some(mode));
            assert_eq!(inherited(&adopted(&made, mode), &[mode]), None, "it says so itself");
        }
        let full = json!({"permissions": rules(FullAccess, &[])});
        assert_eq!(inherited(&full, &[AskFirst]), None, "nobody who works has that mode");
        assert_eq!(inherited(&json!({}), &[FullAccess]), None);
        assert_eq!(inherited(&json!({"permissions": []}), &[FullAccess]), None);
    }

    #[test]
    fn an_agent_that_is_not_there_is_an_error() {
        let agents = json!([{"id": "build", "permissions": []}]);
        assert_eq!(of_agent(&agents, None), Ok(Vec::new()));
        assert!(of_agent(&agents, Some("other")).is_err() && of_agent(&json!([]), None).is_err());
    }
}
