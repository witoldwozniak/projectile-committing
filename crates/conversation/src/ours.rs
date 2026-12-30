//! What the tools of this app's own plugins do, in words for the user (`team/config`). What goes into them and what they answer is
//! written for agents, with ids and all.

use rune::Icon;
use rune_theme_opencode::icons as shared;
use types::{Step, StepState, Store};

/// What a tool of ours does.
pub(crate) struct Tool {
    pub glyph: &'static Icon,
    /// While it runs.
    pub does: &'static str,
    pub did: &'static str,
    /// When its answer isn't one that says that it did. Many end well all the same: the tracker may be away, for example.
    pub tried: &'static str,
    /// How a line of its answer begins that says so. "…" stands for anything.
    done: &'static [&'static str],
}

pub(crate) fn tool(name: &str) -> Option<Tool> {
    let tool = |glyph, does, did, tried, done| Some(Tool { glyph, does, did, tried, done });
    match name {
        "task_start" => tool(
            &shared::BRANCH_OUT,
            "Giving to a Worker:",
            "Gave to a Worker:",
            "Wanted to give to a Worker:",
            &["Started task_"],
        ),
        "task_go_on" => tool(
            &shared::BRANCH_OUT,
            "Having a Worker go on:",
            "Had a Worker go on:",
            "Wanted a Worker to go on:",
            &["The Worker … goes on with the task "],
        ),
        "task_undo" => tool(
            &shared::BRANCH_OUT,
            "Having a task taken back:",
            "Had a task taken back:",
            "Wanted a task to be taken back:",
            &["Started task_"],
        ),
        "task_end" => tool(
            &shared::CHECKLIST,
            "Ending its task:",
            "Ended its task:",
            "Wanted to end its task:",
            &["Written down: "],
        ),
        "task_list" => {
            tool(&shared::CHECKLIST, "Looking at the tasks", "Looked at the tasks", "Looked at the tasks", &[])
        }
        "message_send" => tool(
            &shared::POST_SKILL,
            "Writing to another agent:",
            "Wrote to another agent:",
            "Wanted to write to another agent:",
            &["That Worker gets it.", "The Coordinator gets it.", "Its Coordinator gets it,"],
        ),
        "message_react" => tool(
            &shared::POST_SKILL,
            "Reacting to a message:",
            "Reacted to a message:",
            "Wanted to react to a message:",
            &["Your "],
        ),
        "note_decision" => tool(
            &shared::PENCIL_LINE,
            "Noting a decision:",
            "Noted a decision:",
            "Wanted to note a decision:",
            &["It stands in the timeline."],
        ),
        "project_report" => tool(
            &shared::PENCIL_LINE,
            "Reporting:",
            "Reported:",
            "Wanted to report:",
            &["The user sees it on the home screen."],
        ),
        "review_pull" => {
            tool(&shared::GLASSES, "Reviewing", "Reviewed", "Wanted to review", &["Approved ", "This was round "])
        }
        "merge_pull" => tool(&shared::BRANCH_OUT, "Merging", "Merged", "Wanted to merge", &["Merged as "]),
        "canvas_keep" => tool(&shared::PLUS, "Keeping", "Kept", "Wanted to keep", &["It is "]),
        _ => None,
    }
}

/// What several models are to do at once, which starts only when the user says so.
fn is_duel(step: &Step) -> bool {
    let several = step.input.get("models").and_then(|models| models.as_array()).is_some_and(|models| models.len() > 1);
    several && step.tool == "task_start" && step.output.starts_with("The user sees the suggestion on the home screen")
}

/// The words for a step that is over, by what its answer says. An agent's wish must not stand there as done.
pub(crate) fn did(step: &Step, tool: &Tool) -> &'static str {
    let is_done = tool.done.is_empty() || lines(step).any(|line| says_done(tool, line));
    if is_duel(step) {
        "Suggested a duel:"
    } else if is_done {
        tool.did
    } else {
        tool.tried
    }
}

fn lines(step: &Step) -> impl Iterator<Item = &str> {
    step.output.lines().map(str::trim).filter(|line| !line.is_empty())
}

fn says_done(tool: &Tool, line: &str) -> bool {
    tool.done.iter().any(|begins| match begins.split_once('…') {
        Some((first, then)) => line.strip_prefix(first).is_some_and(|rest| rest.contains(then)),
        None => line.starts_with(begins),
    })
}

/// What its answer says besides that it did it. The rest is for the agent, with ids and what to do next.
pub(crate) fn answer(step: &Step) -> Option<String> {
    let tool = tool(&step.tool)?;
    if is_duel(step) {
        return None;
    }
    let more: Vec<&str> =
        lines(step).filter(|line| !says_done(&tool, line) && !line.starts_with("End your turn")).collect();
    // `TOLD_LATER` in team/config/tasks/index.ts says to the agent what the user needn't read.
    (!more.is_empty())
        .then(|| more.join("\n").replace("Don't call this again: it is written down", "It is written down"))
}

/// What went in, as far as the user reads it: the name of each field, and what stands beside its words when the step is open.
const SAYS: [(&str, &str); 9] = [
    ("goal", "What to do"),
    ("text", "Says"),
    ("emoji", "With"),
    ("summary", "Says"),
    ("now", "Now"),
    ("waits", "Waits"),
    ("next", "Next"),
    ("check", "Done when"),
    ("why", "Why"),
];

fn field<'a>(step: &'a Step, name: &str) -> Option<&'a str> {
    step.input.get(name)?.as_str().map(str::trim).filter(|words| !words.is_empty())
}

/// What the user should read without a click: the step didn't do what the agent wanted, or only some of it.
pub(crate) fn falls_short(step: &Step) -> Option<String> {
    let tool = tool(&step.tool)?;
    let says = step.state == StepState::Done && (did(step, &tool) == tool.tried || step.tool == "task_start");
    let answer = answer(step).filter(|_| says && !tool.done.is_empty())?;
    answer.lines().next().map(str::to_owned)
}

/// The goal of the task that the step names, from the tracker.
fn goal<'a>(store: &'a Store, step: &Step) -> Option<&'a str> {
    match &store.records.get(field(step, "task")?)?.content {
        types::tracker::Content::Task(task) => Some(task.goal.trim()),
        _ => None,
    }
}

/// What the step is about, in a line. `None` when it is no step of ours.
pub(crate) fn about(store: &Store, step: &Step) -> Option<String> {
    tool(&step.tool)?;
    if let Some(number) = step.input.get("pull").and_then(|number| number.as_u64()) {
        return Some(format!("pull request #{number}"));
    }
    let words = || SAYS.iter().filter(|(name, _)| *name != "why").find_map(|(name, _)| field(step, name));
    let words = words().or_else(|| goal(store, step)).or_else(|| field(step, "file"));
    Some(words.and_then(|words| words.lines().next()).unwrap_or_default().to_owned())
}

/// All that it says, for the open step, each with what stands beside it.
pub(crate) fn says<'a>(store: &'a Store, step: &'a Step) -> Vec<(&'static str, &'a str)> {
    let named = goal(store, step).filter(|_| field(step, "goal").is_none()).map(|goal| ("Task", goal));
    named.into_iter().chain(SAYS.into_iter().filter_map(|(name, label)| Some((label, field(step, name)?)))).collect()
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
