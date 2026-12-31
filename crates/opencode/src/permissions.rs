//! What an agent may do without asking, as OpenCode's rules. A session's rules stand behind those of its agent, which has
//! the ones of the server's settings too, and the last one that fits decides. So a mode alone would switch off everything
//! that the settings forbid. Each mode therefore repeats what is denied behind its own rules.

use std::collections::HashMap;

use serde_json::{Value, json};
use types::agents::PermissionMode;

/// The action of the rules that OpenCode's desktop adds to a session while it lends it a browser. They aren't ours.
const BROWSER: &str = "browser";

/// Where the mode stands in a session's metadata, which OpenCode keeps without looking inside. The rules alone can't
/// always say which mode they were made from.
const MODE: &str = "projectile-committing-mode";

/// The action of the rules that say whose the others are. Nothing asks for it. That isn't in the metadata, because writing
/// those could undo what another window wrote.
const WHOSE: &str = "projectile-committing";

/// Ends what this app wrote. What stands behind it is somebody else's, and stays. Once more behind that: whatever is added
/// later is a group of its own.
const END: &str = "what comes after this is somebody else's";

/// This app's denials follow once more, until the next [`END`]: what somebody else wants to be asked about could answer
/// before them otherwise.
const AGAIN: &str = "what comes after this is this app's again";

/// Marks what [`adopted`] made.
const ADOPTED: &str = "adopted";

const ALL: &str = "*";

/// Rules as action, resource and effect.
type Rules = &'static [(&'static str, &'static str, &'static str)];

/// An agent's question to the person needs no approval of its own.
///
/// Looks inside the project's folder. Another folder is an action of its own, `external_directory`. Files with secrets ask, as
/// OpenCode's own rules have it. They are named here so that the team's plugin has them asked about each time, whatever was
/// allowed for good (`team/config/links`). So are the files from which Git or OpenCode takes programs, settings or skills for
/// agents: a change there would do more than it looks like. Reading them stays free, but for the settings of Git, where the
/// address of a remote can hold a password.
const ASK_FIRST: Rules = &[
    (ALL, ALL, "ask"),
    ("question", ALL, "allow"),
    ("read", ALL, "allow"),
    ("read", "*.env", "ask"),
    ("read", "*.env.*", "ask"),
    ("read", "*.env.example", "allow"),
    ("read", "*.envrc", "ask"),
    ("read", "*.git/*config", "ask"),
    ("read", "*.git/*config.worktree", "ask"),
    ("glob", ALL, "allow"),
    ("grep", ALL, "allow"),
    ("edit", ALL, "ask"),
    ("edit", "*.git", "ask"),
    ("edit", "*.git/*", "ask"),
    ("edit", "*.opencode/*", "ask"),
    ("edit", "*.claude/*", "ask"),
    ("edit", "*.agents/*", "ask"),
    ("edit", "*opencode.json", "ask"),
    ("edit", "*opencode.jsonc", "ask"),
];

/// The same, and edits there, but not of those files. Files with secrets ask for changes too, which would tell what is in
/// them or put it under another name.
const ACCEPT_EDITS: Rules = &[
    (ALL, ALL, "ask"),
    ("question", ALL, "allow"),
    ("read", ALL, "allow"),
    ("read", "*.env", "ask"),
    ("read", "*.env.*", "ask"),
    ("read", "*.env.example", "allow"),
    ("read", "*.envrc", "ask"),
    ("read", "*.git/*config", "ask"),
    ("read", "*.git/*config.worktree", "ask"),
    ("glob", ALL, "allow"),
    ("grep", ALL, "allow"),
    ("edit", ALL, "allow"),
    ("edit", "*.env", "ask"),
    ("edit", "*.env.*", "ask"),
    ("edit", "*.env.example", "allow"),
    ("edit", "*.envrc", "ask"),
    ("edit", "*.git", "ask"),
    ("edit", "*.git/*", "ask"),
    ("edit", "*.opencode/*", "ask"),
    ("edit", "*.claude/*", "ask"),
    ("edit", "*.agents/*", "ask"),
    ("edit", "*opencode.json", "ask"),
    ("edit", "*opencode.jsonc", "ask"),
];

