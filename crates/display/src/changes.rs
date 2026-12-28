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
    /// A part of it isn't written like a change, so it may do more than it shows.
    unread: bool,
}

impl All {
    pub fn arrived(&mut self, id: &Id, changes: &[Change]) {
        let entry = self.0.entry(id.clone()).or_default();
        let files = changes.iter().flat_map(|change| parse(&spelled(&patch(change)))).collect();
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
        let id = Id::Asked(request.to_owned(), path.to_owned());
        let (parts, all) = parts(patch);
        // Something without lines is still a change.
        let whole = [patch.to_owned()];
        let parts = if parts.is_empty() { &whole } else { &parts[..] };
        self.arrived(&id, &parts.iter().map(|part| of_patch(path, part)).collect::<Vec<_>>());
        self.0.get_mut(&id).expect("it arrived").unread = !all;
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

/// The parts of a patch that changes one file, maybe several times over, each without its heading. And whether that is all of
/// it. A line that looks like a heading can be content too, so what the hunks say of their length decides.
fn parts(patch: &str) -> (Vec<String>, bool) {
    const HEADING: [&str; 16] = [
        "diff ",
        "index ",
        "Index: ",
        "===",
        "--- ",
        "+++ ",
        "new file ",
        "deleted file ",
        "old mode ",
        "new mode ",
        "similarity ",
        "dissimilarity ",
        "rename ",
        "copy ",
        "Binary files ",
        "\\ ",
    ];
    let (mut parts, mut all): (Vec<String>, _) = (Vec::new(), true);
    // How many lines of the old and the new file the hunk still has, and where the last one ended.
    let (mut old, mut new, mut ended) = (0, 0, 0);
    let mut begins = true;
    for line in patch.split_inclusive('\n') {
        if old > 0 || new > 0 {
            let kind = line.chars().next().filter(|kind| " +-\\".contains(*kind));
            // Some leave the space of an empty line away.
            let kind = kind.or(line.trim_end_matches(['\r', '\n']).is_empty().then_some(' '));
            let (from, to) = match kind {
                Some(' ') => (1, 1),
                Some('-') => (1, 0),
                Some('+') => (0, 1),
                Some(_) => (0, 0),
                None => (old + 1, 0),
            };
            if from <= old && to <= new {
                (old, new) = (old - from, new - to);
                parts.last_mut().expect("a hunk began it").push_str(line);
                continue;
            }
            // It is shorter than it says.
            (old, new, all) = (0, 0, false);
        }
        if let Some((at, lines, more)) = heading(line) {
            // One that doesn't go on behind the last was made from another state of the file.
            if begins || at < ended {
                parts.push(String::new());
            }
            (old, new, ended, begins) = (lines, more, at + lines, false);
            parts.last_mut().expect("one was just made").push_str(line);
        } else if line.starts_with("\\ ") && !begins {
            parts.last_mut().expect("a hunk began it").push_str(line);
        } else {
            begins = true;
            all &= line.trim().is_empty() || HEADING.iter().any(|heading| line.starts_with(heading));
        }
    }
    (parts, all && old == 0 && new == 0)
}

/// Where a hunk begins in the old file, and how many lines it has of the old and of the new one: `@@ -4,7 +4,8 @@`.
fn heading(line: &str) -> Option<(u32, u32, u32)> {
    let (old, rest) = line.strip_prefix("@@ -")?.split_once(" +")?;
    let (new, _) = rest.split_once(" @@")?;
    let range = |range: &str| {
        let (at, lines) = range.split_once(',').unwrap_or((range, "1"));
        Some((at.parse().ok()?, lines.parse().ok()?))
    };
    let ((at, lines), (_, more)): ((u32, u32), (u32, u32)) = (range(old)?, range(new)?);
    Some((at, lines, more))
}

/// A patch in which every character can be seen.
fn spelled(patch: &str) -> String {
    let lines = patch.split('\n').map(|line| kind::spelled(line.strip_suffix('\r').unwrap_or(line)));
    lines.collect::<Vec<_>>().join("\n")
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
        .children(
            changes
                .filter(|changes| changes.unread)
                .map(|_| frame::warning(look, "A part of this change can't be read here, so it isn't shown.")),
        )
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
    fn a_change_in_several_parts_keeps_them_all_and_in_order() {
        let one = "@@ -1,2 +1,2 @@\n door\n--- a lamp\n+++ a big lamp\n";
        let two = "@@ -9 +9,2 @@\n sea\n+@@ -1 +1 @@\n\\ No newline at end of file\n";
        let head = "diff --git a/a.md b/a.md\nindex 1..2 100644\n--- a/a.md\n+++ b/a.md\n";
        // Lines that look like headings are content where a hunk says so.
        assert_eq!(parts(one), (vec![one.to_owned()], true));
        assert_eq!(parts(&format!("{head}{one}{two}")), (vec![format!("{one}{two}")], true));
        // The same file again, with a heading or without.
        assert_eq!(parts(&format!("{one}{head}{two}")), (vec![one.to_owned(), two.to_owned()], true));
        assert_eq!(parts(&format!("{two}{one}")), (vec![two.to_owned(), one.to_owned()], true));
        // What can't be read is told.
        for odd in [format!("{one}rm -rf docs\n"), format!("{one}+more\n"), "@@ -1,3 +1 @@\n door\n".into()] {
            assert!(!parts(&odd).1, "{odd}");
        }
        assert_eq!(parts(""), (Vec::new(), true));

        let mut all = All::default();
        all.arrived_asked("per_1", "a.md", &format!("{one}{head}{two}"));
        let id = Id::Asked("per_1".into(), "a.md".into());
        let files = all.state(&id).files();
        assert_eq!(files.iter().map(|file| file.hunks.len()).collect::<Vec<_>>(), [1, 1]);
        assert!(files.iter().all(|file| file.new_path.as_deref() == Some("a.md")));
        assert_eq!((all.counts(&id), all.0[&id].unread), (Some((2, 1)), false));
    }

    #[test]
    fn characters_that_nobody_sees_are_spelled_out() {
        assert_eq!(
            spelled("+a\u{202e}b\u{1b}[31m\0\tc\r\n-ż👩\u{200d}🚀"),
            "+a⟨U+202E⟩b⟨U+001B⟩[31m⟨U+0000⟩\tc\n-ż👩\u{200d}🚀"
        );
        let mut all = All::default();
        all.arrived_asked("per_1", "a.md", "@@ -1 +1 @@\n-a\n+c\u{202e}d\n");
        assert_eq!(all.0[&Id::Asked("per_1".into(), "a.md".into())].hidden, ["line 1 of a.md"]);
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
