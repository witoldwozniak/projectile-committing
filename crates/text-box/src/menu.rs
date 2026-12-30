//! The lists above the text box: what a `/` or an `@` offers while it is typed, and what the buttons open. All of them
//! are rows that the arrow keys and Enter pick, so there is one place that draws them and one that acts on them.

use look::{Look, Ringed, corner, size, space, text};
use rune::{Align, El, Key, KeyEvent, Side, TextEdit, Tx, col, el, icon, row};
use rune_kit::TextInput;
use rune_theme_opencode::icons;
use types::agents::PermissionMode;
use types::{Command as Ask, Item, ModelChoice, Time, naming};

use crate::commands::{self, Own, What};
use crate::draft::Rows;
use crate::keep::Broken;
use crate::written::{Chip, Written};
use crate::{Asked, ONLY_ANSWERS, TextBoxHost, aside, choice, focus, is_there, least, ready, submit};

/// A list that a button opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What the + adds.
    Add,
    Model,
    Effort,
    Permissions,
    Agent,
    /// The drafts that were put aside.
    Aside,
    /// What the user said before, to say it again.
    Earlier,
    /// How full the conversation is.
    Full,
    /// The messages to go back to.
    Rewind,
    /// Whether the files go back too, for this message.
    RewindFiles(String),
    /// Whether going back to before `to` may overwrite these files.
    Overwrites {
        to: String,
        files: Vec<String>,
        unclear: Vec<String>,
        /// The agent changed these, and they don't go back.
        stays: Vec<String>,
        /// No file goes back.
        nothing: bool,
    },
    /// Whether a message goes to the agent now, although what was picked for it counts only from the next turn.
    Steer,
    /// What to do with a draft that can't be read.
    Broken(Broken),
    /// Commands with this name, when what was typed fits several of them.
    Which(String),
}

pub(crate) struct Open {
    pub session: String,
    pub kind: Kind,
    pub search: TextEdit,
    pub at: usize,
}

pub(crate) struct Row {
    /// Names it within the list.
    pub key: String,
    pub title: String,
    pub says: String,
    /// `says` is a warning.
    pub warns: bool,
    /// `says` stands whole below the title, and not beside it.
    pub below: bool,
    /// The title is shown whole, on several lines if need be.
    pub whole: bool,
    /// And its line breaks are meant.
    pub lines: bool,
    /// At the end, such as where it comes from.
    pub tag: String,
    pub checked: bool,
    /// For a model: whether it is a favorite.
    pub star: Option<bool>,
    /// What stands above it, when a new group starts here.
    pub head: Option<String>,
    /// `None`: it only says something.
    pub does: Option<Does>,
}

impl Row {
    pub fn new(key: impl Into<String>, title: impl Into<String>, says: impl Into<String>, does: Does) -> Row {
        Row { does: Some(does), ..Row::note(key, title, says) }
    }

    pub fn note(key: impl Into<String>, title: impl Into<String>, says: impl Into<String>) -> Row {
        Row {
            key: key.into(),
            title: title.into(),
            says: says.into(),
            warns: false,
            below: false,
            whole: false,
            lines: false,
            tag: String::new(),
            checked: false,
            star: None,
            head: None,
            does: None,
        }
    }
}

/// What a row does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Does {
    Run(What),
    Task(String),
    Remind(Time, String),
    Show(Item),
    /// Puts a chip in place of what was typed.
    Chip(Chip, String),
    Agent(String),
    Model(ModelChoice),
    Effort(Option<String>),
    /// `None`: what the role has.
    Permissions(Option<PermissionMode>),
    /// Opens another list in place of this one.
    Menu(Kind),
    PickFiles,
    PutAside,
    BringBack(String),
    /// Writes this into the text box, behind what is there.
    Write(String),
    /// To before this message, whether the files go back too, and whether those of the person may be overwritten.
    Rewind(String, bool, bool),
    ThrowAway(Broken),
    /// Sends what is in the text box now, as the agent works now, or keeps it until that is done.
    Steer(bool),
    /// Goes where a provider is connected.
    Connect,
    /// Leaves everything as it is.
    Nothing,
}

