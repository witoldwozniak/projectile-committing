//! Why a session stands still, and what the adapter keeps about it: OpenCode knows neither a limit that somebody waits
//! for, nor that a run was cut off when the server went away.

use opencode_kit::model::{StepError, parse_session};
use rune_core::time::LocalTime;
use serde_json::{Value, json};
use types::agents::PermissionMode;
use types::{Author, ModelChoice, Time, UsedUp};

use crate::authors;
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
        renews: renews
            .or(error.retry_after_ms.map(|wait| at + wait))
            .or_else(|| said_to_renew(&error.message, at, LocalTime::at)),
    })
}

/// How the words of Claude Code's own program end when it couldn't reach its service: "… check your internet or DNS (ENOTFOUND)".
const UNREACHED: [&str; 7] =
    ["(ECONNREFUSED)", "(ENOTFOUND)", "(EAI_AGAIN)", "(ENETUNREACH)", "(EHOSTUNREACH)", "(ECONNRESET)", "(ETIMEDOUT)"];

/// Whether nothing could be reached, by an `error` that OpenCode is about to try again after.
pub fn no_network(error: &StepError) -> bool {
    error.kind == "provider.transport" || UNREACHED.iter().any(|code| error.message.trim_end().ends_with(code))
}

/// When a limit renews that says so in words, such as "It resets at 9:00" or "resets 9am": the next time that the user's
/// clock (`local`) shows this after `at`. The time has to be the last that the sentence says, because whatever comes after it can
/// name a time zone or a day. `None` for everything else: a wrong time is worse than none.
fn said_to_renew(message: &str, at: Time, local: impl Fn(Time) -> LocalTime) -> Option<Time> {
    const MINUTE: Time = 60_000;
    const DAY: Time = 24 * 60;
    const ENDS: [char; 3] = ['.', ';', '!'];
    let words: Vec<String> = message.split_whitespace().map(str::to_lowercase).collect();
    let says = words.iter().position(|word| ["reset", "resets", "renew", "renews"].contains(&&**word))?;
    let mut after = words[says + 1..].iter().map(String::as_str).peekable();
    after.next_if_eq(&"at");
    let mut last = after.next()?;
    let time = last.trim_end_matches(ENDS);
    let (digits, mut half) = time.split_at(time.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(time.len()));
    if half.is_empty()
        && last == time
        && let Some(next) = after.next_if(|word| ["am", "pm"].contains(&word.trim_end_matches(ENDS)))
    {
        (last, half) = (next, next.trim_end_matches(ENDS));
    }
    let ends = match after.peek() {
        None | Some(&"\u{b7}") => true,
        Some(next) => last.ends_with(ENDS) && !next.starts_with('('),
    };
    // Digits only: a number can also be read with a sign.
    let number =
        |text: &str| text.bytes().all(|byte| byte.is_ascii_digit()).then(|| text.parse::<Time>().ok()).flatten();
    let (hour, minute) = match digits.split_once(':') {
        Some((hour, minute)) => (number(hour)?, number(minute).filter(|minute| *minute < 60)?),
        // "resets 9" could be anything.
        None => (number(digits).filter(|_| !half.is_empty())?, 0),
    };
    let hour = match half {
        "" if hour < 24 => hour,
        "am" if (1..=12).contains(&hour) => hour % 12,
        "pm" if (1..=12).contains(&hour) => hour % 12 + 12,
        _ => return None,
    };
    if !ends {
        return None;
    }
    let now = local(at);
    let left = (hour * 60 + minute - Time::from(now.hour) * 60 - Time::from(now.minute)).rem_euclid(DAY);
    let left = if left == 0 { DAY } else { left };
    Some(at - at.rem_euclid(MINUTE) + left * MINUTE)
}

/// Marks a message, in its metadata, that is meant to wake its session. OpenCode's inbox doesn't say so, and a notice that
/// is only read in the next run lies there in the same way.
pub const WAKES: &str = "projectile-committing-wakes";
/// Marks one that was put back without waking its session: the person had stopped the agent. OpenCode takes it for a new
/// one, so its time says nothing about that.
pub const RESTS: &str = "projectile-committing-rests";

