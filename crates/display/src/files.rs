//! Files of the project: Markdown, tables, pictures and pages formatted, and any text as an editor that saves by itself. A
//! file that changes on disk changes on screen, and what the user types meanwhile stays (`shared.rs`).

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use look::{Look, space, text, unseen};
use rune::{El, ImageCache, LineFill, PointerEvent, TextEdit, Tx, Waker, col, row};
use rune_kit::markdown::Markdown;
use rune_kit::syntax::lang_for_path;
use rune_kit::{
    Cell, CodeEditor, GutterEvent, GutterLineFill, GutterMarker, GutterPhase, MarkerEvent, SourceAnchor, Table,
    TableColumn, TableState,
};
use rune_theme_opencode::icons;
use serde::{Deserialize, Serialize};
use types::{Attachment, Command, Item, Refusal, Time};

use crate::kind::{self, Kind};
use crate::merge::{self, Keep};
use crate::shared::{AGAIN, Next, QUIET, Shared, Unsaved};
use crate::{Ask, Asked, DisplayHost, Seen, attached, comment, frame, request, shown as record, wake_at, web};

/// The session's folder, and the path of the file in it.
pub type Id = (String, String);

#[derive(Default)]
pub struct Files {
    known: HashMap<Id, File>,
    /// When the plugin was last told that the user types in a view of another part.
    told: HashMap<Id, Time>,
    /// An earlier window left something that isn't saved yet.
    pub left: bool,
    /// Reads pictures in the background.
    pictures: Option<ImageCache>,
}

#[derive(Default)]
struct File {
    /// It is asked for and wasn't answered.
    asked: bool,
    watched: bool,
    /// It has to be read again.
    old: bool,
    problem: Option<String>,
    content: Option<Content>,
    /// The user chose the text of something that has a formatted view.
    source: bool,
    /// Where the view of the text stands.
    layouts: record::Layouts,
    /// What somebody named in each view, by its key.
    aims: HashMap<String, Aim>,
    /// The view and the line, counted from 0, that the pointer is on.
    pointed: Option<(String, usize)>,
}

/// How strongly the numbers of named lines are filled, and the lines that a comment is about.
const NAMED: f32 = 0.45;
const MARKED: f32 = 0.15;

/// The lines that somebody named in a view, and the [`Seen::shown`] they were scrolled to for.
#[derive(Default)]
struct Aim {
    lines: Option<(u32, u32)>,
    done: Option<u64>,
}

struct Content {
    kind: Kind,
    /// `None`: it isn't text.
    text: Option<Words>,
    /// What another part draws when it isn't text.
    raw: Arc<[u8]>,
    picture: Option<attached::Picture>,
    /// Grows with each content, for what draws it from a copy.
    version: u64,
    /// The version that the harness gave it.
    from: String,
}

/// A file for the view of another part.
pub struct Drawn<'a> {
    /// Nothing else on screen has this key.
    pub key: String,
    pub session: &'a str,
    pub file: &'a Id,
    pub content: Raw<'a>,
    /// Another one for each content that came from the disk.
    pub version: u64,
    /// The harness's name for this content, for `from` of [`Command::Write`].
    pub from: &'a str,
}