/// What is being typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Typed {
    /// `/` and the start of a name.
    Slash(String),
    /// One of the app's own, and what stands behind it.
    Words(Own, String),
    /// `@` and a word, and where in the text they are.
    Mention(std::ops::Range<usize>, String),
}

pub(crate) fn typed<H: TextBoxHost>(s: &H, session: &str) -> Option<Typed> {
    let draft = s.text_box().draft(session)?;
    let edit = &draft.edit;
    let (from, to) = edit.range();
    if from != to || edit.is_composing() {
        return None;
    }
    // A message that waits can't become a command.
    if draft.changing().is_none() {
        let written = Written::of(edit, &[]);
        match submit::command(&written) {
            None if edit.text == "/" => return Some(Typed::Slash(String::new())),
            Some((name, rest)) if rest.text.is_empty() => return Some(Typed::Slash(name.to_owned())),
            Some((name, rest)) => {
                if let [What::Own(own)] = commands::named(s, session, name)[..]
                    && own.takes_words()
                    && own.fits(s, session).is_ok()
                {
                    return Some(Typed::Words(own, rest.words().1));
                }
            }
            None => {}
        }
    }
    let before = &edit.text[..to];
    let at = before.rfind('@')?;
    let word = &before[at + 1..];
    let alone = before[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '(');
    let in_chip = edit.pills().any(|(chip, _)| chip.start <= at && at < chip.end);
    (alone && !in_chip && !word.contains(char::is_whitespace)).then(|| Typed::Mention(at..to, word.to_owned()))
}

/// The list that the text in the text box of `session` calls for, when it has the keyboard.
fn typed_rows<H: TextBoxHost>(s: &H, session: &str) -> Option<Vec<Row>> {
    let state = s.text_box();
    let draft = state.draft(session)?;
    let closed = state.closed.as_ref().is_some_and(|(closed, text)| closed == session && *text == draft.edit.text);
    let opened = state.menu.as_ref().is_some_and(|open| open.session == session);
    if opened || closed || draft.listens || draft.recalled().is_some() {
        return None;
    }
    let rows = match typed(s, session)? {
        Typed::Slash(name) => commands::search(s, session, &name).into_iter().map(command_row).collect(),
        Typed::Words(own, words) => word_rows(s, session, own, &words),
        Typed::Mention(_, word) => mentions(s, session, &word),
    };
    (!rows.is_empty()).then_some(rows)
}

fn command_row(command: commands::Command) -> Row {
    let key = match &command.what {
        What::Own(own) => format!("app:{}", own.name()),
        What::Shortcut(id) => id.clone(),
    };
    let row = Row::new(key, format!("/{}", command.name), command.says, Does::Run(command.what));
    Row { tag: command.from.to_owned(), ..row }
}

pub(crate) fn word_rows<H: TextBoxHost>(s: &H, session: &str, own: Own, words: &str) -> Vec<Row> {
    match own {
        Own::Task if words.is_empty() => vec![Row::note("say", "Say what is to be done", "/task Draw the map")],
        Own::Task => vec![Row::new("task", format!("Add the task “{words}”"), "", Does::Task(words.to_owned()))],
        Own::Remind => {
            let (when, note) = words.split_once(char::is_whitespace).unwrap_or((words, ""));
            let row = |time: Time, note: &str| {
                let does = Does::Remind(time, note.trim().to_owned());
                Row::new(format!("in-{time}"), format!("In {}", commands::long(time)), note.trim(), does)
            };
            match commands::time(when) {
                Some(time) => vec![row(time, note)],
                None if words.is_empty() => {
                    ["20m", "1h", "3h", "1d"].map(|time| row(commands::time(time).expect("a time"), "")).into()
                }
                None => vec![Row::note("say", "Say when", "/remind 20m, 2h or 3d, and a note if you like")],
            }
        }
        Own::Model => choice::models(s, session, words),
        Own::Effort => choice::efforts(s, session, words),
        Own::Open => {
            let found = commands::openable(s, session, words);
            if found.is_empty() {
                return vec![Row::note(
                    "say",
                    "Nothing has this name",
                    "/open terminal, a file, a thread or a web address",
                )];
            }
            let row = |(name, says, item): (String, &str, Item)| Row::new(name.clone(), name, says, Does::Show(item));
            found.into_iter().map(row).collect()
        }
        _ => unreachable!("{own:?} takes no words"),
    }
}

