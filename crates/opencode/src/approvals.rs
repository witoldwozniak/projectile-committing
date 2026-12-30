//! What an approval is really about. OpenCode's client hands on only a part of it: a command without the folder it runs in
//! and what stands around it, a file without its change. The rest is read here, before the window hears of the approval.

use std::collections::HashMap;
use std::time::Duration;

use opencode_kit::async_task::sleep_async;
use opencode_kit::client::Server;
use opencode_kit::model::parse_message;
use serde_json::Value;
use types::agents::Refusal;
use types::{Automation, Change, Message, Runs, Step};

use crate::calls::refusal;
use crate::files;
use crate::going_back::EDITS;
use crate::guard::Shared;
use crate::kinds::Kinds;
use crate::outdated::{self, Found};
use crate::translate;

/// How often, and how far apart, the server is asked for a call that it doesn't have yet.
const TRIES: usize = 30;
const SOON: usize = 4;
const TRY_AGAIN: Duration = Duration::from_millis(250);
const TRY_LATER: Duration = Duration::from_secs(2);

/// How many bytes of a change are shown. A window that draws more takes too long, and nobody reads that much.
const SHOWN: usize = 200_000;

/// Said when a change can't be read.
pub const GONE: &str = "This request isn't waiting any more, or isn't known here, so its change can't be read.";

/// What OpenCode's client leaves out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rest {
    /// What it would allow from then on.
    pub always: Vec<String>,
    pub automation: Option<Automation>,
    pub step: Option<Box<Step>>,
    pub folder: Option<String>,
    /// The files whose change is there only in part.
    pub cut: Vec<String>,
    /// Whether the agent's own words are there only in part.
    pub input_cut: bool,
    /// What the change doesn't say about its files.
    pub found: Found,
}

/// The call that `approval` comes from: the message it is in, and its id.
fn source(approval: &Value) -> Option<(&str, &str)> {
    let source = &approval["source"];
    Some((source["messageID"].as_str()?, source["id"].as_str()?))
}

/// What the server's words for `approval` say by themselves. `None` when they name a call, which has to be read.
pub fn at_once(approval: &Value) -> Option<Rest> {
    source(approval).is_none().then(|| said(approval))
}

/// The same for any approval, without the call that it may name.
pub fn said(approval: &Value) -> Rest {
    let always = approval["save"].as_array().into_iter().flatten().filter_map(Value::as_str);
    Rest {
        always: always.map(str::to_owned).collect(),
        automation: automation(&approval["metadata"]),
        ..Rest::default()
    }
}

fn automation(about: &Value) -> Option<Automation> {
    let text = |key: &str| about[key].as_str().map(str::to_owned);
    let runs = text("command").map(Runs::Command).or(text("code").map(Runs::Code)).or(text("prompt").map(Runs::Prompt));
    let unattended = about["unattended"] == true;
    Some(Automation { name: text("automation")?, when: when(&about["trigger"]), unattended, runs })
}

fn when(trigger: &Value) -> Option<String> {
    let text = |key: &str| trigger[key].as_str();
    let words = match trigger["type"].as_str()? {
        "at" => format!("once, {}", text("at")?),
        "every" => format!("every {}", text("every")?),
        "cron" => format!("at the times of the cron line {}", text("cron")?),
        "event" => format!("whenever {} says {}", text("server")?, text("event")?),
        _ => return None,
    };
    Some(text("tz").map_or(words.clone(), |zone| format!("{words} ({zone})")))
}

/// The rest of the approval `id` of `session`. It has no call in it when the server doesn't give that. `is_new`: the agent
/// asks this moment.
pub async fn read(server: &Server, shared: &Shared, session: &str, id: &str, is_new: bool) -> Rest {
    let mut found = Rest::default();
    let mut files = None;
    for again in 0..TRIES {
        if again > 0 {
            sleep_async(if again < SOON { TRY_AGAIN } else { TRY_LATER }).await;
        }
        let Ok(listed) = server.get(&format!("/api/session/{session}/permission")).await else { continue };
        let row = listed["data"].as_array().into_iter().flatten().find(|row| row["id"] == *id);
        // Somebody answered it.
        let Some(row) = row else { break };
        // Before anything else: the person can change a file any moment.
        if files.is_none() {
            files = Some(outdated::remember(server, &shared.asked, session, row, is_new && again == 0).await);
        }
        found = Rest { found: files.clone().unwrap_or_default(), ..whole(server, session, row).await };
        if found.step.is_some() || source(row).is_none() {
            break;
        }
    }
    found
}

