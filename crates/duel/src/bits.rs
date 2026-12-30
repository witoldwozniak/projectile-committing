//! Small things that the views of this part draw or say the same way.

use look::{Look, text};
use rune::El;
use types::{Change, ChangeKind, ModelChoice, blind};

use crate::DuelHost;

pub fn note(look: &Look, words: impl Into<String>) -> El {
    rune::text(words.into()).font(text::SMALL).color(look.muted)
}

pub fn body(look: &Look, words: impl Into<String>) -> El {
    rune::text(words.into()).font(text::BODY).color(look.text)
}

/// Words of an agent: plain, so no link and no picture of theirs can be more than letters.
pub fn said(look: &Look, words: &str) -> El {
    let words: String = words.chars().filter(|letter| *letter == '\n' || !letter.is_control()).collect();
    body(look, words).selectable(true).wrap().wrap_anywhere()
}

pub fn letter(at: usize) -> char {
    blind::letter(at)
}

/// The first words of a goal.
pub fn line(goal: &str) -> String {
    let words = goal.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = words.chars().take(120).collect();
    if short.len() < words.len() {
        short.push('…');
    }
    short
}

/// What an event says after the goal of its task, with which the program for tasks begins it.
pub fn without_goal(text: &str, goal: &str) -> String {
    let flat = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
    let (all, goal) = (flat(text), flat(goal));
    let rest = all.strip_prefix(&goal).or_else(|| {
        // It cuts a long goal.
        let (before, rest) = all.split_once('…')?;
        goal.starts_with(before).then_some(rest)
    });
    rest.and_then(|rest| rest.strip_prefix(": ")).unwrap_or(text).to_owned()
}

/// "1 duel" or "3 duels".
pub fn count(n: usize, one: &str, more: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {more}") }
}

/// "A", "A and B", "A, B and C".
pub fn listed(words: &[String]) -> String {
    match words {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The model's own name, with its effort, and its provider when another one offers the same.
pub fn model<H: DuelHost>(s: &H, choice: &ModelChoice) -> String {
    let catalogs = s.store().projects.order().iter().filter_map(|home| s.store().catalog(home)?.as_ref().ok());
    let known = catalogs.filter_map(|catalog| Some((catalog, catalog.model(choice)?))).next();
    let name = match known {
        Some((catalog, model)) => {
            let twice = catalog.models.iter().filter(|other| other.name == model.name).count() > 1;
            if twice { format!("{} through {}", model.name, model.provider_name) } else { model.name.clone() }
        }
        None => format!("{}/{}", choice.provider, choice.id),
    };
    choice.effort.iter().fold(name, |name, effort| format!("{name} ({effort})"))
}

/// The change with the heading that Git gives it, which not every harness sends.
pub fn patch(change: &Change) -> String {
    let (path, patch) = (&change.path, change.patch.as_deref().unwrap_or_default());
    if patch.starts_with("diff --git ") {
        return patch.to_owned();
    }
    let hunks = patch.find("@@").map_or("", |at| &patch[at..]);
    let (kind, old, new) = match change.change {
        ChangeKind::Added => ("new file mode 100644\n", "/dev/null".to_owned(), format!("b/{path}")),
        ChangeKind::Deleted => ("deleted file mode 100644\n", format!("a/{path}"), "/dev/null".to_owned()),
        ChangeKind::Modified | ChangeKind::Repository { .. } => ("", format!("a/{path}"), format!("b/{path}")),
    };
    if hunks.is_empty() {
        return format!("diff --git a/{path} b/{path}\n{kind}Binary files {old} and {new} differ\n");
    }
    format!("diff --git a/{path} b/{path}\n{kind}--- {old}\n+++ {new}\n{hunks}")
}
