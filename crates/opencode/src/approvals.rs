//! What an approval is really about. OpenCode's client hands on only a part of it: a command without the folder it runs in
//! and what stands around it, a file without its change. The rest is read here, before the window hears of the approval.

use std::collections::HashMap;
use std::time::Duration;

use opencode_kit::async_task::sleep_async;
use opencode_kit::client::Server;
use opencode_kit::model::parse_message;
use serde_json::Value;
use types::{Automation, Message, Runs, Step};

use crate::files;
use crate::translate;

/// How often, and how far apart, the server is asked for a call that it doesn't have yet.
const TRIES: usize = 4;
const TRY_AGAIN: Duration = Duration::from_millis(250);

/// What OpenCode's client leaves out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rest {
    /// What it would allow from then on.
    pub always: Vec<String>,
    pub automation: Option<Automation>,
    pub step: Option<Box<Step>>,
    pub folder: Option<String>,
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

fn said(approval: &Value) -> Rest {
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

/// The rest of the approvals `ids` of `session`. One that couldn't be read has nothing in it.
pub async fn read(server: &Server, session: &str, ids: Vec<String>) -> HashMap<String, Rest> {
    let mut found: HashMap<String, Rest> = HashMap::new();
    for again in 0..TRIES {
        if again > 0 {
            sleep_async(TRY_AGAIN).await;
        }
        let listed = server.get(&format!("/api/session/{session}/permission")).await.unwrap_or_default();
        let rows = listed["data"].as_array().cloned().unwrap_or_default();
        for row in rows {
            let Some(id) = row["id"].as_str().filter(|id| ids.iter().any(|asked| asked == id)) else { continue };
            if found.get(id).is_none_or(|rest| rest.step.is_none()) {
                found.insert(id.to_owned(), whole(server, session, &row).await);
            }
        }
        let is_whole = |id: &String| found.get(id).is_some_and(|rest| rest.step.is_some());
        if ids.iter().all(is_whole) {
            break;
        }
    }
    ids.into_iter().map(|id| (id.clone(), found.remove(&id).unwrap_or_default())).collect()
}

async fn whole(server: &Server, session: &str, approval: &Value) -> Rest {
    let mut rest = said(approval);
    let Some((message, call)) = source(approval) else { return rest };
    let found = server.get(&format!("/api/session/{session}/message/{message}")).await.unwrap_or_default();
    rest.step = step(&found["data"], call, &approval["metadata"]).map(Box::new);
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
    let Message::Reply(reply) = translate::message(&parse_message(message)?) else { return None };
    let mut step = reply.steps().find(|step| step.id == id)?.clone();
    let changes: Vec<_> = about["files"].as_array().into_iter().flatten().filter_map(files::change).collect();
    if !changes.is_empty() {
        step.changes = changes;
    }
    Some(step)
}

/// `given` seen from `home`, without its `..`. `None` when only the server knows what it means.
fn folder(home: &str, given: &str) -> Option<String> {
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
    fn a_folder_is_the_one_where_the_command_ends_up() {
        let from = |given: &str| folder("/work/house", given);
        assert_eq!(from("").as_deref(), Some("/work/house"));
        assert_eq!(from("docs/./a").as_deref(), Some("/work/house/docs/a"));
        assert_eq!(from("docs/../../other").as_deref(), Some("/work/other"));
        assert_eq!(from("/etc").as_deref(), Some("/etc"));
        assert_eq!(from("~/x"), None);
    }
}
