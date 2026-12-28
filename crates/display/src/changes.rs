//! What changed in the code: the files with their lines, since the last commit or since the branch left the main one. And
//! what a request that waits for the user would change in a file.

use std::collections::HashMap;

use look::{Look, space, text};
use rune::{El, Tx, col, row};
use rune_kit::diff::{DiffState, DiffView, LineRange, parse};
use types::agents::Since;
use types::{Change, ChangeKind, Command, Item};

use crate::{Asked, DisplayHost, comment, frame, kind, request};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    /// In this folder, and since when.
    Since(String, Since),
    /// What this request would do to the file with this path.
    Asked(String, String),
}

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

    /// The whole of what a request would change. It comes as a patch alone.
    pub fn arrived_asked(&mut self, request: &str, path: &str, patch: &str) {
        self.arrived(&Id::Asked(request.to_owned(), path.to_owned()), &[of_patch(path, patch)]);
    }

    pub fn failed(&mut self, id: &Id, why: &str) {
        let entry = self.0.entry(id.clone()).or_default();
        (entry.problem, entry.asked) = (Some(why.to_owned()), false);
    }

    /// Something may have changed. What a request would do stays the same, and once it's answered nobody can say it again.
    pub fn gap(&mut self) {
        for (id, changes) in &mut self.0 {
            changes.old = matches!(id, Id::Since(..)) || changes.here.is_none();
            changes.asked = false;
        }
    }

    /// Lets go of what requests would do, which can be large, unless `shown` says that a tab has it.
    pub fn keep_asked(&mut self, shown: impl Fn(&Id) -> bool) {
        self.0.retain(|id, _| matches!(id, Id::Since(..)) || shown(id));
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

/// What a patch does to the file `path`.
fn of_patch(path: &str, patch: &str) -> Change {
    let hunks = patch.find("@@").map_or("", |at| &patch[at..]);
    let begins = |first: char| hunks.lines().filter(|line| line.starts_with(first)).count();
    let count = |first| u32::try_from(begins(first)).unwrap_or(u32::MAX);
    let change = match hunks.split(' ').collect::<Vec<_>>().get(1..3) {
        Some(["-0,0", _]) => ChangeKind::Added,
        Some([_, "+0,0"]) => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    };
    Change { path: path.to_owned(), change, added: count('+'), removed: count('-'), patch: Some(patch.to_owned()) }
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
    let command = match id.clone() {
        Id::Since(directory, since) => Command::Changes { directory, since },
        Id::Asked(request, path) => Command::AskedChange { request, path },
    };
    request(s, command, Asked::Changes(id.clone()));
}

pub fn view<H: DisplayHost>(s: &H, session: &str, id: &Id) -> El {
    let look: &Look = s.look();
    let changes = s.display().changes.0.get(id);
    let kind = |since: Since, words: &str| {
        let chosen = matches!(id, Id::Since(_, chosen) if *chosen == since);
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
    let bar = match id {
        Id::Since(..) => frame::bar(look)
            .child(kind(Since::LastCommit, "Since the last commit"))
            .child(kind(Since::MainBranch, "Since the main branch"))
            .child(rune::spacer()),
        // The file is named below, with its counts.
        Id::Asked(request, _) => {
            // Without a connection nobody knows.
            let waits = s.store().request(request).is_some() || s.store().offline.is_some();
            let words = if waits { "Waits for your answer" } else { "No longer waits for an answer" };
            let color = if waits { look.waits } else { look.muted };
            frame::bar(look).child(rune::text(words).font(text::SMALL).color(color).nowrap())
        }
    };
    let bar = bar.children(counts.filter(|_| matches!(id, Id::Since(..))));
    let content = match changes {
        Some(Changes { problem: Some(why), .. }) => {
            let title = match id {
                Id::Since(..) => "The changes didn't load",
                Id::Asked(..) => "This change can't be shown",
            };
            frame::note(look, title, why)
        }
        Some(Changes { here: Some(state), .. }) if state.files().is_empty() => frame::note(look, "Nothing changed", ""),
        Some(Changes { here: Some(_), .. }) => {
            let (get, get_mut, commented) = (id.clone(), id.clone(), id.clone());
            let session = session.to_owned();
            DiffView::new(
                move |s: &H| s.display().changes.state(&get),
                move |s: &mut H| s.display_mut().changes.state_mut(&get_mut),
            )
            .key(match id {
                Id::Since(_, since) => format!("changes-{since:?}"),
                Id::Asked(request, path) => format!("asked-{request}-{path}"),
            })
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
    fn a_patch_alone_says_what_it_does() {
        for (patch, change, counts) in [
            ("@@ -1,2 +1,3 @@\n door\n-lamp\n+big lamp\n+++ sea\n", ChangeKind::Modified, (2, 1)),
            ("--- /dev/null\n+++ b/a.md\n@@ -0,0 +1 @@\n+lamp\n", ChangeKind::Added, (1, 0)),
            ("@@ -1 +0,0 @@\n-lamp\n", ChangeKind::Deleted, (0, 1)),
            ("", ChangeKind::Modified, (0, 0)),
        ] {
            let read = of_patch("a.md", patch);
            assert_eq!((read.change, (read.added, read.removed)), (change, counts), "{patch}");
            assert_eq!(parse(&super::patch(&read)).len(), 1);
        }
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
