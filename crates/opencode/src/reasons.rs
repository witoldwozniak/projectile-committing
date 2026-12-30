//! Why something went wrong, in words for a person: what happened, and what to do. The method, the address and the status of
//! a call go to the terminal, for whoever looks for the cause there.

use std::io::Write;

use opencode_kit::wire_error::{WireError, WireKind};

/// What went wrong, for the person. What a call was goes to the terminal.
pub fn plain(error: &WireError) -> String {
    note(&error.to_string());
    words(error)
}

/// The same for a failed call that is known only by its text.
pub fn plain_text(text: &str) -> String {
    match WireError::parse(text) {
        Some(error) => plain(&error),
        None => text.to_owned(),
    }
}

const PASSWORD: &str = "The agents can't be reached right now, because the part of the app that runs them has another \
                        password. Close the app and open it again";

/// Why nothing is heard of the agents, as it stands alone in the window until it is over.
pub fn away(error: &WireError) -> String {
    const AWAY: &str = "The agents can't be reached right now";
    // The server's own words for this one tell a person nothing.
    let words = match error.status() {
        Some(401) => PASSWORD.to_owned(),
        _ => words(error),
    };
    if words.starts_with(AWAY) { format!("{words}.") } else { format!("{AWAY}. {words}.") }
}

/// Tells the terminal what a person needn't read. Nobody may listen there any more, and that is no problem of its own.
pub fn note(what: &str) {
    writeln!(std::io::stderr(), "OpenCode: {what}").ok();
}

/// What went wrong with a file or a program of this computer, without the number that the system has for it.
pub fn of_system(error: &std::io::Error) -> String {
    let text = error.to_string();
    text.split(" (os error").next().unwrap_or_default().to_owned()
}

/// Without a period, because some of them stand behind what they are the reason for. One call can fail while all else works,
/// so only one that found nobody says that the agents are away.
pub fn words(error: &WireError) -> String {
    let ours = match &error.kind {
        WireKind::TimedOut => "There was no answer in time from the part of the app that runs the agents",
        WireKind::Unreachable(why) => match why.to_lowercase() {
            why if ["host not found", "lookup", "dns", "no route", "unreachable"]
                .iter()
                .any(|word| why.contains(word)) =>
            {
                "The agents can't be reached right now, because their computer isn't found. Check the address and the network"
            }
            _ => "The agents can't be reached right now, because the part of the app that runs them isn't running",
        },
        WireKind::Dropped(_) => "The connection to the agents was lost before an answer came",
        WireKind::Tls(_) => {
            "The agents can't be reached right now, because no secure connection could be made. Check its certificate"
        }
        WireKind::Redirected { .. } | WireKind::NotOpenCode { .. } => {
            "The agents can't be reached right now, because something else answered. Check the address, and whether the network wants you to sign in first"
        }
        // The server's own sentence says it best.
        WireKind::Status { message: Some(message), .. } if !message.trim().is_empty() => {
            return of_server(message);
        }
        WireKind::Status { status, .. } => match status {
            401 => PASSWORD,
            403 => "This isn't allowed",
            404 => "This isn't there. It may be gone, or a part of the app is of another version",
            413 => "This is too large",
            429 => {
                "This couldn't be done, because the part of the app that runs the agents has too much to do. Try again in a moment"
            }
            502..=504 => {
                "This couldn't be done, because the part of the app that runs the agents can't answer right now. Try again in a moment"
            }
            500.. => "This couldn't be done, because something went wrong in the part of the app that runs the agents",
            _ => "This couldn't be done",
        },
        WireKind::Shape(_) => {
            "The answer can't be read. This window and the part of the app that runs the agents may be of different versions"
        }
        WireKind::TooLarge { limit, .. } => {
            return format!("This is larger than the {} MB that the app reads at once", limit / 1_000_000);
        }
        WireKind::PartialOutput { .. } => "Only the beginning of what a tool said arrived",
        // Without a call these are the words of a step that wasn't done.
        WireKind::Other(why) if error.method.is_empty() => why,
        WireKind::Other(_) => "The connection to the agents failed. Try again in a moment",
    };
    ours.to_owned()
}

/// Whether the agent has a message already that was to be changed, or somebody took it back.
pub fn is_out_of_queue(error: &WireError) -> bool {
    matches!(&error.kind, WireKind::Status { message: Some(message), .. } if message.starts_with(OUT_OF_QUEUE))
}

/// How OpenCode's words for that begin.
const OUT_OF_QUEUE: &str = "Pending input cannot change";

/// OpenCode's words that say nothing to a person, by how they begin, and ours for them.
const OURS: [(&str, &str); 4] = [
    (OUT_OF_QUEUE, "The agent has read this message already, or it was taken back"),
    ("Session not found", "The app doesn't have this conversation"),
    ("PTY session not found", "This terminal isn't there any more"),
    ("Unknown RPC method", "A part of the app can't do this. It may be of another version than the window"),
];

/// The sentence of the server as a person can read it: without the id at its end, and without the names of its parts.
pub fn of_server(message: &str) -> String {
    let message = message.trim();
    if let Some((_, ours)) = OURS.iter().find(|(theirs, _)| message.starts_with(theirs)) {
        return (*ours).to_owned();
    }
    if let Some(branch) = message.strip_prefix("fatal: invalid reference: ") {
        return format!("There is no branch \"{branch}\" here");
    }
    if message.contains("contains modified or untracked files") {
        return "There are new or changed files in it".to_owned();
    }
    // Git says so before each of its own.
    let message = message.strip_prefix("fatal: ").unwrap_or(message);
    match message.rsplit_once(": ") {
        Some((words, last)) if is_id(last) => words.to_owned(),
        _ => message.to_owned(),
    }
}

