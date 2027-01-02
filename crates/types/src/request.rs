use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::command::{self, Fits};
use crate::{Step, Time};

/// How a [`Request`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ended {
    /// The user answered it in this window, or answered another one there that decides it too.
    Here,
    /// It was answered in another window or program.
    Elsewhere,
    /// It went away without an answer, for example because the agent was stopped.
    Unanswered,
    /// It ended while nobody listened.
    Unknown,
}

/// Something that an agent waits on a person for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Request {
    pub id: String,
    /// The session that asks. `None` when a tool asks on its own: then `directory` says where.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory: Option<String>,
    pub ask: Ask,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
// Not `expect`: in the browser it is small enough.
#[allow(clippy::large_enum_variant, reason = "a handful wait at a time, and every view matches on it")]
pub enum Ask {
    Approval(Approval),
    Questions(Questions),
}

/// A tool wants to run.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Approval {
    /// What it wants to do, such as `shell` or `edit`.
    pub action: String,
    /// To what: commands, files or addresses.
    pub resources: Vec<String>,
    /// The harness's own words for it, if it has any.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub message: String,
    /// What the tool was given, by name.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub input: Vec<(String, String)>,
    /// Whether [`Answer::Always`] is on offer.
    pub can_always: bool,
    /// What [`Answer::Always`] would allow, in the harness's patterns, such as `git push *`. Empty although
    /// `can_always`: the harness didn't tell, and then the window doesn't offer it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub always: Vec<String>,
    /// What will run by itself from then on, without asking again, if this is allowed. Then "this one time" isn't true.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation: Option<Automation>,
    /// The whole call that asks. `resources` can leave out what a command does around them, such as the folder it goes to.
    /// `None`: the harness didn't tell, and the window has to say that something may be missing. An agent that writes
    /// scripts which use tools (Code Mode) has the whole script here, not the single call in it. It's what the agent
    /// wrote: something of the person's, such as a hook, can have changed it since, and [`Self::fits`] tells.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<Box<Step>>,
    /// The full path of the folder that a command runs in, when that is known. A hook that changes only the folder can't
    /// be noticed: then this is the one that the agent wrote.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The files whose change in `step` is shown only in part, because it is very large. The window has to say so.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cut: Vec<String>,
    /// Whether what the agent wrote ([`Step::input`]) is there only in part, because it is very large. The change can be there
    /// whole all the same: it is small when an agent writes a large file anew and changes little.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub input_cut: bool,
    /// The files of the change where nobody can tell for sure whether they were changed since the agent asked, by the paths
    /// in `step`: the harness doesn't show them, or this window came later than the request and knows only the lines around
    /// each change. It is allowed all the same, so the window has to say so. A file that the change calls new, or moves
    /// another one to, stands here and in `replaces` when something is there that nobody could read, and only here when
    /// nobody can tell whether anything is there. A moved file has the name in [`Moved::from`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub uncompared: Vec<String>,
    /// The files that would be moved. The change shows only the new path.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<Moved>,
    /// Where something is already that would be replaced, although the change doesn't say so: it calls the file new, or
    /// moves another one there.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub replaces: Vec<String>,
}

/// A file that gets another place. The paths are as in [`Approval::step`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moved {
    pub from: String,
    pub to: String,
}

impl Approval {
    /// Whether `resources` are the commands of the call that is shown. [`Fits::Yes`] also when there is no command to
    /// compare with. It reads the whole command, so ask once and keep the answer.
    pub fn fits(&self) -> Fits {
        let runs = self.automation.as_ref().and_then(|automation| match &automation.runs {
            Some(Runs::Command(command)) => Some(command.as_str()),
            _ => None,
        });
        // Another action, such as the use of a folder outside, names something else than the command.
        let own = |step: &&Step| self.automation.is_some() || step.tool == self.action;
        let step = self.step.as_deref().filter(own).and_then(|step| step.input["command"].as_str());
        let compare = |command| command::fits(command, self.resources.iter().map(String::as_str));
        runs.or(step).map_or(Fits::Yes, compare)
    }
}

/// A command with more letters than this is shown in a line only as the harness read it.
const LINE: usize = 4096;

/// Something that runs later, once or again and again.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Automation {
    pub name: String,
    /// In words, such as "every 1 hour". `None`: the harness didn't tell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// Nobody watches it, and it doesn't ask again.
    pub unattended: bool,
    /// `None`: the harness didn't tell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub runs: Option<Runs>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runs {
    Command(String),
    Code(String),
    /// What an agent is told.
    Prompt(String),
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Questions {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Empty when all of it is of a kind this app can't show, such as a link to open. It still waits.
    pub questions: Vec<Question>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    /// Its name in [`Answer::Answers`].
    pub key: String,
    /// One or two words.
    pub title: String,
    pub text: String,
    pub kind: QuestionKind,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub options: Vec<Choice>,
    /// Whether an answer of the person's own is allowed beside the options.
    #[serde(default)]
    pub own_answer: bool,
    #[serde(default)]
    pub required: bool,
    /// The fewest and the most options, for [`QuestionKind::Many`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fewest: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub most: Option<usize>,
}

