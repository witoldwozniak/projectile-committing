//! What changed in the code: the files with their lines, since the last commit or since the branch left the main one. And
//! what a request that waits for the user would change in a file.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use look::{Look, space, text, unseen};
use rune::{El, Tx, col, row};
use rune_kit::diff::{
    Annotation, DiffRowKind, DiffRowMeta, DiffState, DiffView, FileDiff, LineKind, LineRange, LineRef, Side, parse,
};
use types::agents::{Since, Waker};
use types::{Approval, Change, ChangeKind, Command, Item, Refusal};

use crate::{Asked, DisplayHost, comment, discard, frame, kind, request};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Id {
    /// In this folder, and since when.
    Since(String, Since),
    /// What this request would do to the file with this path.
    Asked(String, String),
}

/// The second one is for whatever still asks for changes that are gone. It has no files.
#[derive(Default)]
pub struct All(HashMap<Id, Changes>, DiffState);

#[derive(Default)]
struct Changes {
    here: Option<DiffState>,
    counts: (u32, u32),
    /// Where new lines have characters that nobody sees.
    hidden: Vec<String>,
    problem: Option<String>,
    /// Nothing keeps versions there, and the user can start Git.
    no_git: bool,
    /// The user started it, and no answer came yet.
    starts: bool,
    /// Why Git didn't start.
    refused: Option<String>,
    /// Something may have changed since.
    old: bool,
    /// When it was asked for, on the window's clock, until the answer comes.
    asked: Option<f64>,
    /// When it is asked for again although nobody said that something changed.
    again: f64,
    /// What is here, so that the same again costs nothing.
    last: Arc<[Change]>,
    /// What came after it and is still being read.
    reading: Option<Reading>,
    /// The same without what changed in the repositories inside.
    outside: Vec<Change>,
    /// The repositories inside that the user opened, by their paths.
    inside: BTreeMap<String, Inside>,
    /// A part of it isn't written like a change, so it may do more than it shows.
    unread: bool,
    /// What it does besides its lines, such as moving the file.
    notes: Vec<String>,
    /// The lines that Rune would cut, by their file and their numbers in the old and the new one.
    long: HashMap<(usize, Option<u32>, Option<u32>), Long>,
    /// How long its line numbers are.
    digits: u32,
}

/// Changes that another thread reads.
struct Reading {
    of: Arc<[Change]>,
    done: Receiver<Read>,
    /// What came meanwhile.
    next: Option<Arc<[Change]>>,
}

/// What stands in changes, ready to be drawn.
struct Read {
    files: Vec<FileDiff>,
    counts: (u32, u32),
    hidden: Vec<String>,
    unread: bool,
    notes: Vec<String>,
    long: HashMap<(usize, Option<u32>, Option<u32>), Long>,
    digits: u32,
}

/// Patches with more bytes than this are read on another thread. This is about 500 lines, which take less than a frame.
const AT_ONCE: usize = 20_000;

/// A repository inside of the project, which the user opened here.
#[derive(Default)]
struct Inside {
    /// What changed in it. `None` until that comes for the first time.
    here: Option<Vec<Change>>,
    problem: Option<String>,
    /// It was asked for, and no answer came yet.
    asked: bool,
}

struct Long {
    kind: LineKind,
    text: String,
    /// The most letters in it without a place to break the line, or [`usize::MAX`] when Rune cuts it anyway.
    run: usize,
}

/// So many seconds after an answer the changes are asked for again while they are on screen: nobody tells the window what the
/// user does in their own editor.
const LOOK: f64 = 5.0;
/// And at least so many times as long as the answer took.
const RESTS: f64 = 10.0;

/// Rune draws no more bytes of a line than these (`MAX_SHAPED_LINE_BYTES` in its `diff/view/rows.rs`).
const SHAPED: usize = 4096;
/// No display is so narrow that it cuts a word of this many letters.
const WORD: usize = 30;
/// More of one line isn't drawn, and that is said.
const LINE: usize = 20_000;

/// A path that is longer than this stands whole above the change.
const PATH: usize = 40;

/// Whether Rune could cut this line, and where it may not break.
fn long(kind: LineKind, text: &str) -> Option<Long> {
    let bytes = text.len() + 3 * text.matches('\t').count();
    let wide = |letter: char| if letter.is_ascii() { 1 } else { 2 };
    let run = text.split([' ', '\t']).map(|word| word.chars().map(wide).sum()).max().unwrap_or(0);
    let run = if bytes > SHAPED { usize::MAX } else { run };
    (run > WORD).then(|| Long { kind, text: text.to_owned(), run })
}