/// The same. What is asked about here, a small model looks at first, and the team's plugin takes its yes for the person's
/// (`team/config/setups/auto`). On a server without that plugin everything asks.
const AUTO: Rules = &[
    (ALL, ALL, "ask"),
    ("question", ALL, "allow"),
    ("read", ALL, "allow"),
    ("read", "*.env", "ask"),
    ("read", "*.env.*", "ask"),
    ("read", "*.env.example", "allow"),
    ("read", "*.envrc", "ask"),
    ("read", "*.git/*config", "ask"),
    ("read", "*.git/*config.worktree", "ask"),
    ("glob", ALL, "allow"),
    ("grep", ALL, "allow"),
    ("edit", ALL, "allow"),
    ("edit", "*.env", "ask"),
    ("edit", "*.env.*", "ask"),
    ("edit", "*.env.example", "allow"),
    ("edit", "*.envrc", "ask"),
    ("edit", "*.git", "ask"),
    ("edit", "*.git/*", "ask"),
    ("edit", "*.opencode/*", "ask"),
    ("edit", "*.claude/*", "ask"),
    ("edit", "*.agents/*", "ask"),
    ("edit", "*opencode.json", "ask"),
    ("edit", "*opencode.jsonc", "ask"),
];

const FULL_ACCESS: Rules = &[(ALL, ALL, "allow")];

const MODES: [(PermissionMode, Rules); 4] = [
    (PermissionMode::AskFirst, ASK_FIRST),
    (PermissionMode::AcceptEdits, ACCEPT_EDITS),
    (PermissionMode::Auto, AUTO),
    (PermissionMode::FullAccess, FULL_ACCESS),
];

/// The rules of `mode` for an agent that has the rules `agents`.
pub fn rules(mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    own(mode).into_iter().chain(denied(mode, agents)).chain([rule(WHOSE, END, "deny")]).collect()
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
            continue;
        }
        // The mode's narrower rules, such as the one for `*.env`, count there too, and only there: elsewhere it stays denied.
        let there = |narrower: &Value| {
            let both = overlap(&resource, &text(narrower, "resource"))?;
            Some(both.into_iter().map(|both| rule(&action, &both, &text(narrower, "effect"))).collect::<Vec<_>>())
        };
        let there: Option<Vec<Vec<Value>>> = of_action.iter().skip(1).map(there).collect();
        let allowed = of_action.first().is_some_and(|rule| rule["effect"] == "allow");
        match there.filter(|_| allowed || mode == PermissionMode::FullAccess) {
            Some(there) => {
                all.push(rule(&action, &resource, "allow"));
                all.extend(there.into_iter().flatten());
            }
            None => all.push(rule(&action, &resource, "ask")),
        }
    }
    all
}

/// As many patterns are written down for an overlap.
const MOST: usize = 32;

/// Patterns that together fit exactly what both `one` and `other` fit. `None` when it takes too many. The tasks' plugin has
/// the same (`team/config/tasks/modes.ts`), and `format/modes.json` holds both to it.
fn overlap(one: &str, other: &str) -> Option<Vec<String>> {
    // A pattern that ends with " *" fits what is before that alone, too.
    let forms = |pattern: &str| -> Vec<Vec<char>> {
        let short = pattern.strip_suffix(" *");
        [Some(pattern), short].into_iter().flatten().map(|form| form.chars().collect()).collect()
    };
    let mut all = Vec::new();
    let mut steps = 0;
    for a in forms(one) {
        for b in forms(other) {
            add(&mut all, "", &meet(&a, &b, &mut HashMap::new(), &mut steps)?);
        }
    }
    (all.len() <= MOST).then_some(all)
}

fn add(found: &mut Vec<String>, start: &str, rest: &[String]) {
    for pattern in rest {
        let pattern = format!("{start}{pattern}");
        if !found.contains(&pattern) {
            found.push(pattern);
        }
    }
}

/// What is known already, by how much is left of each pattern.
type Known = HashMap<(usize, usize), Vec<String>>;