/// What the answer in [`Answer::Answers`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionKind {
    /// A string: the [`Choice::value`] of one option, or the person's own words.
    Text,
    Number,
    YesNo,
    /// A list of strings.
    Many,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub value: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    /// Allows it this time.
    Once,
    /// Allows it from now on. What counts as the same is up to the harness.
    Always,
    /// Allows it this time although a file was changed since ([`crate::agents::Refusal::Outdated`]). That covers the files
    /// that were named last, as they were then. Without such a refusal before it, it is the same as [`Answer::Once`].
    Anyway,
    Reject,
    /// Refuses it with words that the agent reads. The agent goes on after that. OpenCode refuses all other approvals of the
    /// same message too, with the same words.
    RejectWith(String),
    /// An object with an answer for each [`Question::key`].
    Answers(Value),
    /// Leaves the questions unanswered. The agent goes on without.
    Dismiss,
}

impl Automation {
    /// What an agent wants to do with it.
    pub fn wants(&self) -> &'static str {
        match self.runs {
            Some(Runs::Command(_)) => "schedule a command",
            Some(Runs::Code(_)) => "schedule a script",
            Some(Runs::Prompt(_)) => "schedule a message to an agent",
            None => "schedule something",
        }
    }
}

/// What becomes of requests that the user doesn't answer: after a while each is denied, and the agent goes on without it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overdue {
    pub waits: Vec<Deadline>,
    /// Those that were denied for that and that the user can still answer, the oldest first.
    pub denied: Vec<Denied>,
}

/// When the request `id` is denied if nobody answers it. That counts with and without a window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Deadline {
    pub id: String,
    pub until: Time,
}

/// A request that was denied because nobody answered it in time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Denied {
    pub id: String,
    /// The session that asked, and the one that hears the late answer: that which started it when it is a subagent's.
    pub session: String,
    pub root: String,
    pub action: String,
    /// Where it would have run.
    pub folder: String,
    /// All of what it is about.
    pub about: String,
    /// The harness's own words for it, if it has any.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
    pub at: Time,
    /// Whether a yes counts for it as it is. Otherwise the agent asks once more after it.
    pub same: bool,
}

impl Denied {
    /// What the agent wanted. All of it, with the letters named that nobody sees: somebody decides by it.
    pub fn words(&self) -> String {
        let Denied { action, about, why, .. } = self;
        let wants = wants(action).map_or_else(|| format!("use {action}"), |(does, _)| does.to_owned());
        let why = if why.is_empty() || why == about { String::new() } else { format!("\n{why}") };
        crate::unseen::spelled(&format!("Wants to {wants}: {about}{why}"))
    }
}

/// What the harness's `action` means to somebody who doesn't know its tools: with what it is about behind it, and alone. `None`
/// for one of a plugin or of a server for tools, which only its name tells.
pub fn wants(action: &str) -> Option<(&'static str, &'static str)> {
    Some(match action {
        "shell" => ("run", "run a command"),
        "edit" => ("change", "change files"),
        "read" => ("read", "read files"),
        "external_directory" => ("go outside the project", "go outside the project"),
        _ => return None,
    })
}

/// The end of what the app tells an agent in the user's place, when `files` were changed after it asked.
const REDO: &str = " changed since you read it. Read it again before you change it.";

/// What an agent is told that has to begin anew, because somebody changed `files` since it read them.
pub fn redo(files: &str) -> String {
    format!("{files}{REDO}")
}

/// What the user said themselves in a refusal that begins with [`redo`]. `None` when it is another refusal.
pub fn said_with_redo(said: &str) -> Option<&str> {
    said.split_once(REDO).map(|(_, rest)| rest.trim())
}

impl Approval {
    /// The whole line that the agent wrote for its shell. `resources` leave out some of it, such as a `cd` and what stands
    /// behind a `#`. `None` when it isn't known, when it isn't certain that this is what would run, and when it is too long to
    /// find that out each time somebody asks for it.
    fn line(&self) -> Option<&str> {
        let step = self.step.as_ref().filter(|step| step.tool == "shell" && self.action == "shell")?;
        let line = step.input.get("command")?.as_str().filter(|line| line.len() <= LINE)?;
        (self.fits() == Fits::Yes).then_some(line)
    }
}