/// The whole change that the approval `id` of `session` would make to `path`.
pub async fn change(server: &Server, session: &str, id: &str, path: &str) -> Result<String, Refusal> {
    let no = |why: String| Refusal::Failed(why);
    let listed = server.get(&format!("/api/session/{session}/permission")).await.map_err(|e| refusal(&e))?;
    let row = listed["data"].as_array().into_iter().flatten().find(|row| row["id"] == *id);
    let row = row.ok_or_else(|| no(GONE.into()))?;
    let mut changes = changes(&row["metadata"]);
    if changes.is_empty()
        && let Some((message, call)) = source(row)
    {
        let found = server.get(&format!("/api/session/{session}/message/{message}")).await.map_err(|e| refusal(&e))?;
        changes = step(&found["data"], call, &row["metadata"]).map(|step| step.changes).unwrap_or_default();
    }
    // OpenCode's `patch` lists a file once for each part of its patch.
    let parts: Vec<Change> = changes.into_iter().filter(|change| change.path == path).collect();
    if parts.is_empty() {
        return Err(no(format!("This request doesn't change {path}.")));
    }
    let mut whole = String::new();
    for part in parts {
        whole += &part.patch.ok_or_else(|| no(format!("What would change in {path} isn't known.")))?;
        if !whole.ends_with('\n') {
            whole.push('\n');
        }
    }
    Ok(whole)
}

/// The changes that the metadata `about` an approval name.
fn changes(about: &Value) -> Vec<Change> {
    about["files"].as_array().into_iter().flatten().filter_map(files::change).collect()
}

async fn whole(server: &Server, session: &str, approval: &Value) -> Rest {
    let mut rest = said(approval);
    let Some((message, call)) = source(approval) else { return rest };
    let found = server.get(&format!("/api/session/{session}/message/{message}")).await.unwrap_or_default();
    rest.step = step(&found["data"], call, &approval["metadata"]).map(Box::new);
    (rest.cut, rest.input_cut) = rest.step.as_mut().map(|step| cut(step)).unwrap_or_default();
    let command = |step: &Step| step.input["command"].is_string();
    let runs = matches!(&rest.automation, Some(Automation { runs: Some(Runs::Command(_)), .. }));
    if runs || rest.step.as_deref().is_some_and(command) {
        let info = server.get(&format!("/api/session/{session}")).await.unwrap_or_default();
        let given = rest.step.as_deref().and_then(|step| step.input["workdir"].as_str()).unwrap_or_default();
        rest.folder = info["data"]["location"]["directory"].as_str().and_then(|home| folder(home, given));
    }
    rest
}

/// The call `id` in `message`, with what it would change in files.
fn step(message: &Value, id: &str, about: &Value) -> Option<Step> {
    let Message::Reply(reply) = translate::message(&parse_message(message)?, &Kinds::of(std::slice::from_ref(message)))
    else {
        return None;
    };
    let mut step = reply.steps().find(|step| step.id == id)?.clone();
    let changes = changes(about);
    if !changes.is_empty() {
        step.changes = changes;
    }
    Some(step)
}

/// Shortens what `step` would change in files where that is too large. Returns the files, and whether the agent's own words
/// were shortened. Only what goes into files: what is to be run stands there whole, however long it is.
fn cut(step: &mut Step) -> (Vec<String>, bool) {
    let mut files: Vec<String> = Vec::new();
    // A file can stand there several times, once for each part of a patch.
    let mut left: HashMap<&str, usize> = HashMap::new();
    for change in &mut step.changes {
        let Some(patch) = &mut change.patch else { continue };
        let left = left.entry(&change.path).or_insert(SHOWN);
        if shorten(patch, *left) && !files.contains(&change.path) {
            files.push(change.path.clone());
        }
        *left -= patch.len();
    }
    // The agent's words hold the new text once more.
    let input = EDITS.contains(&step.tool.as_str()) && shorten_all(&mut step.input);
    (files, input)
}

/// Shortens every text in `value` that is too large. Returns whether there was any.
fn shorten_all(value: &mut Value) -> bool {
    match value {
        Value::String(text) => shorten(text, SHOWN),
        Value::Array(all) => all.iter_mut().fold(false, |any, value| shorten_all(value) | any),
        Value::Object(all) => all.values_mut().fold(false, |any, value| shorten_all(value) | any),
        _ => false,
    }
}

/// Cuts `text` at the end of a line when it has more than `most` bytes. Returns whether it had.
fn shorten(text: &mut String, most: usize) -> bool {
    if text.len() <= most {
        return false;
    }
    let end = text.floor_char_boundary(most);
    text.truncate(text[..end].rfind('\n').map_or(end, |line| line + 1));
    true
}