fn meet(a: &[char], b: &[char], known: &mut Known, steps: &mut usize) -> Option<Vec<String>> {
    if let Some(found) = known.get(&(a.len(), b.len())) {
        return Some(found.clone());
    }
    *steps += 1;
    if *steps > MOST * MOST {
        return None;
    }
    let mut found = Vec::new();
    match (a.split_first(), b.split_first()) {
        (Some(('*', after_a)), Some(('*', after_b))) => {
            add(&mut found, "*", &meet(after_a, b, known, steps)?);
            add(&mut found, "*", &meet(a, after_b, known, steps)?);
        }
        (Some(('*', after_a)), Some((y, after_b))) => {
            add(&mut found, "", &meet(after_a, b, known, steps)?);
            add(&mut found, &y.to_string(), &meet(a, after_b, known, steps)?);
        }
        (Some((x, after_a)), Some(('*', after_b))) => {
            add(&mut found, "", &meet(a, after_b, known, steps)?);
            add(&mut found, &x.to_string(), &meet(after_a, b, known, steps)?);
        }
        (Some((x, after_a)), Some((y, after_b))) if x == y || *x == '?' || *y == '?' => {
            let sign = if *x == '?' { y } else { x };
            add(&mut found, &sign.to_string(), &meet(after_a, after_b, known, steps)?);
        }
        (Some(_), Some(_)) => {}
        (None, _) | (_, None) => {
            if a.iter().chain(b).all(|sign| *sign == '*') {
                found.push(String::new());
            }
        }
    }
    if found.len() > MOST {
        return None;
    }
    known.insert((a.len(), b.len()), found.clone());
    Some(found)
}

/// The rules of `agent` on the server's list of a folder's agents. `None` stands for the agent that OpenCode takes by
/// itself, the first of the list. The error says why they aren't known.
pub fn of_agent(agents: &Value, agent: Option<&str>) -> Result<Vec<Value>, String> {
    let agents = agents.as_array().map_or(&[][..], Vec::as_slice);
    let found = match agent {
        Some(id) => agents.iter().find(|row| row["id"] == *id),
        None => agents.first(),
    };
    let found = found.ok_or_else(|| format!("there is no agent {}", agent.unwrap_or("at all")))?;
    Ok(found["permissions"].as_array().ok_or("it isn't known what the agent may do")?.clone())
}

/// The agent that OpenCode takes in a folder when nobody picks one: the first of its list of `agents`, unless it has none
/// that a person may pick. `None` also when the `settings` name another one: then the list may be from before them, or the
/// one that they name isn't there.
pub fn default_agent(agents: &Value, settings: &Value) -> Option<String> {
    let first = &agents.as_array()?.first()?;
    let documents = settings.as_array()?.iter();
    let named = documents.filter_map(|document| document["info"]["default_agent"].as_str()).next_back();
    let id = first["id"].as_str().filter(|id| !id.is_empty())?;
    (is_for_people(first) && named.is_none_or(|named| named == id)).then(|| id.to_owned())
}

/// Whether any of `agents` can answer the person.
pub fn can_anybody_answer(agents: &Value) -> bool {
    agents.as_array().into_iter().flatten().any(is_for_people)
}

fn is_for_people(agent: &Value) -> bool {
    agent["mode"] != "subagent" && agent["hidden"] != true
}

/// The files among `settings` that switch an agent off: `agent`, or any.
pub fn switching_off(settings: &Value, agent: Option<&str>) -> Vec<String> {
    let documents = settings.as_array().into_iter().flatten();
    let off = documents.filter(|document| {
        let agents = document["info"]["agents"].as_object();
        let is_it = |id: &str| agent.is_none_or(|agent| agent == id);
        agents.into_iter().flatten().any(|(id, agent)| is_it(id) && agent["disabled"] == true)
    });
    off.filter_map(|document| document["path"].as_str().map(str::to_owned)).collect()
}

/// The mode that a session got from the one that made it, though nothing says so. OpenCode's tool with which an agent makes a
/// session hands on the rules of the agent's session as they are, without its metadata. So the end of our rules has to be there:
/// another program's can begin like a mode and mean something else. `modes` are those that it can be.
pub fn inherited(created: &Value, modes: &[PermissionMode]) -> Option<PermissionMode> {
    if created["parentID"].is_string() || mode(created).is_some() {
        return None;
    }
    let rules = created["permissions"].as_array().filter(|rules| rules.iter().any(is_whose))?;
    // One mode can begin like another, so the longest counts. "Auto" is the same as "accept edits", which allows less.
    let fits = modes.iter().copied().filter(|mode| rules.starts_with(&own(*mode)));
    fits.max_by_key(|mode| (own(*mode).len(), *mode != PermissionMode::Auto))
}

/// The same when nothing is known about who made it: then the session only looks like it.
pub fn looks_inherited(info: &Value) -> Option<PermissionMode> {
    inherited(info, &MODES.map(|(mode, _)| mode))
}

