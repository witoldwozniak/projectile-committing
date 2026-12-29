//! Why a session stands still, and what the adapter keeps about it: OpenCode knows neither a limit that somebody waits
//! for, nor that a run was cut off when the server went away.

use opencode_kit::model::{StepError, parse_session};
use serde_json::{Value, json};
use types::agents::PermissionMode;
use types::{ModelChoice, Time, UsedUp};

use crate::permissions;
use crate::usage::claudes_limit;

/// Where the note stands in a session's metadata, which OpenCode keeps without looking inside.
pub const NOTE: &str = "projectile-committing";

/// Where a session's metadata names the one that it is shown under. OpenCode wakes the parent of a thread after each run,
/// so who doesn't want that makes a session without one and names it here. An agent can write it, so it says where a session
/// is shown and nothing else: no mode, no rights.
const PARENT: &str = "projectile-committing-parent";

/// The failures that mean a used-up limit, as OpenCode names them (`packages/core/src/session/to-session-error.ts`).
/// `provider.rate-limit` isn't one: that is too many calls in a short time, and OpenCode tries again by itself.
const USED_UP: [&str; 8] = [
    "provider.quota",
    "provider.chatgpt-limit",
    "provider.chatgpt-workspace-limit",
    "provider.go-limit",
    "provider.budget-limit",
    "provider.model-budget-limit",
    "provider.free-limit",
    "provider.go-active",
];

/// What subscriptions say when a limit is used up, under the name of a rate limit.
const SUBSCRIPTION_WORDS: [&str; 4] =
    ["usage limit", "usage_limit_reached", "subscription limit reached", "\"ratelimittype\""];

/// The limit that is used up, when `error` says so. `at` is when it happened, and `provider` who was asked.
pub fn used_up(error: &StepError, provider: &str, at: Time) -> Option<UsedUp> {
    let body = error.body.as_deref().unwrap_or_default();
    let said = format!("{} {body}", error.message).to_lowercase();
    let subscription =
        error.kind == "provider.rate-limit" && SUBSCRIPTION_WORDS.iter().any(|words| said.contains(words));
    if !USED_UP.contains(&error.kind.as_str()) && !subscription {
        return None;
    }
    let body: Value = serde_json::from_str(body).unwrap_or_default();
    // ChatGPT puts it into `error`, Claude's program doesn't.
    let field = |name: &str| [&body["error"][name], &body[name]].into_iter().find(|value| !value.is_null()).cloned();
    let renews = field("resets_at").or(field("resetsAt")).and_then(|seconds| seconds.as_i64()).map(|s| s * 1000);
    let renews = renews.or(field("resets_in_seconds").and_then(|s| s.as_i64()).map(|s| at + s * 1000));
    let window = field("rateLimitType").and_then(|name| name.as_str().map(claudes_limit));
    let named = body["metadata"]["limitName"].as_str().or(body["error"]["metadata"]["limitName"].as_str());
    Some(UsedUp {
        provider: provider.to_owned(),
        limit: window.or(named.map(str::to_owned)),
        renews: renews.or(error.retry_after_ms.map(|wait| at + wait)),
    })
}

/// A session that goes on by itself at `at`.
#[derive(Clone, Debug, PartialEq)]
pub struct Later {
    pub at: Time,
    /// The message that tells the agent to go on. Every window that is open sends it, and it arrives once.
    pub id: String,
    pub model: Option<ModelChoice>,
    /// When a window tried it for the first time. It didn't get through, as long as this is there.
    pub tried: Option<Time>,
}

/// What the adapter keeps in a session.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Note {
    /// A run that starts later than this makes the note old.
    pub made: Time,
    /// A restart cut the run off, and it waits for the person.
    pub restart: bool,
    /// How often in a row it went on after a restart and was cut off again.
    pub restarts: u32,
    /// The limit that it waits for.
    pub limit: Option<UsedUp>,
    pub later: Option<Later>,
    /// When the person stopped what was about to go on. Every window reads this before it tells the agent anything.
    pub stopped: Option<Time>,
}

impl Note {
    /// The note in the session `info`, unless a run has begun since it was made.
    pub fn valid(info: &Value) -> Option<Note> {
        let busy = parse_session(info).busy.get();
        Note::of(info).filter(|note| busy.is_none_or(|busy| busy <= note.made))
    }