pub enum Raw<'a> {
    /// As it is on the disk.
    Text(&'a str),
    Bytes(&'a Arc<[u8]>),
}

/// A file with text, which the user can change.
struct Words {
    shared: Shared,
    edit: TextEdit,
    rows: Vec<Vec<String>>,
    table: TableState,
    /// The lines with characters that nobody sees.
    hidden: Vec<u32>,
    /// For the record of what was on screen.
    versions: record::Versions,
    beginnings: record::Words,
}

/// What a file is on screen as.
pub enum OnScreen {
    /// Its text, line by line, and which one that is.
    Text(u64),
    View(Kind),
}

impl Files {
    /// `None` while it isn't here or can't be shown.
    pub fn on_screen(&self, id: &Id) -> Option<OnScreen> {
        let known = self.known.get(id).filter(|known| known.problem.is_none())?;
        let content = known.content.as_ref()?;
        if let Some(kind) = self.formatted(id) {
            return Some(OnScreen::View(kind));
        }
        let words = content.text.as_ref()?;
        Some(OnScreen::Text(words.versions.of(&words.edit.text)))
    }

    /// The rows of `id` that are to be seen in `rect`, where the view with the key `view` is, and what their lines begin with, for the text `version`. `None`: that
    /// isn't known yet.
    pub fn rows(&self, id: &Id, view: &str, rect: [f32; 4], version: u64) -> Option<(Vec<pointing::Row>, Arc<str>)> {
        let known = self.known.get(id)?;
        let rows = record::rows(&known.layouts.of(view), rect)?;
        let words = known.content.as_ref()?.text.as_ref()?;
        let text = Some(&*words.edit.text).filter(|text| words.versions.of(text) == version);
        let beginnings = words.beginnings.of(version, &rows, text);
        Some((rows.into_iter().map(|(row, _)| row).collect(), beginnings))
    }

    /// Forgets where texts stood in views that aren't on screen any more. `on` has the keys of those that are.
    pub fn only_on(&mut self, on: &[String]) {
        for (id, known) in &mut self.known {
            known.layouts.only(on);
            // The dialog has the same key each time that it opens, and somebody may name other lines then.
            let over = key(None, &id.1);
            if !on.contains(&over) {
                known.aims.remove(&over);
            }
        }
    }

    /// Whether a picture was read, or failed, since this was asked before.
    pub fn pictures_arrived(&mut self) -> bool {
        let contents = self.known.values_mut().filter_map(|known| known.content.as_mut());
        contents.filter_map(|content| content.picture.as_mut()).fold(false, |any, picture| picture.arrived() | any)
    }

    /// Where the picture `id` is in `rect`.
    pub fn picture_in(&self, id: &Id, rect: [f32; 4]) -> Option<[f32; 4]> {
        let size = self.known.get(id)?.content.as_ref()?.picture.as_ref()?.intrinsic_size()?;
        Some(fitted(size, rect))
    }

    /// `another`: a part of its own draws this file.
    pub fn arrived(&mut self, id: &Id, file: &Attachment, version: &str, another: bool, waker: Waker) {
        let known = self.known.entry(id.clone()).or_default();
        (known.asked, known.problem) = (false, None);
        let Some(bytes) = kind::bytes(file) else {
            known.problem = Some("Its content didn't come along.".to_owned());
            return;
        };
        if let Some(content) = &mut known.content
            && content.text.as_mut().is_some_and(|words| words.shared.broke_off(&bytes, version))
        {
            version.clone_into(&mut content.from);
            return;
        }
        let text = kind::text(&bytes).map(str::to_owned);
        let kind = if another { Kind::Another } else { kind::of(&id.1, text.as_deref()) };
        let raw = if another && text.is_none() { Arc::from(bytes.as_slice()) } else { Arc::default() };
        let picture = (kind == Kind::Picture).then(|| {
            let cache = self.pictures.get_or_insert_with(|| ImageCache::new(waker));
            attached::Picture::new(cache.load(bytes))
        });
        let before = known.content.take();
        let number = before.as_ref().map_or(0, |content| content.version + 1);
        let before = before.and_then(|content| content.text);
        let text = match (before, text) {
            (Some(mut words), Some(text)) => {
                if words.shared.arrived(text, version.to_owned()) {
                    words.show(kind);
                }
                Some(words)
            }
            (None, Some(text)) => {
                let mut words = Words::new(Shared::new(text, version.to_owned()), &id.1);
                words.show(kind);
                words.edit.set_caret(0);
                Some(words)
            }
            // Somebody put something else in the place of what the user typed.
            (Some(mut words), None) if words.shared.unsaved() => {
                words.shared.unread("The file isn't text any more. What you typed is still here.".to_owned());
                Some(words)
            }
            (_, None) => None,
        };
        let kind = if kind == Kind::Other && text.is_some() { Kind::Text } else { kind };
        known.content = Some(Content { kind, text, raw, picture, version: number, from: version.to_owned() });
    }

    pub fn unread(&mut self, id: &Id, why: &Refusal) {
        let known = self.known.entry(id.clone()).or_default();
        known.asked = false;
        match known.words_mut() {
            // Also when nothing is unsaved: whoever has the keyboard there keeps it.
            Some(words) if matches!(why, Refusal::NoFile { .. }) => words.shared.gone(),
            // Any other failure says nothing about what is in the file.
            Some(words) if words.shared.unsaved() => words.shared.unread(why.words().to_owned()),
            _ => (known.problem, known.content) = (Some(why.words().to_owned()), None),
        }
    }

    /// What the user typed and no file has.
    pub fn unsaved(&self) -> impl Iterator<Item = (&Id, &Shared)> {
        let words =
            self.known.iter().filter_map(|(id, known)| Some((id, &known.content.as_ref()?.text.as_ref()?.shared)));
        words.filter(|(_, shared)| shared.keeps())
    }

    /// The same for the next window.
    pub fn to_keep(&self) -> Vec<Left> {
        let left = self.unsaved().flat_map(|((directory, path), shared)| {
            let left = |unsaved| Left { directory: directory.clone(), path: path.clone(), unsaved };
            shared.to_keep().into_iter().map(left)
        });
        left.collect()
    }

    /// Takes in what an earlier window kept. Each file is read and saved as if it had been typed now.
    pub fn restore(&mut self, left: Vec<Left>, now: Time) {
        for Left { directory, path, unsaved } in left {
            let known = self.known.entry((directory, path.clone())).or_default();
            (self.left, known.problem) = (true, None);
            // Two windows may have left something of the same file.
            if let Some(words) = known.words_mut().filter(|words| words.shared.keeps()) {
                // A crash can leave the same twice: before the window lets go of what it took over.
                if !words.shared.to_keep().contains(&unsaved) {
                    words.shared.left_too(unsaved);
                }
                continue;
            }
            let (kind, shared) = (kind::of(&path, Some(&unsaved.text)), Shared::left(unsaved, now));
            let mut words = Words::new(shared, &path);
            words.show(kind);
            let (raw, from) = (Arc::default(), String::new());
            known.content = Some(Content { kind, text: Some(words), raw, picture: None, version: 0, from });
        }
    }

    /// The files that wait for the user.
    pub fn undecided(&self) -> Vec<Id> {
        self.unsaved().filter(|(_, shared)| shared.stuck().is_some()).map(|(id, _)| id.clone()).collect()
    }

    /// Those of them in the folder `directory`, by their names.
    pub fn stuck_in(&self, directory: &str) -> Vec<String> {
        let stuck = self.unsaved().filter(|((one, _), shared)| one == directory && shared.stuck().is_some());
        let mut names: Vec<String> = stuck.map(|((_, path), _)| path.clone()).collect();
        names.sort();
        names
    }

    /// Writes at once what rests, because the window closes.
    pub fn hurry(&mut self) {
        self.known.values_mut().filter_map(File::words_mut).for_each(|words| words.shared.hurry());
    }

    /// The files that something is on its way to, or will be.
    pub fn saving(&self) -> Vec<String> {
        self.unsaved().filter(|(_, shared)| shared.stuck().is_none()).map(|((_, path), _)| path.clone()).collect()
    }

    /// Why what the user typed in `id` isn't saved, when nothing goes on without them.
    pub fn stuck(&self, id: &Id) -> Option<&str> {
        self.known.get(id)?.content.as_ref()?.text.as_ref()?.shared.stuck()
    }

    /// The user doesn't want what they typed in the deleted file `id`. What other windows left of it is asked about next.
    fn discard(&mut self, id: &Id, now: Time) {
        let Some(words) = self.words_mut(id) else { return };
        // The first is what they typed here, if they did.
        let own = usize::from(words.shared.unsaved());
        let left = words.shared.to_keep().into_iter().skip(own);
        let left = left.map(|unsaved| Left { directory: id.0.clone(), path: id.1.clone(), unsaved }).collect();
        let known = self.known.get_mut(id).expect("it was here");
        (known.content, known.problem) = (None, Some(format!("There is no file {}.", id.1)));
        self.restore(left, now);
    }

    /// Takes in what another window left of `id`, one after the other.
    fn another(&mut self, id: &Id, now: Time) {
        let Some(content) = self.known.get_mut(id).and_then(|known| known.content.as_mut()) else { return };
        if let Some(words) = content.text.as_mut().filter(|words| words.shared.keeps())
            && words.shared.another(now)
        {
            words.show(content.kind);
        }
    }

    pub fn changed(&mut self, id: &Id) {
        let Some(known) = self.known.get_mut(id) else { return };
        match known.words_mut() {
            Some(words) => words.shared.changed(),
            None => known.old = true,
        }
    }

    pub fn written(&mut self, id: &Id, version: &str) {
        self.words_mut(id).into_iter().for_each(|words| words.shared.written(version.to_owned()));
    }

    pub fn unwritten(&mut self, id: &Id, why: &Refusal) {
        let Some(words) = self.words_mut(id) else { return };
        match why {
            Refusal::Changed(_) => words.shared.refused(),
            Refusal::NoFile { .. } => words.shared.gone(),
            why => words.shared.not_written(why.words().to_owned()),
        }
    }

    /// Changes and answers may have been missed.
    pub fn gap(&mut self) {
        // A server that started again has forgotten it.
        self.told.clear();
        for known in self.known.values_mut() {
            (known.asked, known.watched) = (false, false);
            match known.words_mut() {
                Some(words) => words.shared.lost(),
                None => known.old = true,
            }
        }
    }

    /// The content of a page, for the browser. `None` until it's here.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn page(&self, id: &Id) -> Option<(&str, u64)> {
        let content = self.known.get(id)?.content.as_ref()?;
        Some((content.text.as_ref()?.shared.text(), content.version))
    }

    /// Whether the formatted view of `id` is on screen when the file is.
    pub fn formatted(&self, id: &Id) -> Option<Kind> {
        let known = self.known.get(id).filter(|known| !known.source)?;
        known.content.as_ref().map(|content| content.kind).filter(|kind| kind.formats())
    }

    /// Where the text of `id` begins on screen.
    /// The line that the pointer is on.
    #[cfg(test)]
    pub fn pointed(&self, id: &Id) -> Option<usize> {
        self.known[id].pointed.as_ref().map(|(_, line)| *line)
    }

    #[cfg(test)]
    pub fn layout(&self, id: &Id) -> rune_kit::CodeLayoutHandle {
        self.known[id].layouts.of(&key(Some("0"), &id.1))
    }

    #[cfg(test)]
    pub fn top(&self, id: &Id) -> f32 {
        self.known[id].layouts.of(&key(Some("0"), &id.1)).text_rect().expect("it is drawn")[1]
    }

    /// Waits until the pictures were read, for scenes. A phone has no other thread to wait for.
    pub fn wait(&self) {
        let pictures = self.known.values().filter_map(|known| known.content.as_ref()?.picture.as_ref());
        #[cfg(not(target_arch = "wasm32"))]
        pictures.for_each(|picture| {
            let _ = picture.wait();
        });
        #[cfg(target_arch = "wasm32")]
        drop(pictures);
    }

    /// `None` also for a view that is about to go: its file can be gone before it.
    fn words(&self, id: &Id) -> Option<&Words> {
        self.known.get(id)?.content.as_ref()?.text.as_ref()
    }

    fn words_mut(&mut self, id: &Id) -> Option<&mut Words> {
        self.known.get_mut(id)?.words_mut()
    }
}