#[cfg(test)]
thread_local! {
    /// How many bytes of patches this thread has read. A count is the same on every computer, and a time isn't.
    pub static READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Reads changes. For 100,000 lines this takes longer than ten frames.
fn read(changes: &[Change]) -> Read {
    #[cfg(test)]
    READ.set(READ.get() + bytes(changes));
    let files: Vec<_> = changes.iter().flat_map(|change| parse(&spelled(&patch(change)))).collect();
    let mut lines = Vec::new();
    for (at, file) in files.iter().enumerate() {
        lines.extend(file.hunks.iter().flat_map(|hunk| &hunk.lines).map(|line| ((at, line.old, line.new), line)));
    }
    let long: HashMap<_, _> = lines.iter().filter_map(|(at, line)| Some((*at, long(line.kind, &line.text)?))).collect();
    // A row is known by its numbers alone. With two of the same, the wrong line would stand there.
    let twice = lines.iter().filter(|(at, _)| long.contains_key(at)).count() > long.len();
    let last = lines.iter().filter_map(|((_, old, new), _)| *old.max(new)).max();
    Read {
        counts: changes.iter().fold((0, 0), |(more, less), change| (more + change.added, less + change.removed)),
        hidden: changes.iter().filter_map(hidden).collect(),
        unread: twice,
        notes: changes.iter().filter_map(endings).collect(),
        long,
        digits: last.map_or(1, |last| last.ilog10() + 1),
        files,
    }
}

fn bytes(changes: &[Change]) -> usize {
    changes.iter().filter_map(|change| change.patch.as_ref()).map(String::len).sum()
}

/// Wakes the window when it is dropped.
struct Wakes(Waker);

impl Drop for Wakes {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Changes {
    fn read(&mut self, changes: Arc<[Change]>, waker: &Waker) {
        // A browser has no other thread.
        if bytes(&changes) > AT_ONCE && !cfg!(target_arch = "wasm32") {
            let (tell, done) = channel();
            let (of, wakes) = (changes.clone(), Wakes(waker.clone()));
            let reads = move || {
                // It wakes the window once `tell` is gone, also when they couldn't be read.
                let _wakes = wakes;
                let tell = tell;
                // When this fails, nobody waits for it any more.
                _ = tell.send(read(&of));
            };
            if std::thread::Builder::new().name("changes".into()).spawn(reads).is_ok() {
                self.reading = Some(Reading { of: changes, done, next: None });
                return;
            }
        }
        let read = read(&changes);
        self.take(changes, read);
    }

    /// Puts what was read on screen.
    fn take(&mut self, changes: Arc<[Change]>, read: Read) {
        let Read { files, counts, hidden, unread, notes, long, digits } = read;
        match &mut self.here {
            // Where the user reads stays.
            Some(state) => state.set_files(files),
            None => {
                let mut state = DiffState::new(files);
                // What is far to the right would be missed.
                state.set_wrap(true);
                self.here = Some(state);
            }
        }
        self.last = changes;
        (self.counts, self.hidden, self.unread, self.notes) = (counts, hidden, unread, notes);
        (self.long, self.digits) = (long, digits);
        (self.problem, self.no_git, self.refused) = (None, false, None);
    }
}

impl All {
    /// Takes in what changed. A large patch is read on another thread, which calls `waker` when it is done, and
    /// [`All::take_read`] brings it here. Until then the lines from before stay.
    pub fn arrived(&mut self, id: &Id, changes: &[Change], waker: &Waker) {
        let entry = self.0.entry(id.clone()).or_default();
        entry.asked = None;
        if let Some(reading) = &mut entry.reading {
            // One at a time, so that large changes that go on changing are seen too. Only the newest waits.
            reading.next = (*reading.of != *changes).then(|| changes.into());
            return;
        }
        if entry.here.is_some() && entry.problem.is_none() && *entry.last == *changes {
            return;
        }
        entry.read(changes.into(), waker);
    }

    /// Brings here what was read on other threads. Returns whether there was anything.
    pub fn take_read(&mut self, waker: &Waker) -> bool {
        let mut any = false;
        for entry in self.0.values_mut() {
            let Some(reading) = &entry.reading else { continue };
            let read = match reading.done.try_recv() {
                Ok(read) => Ok(read),
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => Err("The app couldn't read them.".to_owned()),
            };
            let Reading { of, next, .. } = entry.reading.take().expect("it is there");
            match read {
                Ok(read) => entry.take(of, read),
                Err(why) => entry.problem = Some(why),
            }
            next.into_iter().for_each(|next| entry.read(next, waker));
            any = true;
        }
        any
    }

    /// The whole of what a request would change. It comes as a patch alone.
    /// `folder` is where the session that asks works. `asks` is `None` when the request is gone already.
    pub fn arrived_asked(
        &mut self,
        request: &str,
        path: &str,
        patch: &str,
        folder: Option<&str>,
        asks: Option<&Approval>,
    ) {
        let id = Id::Asked(request.to_owned(), path.to_owned());
        let Parts { parts, mut notes, names, all } = parts(patch);
        let is_new = parts.first().is_some_and(|part| of_patch(path, part).change == ChangeKind::Added);
        let known = asks.map(|asks| known(asks, path, is_new)).unwrap_or_default();
        let is_moved = asks.is_some_and(|asks| asks.moves.iter().any(|moved| moved.to == path));
        // A heading is worth a guess only as long as nobody knows.
        let headings = names.iter().filter(|_| !is_moved);
        let guessed = headings.filter_map(|(before, after)| moved((before, after), path, folder));
        for told in guessed.chain(known) {
            if !notes.contains(&told) {
                notes.push(told);
            }
        }
        if parts.is_empty() && !names.is_empty() {
            notes.push("None of its lines changes.".to_owned());
        }
        // Something without lines is still a change.
        let whole = [patch.to_owned()];
        let parts = if parts.is_empty() { &whole } else { &parts[..] };
        let changes: Arc<[Change]> = parts.iter().map(|part| of_patch(path, part)).collect();
        // At once, however long it is: the user is asked about it, and must not see it without its notes.
        let entry = self.0.entry(id).or_default();
        (entry.asked, entry.reading) = (None, None);
        let read = read(&changes);
        entry.take(changes, read);
        entry.unread |= !all;
        entry.notes.splice(0..0, notes);
    }

    pub fn failed(&mut self, id: &Id, why: &Refusal) {
        let entry = self.0.entry(id.clone()).or_default();
        // What is still being read is older than this.
        (entry.problem, entry.asked, entry.reading) = (Some(why.words().to_owned()), None, None);
        entry.no_git = matches!(why, Refusal::NoRepository(_));
    }

    /// Git was started in `directory`, or it wasn't and `why`.
    pub fn started(&mut self, directory: &str, why: Option<&Refusal>) {
        let there = |id: &Id| matches!(id, Id::Since(folder, _) if folder == directory);
        for (_, entry) in self.0.iter_mut().filter(|(id, _)| there(id)) {
            entry.starts = false;
            entry.refused = why.map(|why| why.words().to_owned());
            if why.is_none() {
                (entry.problem, entry.no_git, entry.old, entry.asked) = (None, false, true, None);
            }
        }
    }

    /// The answer to `id` came just now, so the next question has time.
    pub fn answered(&mut self, id: &Id, now: f64) {
        let Some(entry) = self.0.get_mut(id) else { return };
        let took = entry.asked.map_or(0.0, |asked| now - asked);
        entry.again = now + LOOK.max(took * RESTS);
    }

    /// The user opens it, so it is asked for at once.
    pub fn opened(&mut self, id: &Id) {
        self.0.entry(id.clone()).or_default().old = true;
    }

    /// Something changed in `directory`.
    pub fn stale(&mut self, directory: &str) {
        let there = |id: &Id| matches!(id, Id::Since(folder, _) if folder == directory);
        self.0.iter_mut().filter(|(id, _)| there(id)).for_each(|(_, changes)| changes.old = true);
    }

    /// Something may have changed. What a request would do stays the same, and once it's answered nobody can say it again.
    pub fn gap(&mut self) {
        for (id, changes) in &mut self.0 {
            changes.old = matches!(id, Id::Since(..)) || changes.here.is_none();
            (changes.asked, changes.starts) = (None, false);
            changes.inside.values_mut().for_each(|inside| inside.asked = false);
        }
    }

    /// Lets go of what requests would do, which can be large, unless `shown` says that a tab has it.
    pub fn keep_asked(&mut self, shown: impl Fn(&Id) -> bool) {
        self.0.retain(|id, _| matches!(id, Id::Since(..)) || shown(id));
    }

    /// Lines added and removed. `None` also when the last look failed: what was there before may be over.
    pub fn counts(&self, id: &Id) -> Option<(u32, u32)> {
        let seen = |changes: &&Changes| changes.here.is_some() && changes.problem.is_none();
        self.0.get(id).filter(seen).map(|changes| changes.counts)
    }

    /// Rune also asks for it after it's gone: the pointer leaves a line only once the line isn't drawn any more. Then it gets
    /// one without files, where nothing happens.
    pub fn state(&self, id: &Id) -> &DiffState {
        self.0.get(id).and_then(|changes| changes.here.as_ref()).unwrap_or(&self.1)
    }

    pub fn state_mut(&mut self, id: &Id) -> &mut DiffState {
        self.0.get_mut(id).and_then(|changes| changes.here.as_mut()).unwrap_or(&mut self.1)
    }
}

/// What is in a patch that changes one file, maybe several times over.
#[derive(Debug, Default, PartialEq)]
struct Parts {
    /// Its hunks, without their headings. Each part was made from the file as the one before it left it.
    parts: Vec<String>,
    /// What the headings say that isn't in the lines.
    notes: Vec<String>,
    /// The names of the file before and after, as each heading has them.
    names: Vec<(String, String)>,
    /// Whether that is all of it.
    all: bool,
}

/// How a file without a last line break is told.
const NO_END: &str = "\\ No newline at end of file";

/// Reads a patch. A line that looks like a heading can be content too, so what the hunks say of their length decides.
fn parts(patch: &str) -> Parts {
    /// These say nothing that isn't in the lines too.
    const PLAIN: [&str; 4] = ["diff ", "index ", "Index: ", "==="];
    /// And these do.
    const TELL: [&str; 9] = [
        "old mode ",
        "new mode ",
        "new file ",
        "deleted file ",
        "similarity ",
        "dissimilarity ",
        "rename ",
        "copy ",
        "Binary files ",
    ];
    let mut read = Parts { all: true, ..Parts::default() };
    // How many lines of the old and the new file the hunk still has, and where the last one ended.
    let (mut old, mut new, mut ended) = (0, 0, 0);
    let (mut begins, mut from) = (true, None::<&str>);
    for line in patch.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\r', '\n']);
        if bare == NO_END && !begins {
            read.parts.last_mut().expect("a hunk began it").push_str(line);
            continue;
        }
        if old > 0 || new > 0 {
            // Some leave the space of an empty line away.
            let taken = match bare.chars().next() {
                Some(' ') | None => Some((1, 1)),
                Some('-') => Some((1, 0)),
                Some('+') => Some((0, 1)),
                Some(_) => None,
            };
            if let Some((less, more)) = taken.filter(|(less, more)| *less <= old && *more <= new) {
                (old, new) = (old - less, new - more);
                read.parts.last_mut().expect("a hunk began it").push_str(line);
                continue;
            }
            // It is shorter than it says.
            (old, new, read.all) = (0, 0, false);
        }
        if let Some((at, lines, more)) = heading(line) {
            // One that doesn't go on behind the last was made from another state of the file.
            if begins || at < ended {
                read.parts.push(String::new());
            }
            (old, new, ended, begins) = (lines, more, at.saturating_add(lines), false);
            read.parts.last_mut().expect("one was just made").push_str(line);
            read.all &= from.take().is_none();
            continue;
        }
        begins = true;
        // The names of the file before and after stand one behind the other.
        if let Some(before) = from.take() {
            match bare.strip_prefix("+++ ") {
                Some(after) => read.names.push((before.to_owned(), after.to_owned())),
                None => read.all = false,
            }
        } else if let Some(before) = bare.strip_prefix("--- ") {
            from = Some(before);
        } else if TELL.iter().any(|tell| bare.starts_with(tell)) {
            read.notes.push(format!("It says: {}", unseen::spelled(bare)));
        } else {
            read.all &= bare.trim().is_empty() || PLAIN.iter().any(|plain| bare.starts_with(plain));
        }
    }
    read.all &= old == 0 && new == 0 && from.is_none();
    read
}

/// Says when the change is made from another file than `path`, which it is written to. OpenCode then names the old one in both
/// lines of the heading, by its full path. `folder` is where the session works. `None`: that isn't known.
fn moved((before, after): (&str, &str), path: &str, folder: Option<&str>) -> Option<String> {
    let name = |name: &str| name.split('\t').next().unwrap_or_default().to_owned();
    let (before, after) = (name(before), name(after));
    let plain =
        |name: &str, side: &str| name.strip_prefix(side).or((name == "/dev/null").then_some(name)).map(str::to_owned);
    // Git writes a letter before each.
    let (before, after) = match (plain(&before, "a/"), plain(&after, "b/")) {
        (Some(before), Some(after)) => (before, after),
        _ => (before, after),
    };
    let whole = folder.map(|folder| format!("{}/{path}", folder.trim_end_matches('/')));
    let other = |name: &&String| *name != "/dev/null" && *name != path && Some(*name) != whole.as_ref();
    let old = [&before, &after].into_iter().find(other)?;
    let (from, to) = (unseen::spelled(old), unseen::spelled(path));
    // "/work/x/a.md" can be "a.md" in another folder, or the same one by another way to it.
    Some(if old.ends_with(&format!("/{path}")) {
        format!("This is written to {to}, and its heading names {from}. If that is another file, it goes away.")
    } else {
        format!(
            "The file moves: {from} goes away. {to} gets all of its content, not only these lines, and replaces a file \
             that is there."
        )
    })
}

/// What the harness found out about the change of `path` that its lines don't say. The card that asks says the same in the
/// same words (`unseen` in `crates/approvals/src/approval.rs`).
fn known(asks: &Approval, path: &str, is_new: bool) -> Vec<String> {
    let to = unseen::spelled(path);
    let has = |paths: &[String], path: &str| paths.iter().any(|one| one == path);
    let maybe_changed = |name: &str| format!("It isn't known whether {name} was changed after the agent asked.");
    let mut told = Vec::new();
    let moves: Vec<_> = asks.moves.iter().filter(|moved| moved.to == path).collect();
    for moved in &moves {
        let from = unseen::spelled(&moved.from);
        told.push(format!("{from} is moved to {to}. All of its content moves, not only these lines."));
        if has(&asks.uncompared, &moved.from) {
            told.push(maybe_changed(&from));
        }
    }
    let is_there = has(&asks.replaces, path);
    if is_there {
        told.push(format!("{to} is there already. Allowing replaces it."));
    }
    if has(&asks.uncompared, path) {
        told.push(if !is_there && (is_new || !moves.is_empty()) {
            format!("It isn't known whether {to} is there already. If it is, allowing replaces it.")
        } else {
            maybe_changed(&to)
        });
    }
    told
}

/// Says when lines end in another way afterward. The lines themselves look the same.
fn endings(change: &Change) -> Option<String> {
    let patch = change.patch.as_deref()?;
    let ends = |first: &[char], with: bool| {
        let lines = patch.split_inclusive('\n').filter(|line| line.starts_with(first) && line.ends_with('\n'));
        lines.filter(|line| line.ends_with("\r\n") == with).count() > 0
    };
    let other = [true, false].iter().any(|with| ends(&['-', ' '], *with) && ends(&['+'], !with));
    other.then(|| format!("Some lines of {} end in another way afterward (CRLF or LF).", unseen::spelled(&change.path)))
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
    let lines = patch.split('\n').map(|line| unseen::spelled(line.strip_suffix('\r').unwrap_or(line)));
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
            if line.strip_prefix('+').is_some_and(|line| !unseen::hidden(line).is_empty()) {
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
        ChangeKind::Modified | ChangeKind::Repository { .. } => ("", format!("a/{path}"), format!("b/{path}")),
    };
    if hunks.is_empty() && is_repository(change) {
        return format!("diff --git a/{path} b/{path}\nnew file mode 160000\n");
    }
    if hunks.is_empty() {
        // Something that has no lines, such as a picture.
        return format!("diff --git a/{path} b/{path}\n{kind}Binary files {old} and {new} differ\n");
    }
    format!("diff --git a/{path} b/{path}\n{kind}--- {old}\n+++ {new}\n{hunks}")
}

impl Changes {
    /// What changed, with the files of the opened repositories right behind each. They don't count for the project: its numbers
    /// would grow with a click.
    fn together(&self) -> Vec<Change> {
        fn add(all: &mut Vec<Change>, changes: &[Change], inside: &BTreeMap<String, Inside>) {
            for change in changes {
                all.push(change.clone());
                let opened = inside.get(&change.path).filter(|_| is_repository(change));
                let begins = all.len();
                add(all, opened.and_then(|opened| opened.here.as_deref()).unwrap_or_default(), inside);
                all[begins..].iter_mut().for_each(|change| (change.added, change.removed) = (0, 0));
            }
        }
        let mut all = Vec::new();
        add(&mut all, &self.outside, &self.inside);
        all
    }

    /// What stands above the change because its lines don't show it.
    fn told(&self) -> Vec<String> {
        let long = self.long.values().filter(|long| long.text.chars().count() > LINE).count();
        let long = match long {
            0 => None,
            1 => Some("One line is too long to be shown whole.".to_owned()),
            many => Some(format!("{many} lines are too long to be shown whole.")),
        };
        self.notes.iter().cloned().chain(long).collect()
    }
}

/// A line of its own for one that Rune would cut at the edge of the display, and for what it says of a repository.
fn whole<H: DisplayHost>(s: &H, id: &Id, row_of: DiffRowMeta, room: &str) -> Option<El> {
    if row_of.kind == DiffRowKind::FileNote {
        return below_heading(s, id, row_of.file);
    }
    if row_of.kind != DiffRowKind::Line {
        return None;
    }
    let changes = s.display().changes.0.get(id)?;
    let line = changes.long.get(&(row_of.file, row_of.old_line, row_of.new_line))?;
    let look: &Look = s.look();
    // Each letter of the code is about six tenths as wide as it is high. The rest is for the numbers.
    // Before the first frame nobody knows how wide it is.
    let across = s.display().rooms.get(room).map_or(320.0, |[across, _]| *across);
    let letter = text::CODE.size * 0.62;
    let room = (across - 60.0) / letter - 2.0 * changes.digits.max(3) as f32;
    if room > 0.0 && (line.run as f32) < room {
        return None;
    }
    let (sign, color) = match line.kind {
        LineKind::Added => ("+", Some(look.done)),
        LineKind::Removed => ("−", Some(look.failed)),
        LineKind::Context => (" ", None),
    };
    let number = row_of.new_line.or(row_of.old_line).map(|at| at.to_string()).unwrap_or_default();
    let number = rune::text(format!("{number} {sign}")).font(text::CODE).color(color.unwrap_or(look.muted)).nowrap();
    // In pieces, because laying out one text of this length takes long.
    let letters: Vec<char> = line.text.chars().take(LINE).collect();
    let pieces = letters.chunks(1_000).map(|piece| {
        rune::text(piece.iter().collect::<String>()).font(text::CODE).color(look.text).wrap_anywhere().w_full()
    });
    let more = line.text.chars().count().saturating_sub(LINE);
    let more = (more > 0).then(|| {
        rune::text(format!("{more} more characters of this line aren't shown.")).font(text::SMALL).color(look.waits)
    });
    let words = col().grow(1.0).min_w(0.0).children(pieces).children(more);
    let shown = row().w_full().items_start().px(space::S).gap(space::S).child(number).child(words);
    Some(if let Some(color) = color { shown.fill(color.alpha(0.12)) } else { shown })
}

/// Asks for the changes when they aren't here or may be old, and again from time to time. Call it before each frame while they
/// are on screen.
pub fn need<H: DisplayHost>(s: &mut H, id: &Id, tx: &mut Tx) {
    let now = s.clock();
    let entry =
        s.display_mut().changes.0.entry(id.clone()).or_insert_with(|| Changes { old: true, ..Changes::default() });
    if entry.asked.is_some() {
        return;
    }
    // What a request would do stays the same.
    let is_due = matches!(id, Id::Since(..)) && now >= entry.again;
    if !entry.old && !is_due {
        if matches!(id, Id::Since(..)) {
            tx.wake_after(std::time::Duration::from_secs_f64(entry.again - now));
        }
        return;
    }
    (entry.old, entry.asked) = (false, Some(now));
    let command = match id.clone() {
        Id::Since(directory, since) => Command::Changes { directory, since },
        Id::Asked(request, path) => Command::AskedChange { request, path },
    };
    request(s, command, Asked::Changes(id.clone()));
}

fn is_repository(change: &Change) -> bool {
    matches!(change.change, ChangeKind::Repository { .. })
}

/// The changes of the project came. What the user opened in it is asked for again.
pub fn came<H: DisplayHost>(s: &mut H, id: &Id, changes: &[Change]) {
    let entry = s.display_mut().changes.0.entry(id.clone()).or_default();
    entry.outside = changes.to_vec();
    let all = show(s, id);
    let entry = s.display_mut().changes.0.get_mut(id).expect("it came");
    // One that went away is closed. The lines of these may still be on their way.
    let there: Vec<String> = all.into_iter().filter(is_repository).map(|one| one.path).collect();
    entry.inside.retain(|path, _| there.contains(path));
    let paths: Vec<String> = entry.inside.keys().cloned().collect();
    paths.iter().for_each(|path| look_inside(s, id, path));
}

/// What changed in the repository `path` came, or it didn't and why.
pub fn came_inside<H: DisplayHost>(s: &mut H, id: &Id, path: &str, answer: Result<&[Change], &Refusal>) {
    let entry = s.display_mut().changes.0.get_mut(id).and_then(|entry| entry.inside.get_mut(path));
    // The user closed it.
    let Some(entry) = entry else { return };
    entry.asked = false;
    match answer {
        Ok(changes) => (entry.here, entry.problem) = (Some(changes.to_vec()), None),
        Err(why) => (entry.here, entry.problem) = (None, Some(why.words().to_owned())),
    }
    show(s, id);
}

/// Shows the changes with those of the opened repositories, and gives them back.
fn show<H: DisplayHost>(s: &mut H, id: &Id) -> Vec<Change> {
    let waker = s.waker();
    let changes = &mut s.display_mut().changes;
    let all = changes.0[id].together();
    changes.arrived(id, &all, &waker);
    place_comments(s);
    all
}

fn look_inside<H: DisplayHost>(s: &mut H, id: &Id, path: &str) {
    let Id::Since(directory, _) = id else { unreachable!("only a look at a folder finds repositories") };
    let Some(entry) = s.display_mut().changes.0.get_mut(id).and_then(|entry| entry.inside.get_mut(path)) else {
        return;
    };
    if std::mem::replace(&mut entry.asked, true) {
        return;
    }
    let command = Command::Within { directory: directory.clone(), path: path.to_owned() };
    request(s, command, Asked::Within(id.clone(), path.to_owned()));
}

/// Shows what changed in the repository `path`, or hides it again.
pub fn toggle<H: DisplayHost>(s: &mut H, id: &Id, path: &str) {
    let state = s.display_mut();
    let Some(entry) = state.changes.0.get_mut(id) else { return };
    if entry.inside.remove(path).is_some() {
        // Opened again, it waits for its own answer.
        state.asked.retain(|_, asked| *asked != Asked::Within(id.clone(), path.to_owned()));
    } else {
        entry.inside.insert(path.to_owned(), Inside::default());
        look_inside(s, id, path);
    }
    show(s, id);
}

/// The repository inside that `file` of the view is about, whether the user opened it, and how many files changed in it.
fn repository<'a, H: DisplayHost>(
    s: &'a H,
    id: &Id,
    file: usize,
) -> Option<(&'a Change, Option<&'a Inside>, Option<u32>)> {
    let entry = s.display().changes.0.get(id)?;
    let name = s.display().changes.state(id).files().get(file)?.path();
    let is_it = |change: &&Change| change.path.trim_end_matches('/') == name.trim_end_matches('/');
    let change = entry.last.iter().find(is_it)?;
    let ChangeKind::Repository { changed } = change.change else { return None };
    Some((change, entry.inside.get(&change.path), changed))
}