/// The most of each kind that an `@` offers.
const MENTIONS: usize = 6;

fn mentions<H: TextBoxHost>(s: &H, session: &str, word: &str) -> Vec<Row> {
    let search = word.to_lowercase();
    let tagged = |chip: Chip, label: String, title: String, says: String, tag: &str| Row {
        tag: tag.to_owned(),
        ..Row::new(chip.id(), title, says, Does::Chip(chip, label))
    };
    let root = s.store().root(session);
    let threads = s.store().threads(root).into_iter().map(|thread| &*thread.id);
    let threads = [root].into_iter().chain(threads).filter(|id| *id != session && s.store().session(id).is_some());
    let threads = threads.map(|id| (id, s.name(id))).filter(|(_, name)| name.to_lowercase().contains(&search));
    let threads = threads.map(|(id, name)| {
        let label = format!("#{name}");
        tagged(Chip::Thread(id.to_owned()), label.clone(), label, String::new(), "Thread")
    });
    let files = s.text_box().found.paths(&commands::directory(s, session), word).into_iter().map(|path| {
        let label = commands::file_label(&path);
        tagged(Chip::File(path.clone()), label.clone(), label.replacen('@', "", 1), path, "File")
    });
    let models = commands::catalog(s, session).map_or(&[][..], |catalog| &catalog.models);
    let models = models.iter().filter(|model| model.name.to_lowercase().contains(&search)).map(|model| {
        let choice = ModelChoice { provider: model.provider.clone(), id: model.id.clone(), effort: None };
        let label = format!("@{}", model.name);
        tagged(Chip::Model(choice), label, model.name.clone(), model.provider_name.clone(), "Model")
    });
    threads.take(MENTIONS).chain(files.take(MENTIONS)).chain(models.take(MENTIONS)).collect()
}

fn opened_rows<H: TextBoxHost>(s: &H, open: &Open) -> Vec<Row> {
    let (session, words) = (&*open.session, open.search.text.trim());
    match &open.kind {
        Kind::Add => aside::add_rows(s, session),
        Kind::Model => choice::models(s, session, words),
        Kind::Effort => choice::efforts(s, session, words),
        Kind::Permissions => choice::permissions(s, session),
        Kind::Agent => choice::agents(s, session),
        Kind::Aside => aside::rows(s, words),
        Kind::Rewind => {
            let search = words.to_lowercase();
            let said = commands::messages(s, session).into_iter();
            let said = said.filter(|(_, text)| text.to_lowercase().contains(&search));
            said.map(|(id, text)| {
                Row::new(id, first_line(&naming::shown(text)), "", Does::Menu(Kind::RewindFiles(id.to_owned())))
            })
            .collect()
        }
        Kind::Earlier => {
            let search = words.to_lowercase();
            let said = commands::messages(s, session).into_iter();
            let said = said.filter(|(_, text)| text.to_lowercase().contains(&search));
            said.map(|(id, text)| Row::new(id, first_line(&naming::shown(text)), "", Does::Write(text.to_owned())))
                .collect()
        }
        Kind::Full => {
            let used = crate::fullness_words(s, session).unwrap_or_default();
            let compact = What::Own(Own::Compact);
            let all = commands::all(s, session).into_iter().any(|command| command.what == compact);
            let compact =
                all.then(|| Row::new("compact", "Make room", "Sums up the conversation so far", Does::Run(compact)));
            [Row::note("used", used, "")].into_iter().chain(compact).collect()
        }
        Kind::RewindFiles(to) => {
            let row = |key: &str, title: &str, says: &str, files| {
                Row::new(key, title, says, Does::Rewind(to.clone(), files, false))
            };
            vec![
                row("messages", "Keep the files as they are", "Only the messages are removed", false),
                row("files", "Also undo its file changes", "The files go back to what they were then", true),
            ]
        }
        Kind::Overwrites { to, files, unclear, stays, nothing } => {
            let does = |files, overwrite| Does::Rewind(to.clone(), files, overwrite);
            let list = |key: &str, head: &str, files: &[String]| -> Vec<Row> {
                let row = |(nth, file): (usize, &String)| Row {
                    head: (nth == 0).then(|| head.to_owned()),
                    whole: true,
                    ..Row::note(format!("{key}-{nth}"), file.clone(), "")
                };
                files.iter().enumerate().map(row).collect()
            };
            let mut rows = vec![
                Row::new("leave", "Cancel", "", Does::Nothing),
                Row::new("messages", "Keep the files as they are", "Only the messages are removed", does(false, false)),
            ];
            let warns = !files.is_empty() || !unclear.is_empty();
            let (title, says) = match warns {
                true => ("Overwrite the files", "What is in them now is lost"),
                false => ("Undo the other files", "They go back to what they were then"),
            };
            let rest = (!nothing).then(|| Row { warns, ..Row::new("overwrite", title, says, does(true, true)) });
            rows.extend(rest);
            rows.extend(list("yours", "Changed since", files));
            rows.extend(list("unclear", "You or the agent changed these since", unclear));
            rows.extend(list("stays", "These files stay as they are now", stays));
            rows
        }
        Kind::Steer => {
            let picked = choice::words(s, session, &choice::changed(s, session));
            vec![
                Row::new("later", "Send when it's done", format!("With {picked}"), Does::Steer(false)),
                Row::new("now", "Send now", "With what the agent uses now", Does::Steer(true)),
                Row::new("leave", "Don't send yet", "", Does::Nothing),
            ]
        }
        Kind::Broken(broken) => aside::broken_rows(s, broken),
        Kind::Which(name) => {
            let same = commands::every(s, session).into_iter().filter(|command| command.name == *name);
            same.map(command_row).collect()
        }
    }
}