/// The message that the session `info` should have gone to work on, when OpenCode was killed before it did. OpenCode takes a
/// message, says so, and only then begins the run that reads it. After that the session looks idle, and nothing wakes it.
/// `rows` is what lies in its inbox, `started` when the server started that runs now. Only what came between its last run
/// and that start counts, and not before `since`: nobody expects an answer to something of long ago.
pub fn left_unread(info: &Value, rows: &[Value], started: Time, since: Time) -> Option<String> {
    // One that was taken back to an earlier message waits for the person.
    if !info["revert"].is_null() || !info["time"]["archived"].is_null() {
        return None;
    }
    let time = |of: &Value, name: &str| of["time"][name].as_i64();
    let last = time(info, "busy").max(time(info, "idle")).unwrap_or(0);
    let wakes = |row: &&Value| {
        let metadata = &row["payload"]["metadata"];
        // What a program or another agent sends has to say so, although it is the user's for OpenCode.
        let is_users = row["type"] == "user" && matches!(authors::named(metadata), Author::User | Author::Unknown);
        let came = time(row, "created").unwrap_or(0);
        let wakes = is_users || metadata[WAKES] == json!(true);
        wakes && metadata[RESTS] != json!(true) && came > last.max(since) && came < started
    };
    rows.iter().find(wakes)?["id"].as_str().map(str::to_owned)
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

    #[test]
    fn only_a_message_that_was_to_wake_its_session_before_the_start_counts_as_left() {
        let info = json!({"id": "s", "time": {"created": 1, "updated": 150, "busy": 90, "idle": 100}});
        let row = |kind: &str, created: Time, metadata: Value| json!({"id": "m", "type": kind, "time": {"created": created}, "payload": {"text": "Hello", "metadata": metadata}});
        let left = |info: &Value, row: Value| left_unread(info, &[row], 200, 50).is_some();
        let (mark, none) = (json!({WAKES: true}), Value::Null);
        assert!(left(&info, row("user", 150, none.clone())) && left(&info, row("synthetic", 150, mark.clone())));
        assert!(left(&info, row("user", 150, json!({"projectile-committing-by": "user"}))));
        // A notice for the next run, and what a program or another agent sends without the mark.
        assert!(!left(&info, row("synthetic", 150, none.clone())));
        assert!(!left(&info, row("user", 150, json!({"projectile-committing-by": {"program": "tasks"}}))));
        assert!(!left(&info, row("user", 150, json!({"sessionOrigin": {"sessionID": "ses_a"}}))));
        assert!(!left(&info, row("synthetic", 150, json!({WAKES: "true"}))));
        assert!(!left(&info, row("user", 150, json!({RESTS: true}))), "put back after a stop");
        // It came before the last run ended, such as one that a stop left in the queue, or after the start. That is also so
        // when the clock was set back in between.
        for at in [80, 100, 200, 250] {
            assert!(!left(&info, row("user", at, none.clone())), "{at}");
        }
        // Too long ago.
        let old = json!({"id": "s", "time": {"created": 1, "busy": 5, "idle": 10}});
        assert!(!left(&old, row("user", 50, none.clone())) && left(&old, row("user", 51, none.clone())));
        // Its first message never got there, or its run did begin.
        assert!(left(&json!({"id": "s", "time": {"created": 140}}), row("user", 150, none.clone())));
        assert!(!left(&json!({"id": "s", "time": {"busy": 160, "idle": 100}}), row("user", 150, none.clone())));
        for (name, value) in [("revert", json!({"messageID": "m"})), ("time", json!({"idle": 100, "archived": 120}))] {
            let mut info = info.clone();
            info[name] = value;
            assert!(!left(&info, row("user", 150, none.clone())), "{name}");
        }
    }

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
        let said = used_up(&error("provider.quota", "Usage limit reached. It resets at 9:00.", &json!({})), "p", 5);
        let clock = LocalTime::at(said.unwrap().renews.unwrap());
        assert_eq!((clock.hour, clock.minute, clock.second), (9, 0, 0));
    }

    #[test]
    fn when_a_limit_renews_is_read_out_of_words_that_leave_no_doubt() {
        const MINUTE: Time = 60_000;
        // December 28, 2026, at 22:05:30 in Warsaw.
        let at = 1_798_491_930_000;
        let after = |message: &str| {
            let renews = said_to_renew(message, at, |at| LocalTime::at_offset(at, 3600));
            renews.map(|renews| (renews - (at - 30_000)) / MINUTE)
        };
        for (message, minutes) in [
            ("Usage limit reached. It resets at 9:00.", 10 * 60 + 55),
            ("You've hit your limit · resets 11pm", 55),
            ("resets 11:30 PM", 85),
            ("Your limit will reset at 12am", 115),
            ("The limit renews at 23:05. Wait until then.", 60),
            ("resets 11pm · /upgrade for more", 55),
            ("It resets at 22:05", 24 * 60),
        ] {
            assert_eq!(after(message), Some(minutes), "{message}");
        }
        for message in [
            "Usage limit reached",
            "Usage limit reached, resets in 3 hours",
            "resets 9",
            "resets Thursday 9am",
            "resets 9am (UTC)",
            "resets 9:00 am (America/New_York)",
            "resets at 9:00 PST",
            "resets 9am ET",
            "resets 9 am CEST.",
            "renews at 23:00 GMT",
            "resets at 9:00, Pacific time",
            "resets at 9:00. (UTC)",
            "resets 9am tomorrow",
            "resets at 09:00Z",
            "resets at 09:00+02:00",
            "resets at -5:00",
            "resets at +5:00",
            "resets at 9:00 on Friday",
            "resets at 25:00",
            "resets at 9:75",
            "resets 13pm",
            "It resets at",
            "Reset your password at 9:00",
        ] {
            assert_eq!(after(message), None, "{message}");
        }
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
