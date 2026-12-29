//! How a message of the user names a thread. The agent needs the thread's id, and the user reads only its name:
//! "#paint-the-lamp (session ses_…)" is "#paint-the-lamp" in the window.

/// What stands between the name and the id.
const BEFORE: &str = " (session ";

/// Before the id of a thread that stands in a text area as one piece. The text box and a correction have the same, so that
/// a name which is copied from one into the other stays the name of its thread.
const CHIP: &str = "thread:";

/// What a text area knows the name of the thread `session` by.
pub fn chip(session: &str) -> String {
    format!("{CHIP}{session}")
}

/// The thread of a [`chip`]. `None`: it names something else.
pub fn of_chip(id: &str) -> Option<&str> {
    id.strip_prefix(CHIP)
}

/// A thread that a text names, by the bytes of the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Named<'a> {
    /// Where its name begins, with the `#`.
    pub start: usize,
    /// Where the name ends, and what only the agent needs begins.
    pub name_ends: usize,
    pub end: usize,
    pub session: &'a str,
}

/// What the agent reads for the thread `session`. `name` begins with `#`.
pub fn name(name: &str, session: &str) -> String {
    format!("{name}{BEFORE}{session})")
}

/// The threads that `text` names in this way.
pub fn named(text: &str) -> Vec<Named<'_>> {
    let mut found: Vec<Named> = Vec::new();
    for (name_ends, _) in text.match_indices(BEFORE) {
        let from = name_ends + BEFORE.len();
        let Some(length) = text[from..].find(')') else { break };
        let session = &text[from..from + length];
        let is_id = session
            .strip_prefix("ses_")
            .is_some_and(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_'));
        // A name can have spaces in it, but no new line.
        let after = found.last().map_or(0, |last| last.end);
        let line = text[after..name_ends].rfind('\n').map_or(after, |at| after + at + 1);
        let mut starts = text[line..name_ends].match_indices('#').map(|(at, _)| line + at);
        let begins = |at: &usize| text[..*at].chars().next_back().is_none_or(char::is_whitespace);
        if let Some(start) = starts.rfind(begins).filter(|_| is_id) {
            found.push(Named { start, name_ends, end: from + length + 1, session });
        }
    }
    found
}

/// `text` as the user reads it, without the ids.
pub fn shown(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut at = 0;
    for thread in named(text) {
        shown.push_str(&text[at..thread.name_ends]);
        at = thread.end;
    }
    shown + &text[at..]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatever_is_written_around_a_thread_stays_and_only_its_id_goes() {
        let words = ["", "Look at ", "ą\n", "# Heading\n", "(session of today) ", " and "];
        let names = ["#first-room", "#Paint the lamp", "#ż (2)", "#fix #12"];
        for before in words {
            for (one, other) in names.iter().zip(names.iter().rev()) {
                for after in words {
                    let text = |one: &str, other: &str| format!("{before}{one} {after} {other}, please.\n");
                    let said = text(&name(one, "ses_a1"), &name(other, "ses_b_2"));
                    assert_eq!(shown(&said), text(one, other), "{said}");
                    let ids: Vec<&str> = named(&said).iter().map(|thread| thread.session).collect();
                    assert_eq!(ids, ["ses_a1", "ses_b_2"], "{said}");
                }
            }
        }
    }

    #[test]
    fn other_words_stay_as_they_are() {
        for text in [
            "The (session ses_a) has no name",
            "#lamp (session tomorrow)",
            "#lamp (session ses_)",
            "#lamp\n (session ses_a)",
            "a#lamp (session ses_a)",
            "#lamp (session ses_a",
            "",
        ] {
            assert_eq!(shown(text), text);
        }
    }
}