impl File {
    fn words_mut(&mut self) -> Option<&mut Words> {
        self.content.as_mut()?.text.as_mut()
    }
}

/// What an earlier window left of a file.
#[derive(Serialize, Deserialize)]
pub struct Left {
    pub directory: String,
    pub path: String,
    #[serde(flatten)]
    pub unsaved: Unsaved,
}

impl Words {
    fn new(shared: Shared, path: &str) -> Words {
        let table = TableState::new().key(format!("table-{path}"));
        Words {
            edit: TextEdit::new(shared.text()),
            shared,
            rows: Vec::new(),
            table,
            hidden: Vec::new(),
            versions: record::Versions::default(),
            beginnings: record::Words::default(),
        }
    }

    /// Puts the text into the editor. The caret stays at its words, and the step can be undone.
    fn show(&mut self, kind: Kind) {
        let text = self.shared.text();
        let caret = merge::moved(&self.edit.text, text, self.edit.range().1);
        self.edit.replace_text_recorded(text);
        self.edit.set_caret(caret);
        self.format(kind);
    }

    fn format(&mut self, kind: Kind) {
        self.hidden = unseen::hidden(self.shared.text());
        if let Kind::Table(between) = kind {
            self.rows = kind::rows(self.shared.text(), between);
        }
    }
}