pub(crate) fn first_line(text: &str) -> String {
    text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("…").to_owned()
}

/// The list that shows for `session`, and the row that Enter picks.
fn shown<H: TextBoxHost>(s: &H, session: &str) -> Option<(Vec<Row>, usize)> {
    let state = s.text_box();
    let (rows, at) = match state.menu.as_ref().filter(|open| open.session == session) {
        Some(open) => (opened_rows(s, open), open.at),
        // It belongs to the text box that has the keyboard.
        None if !state.draft(session)?.edit.focused => return None,
        None => (typed_rows(s, session)?, state.at),
    };
    chosen(rows, at)
}

/// Whether a list is open that a button opened. It has the keyboard then.
pub fn is_open(state: &crate::State) -> bool {
    state.menu.is_some()
}

/// Picks what is chosen in the list for what is typed, for the button to send. With a mouse the text box has lost the
/// keyboard by then. Returns whether there was a list.
pub(crate) fn pick_shown<H: TextBoxHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    let rows = typed_rows(s, session);
    let Some((mut rows, at)) = rows.and_then(|rows| chosen(rows, s.text_box().at)) else { return false };
    match rows.swap_remove(at) {
        Row { does: Some(does), .. } => pick(s, session, does, tx),
        row => s.say(format!("{}: {}", row.title, row.says)),
    }
    true
}

/// Whether there is a row `at`, and it is one that can be picked: others only say something.
fn picks(rows: &[Row], at: usize) -> bool {
    rows.get(at).is_some_and(|row| row.does.is_some())
}

fn chosen(rows: Vec<Row>, at: usize) -> Option<(Vec<Row>, usize)> {
    let at = at.min(rows.len().saturating_sub(1));
    let next = (at..rows.len()).chain(0..at).find(|at| picks(&rows, *at));
    Some((rows, next.unwrap_or(at)))
}