/// What stands at the end of a file's heading.
fn at_heading<H: DisplayHost>(s: &H, session: &str, id: &Id, file: usize) -> El {
    let look: &Look = s.look();
    let Some((change, opened, changed)) = repository(s, id, file) else {
        let changes = s.display().changes.0.get(id);
        let name = s.display().changes.state(id).files().get(file).map(|file| file.path());
        let is_it = |change: &&Change| Some(&*change.path) == name;
        let Some((changes, change)) = changes.and_then(|all| all.last.iter().find(is_it).map(|one| (all, one))) else {
            return rune::el();
        };
        return discard::buttons(s, session, id, change, changes.outside.iter().any(|one| one.path == change.path));
    };
    // Git tells of one that it knows only when it is at another commit, or something changed in it.
    let is_known = change.patch.as_deref().is_some_and(|patch| patch.contains("\n-Subproject commit "));
    let words = match changed {
        Some(0) if is_known => "A repository of its own, at another commit".to_owned(),
        Some(0) => "A repository of its own, where nothing changed".to_owned(),
        Some(1) => "A repository of its own, with 1 changed file".to_owned(),
        Some(many) => format!("A repository of its own, with {many} changed files"),
        None => "A repository of its own".to_owned(),
    };
    let button = (changed != Some(0) || opened.is_some()).then(|| {
        let words = match opened {
            Some(Inside { asked: true, here: None, problem: None }) => "Reading…",
            Some(_) => "Hide",
            None => "Show",
        };
        let (id, path) = (id.clone(), change.path.clone());
        look::button(look, &format!("inside-{path}"), words)
            .label(format!("{words} what changed in {path}"))
            .h(look.icon)
            .on_press(move |s: &mut H, _: &mut Tx| toggle(s, &id, &path))
    });
    let words = rune::text(words).font(text::SMALL).color(look.muted).truncate().min_w(0.0);
    row().min_w(0.0).shrink().items_center().gap(space::S).child(words).children(button)
}