/// The user changed the file `id` in a view of another part. Call it with each change: agents leave the file and its tab
/// alone until [`QUIET`] after the last one. The view saves the file itself.
pub fn typing<H: DisplayHost>(s: &mut H, id: &Id) {
    let now = s.now();
    let told = s.display_mut().files.told.get(id).copied();
    if told.is_some_and(|told| now < told + AGAIN) {
        return;
    }
    s.display_mut().files.told.insert(id.clone(), now);
    // With what may still come before the next time that the plugin hears of it.
    tell(s, id, now + QUIET + AGAIN);
}

/// Tells the plugin until when agents leave a file alone.
fn tell<H: DisplayHost>(s: &mut H, (directory, path): &Id, until: Time) {
    // The plugin knows files by their folder, whichever session of it is open.
    let Some(session) = s.here() else { return };
    let question = s.display().canvases.ask(&session, directory, Ask::Typing { path: path.clone(), until });
    crate::put(s, question);
}

/// Asks for a file that is on screen when it isn't here or is old.
pub fn need<H: DisplayHost>(s: &mut H, id: &Id) {
    let known = s.display_mut().files.known.entry(id.clone()).or_default();
    let watch = !std::mem::replace(&mut known.watched, true);
    let read = !known.asked && (known.old || (known.content.is_none() && known.problem.is_none()));
    if read {
        (known.asked, known.old) = (true, false);
    }
    let (directory, path) = id.clone();
    if watch {
        s.send(Command::Watch { directory: directory.clone(), path: path.clone() });
    }
    if read {
        request(s, Command::Read { directory, path }, Asked::Read(id.clone()));
    }
}

/// Saves what the user typed, brings changes together, and tells the plugin whose files agents leave alone. Returns whether
/// there is something new to draw: that agents wait ends with time alone.
pub fn save<H: DisplayHost>(s: &mut H, tx: &mut Tx) -> bool {
    let mut changed = false;
    let now = s.now();
    let ids: Vec<Id> =
        s.display().files.known.iter().filter(|(_, known)| known.content.is_some()).map(|(id, _)| id.clone()).collect();
    for id in ids {
        let seen = shown(s, &id);
        s.display_mut().files.words_mut(&id).into_iter().for_each(|words| words.shared.seen(seen));
        s.display_mut().files.another(&id, now);
        while let Some(next) = s.display_mut().files.words_mut(&id).and_then(|words| words.shared.next(now)) {
            changed = true;
            let (directory, path) = id.clone();
            match next {
                Next::Read => request(s, Command::Read { directory, path }, Asked::Read(id.clone())),
                Next::Write { text, from } => {
                    request(s, Command::Write { directory, path, text, from }, Asked::Write(id.clone()));
                }
                Next::Typing { until } => tell(s, &id, until),
            }
        }
        let wake = s.display_mut().files.words_mut(&id).and_then(|words| words.shared.wake());
        wake.into_iter().for_each(|at| wake_at(now, at, tx));
    }
    changed
}

/// Whether the file is open on a display that is known here, or in the dialog.
fn shown<H: DisplayHost>(s: &H, (directory, path): &Id) -> bool {
    let is = |item: &Item| matches!(item, Item::File { path: one, .. } if one == path);
    let here = |session: &str| s.directory(session).as_deref() == Some(directory);
    let state = s.display();
    state.canvases.all().any(|(session, canvas)| canvas.tabs().any(|tab| is(&tab.item)) && here(session))
        || state.over.as_ref().is_some_and(|(session, item)| is(item) && here(session))
}