/// `given` seen from `home`, without its `..`. `None` when only the server knows what it means.
pub(crate) fn folder(home: &str, given: &str) -> Option<String> {
    if !home.starts_with('/') || given.starts_with(['~', '$']) {
        return None;
    }
    let path = if given.starts_with('/') { given.to_owned() } else { format!("{home}/{given}") };
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    Some(format!("/{}", parts.join("/")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_automation_says_what_runs_and_when() {
        let every = json!({"type": "every", "every": "1 minute"});
        let about = json!({"automation": "Tidy", "unattended": true, "trigger": every, "command": "rm -r out"});
        let runs = Some(Runs::Command("rm -r out".into()));
        let tidy = Automation { name: "Tidy".into(), when: Some("every 1 minute".into()), unattended: true, runs };
        assert_eq!(at_once(&json!({"id": "a", "metadata": about})).unwrap().automation, Some(tidy));
        assert_eq!(automation(&json!({"command": "ls"})), None, "an ordinary command");
        let bare = automation(&json!({"automation": "New", "trigger": {"type": "new"}})).unwrap();
        assert_eq!((bare.when, bare.runs, bare.unattended), (None, None, false), "nothing is guessed");
        let words = |trigger: Value| when(&trigger).unwrap();
        assert_eq!(words(json!({"type": "at", "at": "in 20 minutes"})), "once, in 20 minutes");
        let cron = json!({"type": "cron", "cron": "0 9 * * *", "tz": "UTC"});
        assert_eq!(words(cron), "at the times of the cron line 0 9 * * * (UTC)");
    }

    #[test]
    fn a_very_large_change_is_cut_and_says_so() {
        let change = |path: &str, patch: String| types::Change {
            path: path.into(),
            patch: Some(patch),
            ..files::change(&json!({"file": path})).unwrap()
        };
        let large = "+żółw\n".repeat(SHOWN);
        let mut step =
            Step { changes: vec![change("small", "+a\n".into()), change("large", large.clone())], ..Step::default() };
        assert_eq!(cut(&mut step), (vec!["large".to_owned()], false));
        let shown = step.changes[1].patch.as_ref().unwrap();
        assert!(
            shown.len() <= SHOWN && shown.len() > SHOWN - 20 && shown.ends_with("żółw\n") && large.starts_with(shown)
        );
        assert_eq!(step.changes[0].patch.as_deref(), Some("+a\n"));
        let mut line = Step { changes: vec![change("line", "ż".repeat(SHOWN))], ..Step::default() };
        assert_eq!(cut(&mut line).0, ["line"], "without an end of a line");
        // A new file stands in the agent's words too. What is to be run is never cut.
        let input = json!({"path": "new.md", "content": large, "more": [{"text": large}]});
        let mut write = Step { tool: "write".into(), input: input.clone(), ..Step::default() };
        assert_eq!(cut(&mut write), (Vec::new(), true), "no change is there, so none is cut");
        assert!(write.input.to_string().len() < 3 * SHOWN, "{}", write.input.to_string().len());
        let mut both = Step { changes: vec![change("sub/new.md", large.clone())], ..write.clone() };
        both.input = input.clone();
        assert_eq!(cut(&mut both), (vec!["sub/new.md".to_owned()], true));
        // The agent wrote all of a file in which little changes.
        let mut little = Step { changes: vec![change("new.md", "+a\n".into())], input, ..write };
        assert_eq!(cut(&mut little), (Vec::new(), true), "its change is there whole");
        // A patch can change one file in several parts, which count together.
        let half = "+żółw\n".repeat(SHOWN / 12);
        let parts = ["a", "b", "a", "a"].map(|path| change(path, half.clone()));
        let mut patch = Step { changes: parts.into(), ..Step::default() };
        assert_eq!(cut(&mut patch).0, ["a"], "once");
        let sizes: Vec<usize> = patch.changes.iter().map(|change| change.patch.as_ref().unwrap().len()).collect();
        assert_eq!((sizes[0], sizes[1]), (half.len(), half.len()));
        assert!(sizes[0] + sizes[2] + sizes[3] <= SHOWN && sizes[2] > 0, "{sizes:?}");
        let run = json!({"command": large});
        let mut shell = Step { tool: "shell".into(), input: run.clone(), ..Step::default() };
        assert_eq!((cut(&mut shell), shell.input), ((Vec::new(), false), run));
    }

    #[test]
    fn a_folder_is_the_one_where_the_command_ends_up() {
        let from = |given: &str| folder("/work/house", given);
        assert_eq!(from("").as_deref(), Some("/work/house"));
        assert_eq!(from("docs/./a").as_deref(), Some("/work/house/docs/a"));
        assert_eq!(from("docs/../../other").as_deref(), Some("/work/other"));
        assert_eq!(from("/etc").as_deref(), Some("/etc"));
        assert_eq!(from("~/x"), None);
    }
}