/// Opens `kind`, or closes it when it is open.
pub fn open<H: TextBoxHost>(s: &mut H, session: &str, kind: Kind, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    let changes = matches!(kind, Kind::Agent | Kind::Model | Kind::Effort | Kind::Permissions)
        || matches!(kind, Kind::Rewind | Kind::RewindFiles(_));
    if changes && s.only_answers(session) {
        return s.say(ONLY_ANSWERS.into());
    }
    // What these offer changes the message as a whole.
    if matches!(kind, Kind::Add | Kind::Aside | Kind::Earlier | Kind::Which(_)) && !ready(s, session) {
        return;
    }
    let was = s.text_box_mut().menu.take();
    if was.is_some_and(|open| open.session == session && open.kind == kind) {
        return focus(session, tx);
    }
    if matches!(kind, Kind::Model | Kind::Effort) {
        // A provider may have been signed in since.
        let directory = commands::directory(s, session);
        s.send(Ask::Catalog { directory });
    }
    let mut search = TextEdit::new("");
    search.focused = searches(&kind);
    let at = 0;
    s.text_box_mut().menu = Some(Open { session: session.to_owned(), kind: kind.clone(), search, at });
    // It starts at what is picked now.
    let rows = opened_rows(s, s.text_box().menu.as_ref().expect("just opened"));
    let at = rows.iter().position(|row| row.checked).unwrap_or(0);
    let there = rows.get(at).map(|row| row_key(session, &row.key));
    s.text_box_mut().menu.as_mut().expect("just opened").at = at;
    there.into_iter().for_each(|there| tx.scroll_into_view(there));
    if searches(&kind) {
        tx.focus_when_shown(format!("menu-search-{session}"), false);
    } else {
        tx.focus_when_shown(format!("menu-{session}"), false);
    }
}

/// A question that came up by itself. It stands above the text box and takes no key from it: whoever writes goes on
/// writing. It is answered with a click or, with Tab, on one of its rows.
pub(crate) struct Question {
    pub session: String,
    kind: Kind,
    /// It came up under the pointer.
    pub rows: Rows,
}

pub(crate) fn ask<H: TextBoxHost>(s: &mut H, session: &str, kind: Kind) {
    s.text_box_mut().question = Some(Question { session: session.to_owned(), kind, rows: Rows::Moved });
}

fn answer<H: TextBoxHost>(s: &mut H, session: &str, does: Does, tx: &mut Tx) {
    let question = &mut s.text_box_mut().question;
    if question.take_if(|question| question.session == session && question.rows == Rows::Still).is_some() {
        focus(session, tx);
        act(s, session, does, tx);
    }
}

/// The question for `session`, unless a list stands there.
fn question<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let look = s.look();
    let question = s.text_box().question.as_ref().filter(|question| question.session == session)?;
    let search = TextEdit::new("");
    let open = Open { session: session.to_owned(), kind: question.kind.clone(), search, at: 0 };
    let rows = opened_rows(s, &open);
    let drawn = rows.iter().flat_map(|row| {
        let mut drawn = draw_row::<H>(look, session, row, false, answer);
        // Nothing in the list has the keyboard, so Tab goes to each of its answers.
        let line = drawn.pop().map(|line| match row.does {
            Some(_) => line.role("button").focusable(true).press_on_return().ring(look),
            None => line,
        });
        drawn.into_iter().chain(line).collect::<Vec<_>>()
    });
    let list = list(session, title(&open.kind)).role("group").children(drawn);
    let leaves = session.to_owned();
    let panel = panel(look, session).role("group").label(title(&open.kind)).on_key(
        move |s: &mut H, ev: &KeyEvent, tx: &mut Tx| {
            let leave = ev.key == Key::Escape;
            if leave {
                answer(s, &leaves, Does::Nothing, tx);
            }
            leave
        },
    );
    Some(panel.child(head(look, title(&open.kind))).child(list))
}

fn searches(kind: &Kind) -> bool {
    matches!(kind, Kind::Model | Kind::Aside | Kind::Rewind | Kind::Earlier)
}

pub(crate) fn close<H: TextBoxHost>(s: &mut H, session: &str, tx: &mut Tx) {
    if s.text_box_mut().menu.take_if(|open| open.session == session).is_some() {
        focus(session, tx);
    }
}