/// The user closes `item`. Says so when it has text of theirs that isn't saved. The text stays for when they open it again.
pub fn closes<H: DisplayHost>(s: &mut H, session: &str, item: &Item) {
    let Item::File { path, .. } = item else { return };
    let id = (s.directory(session).unwrap_or_default(), path.clone());
    let Some(why) = s.display().files.stuck(&id).map(str::to_owned) else { return };
    s.say(format!("What you typed in {path} isn't saved: {why}. You find it under \"+\"."));
}

/// Scrolls to the lines that somebody named, once the text is drawn.
pub fn aim<H: DisplayHost>(s: &mut H, seen: &[Seen], tx: &mut Tx) -> bool {
    let mut changed = false;
    for seen in seen {
        let Item::File { path, lines } = &seen.item else { continue };
        let key = key(seen.tab.as_deref(), path);
        let Some(known) = s.display_mut().files.known.get_mut(&(seen.directory.clone(), path.clone())) else {
            continue;
        };
        let aim = known.aims.entry(key.clone()).or_default();
        if aim.done == Some(seen.shown) || known.content.is_none() {
            continue;
        }
        if known.content.as_ref().is_some_and(|content| content.kind == Kind::Another) {
            aim.done = Some(seen.shown);
            continue;
        }
        if aim.lines != *lines || (lines.is_some() && !known.source) {
            // Formatted text has no lines, so the source comes when somebody named some.
            (aim.lines, known.source) = (*lines, lines.is_some() || known.source);
            changed = true;
        }
        let Some((first, _)) = lines else {
            aim.done = Some(seen.shown);
            continue;
        };
        // A little above it, to see where it stands. The layout is there after the first frame.
        let anchor = SourceAnchor::new((*first as usize).saturating_sub(4), 0, 0, 0.0);
        let layout = known.layouts.of(&key);
        if layout.text_rect().is_some() && layout.scroll_to_anchor(tx, format!("{key}/scroll"), anchor).is_some() {
            aim.done = Some(seen.shown);
        } else {
            changed = true;
            tx.wake_after(std::time::Duration::from_millis(16));
        }
    }
    changed
}

/// The key of the view of a file. The same one can be in a tab and in the dialog.
pub fn key(tab: Option<&str>, path: &str) -> String {
    format!("file-{}-{path}", tab.unwrap_or("over"))
}

pub fn view<H: DisplayHost>(s: &H, session: &str, tab: Option<&str>, id: &Id) -> El {
    let look: &Look = s.look();
    let files = &s.display().files;
    let key = key(tab, &id.1);
    let folder = id.1.rsplit_once('/').map_or("", |(folder, _)| folder);
    let folder = rune::text(folder.to_owned()).font(text::SMALL).color(look.muted).truncate().grow(1.0).min_w(0.0);
    if s.edits(id) {
        let editor = col().w_full().grow(1.0).min_h(0.0).child(s.editor(session, id, tab.is_none()));
        return col()
            .key(key)
            .w_full()
            .h_full()
            .child(frame::bar(look).child(folder).children(s.other(id)))
            .child(editor);
    }
    let Some(known) = files.known.get(id) else { return col() };
    let content = match (&known.problem, &known.content) {
        (Some(why), _) => frame::note(look, "The file didn't load", why),
        (None, None) => frame::note(look, "Reading the file…", ""),
        (None, Some(content)) => match (files.formatted(id), &content.text) {
            (Some(Kind::Another), words) => s.draw(Drawn {
                // The same tab and path can be of another project.
                key: format!("{key}-view-{}", id.0),
                session,
                file: id,
                content: words.as_ref().map_or(Raw::Bytes(&content.raw), |words| Raw::Text(words.shared.text())),
                version: content.version,
                from: &content.from,
            }),
            (Some(Kind::Picture), _) => picture::<H>(look, &key, content),
            (Some(Kind::Markdown), Some(words)) => markdown(s, look, &key, session, id, words),
            (Some(Kind::Table(_)), Some(words)) => table(s, look, &key, id, words),
            (Some(Kind::Page), Some(_)) => web::page(s, session, id),
            (_, Some(words)) => editor(s, &key, session, id, known, words),
            (_, None) => {
                frame::note(look, "Nothing here can show this file", "It isn't text, and no view knows its kind.")
            }
        },
    };
    let words = known.content.as_ref().and_then(|content| content.text.as_ref());
    let toggle = known
        .content
        .as_ref()
        .filter(|content| {
            // What another part draws it also saves. Its text isn't changed here, so that only one of the two does.
            content.kind.formats() && content.kind != Kind::Another && content.text.is_some()
        })
        .map(|_| {
            let (id, words) = (id.clone(), if known.source { "Formatted" } else { "Source" });
            look::button(look, &format!("{key}-source"), words).h(look.icon).on_press(move |s: &mut H, _: &mut Tx| {
                if let Some(known) = s.display_mut().files.known.get_mut(&id) {
                    known.source = !known.source;
                }
            })
        });
    // Otherwise a page with something from the web in it would only look broken.
    let alone = (files.formatted(id) == Some(Kind::Page)).then(|| {
        let words = "This page can't reach the internet";
        rune::text(words).key("page-alone").font(text::SMALL).color(look.muted).truncate().min_w(0.0)
    });
    let bar = frame::bar(look)
        .child(folder)
        .children(alone)
        .children(words.and_then(|words| state(s, words)))
        .children(s.other(id))
        .children(toggle);
    // Only a text has lines to stand below.
    let comment = if words.is_some() && files.formatted(id).is_none() {
        comment::over(s, session, &id.1, &known.layouts.of(&key), &format!("{key}/scroll"))
    } else {
        comment::bar(s, session, Some(&id.1))
    };
    col()
        .key(key)
        .w_full()
        .h_full()
        .child(bar)
        .children(words.and_then(|words| question::<H>(look, id, words)))
        .children(words.and_then(|words| frame::unseen(look, &words.hidden)))
        .child(col().w_full().grow(1.0).min_h(0.0).child(content))
        .children(comment)
}