impl Request {
    /// What an agent waits for, in a line. Letters that nobody sees, or that turn the direction of writing, are named in it
    /// ([`crate::unseen`]): somebody decides by it.
    pub fn words(&self) -> String {
        crate::unseen::spelled(&self.told())
    }

    fn told(&self) -> String {
        match &self.ask {
            Ask::Approval(approval) if !approval.message.is_empty() => approval.message.clone(),
            Ask::Approval(Approval { automation: Some(automation), .. }) => {
                format!("Wants to {}: {}", automation.wants(), automation.name)
            }
            // `*` says nothing about what it is for.
            Ask::Approval(Approval { action, resources, .. }) if resources.iter().all(|resource| resource == "*") => {
                wants(action).map_or_else(|| format!("Wants to use {action}"), |(_, alone)| format!("Wants to {alone}"))
            }
            Ask::Approval(approval @ Approval { action, resources, .. }) => {
                let about = approval.line().map_or_else(|| resources.join(", "), str::to_owned);
                match wants(action) {
                    Some((does, _)) => format!("Wants to {does}: {about}"),
                    None => format!("Wants to use {action}: {about}"),
                }
            }
            Ask::Questions(Questions { title, questions }) => {
                let words = questions.iter().flat_map(|question| [&question.text, &question.title]).chain([title]);
                let first = words.into_iter().find(|words| !words.is_empty());
                first.map_or_else(|| "Asks a question".to_owned(), |words| format!("Asks: {words}"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(ask: Ask) -> Request {
        Request { id: "r".into(), session: Some("s".into()), directory: None, ask }
    }

    #[test]
    fn what_was_denied_is_read_from_the_example_and_says_all_of_it() {
        let example: Value = serde_json::from_str(include_str!("../../../format/tasks/requests.json")).unwrap();
        let overdue: Overdue = serde_json::from_value(example["told"].clone()).unwrap();
        assert_eq!(overdue.waits, [Deadline { id: "per_publish".into(), until: 1_798_896_600_000 }]);
        assert_eq!(overdue.denied[0].words(), "Wants to run: git push");
        assert_eq!(overdue.denied[0].folder, "/work/lighthouse");
        let odd = Denied {
            action: "lamp".into(),
            about: "a\u{202e}b".into(),
            why: "It asks.".into(),
            ..overdue.denied[0].clone()
        };
        assert_eq!(odd.words(), "Wants to use lamp: a⟨U+202E⟩b\nIt asks.");
    }

    #[test]
    fn a_request_says_what_it_is_about() {
        let resources = vec!["ls".into(), "rm x".into()];
        let approval = Approval { action: "shell".into(), resources, ..Approval::default() };
        assert_eq!(request(Ask::Approval(approval)).words(), "Wants to run: ls, rm x");
        // The whole line, also what the harness leaves out, and with each letter that nobody sees.
        let of = |command: &str, resource: &str| {
            let input = serde_json::json!({"command": command});
            let step = Some(Box::new(crate::Step { tool: "shell".into(), input, ..Default::default() }));
            let resources = vec![resource.to_owned()];
            request(Ask::Approval(Approval { action: "shell".into(), resources, step, ..Approval::default() })).words()
        };
        assert_eq!(of("cd docs && ls # all of it", "ls"), "Wants to run: cd docs && ls # all of it");
        assert_eq!(of("ls", "rm x"), "Wants to run: rm x", "something else would run");
        assert_eq!(of("echo rm -rf docs", "rm -rf docs"), "Wants to run: rm -rf docs", "nobody knows for certain");
        assert_eq!(of("ls \u{202e}x", "ls \u{202e}x"), "Wants to run: ls ⟨U+202E⟩x");
        let approval = Approval { action: "execute".into(), resources: vec!["*".into()], ..Approval::default() };
        assert_eq!(request(Ask::Approval(approval.clone())).words(), "Wants to use execute");
        let automation = Some(Automation { name: "Lamp check".into(), ..Automation::default() });
        let words = request(Ask::Approval(Approval { automation, ..approval })).words();
        assert_eq!(words, "Wants to schedule something: Lamp check");
        let color = Question {
            key: "k".into(),
            title: "Color".into(),
            text: "Which color?".into(),
            kind: QuestionKind::Text,
            options: Vec::new(),
            own_answer: true,
            required: false,
            fewest: None,
            most: None,
        };
        let questions = Questions { title: String::new(), questions: vec![color] };
        assert_eq!(request(Ask::Questions(questions)).words(), "Asks: Which color?");
        assert_eq!(request(Ask::Questions(Questions::default())).words(), "Asks a question");
    }
}