/// The keys of a list that shows: the arrows, Enter, Tab and Escape.
pub(crate) fn key<H: TextBoxHost>(s: &mut H, session: &str, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !is_there(s, session) {
        return false;
    }
    let held = ev.mods.cmd || ev.mods.alt || ev.mods.shift || ev.mods.ctrl;
    if held || !matches!(ev.key, Key::Up | Key::Down | Key::Enter | Key::Tab | Key::Escape) {
        return false;
    }
    let Some((mut rows, at)) = shown(s, session) else { return false };
    let step = |to: usize| (to + 1..rows.len()).chain(0..=to).find(|at| picks(&rows, *at));
    let back = |to: usize| (0..to).rev().chain((to..rows.len()).rev()).find(|at| picks(&rows, *at));
    let to = match ev.key {
        Key::Down => step(at),
        Key::Up => back(at),
        Key::Escape => {
            let state = s.text_box_mut();
            if state.menu.as_ref().is_some_and(|open| open.session == session) {
                close(s, session, tx);
            } else {
                let text = state.draft(session).expect("its list shows").edit.text.clone();
                state.closed = Some((session.to_owned(), text));
            }
            return true;
        }
        _ => {
            if let Some(does) = rows.get_mut(at).and_then(|row| row.does.take()) {
                pick(s, session, does, tx);
            }
            return true;
        }
    };
    if let Some(to) = to {
        let state = s.text_box_mut();
        match state.menu.as_mut().filter(|open| open.session == session) {
            Some(open) => open.at = to,
            None => state.at = to,
        }
        tx.scroll_into_view(row_key(session, &rows[to].key));
    }
    true
}

pub(crate) fn pick<H: TextBoxHost>(s: &mut H, session: &str, does: Does, tx: &mut Tx) {
    if !is_there(s, session) {
        return;
    }
    // The list of another text box may be open.
    let opened = s.text_box().menu.as_ref().filter(|open| open.session == session).map(|open| open.kind.clone());
    match (opened, typed(s, session)) {
        (Some(Kind::Which(name)), _) => {
            close(s, session, tx);
            return commands::meant(s, session, &name, does, tx);
        }
        (Some(_), _) | (None, None) => {}
        (None, Some(Typed::Mention(at, _))) => {
            // It was offered for what stood there before.
            let Does::Chip(chip, label) = does else { return };
            let draft = s.text_box_mut().draft_mut(session).expect("its list shows");
            draft.edit.undo_group(|edit| {
                edit.replace_with_pill(at, chip.id(), &label);
                edit.insert(" ");
            });
            draft.typed();
            return;
        }
        (None, Some(Typed::Words(..))) if !commands::fits_files(s, session, &does) => return,
        // What was typed for it goes.
        (None, Some(Typed::Slash(_) | Typed::Words(..))) => {
            s.text_box_mut().draft_mut(session).expect("its list shows").clear_text();
        }
    }
    s.text_box_mut().at = 0;
    if !matches!(does, Does::Menu(_)) {
        close(s, session, tx);
    }
    act(s, session, does, tx);
}

pub(crate) fn act<H: TextBoxHost>(s: &mut H, session: &str, does: Does, tx: &mut Tx) {
    let picked = matches!(does, Does::Agent(_) | Does::Model(_) | Does::Effort(_) | Does::Permissions(_));
    let picked = picked.then(|| does.clone());
    match does {
        Does::Run(what) => commands::run(s, session, &what, tx),
        Does::Task(goal) => commands::task(s, session, &goal),
        Does::Remind(after, note) => commands::remind(s, session, after, &note),
        Does::Show(item) => commands::show(s, item, tx),
        // The @ that it was offered for is gone.
        Does::Chip(..) => {}
        Does::Agent(agent) => choice::pick(s, session, |pick| pick.agent = Some(agent)),
        Does::Model(model) => choice::pick(s, session, |pick| pick.model = Some(model)),
        Does::Effort(effort) => choice::pick_effort(s, session, effort),
        Does::Permissions(mode) => choice::pick(s, session, |pick| pick.permissions = mode),
        Does::Menu(kind) => open(s, session, kind, tx),
        Does::PickFiles => submit::pick_files::<H>(session, tx),
        Does::PutAside => aside::put(s, session),
        Does::Write(text) => commands::write(s, session, &Written::sent(&text)),
        Does::BringBack(name) => aside::bring_back(s, session, &name),
        Does::Rewind(to, files, overwrite) => {
            let session = session.to_owned();
            let ticket = s.send(Ask::Rewind { session: session.clone(), to: to.clone(), files, overwrite });
            s.goes_back(&session, &to, files, ticket);
            s.text_box_mut().asked.insert(ticket, Asked::Rewind { session, to });
        }
        Does::Steer(now) => submit::steer(s, session, now, tx),
        Does::ThrowAway(broken) => aside::throw_away(s, &broken),
        Does::Connect => s.go(host::Place::Accounts(None), tx),
        Does::Nothing => {}
    }
    picked.iter().for_each(|does| choice::remember(s, session, does));
}