/// The session `created` with `mode` as its own, which isn't on the server yet. That may only take rights away. So whatever
/// was asked about or denied beside the mode's own rules counts as somebody else's from now on, and stays.
pub fn adopted(created: &Value, mode: PermissionMode) -> Value {
    let mut adopted = created.clone();
    let rules = created["permissions"].as_array().map_or(&[][..], Vec::as_slice);
    let beside = rules.strip_prefix(&own(mode)[..]).expect("its mode was read from them");
    let beside =
        beside.iter().filter(|rule| !is_whose(rule) && (rule["effect"] != "allow" || is_browser(rule))).cloned();
    adopted["permissions"] = self::rules(mode, &[]).into_iter().chain(beside).collect();
    adopted["metadata"] = keep(created, mode);
    adopted[ADOPTED] = true.into();
    adopted
}

/// Whether [`adopted`] made it.
pub fn is_adopted(created: &Value) -> bool {
    created[ADOPTED] == true
}

/// The same as [`replaced`] for a session whose settings can't be read whole: `agents` are the rules that are known now, and
/// what this app denied in the session before, or wanted to be asked about beside that, stays as well.
pub fn replaced_beside(info: &Value, mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    let Parts { ours, theirs, lent } = parts(info);
    let now = denied(mode, agents);
    // The rules of now among those of before, in their order. The rest isn't known any more.
    let mut same = now.iter().peekable();
    let left: Vec<&Value> = ours.iter().filter(|rule| same.next_if(|next| next == rule).is_none()).collect();
    // Where they aren't all there, an exception of now can stand behind a denial of before.
    let before = if same.peek().is_none() { left } else { ours.iter().collect() };
    let before: Vec<Value> = before.into_iter().filter(|rule| rule["effect"] != "allow").cloned().collect();
    // Nor does what was asked about before open what is denied now.
    let again = again(&[&now, &before]);
    let mut more: Vec<Value> = Vec::new();
    // The last of several that are the same is the one that counts.
    for rule in before.into_iter().chain(again).rev() {
        if !more.contains(&rule) {
            more.push(rule);
        }
    }
    more.reverse();
    together(mode, now.into_iter().chain(more).collect(), theirs, lent)
}

fn rule(action: &str, resource: &str, effect: &str) -> Value {
    json!({"action": action, "resource": resource, "effect": effect})
}

/// Whether `rule` is one that says whose the others are.
fn is_whose(rule: &Value) -> bool {
    rule["action"] == WHOSE
}

fn is_browser(rule: &Value) -> bool {
    rule["action"] == BROWSER
}

/// The rules of `mode`, for an agent that has the rules `agents`, in place of those that the session `info` has now. What
/// somebody else put there stays. Of theirs and ours the stricter one holds: "deny" before "ask" before "allow".
pub fn replaced(info: &Value, mode: PermissionMode, agents: &[Value]) -> Vec<Value> {
    let Parts { theirs, lent, .. } = parts(info);
    together(mode, denied(mode, agents), theirs, lent)
}

/// What has to be denied once more behind `groups`: what a later one wants to be asked about doesn't open what an earlier one
/// denies.
fn again(groups: &[&[Value]]) -> Vec<Value> {
    let is_pattern = |text: &str| text.contains(['*', '?']);
    let meet = |a: &Value, b: &Value| {
        ["action", "resource"].iter().all(|key| {
            let (a, b) = (a[key].as_str().unwrap_or(ALL), b[key].as_str().unwrap_or(ALL));
            a == b || is_pattern(a) || is_pattern(b)
        })
    };
    let mut again: Vec<Value> = Vec::new();
    for (at, group) in groups.iter().enumerate() {
        let asks = || groups[at + 1..].iter().copied().flatten().filter(|rule| rule["effect"] == "ask");
        for denial in group.iter().filter(|rule| rule["effect"] == "deny") {
            if asks().any(|ask| meet(ask, denial)) && !again.contains(denial) {
                again.push(denial.clone());
            }
        }
    }
    again
}

/// `ours` are the denials with their exceptions, behind the mode's own rules.
fn together(mode: PermissionMode, ours: Vec<Value>, theirs: Vec<Vec<Value>>, lent: Option<Value>) -> Vec<Value> {
    // Inside a group the last one that fits decides, as its author meant it.
    let groups: Vec<&[Value]> = [&ours[..]].into_iter().chain(theirs.iter().map(Vec::as_slice)).collect();
    let again = again(&groups);
    let (end, once_more) = (rule(WHOSE, END, "deny"), rule(WHOSE, AGAIN, "deny"));
    let mut all: Vec<Value> = own(mode).into_iter().chain(ours).chain([end.clone()]).collect();
    all.extend(theirs.into_iter().flat_map(|group| group.into_iter().chain([end.clone()])));
    if !again.is_empty() {
        all.extend([once_more].into_iter().chain(again).chain([end]));
    }
    // OpenCode's desktop lends it although the settings deny it otherwise.
    all.extend(lent);
    all
}

