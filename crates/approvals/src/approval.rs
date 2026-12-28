//! A tool that asks before it runs. What is allowed, where and for how long stands above the buttons.

use std::collections::BTreeSet;

use look::{corner, space, text};
use rune::{El, Tx, col, row};
use serde_json::{Map, Value};
use types::{Answer, Approval, Automation, Change, ChangeKind, Request, Runs};

use crate::card::{self, Card};
use crate::{ApprovalsHost, asks, give, usable};

/// How tall the commands get before they scroll, and what the buttons cover.
const COMMANDS: f32 = 220.0;
const COVERS: f32 = 240.0;
/// A command of this many characters is hard to read, so the commands in it are listed too.
const LONG: usize = 160;

/// Something to judge by, in its box.
enum Line {
    /// Our own words.
    Says(&'static str),
    /// The harness's or the agent's.
    Message(String),
    Code(String),
}

pub fn view<H: ApprovalsHost>(s: &H, session: &str, request: &Request, approval: &Approval) -> El {
    let look = s.look();
    let id = &*request.id;
    let mut card = Card::new(s, session, id);
    let by_itself = approval.automation.is_some();
    // Its name as it is, also when it is long: a server for tools can name them as it likes.
    let tool = card::code(look, &approval.action).shrink().px(space::XS).fill(look.selected).radius(corner::ROW);
    let verb = if by_itself { "wants to set up something that runs by itself, with" } else { "wants to use" };
    card.head(s, asks(s, session, request, verb, Some(tool)));

    // It is one text to scroll, so nothing of it can be missed.
    let lines = lines(approval);
    let about: Vec<&str> = lines.iter().filter_map(Line::told).collect();
    let line = |line: &Line| match line {
        Line::Says(says) => card::note(look, *says).color(look.waits),
        Line::Message(words) => card::words(look, card::plain(words)),
        Line::Code(words) => {
            let words = card::code(look, words).w_full();
            col().w_full().shrink_by(0.0).px(space::S).py(space::XS).fill(look.chat).radius(corner::ROW).child(words)
        }
    };
    let all = col().w_full().shrink_by(0.0).gap(space::XS).children(lines.iter().map(line));
    card.long(s, "commands", COMMANDS, &card::amount(&about.join("\n")), all);

    let fact = |name: &str, what: El| {
        let name = rune::text(name.to_owned()).font(text::SMALL).color(look.muted).w(92.0).shrink_by(0.0);
        row().w_full().shrink_by(0.0).gap(space::S).child(name).child(what.grow(1.0).min_w(0.0))
    };
    let store = s.store();
    let of_thread = request.session.as_deref().and_then(|asker| store.session(asker)).map(|asker| &*asker.directory);
    let (what, folder) = match (&approval.folder, of_thread) {
        (Some(folder), _) => ("Starts in", &**folder),
        (None, Some(folder)) => ("Thread's folder", folder),
        (None, None) => ("Folder", request.directory.as_deref().unwrap_or("Not known yet")),
    };
    let mut facts = vec![fact(what, card::note(look, card::plain(folder)).color(look.text))];
    if let Some(automation) = &approval.automation {
        let when = automation.when.as_deref().map_or_else(|| "It isn't known when".to_owned(), card::plain);
        facts.push(fact("When", card::note(look, when).color(look.waits)));
    }
    let known = approval.step.is_some();
    let says = match &approval.automation {
        // What it runs has to be known to be allowed for good.
        Some(Automation { runs: None, .. }) => None,
        Some(Automation { unattended: true, .. }) => {
            Some("All runs from now on. It doesn't ask again, and nobody watches".to_owned())
        }
        Some(_) => Some("All runs from now on".to_owned()),
        None if known => Some("Only what stands above, this one time".to_owned()),
        None => Some("The whole call, this one time, also what is missing above".to_owned()),
    };
    let allow = if by_itself { "Allow every run" } else { "Allow once" };
    let allowed = says.as_deref().unwrap_or("Not offered here: it isn't known what it would run");
    let color = if by_itself || !known { look.waits } else { look.text };
    facts.push(fact(allow, card::note(look, allowed).color(color)));
    // Nothing is allowed for good that can't be seen whole.
    let always = approval.can_always && known && !by_itself;
    if always {
        facts.push(fact("Always allow", covers(s, request, approval)));
    } else if approval.can_always && !by_itself {
        facts.push(fact("Always allow", card::note(look, "Not offered here: the whole call isn't known")));
    }
    let rejects = "Also what else its message asks for. The agent stops";
    facts.push(fact("Reject", card::note(look, rejects).color(look.text)));
    card.long(s, "covers", COVERS, "", col().w_full().shrink_by(0.0).gap(space::S).children(facts));

    let live = usable(s, session, id);
    // Nobody allows something for good while what it covers is still below the edge.
    let covers_read = s.approvals().covers_read(session, id);
    let answer = |key: &str, says: &str, answer: Answer| {
        let (place, request) = (session.to_owned(), id.to_owned());
        let press = move |s: &mut H, tx: &mut Tx| give(s, &place, &request, answer.clone(), tx);
        let for_good = by_itself || key == "always";
        let can = live && (covers_read || !for_good || key == "reject");
        card::button(look, format!("{key}-{id}"), says, can.then_some(press))
    };
    let mut buttons = vec![answer("reject", "Reject", Answer::Reject)];
    if always && !approval.always.is_empty() {
        buttons.push(answer("always", "Always allow", Answer::Always));
    }
    if says.is_some() {
        buttons.push(card::main(look, answer("once", allow, Answer::Once)));
    }
    card.view::<H>(buttons)
}

impl Line {
    fn told(&self) -> Option<&str> {
        match self {
            Line::Says(_) => None,
            Line::Message(words) | Line::Code(words) => Some(words),
        }
    }
}

/// The change without the two lines on top that only name the file once more.
fn without_index<'a>(patch: &'a str, path: &str) -> &'a str {
    let rest = patch.strip_prefix("Index: ").and_then(|rest| rest.strip_prefix(path)?.strip_prefix('\n'));
    let rest = rest.and_then(|rest| rest.split_once('\n')).filter(|(line, _)| line.chars().all(|c| c == '='));
    rest.map_or(patch, |(_, rest)| rest).trim_end()
}