/// Whether what the user typed is saved, and whether agents wait.
fn state<H: DisplayHost>(s: &H, words: &Words) -> Option<El> {
    let look = s.look();
    let (said, color) = match &words.shared {
        shared if shared.failed().is_some() => {
            (format!("Not saved: {}", shared.failed().unwrap_or_default()), look.failed)
        }
        shared if shared.clash().is_some() => ("Not saved yet".to_owned(), look.waits),
        shared if shared.typing(s.now()) => ("You're typing. Agents wait.".to_owned(), look.waits),
        _ => return None,
    };
    Some(rune::text(said).key("file-state").font(text::SMALL).color(color).truncate().min_w(0.0))
}

/// Asks what becomes of lines that both changed.
fn question<H: DisplayHost>(look: &Look, id: &Id, words: &Words) -> Option<El> {
    if words.shared.deleted() {
        return Some(deleted::<H>(look, id, words.shared.unsaved()));
    }
    let clash = words.shared.clash()?;
    let places = clash.places();
    // It can have been an agent, another program or the user themselves.
    let who = if words.shared.from_another() {
        "You left this in another window. The file has the same lines changed"
    } else {
        "The lines you changed also changed in the file"
    };
    let words = if places == 1 { format!("{who}, to this:") } else { format!("{who} in {places} places, to this:") };
    let choice = |key: &str, words: &str, keep: Keep| {
        let id = id.clone();
        look::button(look, key, words).h(look.icon).fill(look.selected).on_press(move |s: &mut H, _: &mut Tx| {
            let now = s.now();
            let Some(known) = s.display_mut().files.known.get_mut(&id).and_then(|known| known.content.as_mut()) else {
                return;
            };
            let kind = known.kind;
            if let Some(words) = &mut known.text {
                words.shared.choose(keep, now);
                words.show(kind);
            }
        })
    };
    // What is in the file there. Their own lines the user sees in the file.
    let theirs = clash.theirs().map(|lines| if lines.is_empty() { "(took the lines away)\n" } else { lines });
    let theirs = theirs.collect::<Vec<_>>().join("…\n");
    let theirs = rune::text(theirs.trim_end().to_owned()).font(text::CODE).color(look.text).wrap();
    let theirs = col().w_full().px(space::M).pb(space::S).child(theirs);
    let theirs =
        col().key("file-theirs").w_full().max_h(160.0).scroll(rune::ScrollSpec { stick_bottom: false }).child(theirs);
    let answers = [
        choice("keep-both", "Keep both", Keep::Both),
        choice("keep-mine", "Keep mine", Keep::Mine),
        choice("keep-theirs", "Take the file's", Keep::Theirs),
    ];
    let bar = asks(look, "file-question", words, answers);
    Some(col().w_full().shrink_by(0.0).fill(look.raised).child(bar).child(theirs))
}

/// The least room for the words of a question that stands beside its answers.
const ASKS: f32 = 200.0;

/// A question above a file, with its answers. They stand below the words where there is no room beside them.
fn asks(look: &Look, key: &str, words: String, answers: impl IntoIterator<Item = El>) -> El {
    let words = rune::text(words).font(text::BODY).color(look.text).wrap().grow(1.0).min_w(ASKS);
    let answers = row().min_w(0.0).shrink_by(1.0).flex_wrap().gap(space::S).children(answers);
    let bar = row().w_full().shrink_by(0.0).flex_wrap().items_center().gap(space::S).px(space::M).py(space::S);
    bar.key(key.to_owned()).role("alert").child(words).child(answers)
}

/// Asks what becomes of a file that somebody deleted, and of what the user typed in it.
fn deleted<H: DisplayHost>(look: &Look, id: &Id, unsaved: bool) -> El {
    let choice = |key: &str, words: &str, act: fn(&mut Files, &Id, Time)| {
        let id = id.clone();
        look::button(look, key, words).h(look.icon).fill(look.selected).on_press(move |s: &mut H, _: &mut Tx| {
            let now = s.now();
            act(&mut s.display_mut().files, &id, now);
        })
    };
    let again = |files: &mut Files, id: &Id, now| {
        files.words_mut(id).into_iter().for_each(|words| words.shared.again(now));
    };
    let words = if unsaved {
        "This file was deleted. What you typed is still here, but isn't saved."
    } else {
        "This file was deleted. This is what was in it."
    };
    let answers = [
        choice("file-again", "Make it again", again),
        choice("file-discard", if unsaved { "Discard" } else { "Don't show it" }, Files::discard),
    ];
    asks(look, "file-deleted", words.to_owned(), answers).fill(look.raised)
}

