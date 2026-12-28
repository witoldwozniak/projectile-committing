//! What changed in the code: the files with their lines, since the last commit or since the branch left the main one.

use std::collections::HashMap;

use look::{Look, space, text};
use rune::{El, Tx, col, row};
use rune_kit::diff::{DiffState, DiffView, LineRange, parse};
use types::agents::Since;
use types::{Change, ChangeKind, Command, Item};

use crate::{Asked, DisplayHost, comment, frame, kind, request};

/// The folder, and since when.
pub type Id = (String, Since);

#[derive(Default)]
pub struct All(HashMap<Id, Changes>);

#[derive(Default)]
struct Changes {
    here: Option<DiffState>,
    counts: (u32, u32),
    /// Where new lines have characters that nobody sees.
    hidden: Vec<String>,
    problem: Option<String>,
    /// Something may have changed since.
    old: bool,
    asked: bool,
}

impl All {
    pub fn arrived(&mut self, id: &Id, changes: &[Change]) {
        let entry = self.0.entry(id.clone()).or_default();
        let files = changes.iter().flat_map(|change| parse(&patch(change))).collect();
        match &mut entry.here {
            // Where the user reads stays.
            Some(state) => state.set_files(files),
            None => entry.here = Some(DiffState::new(files)),
        }
        entry.counts = changes.iter().fold((0, 0), |(more, less), change| (more + change.added, less + change.removed));
        entry.hidden = changes.iter().filter_map(hidden).collect();
        (entry.problem, entry.asked) = (None, false);
    }

    pub fn failed(&mut self, id: &Id, why: &str) {
        let entry = self.0.entry(id.clone()).or_default();
        (entry.problem, entry.asked) = (Some(why.to_owned()), false);
    }

    pub fn gap(&mut self) {
        self.0.values_mut().for_each(|changes| (changes.old, changes.asked) = (true, false));
    }

    /// Lines added and removed.
    pub fn counts(&self, id: &Id) -> Option<(u32, u32)> {
        self.0.get(id).filter(|changes| changes.here.is_some()).map(|changes| changes.counts)
    }

    fn state(&self, id: &Id) -> &DiffState {
        self.0.get(id).and_then(|changes| changes.here.as_ref()).expect("drawn only when it's here")
    }

    fn state_mut(&mut self, id: &Id) -> &mut DiffState {
        self.0.get_mut(id).and_then(|changes| changes.here.as_mut()).expect("drawn only when it's here")
    }
}

/// Names the new lines of a change that have characters nobody sees.
fn hidden(change: &Change) -> Option<String> {
    let (mut at, mut found) = (0, Vec::new());
    for line in change.patch.as_deref()?.lines() {
        if let Some(hunk) = line.strip_prefix("@@ ") {
            let new = hunk.split_once('+').map_or("", |(_, new)| new);
            at = new.split(|letter: char| !letter.is_ascii_digit()).next()?.parse().unwrap_or(0);
        } else if at > 0 && !line.starts_with(['-', '\\']) {
            if line.strip_prefix('+').is_some_and(|line| !kind::hidden(line).is_empty()) {
                found.push(at);
            }
            at += 1;
        }
    }
    (!found.is_empty()).then(|| format!("{} of {}", kind::named(&found), change.path))
}

/// The first three, and how many more there are.
fn several(hidden: &[String]) -> String {
    let first = hidden[..hidden.len().min(3)].join(", ");
    if hidden.len() > 3 { format!("{first} and {} more", hidden.len() - 3) } else { first }
}

/// The change with the heading that Git gives it, which not every harness sends.
fn patch(change: &Change) -> String {
    let path = &change.path;
    let patch = change.patch.as_deref().unwrap_or_default();
    if patch.starts_with("diff --git ") {
        return patch.to_owned();
    }
    let hunks = patch.find("@@").map_or("", |at| &patch[at..]);
    let (kind, old, new) = match change.change {
        ChangeKind::Added => ("new file mode 100644\n", "/dev/null".to_owned(), format!("b/{path}")),
        ChangeKind::Deleted => ("deleted file mode 100644\n", format!("a/{path}"), "/dev/null".to_owned()),
        ChangeKind::Modified => ("", format!("a/{path}"), format!("b/{path}")),
    };
    if hunks.is_empty() {
        // Something that has no lines, such as a picture.
        return format!("diff --git a/{path} b/{path}\n{kind}Binary files {old} and {new} differ\n");
    }
    format!("diff --git a/{path} b/{path}\n{kind}--- {old}\n+++ {new}\n{hunks}")
}

/// Asks for the changes when they aren't here or may be old.
pub fn need<H: DisplayHost>(s: &mut H, id: &Id) {
    let entry =
        s.display_mut().changes.0.entry(id.clone()).or_insert_with(|| Changes { old: true, ..Changes::default() });
    if entry.asked || !entry.old {
        return;
    }
    (entry.old, entry.asked) = (false, true);
    request(s, Command::Changes { directory: id.0.clone(), since: id.1 }, Asked::Changes(id.clone()));
}

