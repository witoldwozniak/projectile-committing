//! What the tools of this app's own plugins do, in words for the user (`team/config`). What goes into them and what they answer is
//! written for agents, with ids and all.

use rune::Icon;
use rune_theme_opencode::icons as shared;
use types::{Step, StepState, Store};

/// The picture, and the words for while it runs and for after.
pub(crate) fn verb(tool: &str) -> Option<(&'static Icon, &'static str, &'static str)> {
    Some(match tool {
        "task_start" => (&shared::BRANCH_OUT, "Giving to a Worker:", "Gave to a Worker:"),
        "task_go_on" => (&shared::BRANCH_OUT, "Having a Worker go on:", "Had a Worker go on:"),
        "task_undo" => (&shared::BRANCH_OUT, "Taking a task back:", "Took a task back:"),
        "task_end" => (&shared::CHECKLIST, "Ending its task:", "Ended its task:"),
        "task_list" => (&shared::CHECKLIST, "Looking at the tasks", "Looked at the tasks"),
        "message_send" => (&shared::POST_SKILL, "Writing to another agent:", "Wrote to another agent:"),
        "message_react" => (&shared::POST_SKILL, "Reacting to a message:", "Reacted to a message:"),
        "note_decision" => (&shared::PENCIL_LINE, "Noting a decision:", "Noted a decision:"),
        "project_report" => (&shared::PENCIL_LINE, "Reporting:", "Reported:"),
        "review_pull" => (&shared::GLASSES, "Reviewing", "Reviewed"),
        "merge_pull" => (&shared::BRANCH_OUT, "Merging", "Merged"),
        "canvas_keep" => (&shared::PLUS, "Keeping", "Kept"),
        _ => return None,
    })
}

/// What went in, as far as the user reads it: the name of each field, and what stands in front of its words when the step is open.
const SAYS: [(&str, &str); 9] = [
    ("goal", "What to do"),
    ("text", ""),
    ("emoji", ""),
    ("summary", ""),
    ("now", ""),
    ("waits", "What waits"),
    ("next", "Next"),
    ("check", "The check"),
    ("why", "Why"),
];

fn field<'a>(step: &'a Step, name: &str) -> Option<&'a str> {
    step.input.get(name)?.as_str().map(str::trim).filter(|words| !words.is_empty())
}

/// What the step is about, in a line. `None` when it is no step of ours.
pub(crate) fn about(step: &Step) -> Option<String> {
    verb(&step.tool)?;
    let pull = step.input.get("pull").and_then(|number| number.as_u64());
    let words = || SAYS.iter().find_map(|(name, _)| field(step, name)).or(field(step, "file"));
    Some(match pull {
        Some(number) => format!("pull request #{number}"),
        None => words().and_then(|words| words.lines().next()).unwrap_or_default().to_owned(),
    })
}

/// All that it says, for the open step. The answer is shown only when it has something for the user.
pub(crate) fn says(step: &Step) -> Vec<String> {
    let mut said: Vec<String> = Vec::new();
    for (name, label) in SAYS {
        if let Some(words) = field(step, name) {
            said.push(if label.is_empty() { words.to_owned() } else { format!("{label}: {words}") });
        }
    }
    said
}

/// The conversations of the Workers that the step started or had go on. The tracker knows them by the task, so nothing that is
/// only said counts.
pub(crate) fn workers<'a>(store: &'a Store, step: &Step) -> Vec<&'a str> {
    if step.state != StepState::Done {
        return Vec::new();
    }
    // "Started task_0123: the Worker ses_4567 in /work." for each, and more after that.
    let started = step.output.lines().filter_map(|line| line.strip_prefix("Started ")?.split(':').next());
    let tasks: Vec<&str> = match &*step.tool {
        "task_start" | "task_undo" => started.collect(),
        "task_go_on" => field(step, "task").into_iter().collect(),
        _ => return Vec::new(),
    };
    let mut found: Vec<&str> = Vec::new();
    for task in tasks {
        let session = match store.records.get(task).map(|record| &record.content) {
            Some(types::tracker::Content::Task(task)) => task.session.as_deref(),
            _ => None,
        };
        if let Some(session) = session.filter(|session| store.session(session).is_some())
            && !found.contains(&session)
        {
            found.push(session);
        }
    }
    found
}