/// One of OpenCode's, such as `msg_2c0044762001ScHgez82PyxRjH`.
fn is_id(word: &str) -> bool {
    let parts = word.split_once('_');
    parts.is_some_and(|(kind, id)| {
        kind.len() == 3
            && kind.chars().all(|c| c.is_ascii_lowercase())
            && id.len() > 15
            && id.chars().all(char::is_alphanumeric)
    })
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A person wants to know what doesn't work, and only then which part of the app is to blame.
    #[test]
    fn each_reason_begins_with_what_is_lost_and_the_line_that_stays_says_it_once() {
        for error in all() {
            assert!(!words(&error).starts_with("The part of the app"), "{}", words(&error));
            let line = away(&error);
            assert!(line.starts_with("The agents can't be reached right now") && line.ends_with('.'), "{line}");
            assert_eq!(line.matches("can't be reached").count(), 1, "{line}");
        }
        // Such as a slow model: everybody else works on.
        for kind in [WireKind::TimedOut, WireKind::Dropped("".into()), WireKind::Other("odd".into())] {
            let said = words(&WireError::new("POST", "/api/x", kind));
            assert!(!said.contains("can't be reached"), "{said}");
        }
    }

    /// One of each kind, as the client makes them.
    pub fn all() -> Vec<WireError> {
        let status =
            |status, message: Option<&str>| WireKind::Status { status, tag: None, message: message.map(str::to_owned) };
        let kinds = [
            WireKind::Unreachable("Connection refused (os error 111)".into()),
            WireKind::Unreachable("host not found".into()),
            WireKind::TimedOut,
            WireKind::Dropped("Connection reset by peer (os error 104)".into()),
            WireKind::Tls("invalid peer certificate: UnknownIssuer".into()),
            WireKind::Redirected { status: 302, location: Some("http://login.example/start".into()) },
            WireKind::NotOpenCode { status: 200, what: "text/html".into() },
            WireKind::Shape("no list of messages in the reply".into()),
            WireKind::TooLarge { limit: 32_000_000, length: Some(65_000_000) },
            WireKind::PartialOutput { head: "a".into(), at_least: 12 },
            WireKind::Other("Invalid argument (os error 22)".into()),
            status(
                403,
                Some("The app knows no project in this folder. Write the first message in it on the computer."),
            ),
            status(500, Some(" ")),
            status(404, Some("Session not found: ses_d3ffa2342ffeOawFLfWTiQyQ0z")),
            status(409, Some("Pending input cannot change to steer: msg_2c04fdb2f001hPaYEZ7IxcOSSn")),
            status(404, Some("Permission request not found: per_2c04fdb2f001hPaYEZ7IxcOSSn")),
        ];
        let bare = [400, 401, 403, 404, 409, 413, 429, 500, 503].map(|number| status(number, None));
        let path = "/api/permission/request?location%5Bdirectory%5D=%2Fhome%2Fme";
        kinds.into_iter().chain(bare).map(|kind| WireError::new("POST", path, kind)).collect()
    }

    /// Fails when `text` has a part that only a programmer can read.
    pub fn assert_plain(text: &str) {
        let technical =
            ["/api/", "GET", "POST", "PATCH", "DELETE", "http", "status", "os error", "location", "%5B", "%2F", "::"];
        let found: Vec<_> = technical.iter().filter(|part| text.contains(**part)).collect();
        let numbers =
            |word: &str| word.len() == 3 && word.parse::<u16>().is_ok_and(|number| (300..600).contains(&number));
        let number = text.split(|c: char| !c.is_alphanumeric()).find(|word| numbers(word));
        let id = text.split(|c: char| !c.is_alphanumeric() && c != '_').find(|word| is_id(word));
        assert!(id.is_none(), "{id:?} in: {text}");
        assert!(!text.trim().is_empty() && found.is_empty() && number.is_none(), "{found:?} {number:?} in: {text}");
    }

    #[test]
    fn a_person_reads_what_happened_and_nothing_of_the_call() {
        for error in all() {
            assert_plain(&words(&error));
            assert_plain(&plain_text(&error.to_string()));
        }
        let refused = &all()[11];
        assert_eq!(
            words(refused),
            "The app knows no project in this folder. Write the first message in it on the computer."
        );
        assert_eq!(plain_text(&refused.to_string()), words(refused));
        assert_eq!(words(&all()[13]), "The app doesn't have this conversation");
        assert_eq!(words(&all()[14]), "The agent has read this message already, or it was taken back");
        assert_eq!(words(&all()[15]), "Permission request not found");
        for (theirs, ours) in [
            ("PTY session not found: pty_x", "This terminal isn't there any more"),
            ("fatal: invalid reference: lamps", "There is no branch \"lamps\" here"),
            ("fatal: 'lamps' is already used by worktree at '/work'", "'lamps' is already used by worktree at '/work'"),
            (
                "fatal: '/lamps' contains modified or untracked files, use --force to delete it",
                "There are new or changed files in it",
            ),
            ("The file is too large.", "The file is too large."),
        ] {
            assert_eq!(of_server(theirs), ours);
        }
        assert!(of_server("Unknown RPC method: canvas.nope").starts_with("A part of the app can't do this."));
        assert_eq!(words(&WireError::from("One step wasn't done")), "One step wasn't done");
        assert_eq!(plain_text("One step wasn't done"), "One step wasn't done");
        let missing = std::io::Error::from_raw_os_error(2);
        assert_plain(&of_system(&missing));
    }
}