/// How a value that a tool was given reads.
fn value(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), str::to_owned)
}

/// All that is known of what is asked for, the main thing first.
fn lines(approval: &Approval) -> Vec<Line> {
    let mut lines = Vec::new();
    if !approval.message.is_empty() {
        lines.push(Line::Message(approval.message.clone()));
    }
    let code = |name: &str, value: &str| Line::Code(format!("{name}: {value}"));
    if let Some(Automation { name, runs, .. }) = &approval.automation {
        lines.push(match runs {
            Some(Runs::Command(command)) => Line::Code(command.clone()),
            Some(Runs::Code(script)) => Line::Code(script.clone()),
            Some(Runs::Prompt(prompt)) => code("An agent is told", prompt),
            None => Line::Says("It isn't known what it runs."),
        });
        lines.push(code("Its name", name));
    }

    let empty = Map::new();
    let step = approval.step.as_deref();
    let given = step.and_then(|step| step.input.as_object()).unwrap_or(&empty);
    let command = given.get("command").and_then(Value::as_str);
    lines.extend(command.map(|command| Line::Code(command.to_owned())));
    let changes = step.map(|step| &*step.changes).unwrap_or_default();
    lines.extend(changes.iter().map(|change| {
        let Change { path, added, removed, patch, change } = change;
        let what = match change {
            ChangeKind::Added => "New file",
            ChangeKind::Modified => "Changes",
            ChangeKind::Deleted => "Deletes",
        };
        let patch = patch.as_ref().map_or_else(String::new, |patch| format!("\n{}", without_index(patch, path)));
        Line::Code(format!("{what}: {path} (+{added} -{removed}){patch}"))
    }));

    // What the harness made of it, where that says more than the call.
    let runs = match &approval.automation {
        Some(Automation { runs: Some(Runs::Command(command)), .. }) => Some(&**command),
        _ => command,
    };
    // Otherwise it asks for something about the call, such as another folder that the command reaches.
    let itself = approval.automation.is_some() || step.is_some_and(|step| step.tool == approval.action);
    let shown = |resource: &String| {
        let short = |command: &str| !command.contains('\n') && command.len() < LONG;
        let in_command = runs
            .is_some_and(|command| command == resource || (itself && short(command) && command.contains(&**resource)));
        in_command || (itself && resource == "*") || changes.iter().any(|change| change.path == *resource)
    };
    let resources: Vec<&String> = approval.resources.iter().filter(|resource| !shown(resource)).collect();
    if !resources.is_empty() && step.is_some() {
        lines.push(Line::Says(if runs.is_some() && itself { "The commands in it:" } else { "It asks for:" }));
    }
    lines.extend(resources.into_iter().map(|resource| Line::Code(resource.clone())));

    // The changes say what was given to a tool for files.
    let whole = !changes.is_empty() && changes.iter().all(|change| change.patch.is_some());
    let named = |given: &Value| approval.automation.as_ref().is_some_and(|own| given.as_str() == Some(&own.name));
    let rest = given.iter().filter(|(name, given)| *name != "command" && !whole && !named(given));
    lines.extend(rest.map(|(name, given)| code(name, &value(given))));
    let more = approval.input.iter().filter(|(name, _)| !given.contains_key(name));
    lines.extend(more.map(|(name, given)| code(name, given)));
    if step.is_none() {
        lines.push(Line::Says("This is all that is known: the whole call didn't load, so something may be missing."));
    }
    lines
}

/// What "Always allow" would allow, for whom and for how long.
fn covers<H: ApprovalsHost>(s: &H, request: &Request, approval: &Approval) -> El {
    let (look, store) = (s.look(), s.store());
    if approval.always.is_empty() {
        return card::note(look, "Not offered here: it isn't known what it would cover");
    }
    let action = card::plain(&approval.action);
    let (says, patterns) = if approval.always.iter().any(|pattern| pattern == "*") {
        (format!("Every use of {action}, whatever it is given"), None)
    } else {
        // Two commands of one line can lead to the same one.
        let patterns: BTreeSet<String> = approval.always.iter().map(|pattern| card::plain(pattern)).collect();
        let patterns = patterns.into_iter().collect::<Vec<_>>().join("\n");
        let says = format!("Every use of {action} that fits this, where * is anything:");
        (says, Some(card::code(look, &patterns).w_full()))
    };
    let project = store.home_of_request(request).map(|home| store.projects.name(home));
    let project = project.map_or_else(|| "the project".to_owned(), |name| format!("the project {}", card::plain(name)));
    let whom = format!(
        "For every agent in {project} and its clones, from now on, also what waits already. Can't be taken back here."
    );
    let says = card::note(look, says).color(look.text);
    col().gap(2.0).child(says).children(patterns).child(card::note(look, whom).color(look.waits))
}