fn row_key(session: &str, row: &str) -> String {
    format!("pick-{session}-{row}")
}

fn title(kind: &Kind) -> &'static str {
    match kind {
        Kind::Add => "Add",
        Kind::Model => "Model",
        Kind::Effort => "Effort",
        Kind::Permissions => "Permissions",
        Kind::Agent => "Agent",
        Kind::Aside => "Saved drafts",
        Kind::Earlier => "Earlier messages",
        Kind::Full => "Context",
        Kind::Rewind => "Rewind to before",
        Kind::RewindFiles(_) => "What to rewind",
        Kind::Overwrites { nothing: true, .. } => "The file changes can't be undone",
        Kind::Overwrites { files, unclear, .. } if files.is_empty() && unclear.is_empty() => {
            "Some file changes can't be undone"
        }
        Kind::Overwrites { .. } => "Files would be overwritten",
        Kind::Steer => "Your choice starts with the next answer",
        Kind::Broken(_) => "A draft that can't be read",
        Kind::Which(_) => "Several have this name",
    }
}

fn list(session: &str, label: &str) -> El {
    col()
        .key(format!("menu-rows-{session}"))
        .role("listbox")
        .label(label.to_owned())
        .w_full()
        .shrink()
        .min_h(0.0)
        .max_h(340.0)
        .scroll(rune::ScrollSpec::default())
        .padding(space::XS)
}

fn panel(look: &Look, session: &str) -> El {
    col()
        .key(format!("menu-{session}"))
        .w_full()
        .fill(look.raised)
        .radius(corner::MENU)
        .border(size::LINE, look.selected)
        .transition(look::motion::arrive())
}

/// How wide a list is that stands above its button.
const BESIDE_BUTTON: f32 = 360.0;

/// The button that opens such a list, by the beginning of its key.
fn button(kind: &Kind) -> Option<&'static str> {
    match kind {
        Kind::Agent => Some("agent"),
        Kind::Model => Some("model"),
        Kind::Effort => Some("effort"),
        Kind::Permissions => Some("permissions"),
        Kind::Add => Some("add"),
        _ => None,
    }
}

fn head(look: &Look, title: &str) -> El {
    let title = rune::text(title.to_owned()).font(text::SMALL).color(look.muted);
    row().w_full().px(space::M).pt(space::S).child(title)
}

/// The list over the messages, right above the text box.
pub(crate) fn view<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let whole = |list: El| list.pin(Some(0.0), None, Some(0.0), Some(space::XS));
    let Some((rows, at)) = shown(s, session) else { return question(s, session).map(whole) };
    let look = s.look();
    let open = s.text_box().menu.as_ref().filter(|open| open.session == session);
    let nothing = rows.is_empty().then(|| {
        let words = open.map_or("", |open| choice::nothing(s, session, &open.kind));
        rune::text(words.to_owned()).font(text::SMALL).color(look.muted).padding(space::S).wrap()
    });
    let list = list(session, open.map_or("Suggestions", |open| title(&open.kind)))
        .children(rows.iter().enumerate().flat_map(|(nth, row)| draw_row::<H>(look, session, row, nth == at, pick)))
        .children(nothing);
    let panel = panel(look, session).focusable(true);
    let Some(open) = open else { return Some(whole(panel.child(list))) };
    let search = searches(&open.kind).then(|| {
        let input = TextInput::new(&open.search)
            .placeholder("Search")
            .label("Search")
            .width(None)
            .on_edit_opt(|s: &mut H| s.text_box_mut().menu.as_mut().map(|open| &mut open.search))
            .on_change(|s: &mut H, _: &mut Tx| s.text_box_mut().menu.iter_mut().for_each(|open| open.at = 0))
            .build(&look.kit())
            .min_h(look.row)
            .key(format!("menu-search-{session}"));
        el().w_full().px(space::S).pt(space::S).child(input)
    });
    let (keys, dismissed) = (session.to_owned(), session.to_owned());
    let panel = panel
        .on_key_preview(move |s: &mut H, ev: &KeyEvent, tx: &mut Tx| key(s, &keys, ev, tx))
        .modal_tx(true, move |s: &mut H, tx: &mut Tx| close(s, &dismissed, tx))
        .child(head(look, title(&open.kind)))
        .children(search)
        .child(list);
    // What a button opens stands right above that button. In a low window its rows scroll, and its name and the search stay.
    Some(match button(&open.kind) {
        Some(name) if !s.only_answers(session) => {
            panel.w(BESIDE_BUTTON).anchored_fit(format!("{name}-{session}"), Side::Top, Align::Start, space::XS)
        }
        _ => whole(panel),
    })
}