/// What stands below the heading of a repository, where Rune would say that the file is empty.
fn below_heading<H: DisplayHost>(s: &H, id: &Id, file: usize) -> Option<El> {
    let look: &Look = s.look();
    let (_, opened, changed) = repository(s, id, file)?;
    let (words, color) = match opened {
        Some(Inside { problem: Some(why), .. }) => (why.as_str(), look.failed),
        Some(Inside { here: Some(files), .. }) if !files.is_empty() => ("Its changed files are below.", look.muted),
        _ if changed.is_none() => ("Nobody could count what changed in it.", look.muted),
        _ => ("Git keeps its changes apart from the project's.", look.muted),
    };
    let words = rune::text(words.to_owned()).font(text::SMALL).color(color).wrap().grow(1.0).min_w(0.0);
    Some(row().w_full().px(space::XL).py(space::S).child(words))
}

/// Starts Git in `directory`. Only the user's click does.
fn start<H: DisplayHost>(s: &mut H, directory: &str) {
    for (id, entry) in &mut s.display_mut().changes.0 {
        if matches!(id, Id::Since(folder, _) if folder == directory) {
            (entry.starts, entry.refused) = (true, None);
        }
    }
    request(s, Command::StartGit { directory: directory.to_owned() }, Asked::StartGit(directory.to_owned()));
}