pub fn view<H: DisplayHost>(s: &H, session: &str, id: &Id) -> El {
    let look: &Look = s.look();
    let changes = s.display().changes.0.get(id);
    let kind = |since: Since, words: &str| {
        let chosen = id.1 == since;
        let button = look::button(look, &format!("since-{words}"), words).h(look.icon);
        let button = if chosen { button.fill(look.selected) } else { button };
        let session = session.to_owned();
        button.on_press(move |s: &mut H, tx: &mut Tx| {
            if !chosen {
                crate::show(s, &session, Item::Changes { since }, host::Beside::Tab, tx);
            }
        })
    };
    let counts = changes.filter(|changes| changes.here.is_some()).map(|changes| changes.counts);
    let counts = counts.map(|(more, less)| {
        let count = |words: String, color| rune::text(words).font(text::SMALL).color(color);
        row().gap(space::S).child(count(format!("+{more}"), look.done)).child(count(format!("−{less}"), look.failed))
    });
    let bar = frame::bar(look)
        .child(kind(Since::LastCommit, "Since the last commit"))
        .child(kind(Since::MainBranch, "Since the main branch"))
        .child(rune::spacer())
        .children(counts);
    let content = match changes {
        Some(Changes { problem: Some(why), .. }) => frame::note(look, "The changes didn't load", why),
        Some(Changes { here: Some(state), .. }) if state.files().is_empty() => frame::note(look, "Nothing changed", ""),
        Some(Changes { here: Some(_), .. }) => {
            let (get, get_mut, commented) = (id.clone(), id.clone(), id.clone());
            let session = session.to_owned();
            DiffView::new(
                move |s: &H| s.display().changes.state(&get),
                move |s: &mut H| s.display_mut().changes.state_mut(&get_mut),
            )
            .key(format!("changes-{:?}", id.1))
            .on_comment(move |s: &mut H, lines: LineRange, tx: &mut Tx| {
                let file = &s.display().changes.state(&commented).files()[lines.file];
                let path = file.new_path.as_ref().or(file.old_path.as_ref()).cloned().unwrap_or_default();
                comment::begin(s, &session, &path, (lines.start.line, lines.end.line), tx);
            })
            .build(s, &look.kit())
            .w_full()
            .h_full()
        }
        _ => frame::note(look, "Reading the changes…", ""),
    };
    col()
        .w_full()
        .h_full()
        .child(bar)
        .children(changes.filter(|changes| !changes.hidden.is_empty()).map(|changes| {
            frame::warning(look, &format!("Characters that you can't see are on {}.", several(&changes.hidden)))
        }))
        .child(col().w_full().grow(1.0).min_h(0.0).child(content))
        .children(comment::bar(s, session, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_without_gits_heading_is_read_too() {
        let hunk = "@@ -1,2 +1,2 @@\n door\n-lamp\n+big lamp\n";
        let change = |change, patch: Option<&str>| Change {
            path: "docs/a room.md".into(),
            change,
            added: 1,
            removed: 1,
            patch: patch.map(str::to_owned),
        };
        for (kind, text) in [
            (ChangeKind::Modified, hunk.to_owned()),
            (ChangeKind::Modified, format!("Index: x\n===\n--- docs/a room.md\n+++ docs/a room.md\n{hunk}")),
            (ChangeKind::Added, "@@ -0,0 +1 @@\n+big lamp\n".to_owned()),
        ] {
            let files = parse(&patch(&change(kind, Some(&text))));
            assert_eq!(files.len(), 1, "{text}");
            assert_eq!(files[0].new_path.as_deref(), Some("docs/a room.md"));
            assert_eq!(files[0].hunks.len(), 1);
        }
        assert!(parse(&patch(&change(ChangeKind::Modified, None)))[0].binary);
    }

    #[test]
    fn a_warning_stays_short() {
        let names: Vec<String> = (1..=200).map(|at| format!("line 1 of {at}.rs")).collect();
        assert_eq!(several(&names[..1]), "line 1 of 1.rs");
        assert_eq!(several(&names), "line 1 of 1.rs, line 1 of 2.rs, line 1 of 3.rs and 197 more");
    }

    #[test]
    fn new_lines_with_hidden_characters_are_named() {
        let patch = "@@ -3,3 +7,3 @@\n door\n-a\u{202e}b\n+c\u{202e}d\n+++ x\u{200b}\n old\u{202e}\n@@ -20 +30 @@\n+e\u{200b}\n";
        let change = Change {
            path: "a.rs".into(),
            change: ChangeKind::Modified,
            added: 3,
            removed: 1,
            patch: Some(patch.into()),
        };
        assert_eq!(hidden(&change).as_deref(), Some("lines 8, 9, 30 of a.rs"));
        assert_eq!(hidden(&Change { patch: Some("@@ -1 +1 @@\n-a\n+b\n".into()), ..change }), None);
    }
}