    /// The note in the session `info`. A copy or a thread of a session gets its metadata too, but not its note.
    pub fn of(info: &Value) -> Option<Note> {
        let note = &info["metadata"][NOTE];
        if note["session"] != info["id"] || !note.is_object() {
            return None;
        }
        let later = |later: &Value| {
            Some(Later {
                at: later["at"].as_i64()?,
                id: later["id"].as_str()?.to_owned(),
                model: choice(&later["model"]),
                tried: later["tried"].as_i64(),
            })
        };
        Some(Note {
            made: note["made"].as_i64()?,
            restart: note["restart"] == json!(true),
            restarts: note["restarts"].as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0),
            limit: serde_json::from_value(note["limit"].clone()).unwrap_or(None),
            later: later(&note["later"]),
            stopped: note["stopped"].as_i64(),
        })
    }

    /// The metadata of the session `info` with `note` in it, or without any.
    pub fn put(info: &Value, note: Option<&Note>) -> Value {
        let mut metadata = if info["metadata"].is_object() { info["metadata"].clone() } else { json!({}) };
        let fields = metadata.as_object_mut().expect("made one above");
        match note {
            Some(note) => {
                let later = note.later.as_ref();
                let later = later.map(|later| {
                    let model = later.model.as_ref();
                    let model = model.map(|m| json!({"provider": m.provider, "id": m.id, "effort": m.effort}));
                    json!({"at": later.at, "id": later.id, "model": model, "tried": later.tried})
                });
                let (made, restart, restarts) = (note.made, note.restart, note.restarts);
                let session = &info["id"];
                let note = json!({
                    "session": session, "made": made, "restart": restart, "restarts": restarts, "limit": note.limit,
                    "later": later, "stopped": note.stopped,
                });
                fields.insert(NOTE.to_owned(), note)
            }
            None => fields.remove(NOTE),
        };
        metadata
    }
}

fn choice(value: &Value) -> Option<ModelChoice> {
    let text = |key: &str| value[key].as_str().map(str::to_owned);
    Some(ModelChoice { provider: text("provider")?, id: text("id")?, effort: text("effort") })
}

/// What a session has that OpenCode's client doesn't hand on.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Details {
    pub permissions: Option<PermissionMode>,
    pub note: Option<Note>,
    /// The session under which a program wants it shown ([`PARENT`]).
    pub under: Option<String>,
}

impl Details {
    pub fn of(info: &Value) -> Details {
        let under = info["metadata"][PARENT].as_str();
        let is_id = |id: &&str| id.starts_with("ses_") && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let under = under.filter(is_id).map(str::to_owned);
        Details { permissions: permissions::mode(info), note: Note::of(info), under }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(kind: &str, message: &str, body: &Value) -> StepError {
        let error = json!({"type": kind, "message": message, "response": {"body": body.to_string()}});
        StepError::parse(&error).unwrap()
    }

    #[test]
    fn a_used_up_limit_is_told_from_other_failures() {
        let none = json!({});
        assert!(used_up(&error("provider.quota", "Usage limit reached", &none), "p", 0).is_some());
        for (kind, message) in [
            ("provider.rate-limit", "Too many requests, slow down"),
            ("provider.auth", "Usage limit reached"),
            ("provider.internal", "Overloaded"),
            ("unknown", "limit"),
        ] {
            assert_eq!(used_up(&error(kind, message, &none), "p", 0), None, "{kind}");
        }
    }

    #[test]
    fn a_used_up_limit_says_which_and_when_it_renews() {
        let claude = json!({"status": "rejected", "rateLimitType": "five_hour", "resetsAt": 9000});
        let limit = used_up(&error("provider.rate-limit", "You've hit your limit", &claude), "claude-agent", 5);
        let (provider, name) = ("claude-agent".to_owned(), Some("5 hours".to_owned()));
        assert_eq!(limit, Some(UsedUp { provider, limit: name, renews: Some(9_000_000) }));

        let chatgpt = json!({"error": {"type": "usage_limit_reached", "resets_in_seconds": 60}});
        let limit = used_up(&error("provider.rate-limit", "The usage limit has been reached", &chatgpt), "openai", 5);
        assert_eq!(limit.unwrap().renews, Some(60_005));

        let mut unknown = error("provider.quota", "Usage limit reached", &json!({}));
        assert_eq!(used_up(&unknown, "p", 5).unwrap().renews, None, "nobody told, so it isn't guessed");
        unknown.retry_after_ms = Some(10);
        assert_eq!(used_up(&unknown, "p", 5).unwrap().renews, Some(15));
    }

    #[test]
    fn a_note_stays_with_its_session_and_leaves_the_rest_alone() {
        let model = Some(ModelChoice { provider: "p".into(), id: "m".into(), effort: None });
        let later = Some(Later { at: 7, id: "msg_1".into(), model, tried: Some(8) });
        let limit = Some(UsedUp { provider: "p".into(), limit: Some("Week".into()), renews: None });
        let note = Note { made: 3, restart: true, restarts: 2, limit, later, stopped: Some(9) };
        let mut info = json!({"id": "ses_a", "metadata": {"theirs": 1}});
        info["metadata"] = Note::put(&info, Some(&note));
        assert_eq!(Note::of(&info), Some(note));
        let copy = json!({"id": "ses_b", "metadata": info["metadata"]});
        assert_eq!(Note::of(&copy), None);
        assert_eq!(Note::put(&info, None), json!({"theirs": 1}));
    }
}