/// `picks`: what a click on it does with what it is for.
fn draw_row<H: TextBoxHost>(
    look: &Look,
    session: &str,
    row: &Row,
    chosen: bool,
    picks: fn(&mut H, &str, Does, &mut Tx),
) -> Vec<El> {
    let head = row.head.as_ref().map(|head| {
        let words = rune::text(head.clone()).font(text::SMALL).color(look.muted).truncate();
        rune::row().w_full().px(space::S).pt(space::S).pb(space::XS).child(words)
    });
    if row.title.is_empty() {
        return head.into_iter().collect();
    }
    let title = if row.whole {
        // A file can have a line break in its name, which must not look like another file.
        let words = row.title.split('\n').map(|line| line.replace(char::is_control, " "));
        let words = if row.lines { words.collect::<Vec<_>>().join("\n") } else { words.collect::<Vec<_>>().join(" ") };
        rune::text(words).wrap().wrap_anywhere()
    } else {
        rune::text(row.title.clone()).truncate()
    };
    let title = title.font(text::BODY).color(look.text);
    // The name matters more than what it says.
    let alone = row.says.is_empty() || row.below;
    let title = if alone { title.shrink().min_w(0.0) } else { title.shrink_by(0.0).max_w_frac(0.6) };
    let color = if row.warns { look.waits } else { look.muted };
    let says = (!row.says.is_empty()).then(|| rune::text(row.says.clone()).font(text::SMALL).color(color));
    let words = if row.below {
        let says = says.map(|says| says.wrap().w_full());
        vec![col().grow(1.0).shrink().min_w(0.0).py(space::XS).child(title).children(says)]
    } else {
        let says = says.map(|says| says.truncate().shrink().min_w(0.0));
        [title].into_iter().chain(says).chain([rune::spacer()]).collect()
    };
    let tag = (!row.tag.is_empty()).then(|| rune::text(row.tag.clone()).font(text::SMALL).color(look.muted).nowrap());
    let check = row.checked.then(|| icon(&icons::CHECK_SMALL, size::SIGN).color(look.text));
    let mut line = rune::row()
        .key(row_key(session, &row.key))
        .role("option")
        .label([&*row.title, &*row.says, &*row.tag].join(" ").trim().to_owned())
        .a11y_selected(chosen)
        .w_full()
        .min_h(look.row)
        .items_center()
        .gap(space::S)
        .px(space::S)
        .radius(corner::ROW)
        .children(words)
        .children(tag)
        .children(check);
    if chosen && row.does.is_some() {
        line = line.fill(look.selected);
    }
    if let Some(does) = &row.does {
        let (does, session) = (does.clone(), session.to_owned());
        line = line.hover(look.hover).on_press(move |s: &mut H, tx: &mut Tx| picks(s, &session, does.clone(), tx));
    }
    if let (Some(favorite), Some(Does::Model(model))) = (row.star, &row.does) {
        let says = if favorite { "Remove from favorites" } else { "Add to favorites" };
        let color = if favorite { look.waits } else { look.muted };
        let model = model.clone();
        let star = el()
            .key(format!("star-{session}-{}", row.key))
            .role("button")
            .label(format!("{says}: {}", row.title))
            .help(says)
            .focusable(true)
            .size(least(look, size::LOW), least(look, size::LOW))
            .shrink_by(0.0)
            .center()
            .radius(corner::ROW)
            .hover(look.line)
            .press_scale(look::motion::PRESSED)
            .on_press(move |s: &mut H, _: &mut Tx| choice::star(s, &model))
            .child(rune::text(if favorite { "★" } else { "☆" }).font(text::BODY).color(color));
        line = line.child(star);
    }
    head.into_iter().chain([line]).collect()
}
