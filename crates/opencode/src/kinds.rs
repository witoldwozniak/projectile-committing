//! What kind of failure OpenCode names for a tool's call. Its words don't tell: a tool writes them, and one of somebody
//! else's server can write what OpenCode says for a refusal. OpenCode's client passes on the words and not the kind, so it
//! is read beside them, and what has no kind here is a failure like any other.

use std::collections::HashMap;

use serde_json::Value;

/// A kind that no tool can give its own failure (`packages/core/src/session/to-session-error.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The person refused it with words, or a rule didn't allow it.
    Rejected,
    /// The person refused it without a word or didn't answer it, or it was stopped.
    Aborted,
}

/// The kinds of the calls that failed, by the message that a call is in and by the call. Two messages can have calls with
/// the same id.
#[derive(Debug, Clone, Default)]
pub struct Kinds(HashMap<String, HashMap<String, Kind>>);

impl Kinds {
    /// Those in `rows`, messages as the server writes them.
    pub fn of(rows: &[Value]) -> Kinds {
        let mut kinds = Kinds::default();
        for row in rows {
            for part in row["content"].as_array().into_iter().flatten().filter(|part| part["type"] == "tool") {
                if let (Some(message), Some(call)) = (row["id"].as_str(), part["id"].as_str()) {
                    kinds.learn(message, call, &part["state"]["error"]);
                }
            }
        }
        kinds
    }

    /// `call` in `message` failed with `error`.
    pub fn learn(&mut self, message: &str, call: &str, error: &Value) {
        let kind = match error["type"].as_str() {
            Some("permission.rejected") => Kind::Rejected,
            Some("aborted") => Kind::Aborted,
            _ => return,
        };
        self.0.entry(message.to_owned()).or_default().insert(call.to_owned(), kind);
    }

    pub fn extend(&mut self, more: Kinds) {
        for (message, calls) in more.0 {
            self.0.entry(message).or_default().extend(calls);
        }
    }

    pub fn get(&self, message: &str, call: &str) -> Option<Kind> {
        self.0.get(message)?.get(call).copied()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_the_kinds_that_no_tool_can_choose_are_known() {
        let part = |id: &str, kind: &str| {
            let error = json!({"type": kind, "message": "The user declined this tool call"});
            json!({"type": "tool", "id": id, "state": {"status": "error", "error": error}})
        };
        let done = json!({"type": "tool", "id": "done", "state": {"status": "completed"}});
        let first = [part("a", "permission.rejected"), part("b", "aborted"), part("c", "tool.execution"), done];
        // Another message can have a call with the same id.
        let rows =
            [json!({"id": "msg_1", "content": first}), json!({"id": "msg_2", "content": [part("a", "unknown")]})];
        let kinds = Kinds::of(&rows);
        let known = ["a", "b", "c", "done"].map(|call| kinds.get("msg_1", call));
        assert_eq!(known, [Some(Kind::Rejected), Some(Kind::Aborted), None, None]);
        assert_eq!(kinds.get("msg_2", "a"), None);
    }
}