/// The rules of a session, by whose they are.
#[derive(Default)]
struct Parts {
    /// The denials of this app with their exceptions, without the mode's own rules.
    ours: Vec<Value>,
    /// What somebody else denies or wants to be asked about, such as another program that holds the session tighter.
    /// By when it was added.
    theirs: Vec<Vec<Value>>,
    /// The browser, while OpenCode's desktop lends it.
    lent: Option<Value>,
}

fn parts(info: &Value) -> Parts {
    let rules = info["permissions"].as_array().map_or(&[][..], Vec::as_slice);
    // Whatever stands behind it and is about it ends the loan.
    let about =
        |rule: &Value| rule["action"].as_str().is_some_and(|action| action == BROWSER || action.contains(['*', '?']));
    let last = rules.iter().rposition(about).filter(|at| is_browser(&rules[*at]) && rules[*at]["effect"] != "deny");
    let mut parts = Parts { lent: last.map(|at| rules[at].clone()), ..Parts::default() };
    let first = mode(info).map(own).filter(|own| rules.starts_with(own)).map_or(0, |own| own.len());
    let is_marked = rules.iter().any(is_whose);
    // Without a mark somebody put others in the place of ours, and what they say about everything is up to the mode.
    let whole =
        |rule: &Value| !is_marked && rule["action"] == ALL && rule["resource"] == ALL && rule["effect"] == "ask";
    let (mut is_ours, mut is_first, mut group) = (is_marked, true, Vec::new());
    for (at, rule) in rules.iter().enumerate().skip(first) {
        if is_whose(rule) {
            is_ours = rule["resource"] == AGAIN;
            is_first = false;
            parts.theirs.push(std::mem::take(&mut group));
        } else if is_ours {
            // Those that follow again are among the first.
            parts.ours.extend(is_first.then(|| rule.clone()));
        } else if rule["effect"] != "allow" && !whole(rule) && Some(at) != last {
            group.push(rule.clone());
        }
    }
    parts.theirs.push(group);
    // The same once more says nothing new.
    let all = std::mem::take(&mut parts.theirs);
    for group in all.into_iter().filter(|group| !group.is_empty()) {
        if !parts.theirs.contains(&group) {
            parts.theirs.push(group);
        }
    }
    parts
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
    fn the_agent_that_opencode_takes_is_only_told_when_it_is_sure() {
        let agent = |id: &str, mode: &str| json!({"id": id, "mode": mode});
        let lead = json!([agent("lead", "primary"), agent("build", "primary"), agent("helper", "subagent")]);
        let named = |ids: &[&str]| ids.iter().map(|id| json!({"info": {"default_agent": id}})).collect::<Value>();
        for (agents, settings, taken) in [
            (&lead, named(&["lead"]), Some("lead")),
            (&lead, named(&["build", "lead"]), Some("lead")),
            (&lead, json!([{"info": {}}]), Some("lead")),
            // The settings are newer than the list, or name one that isn't there.
            (&lead, named(&["lead", "build"]), None),
            (&lead, named(&["nobody"]), None),
            (&json!([agent("helper", "subagent")]), json!([]), None),
            (&json!([{"id": "title", "mode": "primary", "hidden": true}]), json!([]), None),
            (&json!([]), json!([]), None),
            (&lead, Value::Null, None),
        ] {
            assert_eq!(default_agent(agents, &settings).as_deref(), taken, "{agents} {settings}");
        }
    }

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

    /// Whether any of `rules` is about it.
    fn fits_any(rules: &[Value], action: &str, resource: &str) -> bool {
        let closed = |mut rule: Value| {
            rule["effect"] = "deny".into();
            rule
        };
        decide(&rules.iter().cloned().map(closed).collect::<Vec<_>>(), action, resource) == "deny"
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
    }

    /// The tasks' plugin writes the same for a Worker.
    #[test]
    fn the_rules_are_those_of_the_example() {
        let examples: Value = serde_json::from_str(include_str!("../../../format/modes.json")).unwrap();
        for example in examples.as_array().unwrap() {
            let mode = serde_json::from_value(example["mode"].clone()).unwrap();
            let agent = example["agent"].as_array().unwrap();
            assert_eq!(Value::from(rules(mode, agent)), example["rules"], "{mode:?} {agent:?}");
        }
        assert_eq!(overlap("*a*b*c*d*e*f*", "*f*e*d*c*b*a*"), None);
    }

    #[test]
    fn accepting_edits_asks_about_files_with_secrets_also_in_older_sessions() {
        let mode = PermissionMode::AcceptEdits;
        let now = own(mode);
        // Changes of such a file passed once, and a session has the rules of the day it was written.
        let is_new = |rule: &&Value| rule["action"] == "edit" && rule["resource"] != ALL;
        let before: Vec<Value> = now.iter().filter(|rule| !is_new(rule)).cloned().collect();
        let agents = [rule("shell", "rm *", "deny")];
        let older: Vec<Value> = before.into_iter().chain(agents.clone()).chain([rule(WHOSE, END, "deny")]).collect();
        let info = json!({"permissions": older, "metadata": keep(&Value::Null, mode)});
        assert_eq!(decide(&older, "edit", ".env"), "allow");
        assert_eq!(replaced(&info, mode, &agents), rules(mode, &agents), "the next look brings it up to date");
        for rules in [rules(mode, &agents), replaced_beside(&info, mode, &agents)] {
            for action in ["read", "edit"] {
                for file in [".env", "app/.env", ".env.local"] {
                    assert_eq!(decide(&rules, action, file), "ask", "{action} {file}");
                }
            }
            assert_eq!(decide(&rules, "shell", "rm x"), "deny");
        }
        for file in ["src/a.rs", ".env.example"] {
            assert_eq!(decide(&now, "edit", file), "allow", "{file}");
        }
    }

    #[test]
    fn asking_first_looks_around_by_itself_also_in_older_sessions() {
        let mode = PermissionMode::AskFirst;
        let agents = [rule("shell", "rm *", "deny"), rule("read", "closed/*", "deny")];
        // It asked about everything once.
        let older = [rule(ALL, ALL, "ask"), rule("question", ALL, "allow")];
        let older: Vec<Value> = older.into_iter().chain(agents.clone()).chain([rule(WHOSE, END, "deny")]).collect();
        let info = json!({"permissions": older, "metadata": keep(&Value::Null, mode)});
        assert_eq!(replaced(&info, mode, &agents), rules(mode, &agents), "the next look brings it up to date");
        let kept = replaced_beside(&info, mode, &agents);
        for (action, resource, now) in [
            ("read", "src/a.rs", "allow"),
            ("read", ".env.example", "allow"),
            ("glob", "*.rs", "allow"),
            ("grep", "lamp", "allow"),
            ("question", "x", "allow"),
            ("read", ".env", "ask"),
            ("read", "app/.env.local", "ask"),
            ("read", ".envrc", "ask"),
            ("read", ".git/config", "ask"),
            ("read", ".git/HEAD", "allow"),
            ("edit", "src/a.rs", "ask"),
            ("shell", "ls", "ask"),
            ("external_directory", "/etc/*", "ask"),
            ("webfetch", "https://example.com", "ask"),
            ("something_new", "x", "ask"),
            ("read", "closed/a", "deny"),
            ("shell", "rm x", "deny"),
        ] {
            assert_eq!(decide(&rules(mode, &agents), action, resource), now, "{action} {resource}");
            // While the settings can't be read whole, it is never freer than that.
            let strict = |effect: &str| ["deny", "ask", "allow"].iter().position(|known| *known == effect).unwrap();
            assert!(strict(&decide(&kept, action, resource)) <= strict(now), "{action} {resource}");
        }
    }

    /// The browser is lent until somebody says something else about it, or about everything.
    #[test]
    fn a_loan_ends_with_what_is_said_about_it_later() {
        let agents = [rule(BROWSER, ALL, "deny")];
        let lent = rule(BROWSER, ALL, "allow");
        for (later, is) in [
            (rule("shell", ALL, "ask"), "allow"),
            (rule(ALL, ALL, "ask"), "deny"),
            (rule("b*", ALL, "deny"), "deny"),
            (rule(BROWSER, ALL, "deny"), "deny"),
        ] {
            let mut info = json!({"metadata": keep(&Value::Null, PermissionMode::FullAccess)});
            info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
            info["permissions"].as_array_mut().unwrap().extend([lent.clone(), later.clone()]);
            for _ in 0..2 {
                info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
                assert_eq!(decide(info["permissions"].as_array().unwrap(), BROWSER, "x"), is, "{later}");
            }
        }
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
                assert_eq!(rules.len(), own(mode).len() + 3, "with the end of ours and of theirs");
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

    /// Whatever stands in a session: when it gets the mode of who made it, nothing is allowed that wasn't before.
    #[test]
    fn a_session_that_is_adopted_never_gets_more_rights() {
        let mut state = 0x1234_5678_u32;
        let mut pick = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % n
        };
        let (actions, resources) = (["*", "shell", "edit", "read", BROWSER], ["*", "a*", "ab", "*.env", "b"]);
        let mut some = |most: usize| -> Vec<Value> {
            let count = pick(most);
            let rule = |_| rule(actions[pick(5)], resources[pick(5)], ["allow", "deny", "ask"][pick(3)]);
            (0..count).map(rule).collect()
        };
        let freedom = |rules: &[Value], action: &str, resource: &str| {
            ["deny", "ask", "allow"].iter().position(|effect| decide(rules, action, resource) == *effect).unwrap()
        };
        let mut adoptions = 0;
        for _ in 0..3000 {
            for (mode, _) in MODES {
                let mut before = if some(2).is_empty() { rules(mode, &some(4)) } else { own(mode) };
                before.extend(some(4));
                let info = json!({"permissions": before});
                let Some(mode) = looks_inherited(&info) else { continue };
                adoptions += 1;
                let mut info = adopted(&info, mode);
                let agents = some(4);
                for step in [replaced_beside, replaced, replaced] {
                    info["permissions"] = step(&info, mode, &agents).into();
                    let after = info["permissions"].as_array().unwrap();
                    for (action, resource) in
                        actions[1..].iter().flat_map(|action| ["ab", "b", "x.env", "c"].map(|what| (*action, what)))
                    {
                        let (was, is) = (freedom(&before, action, resource), freedom(after, action, resource));
                        assert!(is <= was, "{action} {resource}\nbefore {before:#?}\nafter {after:#?}");
                    }
                }
            }
        }
        assert!(adoptions > 1000, "{adoptions}");
    }

    /// Whatever anybody adds or was there before: what ours denies stays denied, what theirs denies stays denied, and what
    /// either wants to be asked about is never allowed without asking. For each command, and at every later look.
    #[test]
    fn the_stricter_of_ours_and_theirs_holds() {
        let mut state = 0x0bad_cafe_u32;
        let mut pick = move |n: usize| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as usize % n
        };
        let (actions, resources) = (["*", "shell", "edit", "re*"], ["*", "a*", "ab", "*.env", "b"]);
        let samples: Vec<(&str, &str)> = ["shell", "edit", "read", "other"]
            .iter()
            .flat_map(|action| ["ab", "abc", "b", "x.env", "z"].map(|resource| (*action, resource)))
            .collect();
        let freedom = |word: &str| ["deny", "ask", "allow"].iter().position(|effect| *effect == word).unwrap();
        let mut counts = [0; 3];
        for round in 0..1500 {
            let mut some = |most: usize| -> Vec<Value> {
                let count = pick(most);
                let rule = |_| rule(actions[pick(4)], resources[pick(5)], ["allow", "deny", "ask"][pick(3)]);
                (0..count).map(rule).collect()
            };
            let mode = MODES[round % 3].0;
            let maker = some(4);
            // Each has to hold by itself: what this app denied last, and what others said since.
            let mut ours = vec![rules(mode, &maker)];
            let mut theirs = vec![some(4)];
            let mut info =
                json!({"permissions": rules(mode, &maker).into_iter().chain(theirs[0].clone()).collect::<Vec<_>>()});
            if round % 2 == 0 {
                info["metadata"] = keep(&info, mode);
            } else {
                // It was made by an agent, so all that it had counts, as it was.
                theirs = vec![info["permissions"].as_array().unwrap().clone()];
                ours.clear();
                info = adopted(&info, mode);
            }
            for look in 0..5 {
                let agents = some(5);
                let is_whole = look % 2 == 1;
                let step = if is_whole { replaced } else { replaced_beside };
                if is_whole {
                    ours.clear();
                }
                ours.push(rules(mode, &agents));
                info["permissions"] = step(&info, mode, &agents).into();
                let after = info["permissions"].as_array().unwrap().clone();
                assert_eq!(step(&info, mode, &agents), after, "it neither grows nor changes sides");
                for (action, resource) in &samples {
                    let is = freedom(&decide(&after, action, resource));
                    let case = || {
                        format!("{mode:?} {action} {resource}\nours {ours:#?}\ntheirs {theirs:#?}\nafter {after:#?}")
                    };
                    let ours = ours.iter().map(|rules| freedom(&decide(rules, action, resource))).min().unwrap();
                    assert!(is <= ours, "{}", case());
                    for group in theirs.iter().filter(|group| fits_any(group, action, resource)) {
                        assert!(is <= freedom(&decide(group, action, resource)), "{}", case());
                    }
                    counts[is] += 1;
                }
                let more = some(3);
                theirs.push(more.clone());
                info["permissions"].as_array_mut().unwrap().extend(more);
            }
        }
        assert!(counts.iter().all(|count| *count > 2000), "{counts:?}");
    }

    /// The settings deny something, and another program wants to be asked about all of its kind. An "always" that was saved
    /// would answer the question.
    #[test]
    fn a_question_of_somebody_else_does_not_open_what_the_settings_deny() {
        let agents = [rule("shell", "touch denied*", "deny")];
        let mut info = json!({"metadata": keep(&Value::Null, PermissionMode::FullAccess)});
        info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
        info["permissions"].as_array_mut().unwrap().push(rule("shell", ALL, "ask"));
        for step in [replaced, replaced_beside] {
            let rules = step(&info, PermissionMode::FullAccess, &agents);
            assert_eq!(decide(&rules, "shell", "touch denied.txt"), "deny");
            assert_eq!(decide(&rules, "shell", "touch other"), "ask");
            assert_eq!(decide(&rules, "edit", "a"), "allow");
        }
        // The settings let go, and only the question is left.
        info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
        let rules = replaced(&info, PermissionMode::FullAccess, &[]);
        assert_eq!(decide(&rules, "shell", "touch denied.txt"), "ask");
    }

    /// A session of another program, or one from a build that didn't end its rules, can begin like one of ours.
    #[test]
    fn only_rules_with_our_end_are_the_ones_of_a_maker() {
        for (mode, _) in MODES {
            for more in [vec![], vec![rule("shell", ALL, "ask")], vec![rule("shell", ALL, "deny")]] {
                let theirs: Vec<Value> = own(mode).into_iter().chain(more).collect();
                assert_eq!(looks_inherited(&json!({"permissions": theirs})), None, "{mode:?}");
            }
        }
    }

    /// Somebody else can hold a session tighter by an "ask" as well as by a denial.
    #[test]
    fn what_somebody_else_wants_to_be_asked_about_stays() {
        let (ask, deny) = (rule("shell", ALL, "ask"), rule("edit", "docs/*", "deny"));
        let agents = [deny.clone(), rule("edit", "docs/a", "allow")];
        let mut added = json!({"metadata": keep(&Value::Null, PermissionMode::FullAccess)});
        added["permissions"] = rules(PermissionMode::FullAccess, &agents).into();
        let mut whole = added.clone();
        added["permissions"].as_array_mut().unwrap().extend([ask.clone(), deny.clone()]);
        let mut asking = whole.clone();
        whole["permissions"] = json!([rule(ALL, ALL, "allow"), ask, deny]);
        asking["permissions"] = json!([rule(ALL, ALL, "ask"), ask, deny]);
        for mut info in [added, whole, asking] {
            for _ in 0..2 {
                info["permissions"] = replaced(&info, PermissionMode::FullAccess, &agents).into();
                let rules = info["permissions"].as_array().unwrap();
                assert_eq!(decide(rules, "shell", "ls"), "ask");
                assert_eq!(decide(rules, "edit", "docs/a"), "deny", "our exception isn't theirs");
                assert_eq!(decide(rules, "read", "a"), "allow", "the rest has the mode that the user chose");
            }
        }
    }

    #[test]
    fn a_session_that_an_agent_made_has_the_mode_of_its_maker() {
        use PermissionMode::{AcceptEdits, AskFirst, Auto, FullAccess};
        let agents = [rule("shell", "rm *", "deny")];
        for (mode, _) in MODES {
            let made = json!({"permissions": rules(mode, &agents)});
            // "Auto" has the rules of "accept edits". When either could have made it, it gets the one that allows less.
            let told = if mode == Auto { AcceptEdits } else { mode };
            assert_eq!(inherited(&made, &[AskFirst, AcceptEdits, Auto, FullAccess]), Some(told));
            assert_eq!(inherited(&made, &[FullAccess, Auto, AcceptEdits, AskFirst]), Some(told), "in any order");
            assert_eq!(looks_inherited(&made), Some(told));
            assert_eq!(inherited(&made, &[mode]), Some(mode));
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