/// What stands there for a folder without Git, and the way out of that.
fn no_git<H: DisplayHost>(s: &H, id: &Id, entry: &Changes) -> El {
    let look: &Look = s.look();
    let Id::Since(directory, _) = id else { unreachable!("only a look at a folder finds no Git") };
    let words =
        format!("Git remembers each version that is committed. It would start in {directory} and commit nothing.");
    let button = look::button(look, "start-git", if entry.starts { "Starting Git…" } else { "Start Git here" });
    let button = if entry.starts {
        button
    } else {
        let directory = directory.clone();
        button.on_press(move |s: &mut H, _: &mut Tx| start(s, &directory))
    };
    let why = entry.refused.as_ref().map(|why| {
        let words = rune::text(format!("Git didn't start: {why}")).font(text::BODY).color(look.failed);
        words.wrap().max_w(380.0).align(rune::Align::Center).role("alert")
    });
    frame::note(look, "This folder has no Git, so changes can't be shown", &words).children(why).child(button)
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
    let counts = s.display().changes.counts(id).map(|(more, less)| {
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
            // OpenCode takes away what all lines of a part have in common there, and doesn't say when it did.
            let shorter = rune::text("Indentation may be shortened").font(text::SMALL).color(look.muted).truncate();
            frame::bar(look)
                .child(rune::text(words).font(text::SMALL).color(color).nowrap())
                .child(shorter.grow(1.0).min_w(0.0))
        }
    };
    let bar = bar.children(counts.filter(|_| matches!(id, Id::Since(..))));
    // The heading below cuts a long one.
    let path = match id {
        Id::Asked(_, path) if path.chars().count() > PATH => Some(
            row().w_full().shrink_by(0.0).px(space::M).py(space::XS).child(
                rune::text(unseen::spelled(path))
                    .font(text::SMALL)
                    .color(look.muted)
                    .wrap_anywhere()
                    .grow(1.0)
                    .min_w(0.0),
            ),
        ),
        _ => None,
    };
    let room = format!("changes-of-{session}-{id:?}");
    let content = match changes {
        Some(entry @ Changes { no_git: true, .. }) => no_git(s, id, entry),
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
            let (session, of_heading) = (session.to_owned(), session.to_owned());
            DiffView::new(
                move |s: &H| s.display().changes.state(&get),
                move |s: &mut H| s.display_mut().changes.state_mut(&get_mut),
            )
            .code_font(text::CODE)
            .decorate_row({
                let (id, room) = (id.clone(), room.clone());
                move |s: &H, row, el| whole(s, &id, row, &room).unwrap_or(el)
            })
            .key(match id {
                Id::Since(_, since) => format!("changes-{since:?}"),
                Id::Asked(request, path) => format!("asked-{request}-{path}"),
            })
            .on_comment(move |s: &mut H, lines: LineRange, tx: &mut Tx| {
                let Some(file) = s.display().changes.state(&commented).files().get(lines.file) else { return };
                let path = file.new_path.as_ref().or(file.old_path.as_ref()).cloned().unwrap_or_default();
                let old = lines.end.side == Side::Old;
                comment::begin_on(s, &session, &path, (lines.start.line, lines.end.line), old, tx);
            })
            .header_actions({
                let (id, session) = (id.clone(), of_heading);
                move |s: &H, file| at_heading(s, &session, &id, file)
            })
            .annotation(|s: &H, at: &Annotation| comment::bar(s, &at.id, None).unwrap_or_else(rune::el))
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
        .children(discard::told(s, session, id))
        .children(changes.filter(|changes| !changes.hidden.is_empty()).map(|changes| {
            frame::warning(look, &format!("Characters that you can't see are on {}.", several(&changes.hidden)))
        }))
        .children(path)
        .children(changes.into_iter().flat_map(|changes| changes.told()).map(|words| frame::told(look, &words)))
        .children(
            changes
                .filter(|changes| changes.unread)
                .map(|_| frame::warning(look, "A part of this change can't be read here, so it isn't shown.")),
        )
        .child(crate::measured::<H>(col().w_full().grow(1.0).min_h(0.0).child(content), room.clone()))
        // The line can be gone from the changes, or in another file.
        .children(comment::bar(s, session, None).filter(|_| !shows_comment(s, session, id)))
}

/// Whether the comment of `session` stands under its line in the changes `id`.
fn shows_comment<H: DisplayHost>(s: &H, session: &str, id: &Id) -> bool {
    s.display().changes.state(id).annotations().iter().any(|at| at.id == session)
}

/// Takes in the large changes that were read since. Returns whether there is something new to draw.
pub fn poll<H: DisplayHost>(s: &mut H) -> bool {
    let waker = s.waker();
    let any = s.display_mut().changes.take_read(&waker);
    if any {
        place_comments(s);
    }
    any
}

/// Puts each comment that somebody writes under the last of its lines, and marks these.
pub fn place_comments<H: DisplayHost>(s: &mut H) {
    let state = s.display_mut();
    for (id, changes) in &mut state.changes.0 {
        let (Id::Since(directory, _), Some(diff)) = (id, &mut changes.here) else { continue };
        let here = state.comments.shown(directory);
        let places: Vec<_> =
            here.filter_map(|comment| Some((&*comment.session, lines_of(diff.files(), comment)?))).collect();
        let under: Vec<_> = places.iter().map(|(session, at)| Annotation::new(at.file, at.end, *session)).collect();
        let marks = places.first().map(|(_, at)| *at);
        if diff.annotations() != under || (marks.is_some() && diff.selection() != marks) {
            diff.set_annotations(under);
            diff.set_selection(marks);
        }
    }
}

/// Where the lines of a comment are among `files`.
fn lines_of(files: &[FileDiff], comment: &comment::Writing) -> Option<LineRange> {
    let is_it = |file: &FileDiff| file.new_path.as_ref().or(file.old_path.as_ref()) == Some(&comment.path);
    let sides = if comment.old { [Side::Old, Side::New] } else { [Side::New, Side::Old] };
    let (first, last) = comment.lines;
    files.iter().enumerate().filter(|(_, file)| is_it(file)).find_map(|(at, file)| {
        let is_there = |line: &LineRef| file.line_text(*line).is_some();
        // The first of several can be one that went away while the last is a new one.
        let start = sides.map(|side| LineRef::new(side, first)).into_iter().find(is_there)?;
        let end = Some(LineRef::new(sides[0], last)).filter(is_there)?;
        Some(LineRange { file: at, start, end })
    })
}

#[cfg(test)]
mod tests {
    use types::Moved;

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

    fn id() -> Id {
        Id::Asked("per_1".into(), "a.md".into())
    }

    fn asked(patch: &str) -> All {
        let mut all = All::default();
        all.arrived_asked("per_1", "a.md", patch, Some("/work"), None);
        all
    }

    #[test]
    fn a_change_in_several_parts_keeps_them_all_and_in_order() {
        let one = "@@ -1,2 +1,2 @@\n door\n--- a lamp\n+++ a big lamp\n";
        let two = "@@ -9 +9,2 @@\n sea\n+@@ -1 +1 @@\n\\ No newline at end of file\n";
        let head = "diff --git a/a.md b/a.md\nindex 1..2 100644\n--- a/a.md\n+++ b/a.md\n";
        // Lines that look like headings are content where a hunk says so.
        let read = |patch: &str| {
            let read = parts(patch);
            assert_eq!((&read.notes, read.all), (&Vec::new(), true), "{patch}");
            read.parts
        };
        assert_eq!(read(one), [one]);
        assert_eq!(read(&format!("{head}{one}{two}")), [format!("{one}{two}")]);
        // The same file again, with a heading or without.
        assert_eq!(read(&format!("{one}{head}{two}")), [one, two]);
        assert_eq!(read(&format!("{two}{one}")), [two, one]);
        assert!(read("").is_empty());

        let mut all = asked(&format!("{one}{head}{two}"));
        let files = all.state(&id()).files();
        assert_eq!(files.iter().map(|file| file.hunks.len()).collect::<Vec<_>>(), [1, 1]);
        assert!(files.iter().all(|file| file.new_path.as_deref() == Some("a.md")));
        assert_eq!((all.counts(&id()), all.0[&id()].unread), (Some((2, 1)), false));
        all.failed(&id(), &Refusal::Failed("Git can't read it".into()));
        assert_eq!(all.counts(&id()), None, "nobody knows them now");
    }

    #[test]
    fn what_cannot_be_read_as_a_change_is_told() {
        let one = "@@ -1 +1 @@\n-a\n+b\n";
        for odd in [
            format!("{one}rm -rf docs\n"),
            format!("{one}+more\n"),
            format!("{one}+++ more\n"),
            format!("{one}--- less\n"),
            format!("{one}--- less\n{one}"),
            format!("{one}\\ rm -rf docs\n"),
            "@@ -1,3 +1 @@\n door\n".into(),
            "@@ -1,2 +1,2 @@\n-a\n+b\n\\ odd\n c\n".into(),
            "@@ -1,1 +1,3 @@\n-a\n+b\n@@ -9 +9 @@\n-a\n+b\n".into(),
            "@@ -4294967295,2 +1 @@\n-a\n+b\n".into(),
            // Two long lines, or a long and a short one, with the same number.
            format!("@@ -1,0 +1 @@\n+{0}\n@@ -5,0 +1 @@\n+{0}b\n", "a".repeat(300)),
            format!("@@ -1,0 +1 @@\n+{0}\n@@ -5,0 +1 @@\n+b\n", "a".repeat(300)),
        ] {
            let all = asked(&odd);
            assert!(all.0[&id()].unread, "{odd}");
        }
        assert!(!asked(one).0[&id()].unread);
    }

    #[test]
    fn what_only_the_heading_says_is_told() {
        let one = "@@ -1 +1 @@\n-a\n+b\n";
        let told = |heading: &str| asked(&format!("{heading}{one}")).0[&id()].told().join("|");
        for (before, after) in
            [("a/a.md", "b/a.md"), ("/work/a.md\tx", "/work/a.md\ty"), ("/dev/null", "b/a.md"), ("a/a.md", "/dev/null")]
        {
            assert_eq!(told(&format!("--- {before}\n+++ {after}\n")), "");
        }
        // As OpenCode writes it when "old.txt" moves here: it names the old file in each line.
        let real = "Index: /work/old.txt\n===================================================================\n\
            --- /work/old.txt\n+++ /work/old.txt\n";
        for heading in [real, "--- a/old.txt\n+++ b/a.md\n", "--- old.txt\t2026\n+++ a.md\t2026\n"] {
            let told = told(heading);
            assert!(told.contains("old.txt goes away") && told.contains("a.md gets all of its content"), "{told}");
        }
        // The same name in another folder of the project, and a folder that nobody knows.
        let other = "--- /work/x/a.md\n+++ /work/x/a.md\n";
        assert!(told(other).contains("names /work/x/a.md"), "{}", told(other));
        let mut unknown = All::default();
        unknown.arrived_asked("per_1", "a.md", &format!("--- /work/a.md\n+++ /work/a.md\n{one}"), None, None);
        assert!(unknown.0[&id()].told()[0].contains("names /work/a.md"));
        // Only the name changes, and it is said once.
        let all = asked(&format!("{real}{real}"));
        assert_eq!(all.0[&id()].told().len(), 2, "{:?}", all.0[&id()].told());
        assert!(all.0[&id()].told()[1].contains("None of its lines"));
        assert_eq!(told("old mode 100644\nnew mode 100755\n"), "It says: old mode 100644|It says: new mode 100755");
        assert!(told("rename from \u{202e}a\nrename to b\n").contains("rename from ⟨U+202E⟩a"));
        assert!(asked("@@ -1 +1 @@\n-a\r\n+a\n").0[&id()].told()[0].contains("end in another way"));
        assert!(asked("@@ -1 +1 @@\n-a\r\n+b\r\n").0[&id()].told().is_empty());
        assert!(asked("@@ -1 +1,2 @@\n a\n+b\r\n").0[&id()].told()[0].contains("end in another way"));
    }

    #[test]
    fn what_the_harness_found_out_is_told_in_place_of_a_guess() {
        let one = "@@ -1 +1 @@\n-a\n+b\n";
        let from = |from: &str| vec![Moved { from: from.into(), to: "a.md".into() }];
        let told = |heading: &str, asks: Approval| {
            let mut all = All::default();
            all.arrived_asked("per_1", "a.md", &format!("{heading}{one}"), Some("/work"), Some(&asks));
            all.0[&id()].told().join("|")
        };
        let heading = "--- /work/old.txt\n+++ /work/old.txt\n";
        let moves = "old.txt is moved to a.md. All of its content moves, not only these lines.";
        let (there, maybe) = (
            "a.md is there already. Allowing replaces it.",
            "It isn't known whether a.md is there already. If it is, allowing replaces it.",
        );
        // Only what is true of this one, and a sure move without a word of what may be there.
        assert_eq!(told(heading, Approval { moves: from("old.txt"), ..Approval::default() }), moves);
        let replaces = vec!["a.md".to_owned()];
        let both =
            told(heading, Approval { moves: from("old.txt"), replaces: replaces.clone(), ..Approval::default() });
        assert!(both.starts_with(&format!("{moves}|{there}")), "{both}");
        let unseen = Approval { moves: from("old.txt"), uncompared: replaces.clone(), ..Approval::default() };
        assert!(told(heading, unseen).starts_with(&format!("{moves}|{maybe}")));
        // A file that the change calls new, although one is there.
        assert!(told("", Approval { replaces: replaces.clone(), ..Approval::default() }).starts_with(there));
        let unseen = Approval { uncompared: replaces.clone(), ..Approval::default() };
        assert_eq!(told("", unseen.clone()), "It isn't known whether a.md was changed after the agent asked.");
        let mut new = All::default();
        new.arrived_asked("per_1", "a.md", "@@ -0,0 +1 @@\n+b\n", Some("/work"), Some(&unseen));
        assert_eq!(new.0[&id()].told(), [maybe]);
        // Of a moved file, the old name says that nobody could compare it.
        let source = Approval { moves: from("old.txt"), uncompared: vec!["old.txt".into()], ..Approval::default() };
        let changed = "It isn't known whether old.txt was changed after the agent asked.";
        assert_eq!(told(heading, source), format!("{moves}|{changed}"));
        // What is sure goes before what isn't.
        let both = Approval { uncompared: replaces.clone(), replaces, ..Approval::default() };
        let unread = "It isn't known whether a.md was changed after the agent asked.";
        assert_eq!(told("", both), format!("{there}|{unread}"), "something is there, and nobody could read it");
        // Other files of the same request.
        let elsewhere = vec![Moved { from: "a.md".into(), to: "b.md".into() }];
        assert_eq!(told("", Approval { moves: elsewhere, replaces: vec!["b.md".into()], ..Approval::default() }), "");
        // The harness couldn't look: the heading is all there is.
        assert!(told(heading, Approval::default()).contains("/work/old.txt goes away"));
        let odd = Approval { moves: from("\u{202e}x"), ..Approval::default() };
        assert!(told("", odd).starts_with("⟨U+202E⟩x is moved to a.md"));
    }

    #[test]
    fn characters_that_nobody_sees_are_spelled_out() {
        assert_eq!(
            spelled("+a\u{202e}b\u{1b}[31m\0\tc\r\n-ż👩\u{200d}🚀"),
            "+a⟨U+202E⟩b⟨U+001B⟩[31m⟨U+0000⟩\tc\n-ż👩\u{200d}🚀"
        );
        let all = asked("@@ -1 +1 @@\n-a\n+c\u{202e}d\n");
        assert_eq!(all.0[&id()].hidden, ["line 1 of a.md"]);
        assert_eq!(all.state(&id()).files()[0].hunks[0].lines[1].text, "c⟨U+202E⟩d");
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
