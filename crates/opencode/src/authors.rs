//! Who wrote a message that OpenCode calls the user's. It gives an agent everything that way: what the user writes, what
//! another agent tells it, and what a program sends. Every message that this app sends for the user carries a mark in its
//! metadata, which OpenCode keeps and shows neither to the agent nor lets it write with its tools for sessions. An agent
//! that may run commands can write it all the same (`opencode api`), so the mark is for showing who wrote something, and
//! nothing may be allowed because of it.

use serde_json::{Value, json};
use types::Author;

/// Where the mark stands in a message's metadata: `"user"`, or `{"program": "its name"}` for a program that prompts an
/// agent by itself.
const MARK: &str = "projectile-committing-by";

/// What OpenCode writes there when an agent prompts another session with its tool
/// (`packages/core/src/tool/plugin/cross-session.ts`).
const ORIGIN: &str = "sessionOrigin";

/// How the first message to a thread begins (`packages/core/src/tool/plugin/subagent.ts`).
const SPAWNED: &str = "You are a subagent spawned by another session.\n";

/// The author that the `metadata` of a message names.
pub fn named(metadata: &Value) -> Author {
    let text = |value: &Value| value.as_str().map(str::to_owned);
    let mark = &metadata[MARK];
    if *mark == "user" {
        Author::User
    } else if let Some(name) = text(&mark["program"]) {
        Author::Program(name)
    } else {
        text(&metadata[ORIGIN]["sessionID"]).map_or(Author::Unknown, Author::Agent)
    }
}

/// The session that a message of a program is about. Like the author, it only leads somewhere, and allows nothing.
pub fn about(metadata: &Value) -> Option<String> {
    let session = metadata[MARK]["about"].as_str()?;
    let is_id = session.starts_with("ses_") && session.chars().all(|sign| sign.is_ascii_alphanumeric() || sign == '_');
    is_id.then(|| session.to_owned())
}

/// The author of a message that names none, by its `text`. `parent` is the session that the message's session reports to.
pub fn by_text(text: &str, parent: Option<&str>) -> Author {
    parent.filter(|_| text.starts_with(SPAWNED)).map_or(Author::Unknown, |parent| Author::Parent(parent.to_owned()))
}

/// Adds the mark of the user to the `body` of a message.
pub fn mark(body: &mut Value) {
    if !body["metadata"].is_object() {
        body["metadata"] = json!({});
    }
    body["metadata"][MARK] = "user".into();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mark_says_that_it_was_the_user() {
        let mut body = json!({"text": "Hello", "metadata": {"agent": "build"}});
        mark(&mut body);
        assert_eq!(named(&body["metadata"]), Author::User);
        assert_eq!(body["metadata"]["agent"], "build");
        let mut bare = json!({"text": "Hello"});
        mark(&mut bare);
        assert_eq!(named(&bare["metadata"]), Author::User);
        assert_eq!(named(&json!({"sessionOrigin": {"sessionID": "ses_a"}})), Author::Agent("ses_a".into()));
        assert_eq!(named(&json!({MARK: {"program": "nightly"}})), Author::Program("nightly".into()));
        for nothing in [Value::Null, json!({}), json!({MARK: "somebody"}), json!({MARK: 1, "agent": "build"})] {
            assert_eq!(named(&nothing), Author::Unknown, "{nothing}");
        }
    }

    #[test]
    fn a_program_names_the_session_that_it_speaks_of() {
        assert_eq!(about(&json!({MARK: {"program": "tasks", "about": "ses_a1"}})), Some("ses_a1".into()));
        for nothing in [json!({}), json!({MARK: "user"}), json!({MARK: {"about": 1}}), json!({MARK: {"about": "../x"}})]
        {
            assert_eq!(about(&nothing), None, "{nothing}");
        }
    }

    #[test]
    fn a_thread_knows_its_first_message() {
        let first = format!("{SPAWNED}Look there");
        assert_eq!(by_text(&first, Some("ses_a")), Author::Parent("ses_a".into()));
        assert_eq!(by_text(&first, None), Author::Unknown);
        assert_eq!(by_text("And there", Some("ses_a")), Author::Unknown);
    }
}