fn picture<H: DisplayHost>(look: &Look, key: &str, content: &Content) -> El {
    let Some(picture) = &content.picture else { return col() };
    if let Some(why) = picture.error() {
        return frame::note(look, "The picture can't be read", &why.to_string());
    }
    attached::shown(picture, |shown| record::watched::<H>(shown, record::inner_key(key)))
}

/// Where a picture of this size is in `rect`: as large as it can be, and in the middle.
fn fitted([width, height]: [f32; 2], [left, top, across, down]: [f32; 4]) -> [f32; 4] {
    let by = if width > 0.0 && height > 0.0 { (across / width).min(down / height) } else { 0.0 };
    let (width, height) = (width * by, height * by);
    [left + (across - width) / 2.0, top + (down - height) / 2.0, width, height]
}

fn markdown<H: DisplayHost>(s: &H, look: &Look, key: &str, session: &str, id: &Id, words: &Words) -> El {
    let link = s.focused_link().filter(|(path, _)| path.contains("-markdown")).map(|(_, to)| to);
    let (session, file) = (session.to_owned(), id.1.clone());
    let words = look::ringed_link(Markdown::new(words.shared.text()), look, link)
        .key(format!("{key}-markdown"))
        .scroll_wide(true)
        .on_link_tx(move |s: &mut H, link, tx: &mut Tx| {
            let other = tx.mods().ctrl || tx.mods().cmd;
            crate::follow(s, &session, link, Some(&file), other, tx);
        })
        .on_link_key((id, "display"))
        .render(&look::markdown(&look.kit()));
    let page = col().w_full().max_w(760.0).padding(space::XL).child(words);
    scrolled(key, page)
}

fn scrolled(key: &str, content: El) -> El {
    col().key(format!("{key}-scroll")).w_full().h_full().scroll(rune::ScrollSpec { stick_bottom: false }).child(content)
}

fn table<H: DisplayHost>(s: &H, look: &Look, key: &str, id: &Id, words: &Words) -> El {
    let Some(names) = words.rows.first() else { return frame::note(look, "This table is empty", "") };
    let (get, get_mut, count, cell): (Rc<Id>, Rc<Id>, Rc<Id>, Rc<Id>) =
        (id.clone().into(), id.clone().into(), id.clone().into(), id.clone().into());
    let table = Table::new_opt(
        move |s: &H| s.display().files.words(&get).map(|words| &words.table),
        move |s: &mut H| s.display_mut().files.words_mut(&get_mut).map(|words| &mut words.table),
        move |s: &H| s.display().files.words(&count).map_or(0, |words| words.rows.len().saturating_sub(1)),
        |_: &H, row| row.to_string().into(),
    )
    .key(format!("{key}-table"))
    .scroll_wide(true)
    .cell(move |s: &H, row, column: &str| {
        let text = || s.display().files.words(&cell)?.rows.get(row + 1)?.get(column.parse::<usize>().ok()?).cloned();
        Cell::text(text().unwrap_or_default())
    });
    let column = |(at, name): (usize, &String)| TableColumn::new(at.to_string(), name.clone()).flex(1.0).min(90.0);
    let table = names.iter().enumerate().map(column).fold(table, Table::column);
    col().w_full().h_full().child(table.build(s, &look.kit()).w_full().h_full())
}

/// Takes in what the editor has now.
fn took<H: DisplayHost>(s: &mut H, id: &Id) {
    let now = s.now();
    let content = s.display_mut().files.known.get_mut(id).and_then(|known| known.content.as_mut());
    let Some(Content { kind, text: Some(words), .. }) = content else { return };
    without_nul(&mut words.edit, words.shared.text());
    let text = words.edit.text.clone();
    if text != words.shared.text() {
        words.shared.type_in(text, now);
        words.format(*kind);
    }
}

/// Takes the sign NUL out of what came into `edit` since it was `before`, such as with a paste. Nobody sees it, and other
/// programs take a file that has one for no text.
fn without_nul(edit: &mut TextEdit, before: &str) {
    let count = |text: &str| text.bytes().filter(|byte| *byte == 0).count();
    // What is taken back or done again was there before.
    let is_taken_back = edit.history_len().1 > 0;
    if count(&edit.text) <= count(before) || is_taken_back {
        return;
    }
    let same = |(a, b): &(char, char)| a == b;
    let size = |letters: Vec<(char, char)>| letters.iter().map(|(letter, _)| letter.len_utf8()).sum::<usize>();
    let start = size(edit.text.chars().zip(before.chars()).take_while(same).collect());
    let ends = size(edit.text[start..].chars().rev().zip(before[start..].chars().rev()).take_while(same).collect());
    let clean = edit.text[start..edit.text.len() - ends].replace('\0', "");
    // As if it had come without the sign: with a step of its own for that, taking it back would bring the sign again.
    edit.undo();
    if edit.text != before {
        // It went together with something else that was typed.
        edit.redo();
        edit.set_selection(start, edit.text.len() - ends);
    } else {
        edit.set_selection(start, before.len() - ends);
    }
    edit.insert(&clean);
}

/// Puts `text` into the editor as if the user had typed it, for scenes and tests.
pub fn typed<H: DisplayHost>(s: &mut H, id: &Id, text: &str) {
    if let Some(words) = s.display_mut().files.words_mut(id) {
        words.edit.replace_text_recorded(text);
        took(s, id);
    }
}

/// Takes back what was typed last, as Ctrl+Z does.
#[cfg(test)]
pub fn undone<H: DisplayHost>(s: &mut H, id: &Id) {
    if let Some(words) = s.display_mut().files.words_mut(id) {
        words.edit.undo();
        took(s, id);
    }
}

fn editor<H: DisplayHost>(s: &H, key: &str, session: &str, id: &Id, known: &File, words: &Words) -> El {
    let (look, writes) = (s.look(), s.writes());
    let (edited, typed, commented) = (id.clone(), id.clone(), (session.to_owned(), id.1.clone()));
    let index = |line: u32| line.saturating_sub(1) as usize;
    let fill = |(first, last): (u32, u32), strong: f32| {
        GutterLineFill::new(index(first), index(last)).bg(look.accent.alpha(strong))
    };
    let named = known.aims.get(key).and_then(|aim| aim.lines).map(|lines| fill(lines, NAMED));
    let on = s.display().comments.of(session).filter(|comment| comment.path == id.1).map(|comment| comment.lines);
    let marks = on.map(|(first, last)| {
        // Rune counts in bytes here, and up to the end of the last line.
        let begins = |line: usize| words.edit.text.split_inclusive('\n').take(line).map(str::len).sum::<usize>();
        let until = begins(index(last) + 1);
        let until = until - usize::from(words.edit.text[..until].ends_with('\n'));
        LineFill::new(begins(index(first)), until).bg(look.accent.alpha(MARKED))
    });
    // A comment is begun at the line under the pointer.
    let plus = known.pointed.as_ref().filter(|(view, _)| view == key).map(|(_, line)| {
        GutterMarker::new("comment", *line, &icons::PLUS_SMALL).color(look.link).help("Comment on this line")
    });
    let (layout, pointed, view) = (known.layouts.of(key), id.clone(), key.to_owned());
    let (left, marked) = (id.clone(), commented.clone());
    let editor = CodeEditor::new(&words.edit)
        .key(key.to_owned())
        .read_only(!writes)
        .language_opt(lang_for_path(&id.1).map(str::to_owned))
        .style(text::CODE)
        .wrap(matches!(kind::of(&id.1, Some("")), Kind::Markdown))
        .layout_handle(&known.layouts.of(key))
        .gutter_line_fills(named.into_iter().chain(on.map(|lines| fill(lines, NAMED))))
        .line_fills(marks)
        .gutter_marker_lanes(1)
        .markers(plus)
        .on_marker_press(move |s: &mut H, at: MarkerEvent, tx: &mut Tx| {
            let line = u32::try_from(at.line + 1).unwrap_or(u32::MAX);
            comment::begin(s, &marked.0, &marked.1, (line, line), tx);
        })
        .on_edit_opt(move |s: &mut H| s.display_mut().files.words_mut(&edited).map(|words| &mut words.edit))
        .on_change(move |s: &mut H, _: &mut Tx| took(s, &typed))
        // The numbers of the lines are for comments: a click for one line, and a drag for several.
        .on_gutter_press(move |s: &mut H, ev: GutterEvent, tx: &mut Tx| {
            if ev.phase == GutterPhase::Up {
                let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
                let lines = (line(ev.anchor_line_number()), line(ev.line_number()));
                comment::begin(s, &commented.0, &commented.1, lines, tx);
            }
            true
        });
    // The editor itself scrolls only when it is told how high it is.
    let room = col().key(format!("{key}/scroll")).w_full().h_full().scroll(rune::ScrollSpec { stick_bottom: false });
    let room = room.child(editor.build(&look.kit()).w_full().grow(1.0).shrink_by(0.0));
    let room = room
        .on_pointer_move_local(move |s: &mut H, at: PointerEvent, tx: &mut Tx| {
            let line = || {
                let ([_, top, _, height], y) = (layout.text_rect()?, at.window_y);
                (top..top + height).contains(&y).then(|| layout.visual_row_at_y(y - top)).flatten()
            };
            let now = line().map(|row| (view.clone(), row.source_line));
            let known = s.display_mut().files.known.get_mut(&pointed);
            // Nothing is drawn while it moves along one line.
            match known.filter(|known| known.pointed != now) {
                Some(known) => known.pointed = now,
                None => tx.live_only(),
            }
        })
        .on_hover_change(move |s: &mut H, inside, _: &mut Tx| {
            if !inside && let Some(known) = s.display_mut().files.known.get_mut(&left) {
                known.pointed = None;
            }
        });
    record::placed::<H>(room, record::inner_key(key))
}
