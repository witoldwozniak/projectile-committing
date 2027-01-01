//! Where the person writes: Markdown that is formatted while it is typed, with chips, files, commands and dictation, who
//! answers and with what, and the messages that wait. This crate belongs to the "Text box" part of docs/plan.md.
//!
//! | File | What it holds |
//! |---|---|
//! | `draft.rs`, `written.rs` | What was written for each session, and its way to the harness and back. Every change to it goes through here |
//! | `keep.rs`, `window.rs`, `aside.rs` | What stays when the window closes, whose it is, and drafts that were put aside |
//! | `submit.rs`, `keyboard.rs` | Sending, and the keys |
//! | `menu.rs` | The lists above the text box, for what is typed and for the buttons |
//! | `commands.rs` | What a `/` offers. The command palette can use [`commands::all`] and [`commands::run`] |
//! | `choice.rs` | Agent, provider, model, effort and permission mode |
//! | `queue.rs` | The messages that wait for the agent, and those that didn't get to it |
//! | `provider.rs` | What to do when no model can answer |
//! | `files.rs`, `dictation.rs`, `markdown.rs` | Files, Hex, and how Markdown is drawn |

use std::collections::HashMap;
use std::sync::Arc;

use host::{Host, Insert, Place, Scene};
use look::{Look, Ringed, corner, size, space, text};
use rune::{ClipboardContent, Color, El, Icon, KeyEvent, Mark, MarkRange, Tx, Waker, col, el, icon, row};
use rune_kit::{TextArea, TextAreaMetrics};
use rune_theme_opencode::icons;
use types::agents::When;
use types::{Ticket, Update, tracker};

mod aside;
mod choice;
pub mod commands;
pub mod dictation;
mod draft;
mod files;
mod keep;
mod keyboard;
#[cfg(test)]
mod lost;
mod markdown;
mod menu;
mod pickers;
mod provider;
mod queue;
mod scenes;
mod submit;
#[cfg(test)]
mod tests;
mod window;
mod written;

pub use choice::{leads, now as choice};
pub use draft::{Draft, Known, Picked, Unsent};
pub use files::drafted;
pub use keep::{Broken, UNKEPT, restore, save, unkept};
pub use menu::{Kind, is_open, open};
pub use provider::is_there as has_provider;
pub use queue::left;
pub use scenes::scenes;
pub use submit::{goes_with, send};
pub use written::{Attached, Chip, Written};

/// What the text box itself keeps, for every session it is drawn for.
pub struct State {
    drafts: HashMap<String, Draft>,
    /// The list that a button opened. There is one at a time.
    menu: Option<menu::Open>,
    question: Option<menu::Question>,
    /// The row that Enter picks in the list for what is typed.
    at: usize,
    /// Escape closed that list, for this session and this text.
    closed: Option<(String, String)>,
    found: Found,
    /// Commands whose answer this crate acts on.
    asked: HashMap<Ticket, Asked>,
    /// Records on their way to the tracker: the session, what was written for it, and what to say once it is there.
    saving: HashMap<Ticket, (String, String, String)>,
    /// The sessions that agents began to work on, and when the last turn before that had ended, by the harness's clock.
    works: HashMap<String, Option<types::Time>>,
    /// When the last turn of each session ended, as it was last heard. The store is ahead of that: it takes in all news
    /// before this part hears the first of it.
    ended: HashMap<String, Option<types::Time>>,
    /// The messages that went out, and whether from the field ([`TextBoxHost::sent`]).
    #[cfg(test)]
    went: Vec<(String, bool)>,
    reading: files::Reading,
    /// The pictures among the files, small.
    small: look::small::Small,
    ears: Box<dyn dictation::Ears>,
    listening: Option<dictation::Listening>,
    /// Why nothing listens, for the session where the microphone was pressed. It goes when the user closes it, dictates again
    /// or sends a message there.
    deaf: Option<(String, String)>,
    /// A copy of a conversation that is ready, while the user looks at another one.
    copy: Option<String>,
    /// The folders whose list of models is empty.
    lacks: HashMap<String, provider::Lack>,
    /// How much room the buttons for who answers have in each text box.
    rooms: HashMap<String, f32>,
    keeping: keep::Keeping,
}

impl Default for State {
    fn default() -> State {
        State::with_ears(dictation::ears())
    }
}

impl State {
    /// With something else than Hex to listen.
    pub fn with_ears(ears: Box<dyn dictation::Ears>) -> State {
        State {
            drafts: HashMap::new(),
            menu: None,
            question: None,
            at: 0,
            closed: None,
            found: Found::default(),
            asked: HashMap::new(),
            saving: HashMap::new(),
            works: HashMap::new(),
            ended: HashMap::new(),
            #[cfg(test)]
            went: Vec::new(),
            reading: files::Reading::default(),
            small: look::small::Small::default(),
            ears,
            listening: None,
            deaf: None,
            copy: None,
            lacks: HashMap::new(),
            rooms: HashMap::new(),
            keeping: keep::Keeping::default(),
        }
    }

    /// The name of this window, which no other one ever has, and how to find out whether another is open. A program that
    /// runs on Linux finds both out by itself.
    pub fn in_window(mut self, name: String, is_open: fn(&str) -> bool) -> State {
        (self.keeping.window, self.keeping.is_open) = (name, is_open);
        self
    }

    /// Every conversation that was opened has one, most of them empty.
    pub fn drafts(&self) -> impl Iterator<Item = &Draft> {
        self.drafts.values()
    }

    pub fn draft(&self, session: &str) -> Option<&Draft> {
        self.drafts.get(session)
    }

    pub fn draft_mut(&mut self, session: &str) -> Option<&mut Draft> {
        self.drafts.get_mut(session)
    }

    pub fn insert(&mut self, draft: Draft) {
        self.keeping.note(&draft.session);
        self.drafts.insert(draft.session.clone(), draft);
    }

    pub fn remove(&mut self, session: &str) -> Option<Draft> {
        self.menu.take_if(|open| open.session == session);
        self.keeping.note(session);
        self.rooms.remove(session);
        self.drafts.remove(session)
    }
}

/// What the answer to a command means here.
enum Asked {
    /// If the harness refuses the command, the message goes back into the text box. [`Update::NotSent`] tells of one that
    /// it took and then couldn't deliver.
    Send { session: String, message: String },
    /// The copy opens, if the user is still where they asked for it.
    Fork { from: String },
    /// If the harness refuses, what was written comes back as a message of its own.
    Rewrite { session: String, written: Written },
    /// Once it isn't in the queue any more, what was written comes back. If the harness refuses, it is where it was, or the
    /// agent has read it.
    Withdraw { session: String, written: Written },
    /// If files of the person would be overwritten, they are asked.
    Rewind { session: String, to: String },
}

/// The files that were found for the last words.
#[derive(Default)]
struct Found {
    asked: Option<(Ticket, String, String)>,
    directory: String,
    words: String,
    paths: Vec<String>,
    /// The harness can't look for files, so it isn't asked again until it connects anew.
    refused: bool,
}

impl Found {
    fn ask(&mut self, ticket: Ticket, directory: String, words: String) {
        self.asked = Some((ticket, directory, words));
    }

    fn knows(&self, directory: &str, words: &str) -> bool {
        self.directory == directory && self.words == words
    }

    /// The files for `words`. Until the answer for them is here, those of the last words that still fit.
    fn paths(&self, directory: &str, words: &str) -> Vec<String> {
        if self.knows(directory, words) {
            return self.paths.clone();
        }
        let still = !words.is_empty() && self.directory == directory && !self.words.is_empty();
        let words = words.to_lowercase();
        self.paths.iter().filter(|path| still && path.to_lowercase().contains(&words)).cloned().collect()
    }
}

/// The window, as this part sees it.
pub trait TextBoxHost: Host {
    fn text_box(&self) -> &State;
    fn text_box_mut(&mut self) -> &mut State;

    /// How the model did in duels, in a few words, for its row in the list of models.
    fn duels(&self, _model: &types::ModelChoice) -> Option<String> {
        None
    }

    /// Wakes the window from any thread, so that [`poll`] runs.
    fn waker(&self) -> Waker;

    /// Changes what `part` keeps in one step: `change` gets what is kept now, and no other window reads or writes between
    /// that and the end. On an error nothing was changed.
    fn take<T>(
        &mut self,
        part: &str,
        change: impl FnOnce(&mut serde_json::Map<String, serde_json::Value>) -> T,
    ) -> Result<T, String>;

    /// Keeps `content`, the content of a file in a draft, in a file of its own, and returns the name of that. `known`: it had this
    /// name the last time, and may still be there. It goes once nothing that [`Self::take`] keeps names it any more. `None`: the
    /// window has no place for such files.
    fn keep_file(&mut self, _known: Option<&str>, _content: &str) -> Option<Result<String, String>> {
        None
    }

    /// Reads what [`Self::keep_file`] keeps under `name`. `None`: it is lost for good. An error can be over in a moment.
    fn kept_file(&self, _name: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    /// Whether the harness has said which conversations there are.
    fn knows_all(&self) -> bool {
        true
    }

    /// Whether the user can only answer in `session`, because somebody else says who works there and with what: the agent,
    /// the model, the effort and the mode stay as they are, and so does what was said.
    fn only_answers(&self, _session: &str) -> bool {
        false
    }

    /// What the user answers in `session`. It stands right above what they write.
    fn answers_to(&self, _session: &str) -> Option<El> {
        None
    }

    /// `/rewind` goes back to the message `to` with the command `ticket`. Whoever knows who said it puts its words and files
    /// into the text box once that is done.
    fn goes_back(&mut self, _session: &str, _to: &str, _files: bool, _ticket: Ticket) {}

    /// The message `message` of `session` went out. `from_field`: it left the text box just now, whose key is `text-box-` and
    /// the session. Others waited above it, and can go out by themselves, also in a conversation that isn't on screen.
    fn sent(&mut self, _session: &str, _message: &str, _from_field: bool, _tx: &mut Tx) {}

    /// The session whose chat gets the keys that nothing with the focus takes. With a second chat on the display, that is the
    /// one with the keyboard.
    fn chat_with_keyboard(&self) -> Option<String> {
        match self.place() {
            Place::Session(session) => Some(session),
            _ => None,
        }
    }

    /// Another button of the window's for the text box of `session`. It stands beside the microphone.
    fn beside_microphone(&self, _session: &str) -> Option<El> {
        None
    }

    /// Shows the file `at` of [`drafted`] large, over the window. Closing that changes nothing here.
    fn show_large(&mut self, session: &str, at: usize, tx: &mut Tx);

    /// Why nobody can dictate now, such as that something else has the microphone.
    fn no_dictation(&self) -> Option<String> {
        None
    }

    /// What has to be done before a dictation opens the microphone, such as that voice in another window lets go of it.
    fn before_dictation(&self) -> Option<dictation::First> {
        None
    }
}

/// Whether another conversation in the project of `session` is being begun, so that this one isn't the first: its first message
/// is on its way, or was written before anything was here.
pub fn begins_another<H: TextBoxHost>(s: &H, session: &str) -> bool {
    let (store, drafts) = (s.store(), &s.text_box().drafts);
    let Some(own) = drafts.get(session) else { return false };
    let here = store.projects.around(&own.directory);
    let others = drafts.values().filter(|draft| draft.session != session && store.session(&draft.session).is_none());
    // A later one's id comes first in the alphabet.
    let before = |draft: &&Draft| !draft.is_empty() && (own.is_empty() || draft.session > own.session);
    let mut first = others.filter(|draft| draft.sending() || !own.sending() && before(draft));
    first.any(|draft| store.projects.around(&draft.directory) == here)
}

/// Whether `session` still has a text box. A click or a key can be on its way when its conversation is deleted, and acts on
/// what was drawn before. Whatever such a click or key calls asks this first, and then does nothing.
fn is_there<H: TextBoxHost>(s: &H, session: &str) -> bool {
    s.text_box().draft(session).is_some()
}

/// Whether the message in the text box of `session` can be handled as a whole. Says why when it can't.
fn ready<H: TextBoxHost>(s: &mut H, session: &str) -> bool {
    let Some(ready) = s.text_box().draft(session).map(Draft::ready) else { return false };
    if let Err(why) = ready {
        s.say(why.into());
    }
    ready.is_ok()
}

/// Why something can't be changed where the user only answers.
const ONLY_ANSWERS: &str = "You can write here only when this agent asks you something.";

/// Gives the keyboard to the text box of `session`.
pub fn focus(session: &str, tx: &mut Tx) {
    tx.focus_in(format!("text-box-{session}"), PROMPT, false);
}

/// How high a line of the text box is.
fn line(look: &Look) -> f32 {
    look.icon + space::S
}

/// How large something small is: `size` with a mouse, and what a finger needs on the phone.
fn least(look: &Look, size: f32) -> f32 {
    if for_touch(look) { look.icon } else { size }
}

fn for_touch(look: &Look) -> bool {
    look.icon >= size::TOUCH
}

/// The key of the text area. It is the same in every text box, so it is only looked for inside `text-box-` and the
/// session. OpenCode's approvals give the keyboard back to an element with this name.
const PROMPT: &str = "prompt";

/// Whatever is open on top of the window has Escape before the text box, where it can stop the agent.
const LAST: rune::EscapeBand = rune::EscapeBand::new("text box", -100);

/// The text box of `session`, with what waits above it. It can be drawn for a thread on the display while the chat has
/// its own, so every key in it has to name the session.
pub fn view<H: TextBoxHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let Some(draft) = s.text_box().draft(session) else {
        return el().w_full();
    };
    // A list grows up from the top of the text box, over the messages.
    let menu = menu::view(s, session).map(|menu| el().key(format!("list-{session}")).w_full().h(0.0).child(menu));
    let (dropped, pressed) = (session.to_owned(), session.to_owned());
    // Always the same two lines: the words with what sends them, and below them who answers. So nothing changes its place
    // with the length of a name or with the first letter.
    let words = row().w_full().items_end().gap(space::XS).child(area(s, draft)).child(buttons(s, draft));
    let who = row()
        .w_full()
        .items_center()
        .gap(2.0)
        .pb(space::XS)
        .child(add_button::<H>(look, session))
        .child(pickers::view(s, draft))
        .children(fullness(s, session));
    let field = col()
        .key(format!("text-box-{session}"))
        .role("form")
        .label(format!("Message #{}", s.name(session)))
        .w_full()
        .px(space::S)
        .radius(corner::ROW)
        .border(size::LINE, look.line)
        .fill(look.raised)
        .on_drop_file_handles(move |s: &mut H, files: &[rune::FileHandle], _: &mut Tx| {
            files::attach(s, &dropped, files.to_vec());
        })
        // What a button or the text itself doesn't take. The cursor comes back to where it was last.
        .on_press(move |_: &mut H, tx: &mut Tx| focus(&pressed, tx))
        .children(attached::<H>(s, draft))
        .child(words)
        .child(who);
    let above: Vec<El> = copy(s, session)
        .into_iter()
        .chain(queue::unsent(s, session))
        .chain(queue::view(s, session))
        .chain(provider::view(s, session))
        .chain(s.answers_to(session))
        .chain(was_in(s, draft))
        .collect();
    // In a low window it scrolls, and what is written stays in sight. What stands nearest to it is seen first.
    let above = (!above.is_empty()).then(|| {
        let list = col().key(format!("above-{session}")).w_full().gap(space::XS).shrink().min_h(0.0);
        list.scroll(rune::ScrollSpec::stick_bottom()).children(above.into_iter().map(|part| part.shrink_by(0.0)))
    });
    col()
        .key(format!("writing-{session}"))
        .w_full()
        .shrink()
        .min_h(0.0)
        .padding(space::S)
        .gap(space::XS)
        .fill(look.chat)
        .on_escape(|s: &mut H, tx: &mut Tx| submit::escape(s, tx))
        .escape_band(LAST)
        .children(above)
        .children(menu)
        .child(field.shrink_by(0.0))
        .children(below(s, draft).map(|below| below.shrink_by(0.0)))
}

/// Where the words come from, when their conversation was deleted.
fn was_in<H: TextBoxHost>(s: &H, draft: &Draft) -> Option<El> {
    let (look, session) = (s.look(), draft.session.clone());
    let words = rune::text(draft.was_in.as_ref()?.says()).font(text::SMALL).color(look.waits).wrap_anywhere();
    let line =
        row().key(format!("was-in-{session}")).role("status").w_full().items_center().px(space::S).gap(space::XS);
    let close =
        glyph_button(look, &format!("was-in-close-{session}"), "Close this note", &icons::CLOSE_SMALL, look.muted)
            .on_press(move |s: &mut H, _: &mut Tx| {
                if let Some(draft) = s.text_box_mut().draft_mut(&session) {
                    draft.was_in = None;
                    draft.touched = true;
                }
            });
    Some(line.child(words.shrink().min_w(0.0)).child(rune::spacer()).child(close))
}

/// The copy that the user asked for before they went elsewhere.
fn copy<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let copy = s.text_box().copy.clone().filter(|_| s.place() == Place::Session(session.to_owned()))?;
    let look = s.look();
    let words = rune::text("The copy of the conversation is ready.").font(text::SMALL).color(look.muted).truncate();
    let open = small_button(look, &format!("copy-open-{session}"), "Open").on_press(move |s: &mut H, tx: &mut Tx| {
        s.text_box_mut().copy = None;
        s.go(Place::Session(copy.clone()), tx);
    });
    let close =
        glyph_button(look, &format!("copy-close-{session}"), "Close this note", &icons::CLOSE_SMALL, look.muted)
            .on_press(|s: &mut H, _: &mut Tx| s.text_box_mut().copy = None);
    let line = row().key(format!("copy-{session}")).role("status").w_full().items_center().px(space::S).gap(space::XS);
    Some(line.child(words.shrink().min_w(0.0)).child(rune::spacer()).child(open).child(close))
}

fn area<H: TextBoxHost>(s: &H, draft: &Draft) -> El {
    let look = s.look();
    let session = &draft.session;
    let caret = draft.edit.focused.then(|| draft.edit.range());
    let chips: Vec<_> = draft.edit.pills().map(|(at, _)| at).collect();
    let drawn = markdown::draw(look, &draft.edit.text, &chips, caret);
    // A text area strikes out only what is marked. The marks are on what is drawn, and never in the text itself.
    let struck = (!drawn.struck.is_empty()).then(|| {
        let mut edit = draft.edit.view_snapshot();
        let strikes = drawn.struck.iter().map(|at| MarkRange { start: at.start, end: at.end, mark: Mark::Strike });
        edit.set_marks(draft.edit.marks().iter().cloned().chain(strikes).collect());
        edit
    });
    let listens = draft.listens;
    let placeholder = match (draft.changing(), listens) {
        (_, true) => "Speak now".to_owned(),
        (Some(_), _) => "Edit the queued message".to_owned(),
        _ => format!("Message #{}", s.name(session)),
    };
    // What the keys do while an agent works stands in the empty box, so that no line comes and goes and moves it. Once
    // something is written, the buttons say it.
    let hint = if draft.changing().is_none() && !listens { keys_do(s, session) } else { None };
    // A placeholder would go on in a second line where the box is narrow.
    let hint = hint.filter(|_| draft.edit.text.is_empty() && !draft.edit.is_composing()).map(|keys| {
        let words = rune::text(format!("{placeholder} ({keys})")).font(text::BODY).color(look.muted).truncate();
        row()
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .px(space::S)
            .items_center()
            .child(words.shrink().min_w(0.0))
            .a11y_hidden()
            .inert()
    });
    // In the letters of the chat, so that a message keeps its size when it goes out.
    let mut kit = Arc::unwrap_or_clone(look.kit());
    kit.metrics.text_area = Some(TextAreaMetrics { style: text::BODY, padding: space::S });
    let [edits, submits, changes, keys, pastes] = [(); 5].map(|()| session.clone());
    let area = TextArea::new(struck.as_ref().unwrap_or(&draft.edit))
        .plain()
        .auto_grow(1, most_lines())
        .scroll_bar(true)
        .width(None)
        .label(placeholder.clone())
        .placeholder(if hint.is_some() { String::new() } else { placeholder })
        .read_only(listens)
        .spans(drawn.spans)
        .conceal(drawn.hidden)
        .pill_colors(look.selected, Some(look.link))
        .on_edit_opt(move |s: &mut H| s.text_box_mut().draft_mut(&edits).map(|draft| &mut draft.edit))
        .on_submit(move |s: &mut H, tx: &mut Tx| submit::submit(s, &submits, false, tx))
        .on_change(move |s: &mut H, _: &mut Tx| submit::changed(s, &changes))
        .on_key_preview(move |s: &mut H, ev: &KeyEvent, tx: &mut Tx| submit::preview(s, &keys, ev, tx))
        .on_input_paste(move |s: &mut H, pasted: &ClipboardContent, _: &mut Tx| files::paste(s, &pastes, pasted))
        .build(&kit);
    // F6 leads here. The text area can't be marked itself, but a group of only it can.
    let area = area.key(PROMPT).focus_group().landmark_entry();
    area.min_h(line(look)).justify_center().grow(1.0).shrink().min_w(0.0).children(hint)
}

/// What Enter and Ctrl+Enter do while the agent works. On the phone there are only the buttons.
fn keys_do<H: TextBoxHost>(s: &H, session: &str) -> Option<String> {
    if for_touch(s.look()) || !s.store().works(session) {
        return None;
    }
    let [enter, ctrl] = [false, true].map(|other| match submit::when(s, session, other) {
        When::Now => "send now",
        When::Queued => "send when it's done",
    });
    Some(format!("Enter: {enter}, Ctrl+Enter: {ctrl}"))
}

/// How many lines the text box grows to: a third of the window, and never so few that nobody can read what they write.
fn most_lines() -> usize {
    const FEWEST: usize = 4;
    let high = rune::memo::window_size().map_or(800.0, |(_, high)| high);
    ((high / 3.0 / text::BODY.line_px()) as usize).max(FEWEST)
}

fn add_button<H: TextBoxHost>(look: &Look, session: &str) -> El {
    let here = session.to_owned();
    let add = look::icon_button(look, &format!("add-{session}"), "Add files or a draft", &icons::PLUS)
        .press_scale(look::motion::PRESSED)
        .on_press(move |s: &mut H, tx: &mut Tx| menu::open(s, &here, Kind::Add, tx));
    row().key(format!("add-line-{session}")).shrink_by(0.0).items_center().child(add)
}

/// The files that go out with the message.
fn attached<H: TextBoxHost>(s: &H, draft: &Draft) -> Option<El> {
    let reading = s.text_box().reading.of(&draft.session);
    if draft.files.is_empty() && reading == 0 {
        return None;
    }
    let look = s.look();
    let files = draft.files.iter().enumerate().map(|(at, file)| {
        let small = s.text_box().small.draw(look, &files::picture_name(file));
        let glyph = if file.mime.starts_with("image/") { &icons::PHOTO } else { &icons::FILE_DOCUMENT };
        let (session, name) = (draft.session.clone(), file.name.clone());
        let remove = look::icon_button(look, &format!("remove-{session}-{at}"), "Take it off", &icons::CLOSE_SMALL)
            .size(least(look, 24.0), least(look, 24.0))
            .on_press(move |s: &mut H, tx: &mut Tx| {
                let Some(draft) = s.text_box_mut().draft_mut(&session) else { return };
                // Another one may be in its place, such as after the first of two quick clicks.
                if draft.files.get(at).is_some_and(|file| file.name == name) {
                    draft.files.remove(at);
                    draft.typed();
                }
                focus(&session, tx);
            });
        let key = format!("file-{}-{}", draft.session, file.name);
        if let Some(small) = small {
            let about = format!("{}, {}", file.name, files::about(file));
            let remove = remove.fill(look.raised).pin(None, Some(2.0), Some(2.0), None);
            let small = opens::<H>(look, draft, at, small).help(about.clone());
            return el().key(key).label(about).transition(look::motion::pop()).child(small).child(remove);
        }
        // One that can't be shown small may still show large, and that says why when it doesn't.
        let about = row().h_full().shrink().min_w(0.0).items_center().gap(space::XS).pl(space::S).radius(corner::ROW);
        let about = about
            .child(icon(glyph, size::SMALL_SIGN).color(look.muted))
            .child(rune::text(file.name.clone()).font(text::SMALL).color(look.text).truncate().shrink())
            .child(rune::text(files::about(file)).font(text::SMALL).color(look.muted).nowrap());
        let about = match file.shows() {
            _ if !file.is_picture() => about,
            Ok(_) => opens::<H>(look, draft, at, about),
            Err(why) => about.help(why),
        };
        row()
            .key(key)
            .label(file.name.clone())
            .h(look.icon)
            .max_w_full()
            .items_center()
            .gap(space::XS)
            .pr(space::XS)
            .radius(corner::ROW)
            .fill(look.selected)
            .transition(look::motion::pop())
            .child(about)
            .child(remove)
    });
    let reading = (reading > 0).then(|| {
        let here = draft.session.clone();
        let key = format!("stop-reading-{here}");
        let stop = look::icon_button(look, &key, "Don't add it", &icons::CLOSE_SMALL)
            .size(least(look, 24.0), least(look, 24.0))
            .on_press(move |s: &mut H, tx: &mut Tx| {
                files::stop_reading(s, &here);
                focus(&here, tx);
            });
        let words = rune::text("Reading…").font(text::SMALL).color(look.muted);
        row().items_center().gap(space::XS).child(words).child(stop)
    });
    Some(
        row()
            .key(format!("files-{}", draft.session))
            .w_full()
            .flex_wrap()
            .items_center()
            .gap(space::XS)
            .pt(space::S)
            .children(files)
            .children(reading),
    )
}

/// `shown`, which stands for the picture `at` in the text box, as a button that shows it large. The button that takes it off
/// stands beside it and not in it, so a screen reader finds both.
fn opens<H: TextBoxHost>(look: &Look, draft: &Draft, at: usize, shown: El) -> El {
    let session = draft.session.clone();
    shown
        .key(format!("large-{session}-{at}"))
        .role("button")
        .label(format!("Show {}", draft.files[at].name))
        .focusable(true)
        // Whoever clicks only looks, and goes on writing where they were.
        .keyboard_focus_only()
        .preserve_focus_on_press(true)
        .hover(look.selected)
        .press_scale(look::motion::PRESSED)
        .ring(look)
        .on_press(move |s: &mut H, tx: &mut Tx| s.show_large(&session, at, tx))
}

/// The microphone, and the buttons to send or to stop.
fn buttons<H: TextBoxHost>(s: &H, draft: &Draft) -> El {
    group(s.look(), format!("buttons-{}", draft.session))
        .shrink_by(0.0)
        .children(s.beside_microphone(&draft.session))
        .child(microphone(s, &draft.session))
        .children(other_button(s, draft))
        .child(send_button(s, draft))
}

/// Things that stay together in a line of the text box.
fn group(look: &Look, key: String) -> El {
    row().key(key).min_h(line(look)).items_center().gap(2.0)
}

/// A button that does something, such as "Send now".
fn small_button(look: &Look, key: &str, words: &str) -> El {
    let words = rune::text(words.to_owned()).font(text::SMALL).color(look.text).truncate().min_w(0.0).shrink();
    pressable(look, key)
        .h(least(look, size::LOW))
        .px(space::S)
        .fill(look.raised)
        .border(size::LINE, look.edge())
        .child(words)
}

fn glyph_button(look: &Look, key: &str, says: &str, glyph: &'static Icon, color: Color) -> El {
    let glyph = icon(glyph, size::SIGN).color(color);
    pressable(look, key)
        .size(look.icon, look.icon)
        .shrink_by(0.0)
        .center()
        .label(says.to_owned())
        .help(says.to_owned())
        .child(glyph)
}

fn pressable(look: &Look, key: &str) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .focusable(true)
        .items_center()
        .radius(corner::ROW)
        .hover(look.selected)
        .press_scale(look::motion::PRESSED)
        .ring(look)
}

/// How many tokens the conversation has, and how many the model of the next message can hold.
fn context<H: TextBoxHost>(s: &H, session: &str) -> Option<(u64, Option<u64>)> {
    let context = s.store().talk(session)?.context?;
    let model = choice::now(s, session).model;
    let model = model.and_then(|model| commands::catalog(s, session)?.model(&model)?.holds);
    Some((context.used, model.or(context.holds).filter(|holds| *holds > 0)))
}

fn fullness_words<H: TextBoxHost>(s: &H, session: &str) -> Option<String> {
    let (used, holds) = context(s, session)?;
    let used = choice::tokens(used);
    Some(
        holds.map_or(format!("{used} of context used"), |holds| {
            format!("{used} of {} context used", choice::tokens(holds))
        }),
    )
}

/// How full the conversation is, when that is known.
fn fullness<H: TextBoxHost>(s: &H, session: &str) -> Option<El> {
    let look = s.look();
    let (used, holds) = context(s, session)?;
    let percent = holds.map(|holds| used * 100 / holds);
    let words = match percent {
        // The names beside it need the room. What it is a part of stands in the help and in what it opens.
        Some(percent) => format!("{percent}%"),
        None => format!("{} used", choice::tokens(used)),
    };
    let color = if percent.is_some_and(|percent| percent >= 80) { look.waits } else { look.muted };
    // OpenCode does that by itself, unless its settings say otherwise.
    let says = format!("{}. When it's nearly full, older messages are usually summed up", fullness_words(s, session)?);
    let here = session.to_owned();
    let words = rune::text(words).font(text::SMALL).color(color).nowrap();
    let button = pressable(look, &format!("full-{session}")).h(least(look, size::LOW)).shrink_by(0.0).px(space::XS);
    let open = move |s: &mut H, tx: &mut Tx| menu::open(s, &here, Kind::Full, tx);
    Some(button.label(says.clone()).help(says).child(words).on_press(open))
}

/// The shared icons have none, and a wave stands for voice beside it.
static MICROPHONE: Icon = Icon {
    name: "microphone",
    view: 16.0,
    body: "<path d=\"M8 1.8A2 2 0 0 1 10 3.8V7.5A2 2 0 0 1 6 7.5V3.8A2 2 0 0 1 8 1.8M3.5 7.5A4.5 4.5 0 0 0 12.5 7.5M8 \
           12V14.2\" stroke=\"currentColor\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
};

fn microphone<H: TextBoxHost>(s: &H, session: &str) -> El {
    let look = s.look();
    let listening = s.text_box().listening.as_ref().filter(|listening| listening.session == session);
    let elsewhere = s.text_box().listening.is_some() && listening.is_none();
    let says = match (listening.is_some(), elsewhere) {
        (true, _) => "Stop listening".to_owned(),
        (_, true) => "You dictate in another text box".to_owned(),
        _ => format!("Dictate ({})", keyboard::DICTATE.shown()),
    };
    let color = if listening.is_some_and(|listening| listening.ready) { look.failed } else { look.muted };
    let here = session.to_owned();
    glyph_button(look, &format!("dictate-{session}"), &says, &MICROPHONE, color).on_press(
        move |s: &mut H, tx: &mut Tx| {
            dictation::toggle(s, &here);
            // Enter and Escape end it.
            focus(&here, tx);
        },
    )
}

/// What Escape and Ctrl+Enter do, for those who have only a finger: it leaves a dictation or a change, or sends in the
/// other way while the agent works.
fn other_button<H: TextBoxHost>(s: &H, draft: &Draft) -> Option<El> {
    let session = draft.session.clone();
    let key = format!("other-{session}");
    if draft.listens {
        let button = small_button(s.look(), &key, "Discard").shrink_by(0.0).help("Remove the spoken words");
        return Some(button.on_press(move |s: &mut H, tx: &mut Tx| {
            dictation::discard(s);
            focus(&session, tx);
        }));
    }
    if draft.changing().is_some() {
        let button = small_button(s.look(), &key, "Cancel").shrink_by(0.0).help("Leave the message as it was");
        return Some(button.on_press(move |s: &mut H, tx: &mut Tx| {
            submit::stop_change(s, &session);
            focus(&session, tx);
        }));
    }
    if draft.box_is_empty() || !s.store().works(&session) {
        return None;
    }
    let (words, help) = match submit::when(s, &session, true) {
        When::Now => ("Send now", "The agent reads it while it works (Ctrl+Enter)"),
        When::Queued => ("Queue", "Send it when the agent is done (Ctrl+Enter)"),
    };
    let button = small_button(s.look(), &key, words).shrink_by(0.0).help(help);
    Some(button.on_press(move |s: &mut H, tx: &mut Tx| submit::submit(s, &session, true, tx)))
}

/// Sends when there is something to send. Otherwise it stops the agent while that works, and else it is dim and waits for the
/// first letter in its place.
fn send_button<H: TextBoxHost>(s: &H, draft: &Draft) -> El {
    let look = s.look();
    let session = draft.session.clone();
    if !draft.box_is_empty() {
        let says = match (draft.changing(), submit::when(s, &session, false)) {
            (Some(_), _) => "Save the change",
            (None, When::Now) => "Send",
            (None, When::Queued) => "Queue",
        };
        let send = glyph_button(look, &format!("send-{session}"), says, &icons::ARROW_UP, look.on_fill);
        let send = look::main(look, send);
        let send = match submit::when(s, &session, false) {
            _ if draft.changing().is_some() || !s.store().works(&session) => send,
            When::Now => send.help("The agent reads it while it works (Enter)"),
            When::Queued => send.help("Send it when the agent is done (Enter)"),
        };
        return send.on_press(move |s: &mut H, tx: &mut Tx| submit::submit(s, &session, false, tx));
    }
    if s.store().works(&session) {
        let stop = glyph_button(look, &format!("stop-{session}"), "Stop the agent (Escape)", &icons::STOP, look.text);
        return stop.fill(look.selected).on_press(move |s: &mut H, _: &mut Tx| _ = submit::stop(s, &session));
    }
    let glyph = icon(&icons::ARROW_UP, size::SIGN).color(look.muted);
    let place = row().key(format!("no-send-{session}")).role("button").label("Send").disabled(true);
    let place = place.size(look.icon, look.icon).shrink_by(0.0).center().radius(corner::ROW);
    place.fill(look.selected).opacity(0.6).child(glyph)
}

/// What there is to say under the text box: what the microphone does, why what is written came back, what became of a
/// command, or that a choice has to wait.
fn below<H: TextBoxHost>(s: &H, draft: &Draft) -> Option<El> {
    let look = s.look();
    let came_back = draft.problem.as_ref().filter(|_| !draft.written().is_empty() && draft.changing().is_none());
    let dictates = dictation::words(s, &draft.session);
    // Only this one is over once it was read. The others stand for something that is still wrong.
    let closes = dictates.as_ref().is_some_and(|(_, problem)| *problem);
    let (words, problem) = if let Some(words) = dictates {
        words
    } else if let Some(why) = came_back.filter(|_| draft.recalled().is_none()) {
        (why.clone(), true)
    } else if let Some(notice) = &draft.notice {
        (notice.clone(), false)
    } else if draft.changing().is_some() {
        let (enter, escape) = if for_touch(look) { ("The arrow", "Cancel") } else { ("Enter", "Escape") };
        (format!("{enter}: save. {escape}: leave the message as it was."), false)
    } else if submit::waits_for_the_end(s, &draft.session, &choice::to_send(s, &draft.session)) {
        let keeps = match (for_touch(look), submit::when(s, &draft.session, false)) {
            (false, When::Queued) => "Enter",
            (false, When::Now) => "Ctrl+Enter",
            (true, When::Queued) => "The arrow",
            (true, When::Now) => "Queue",
        };
        (format!("Your choice starts with the next answer. {keeps}: send then."), false)
    } else {
        return None;
    };
    let color = if problem { look.failed } else { look.muted };
    let words = rune::text(words).font(text::SMALL).color(color).wrap().min_w(0.0).shrink();
    let close = closes.then(|| {
        let session = draft.session.clone();
        look::icon_button(look, &format!("deaf-close-{session}"), "Close this message", &icons::CLOSE_SMALL)
            .size(least(look, 24.0), least(look, 24.0))
            .shrink_by(0.0)
            .on_press(move |s: &mut H, tx: &mut Tx| {
                dictation::forget_failure(s, &session);
                focus(&session, tx);
            })
    });
    let line = row().key(format!("below-{}", draft.session)).w_full().items_center().gap(space::XS).px(space::S);
    let line = line.child(words).children(close);
    Some(if problem { line.role("alert") } else { line.role("status") })
}

/// Puts something behind what is in the text box of `session`.
pub fn insert<H: TextBoxHost>(s: &mut H, session: &str, insert: Insert, _: &mut Tx) {
    commands::insert(s, session, insert, None);
}

/// The window closes while messages that wait in `session` are taken out of the queue and put back. They may be nowhere else
/// then, so they are kept, and go once the harness says that it has them.
pub fn keep_queue<H: TextBoxHost>(s: &mut H, session: &str) {
    let waiting = s.store().talk(session).map(|talk| talk.waiting.clone()).unwrap_or_default();
    let Some(draft) = s.text_box_mut().draft_mut(session) else { return };
    let why = types::Refusal::Unsure("the window closed while the queue was being changed".into());
    for types::agents::Waiting { message, .. } in waiting {
        draft.give_back(&message.id, &message.text, &message.files, &why);
    }
}

/// Takes out again what [`insert`] put there, unless the person has changed it.
pub fn take_out<H: TextBoxHost>(s: &mut H, session: &str, inserted: &Insert) {
    if let Some(draft) = s.text_box_mut().draft_mut(session) {
        match inserted {
            Insert::Text(words) => draft.take_out_words(words),
            Insert::Attachment(file) => draft.take_out_file(file),
            // Nobody takes these out.
            Insert::File(_) | Insert::Comment { .. } => {}
        }
    }
}

/// The same for something about the thread `about`, which has no text box itself. It begins with the thread's name.
pub fn insert_about<H: TextBoxHost>(s: &mut H, session: &str, about: &str, insert: Insert, _: &mut Tx) {
    commands::insert(s, session, insert, Some(about));
}

/// How often what is written in `session` and hasn't gone out names the thread `about`.
pub fn notes_about<H: TextBoxHost>(s: &H, session: &str, about: &str) -> usize {
    s.text_box().draft(session).map_or(0, |draft| draft.names(&Chip::Thread(about.to_owned())))
}

/// Whether the text box asks the person about this refusal, so that nobody else has to say it. Ask before [`hear`].
pub fn shows_itself<H: TextBoxHost>(s: &H, update: &Update) -> bool {
    let Update::Refused { ticket, why: types::Refusal::Overwrites { .. } } = update else { return false };
    matches!(s.text_box().asked.get(ticket), Some(Asked::Rewind { .. }))
}

/// Takes in what the store doesn't keep, such as a message that comes back.
pub fn hear<H: TextBoxHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    match update {
        Update::Gone(session) => gone(s, session),
        Update::Works { session, works: true } => {
            let known = s.store().session(session).and_then(|runs| runs.idle);
            let state = s.text_box_mut();
            let ended = state.ended.get(session).copied().unwrap_or(known);
            state.works.insert(session.clone(), ended);
        }
        Update::Connected => s.text_box_mut().found.refused = false,
        Update::Sent { session, message } => {
            forget_sending(s, message);
            s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.sent(message));
            forget_read(s, session);
        }
        Update::Messages { session, messages, .. } | Update::Older { session, messages, .. } => {
            arrived(s, session, said(messages));
        }
        Update::Message { session, message } => arrived(s, session, said(std::slice::from_ref(message))),
        Update::NotSent { session, message, text, files, why } => {
            forget_sending(s, message);
            // A conversation that was deleted handed its messages on.
            let draft = s.text_box_mut().draft_mut(session);
            draft.into_iter().for_each(|draft| draft.give_back(message, text, files, why));
        }
        Update::Session(runs) => {
            s.text_box_mut().ended.insert(runs.id.clone(), runs.idle);
            let draft = s.text_box_mut().draft_mut(&runs.id);
            draft.into_iter().for_each(|draft| draft.settle(runs));
        }
        Update::Queue { session, waiting } => {
            let ids: Vec<&str> = waiting.iter().map(|waiting| &*waiting.message.id).collect();
            s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| {
                draft.queue_is(&ids);
                draft.arrived(&ids);
            });
            forget_read(s, session);
        }
        Update::Found { ticket, paths } => {
            let found = &mut s.text_box_mut().found;
            if let Some((_, directory, words)) = found.asked.take_if(|(asked, _, _)| asked == ticket) {
                (found.directory, found.words, found.paths) = (directory, words, paths.clone());
            }
        }
        Update::Forked { ticket, session } => {
            if let Some(Asked::Fork { from }) = s.text_box_mut().asked.remove(ticket) {
                if s.place() == Place::Session(from) {
                    s.go(Place::Session(session.clone()), tx);
                } else {
                    s.text_box_mut().copy = Some(session.clone());
                }
            }
        }
        Update::Done(ticket) => {
            let state = s.text_box_mut();
            if let Some(Asked::Withdraw { session, written }) = state.asked.remove(ticket)
                && let Some(draft) = state.draft_mut(&session)
            {
                draft.withdrawn(written);
            }
        }
        Update::Refused { ticket, why } => {
            let state = s.text_box_mut();
            if state.found.asked.take_if(|(asked, _, _)| asked == ticket).is_some() {
                state.found.refused = true;
            }
            match state.asked.remove(ticket) {
                Some(Asked::Rewrite { session, written }) => {
                    let why = format!("The queued message wasn't changed: {}", why.words());
                    commands::put_back(s, &session, written, &why);
                }
                Some(Asked::Send { session, message }) => {
                    // A conversation that was deleted handed its messages on.
                    let draft = state.draft_mut(&session);
                    draft.into_iter().for_each(|draft| draft.take_back(&message, why));
                }
                Some(Asked::Rewind { session, to }) => {
                    if let types::Refusal::Overwrites { files, unclear, stays, nothing, .. } = why {
                        let (files, unclear, stays) = (files.clone(), unclear.clone(), stays.clone());
                        let kind = Kind::Overwrites { to, files, unclear, stays, nothing: *nothing };
                        menu::ask(s, &session, kind);
                        // The question waits there, and whoever went elsewhere meanwhile doesn't see it.
                        if s.place() != Place::Session(session.clone()) {
                            s.say(format!("In #{}: {}", s.name(&session), why.words()));
                        }
                    }
                }
                Some(Asked::Fork { .. } | Asked::Withdraw { .. }) | None => {}
            }
        }
        _ => {}
    }
}

/// The conversation `session` was deleted. What still comes in for it goes to the one that stands in for it.
fn gone<H: TextBoxHost>(s: &mut H, session: &str) {
    let state = s.text_box_mut();
    state.works.remove(session);
    state.ended.remove(session);
    state.copy.take_if(|copy| copy == session);
    state.question.take_if(|question| question.session == session);
    let instead = state.drafts.values().find(|draft| draft.instead_of.as_deref() == Some(session));
    let instead = instead.map(|draft| draft.session.clone());
    if let Some(instead) = &instead {
        state.reading.move_to(session, instead);
        state
            .saving
            .values_mut()
            .filter(|(saving, ..)| saving == session)
            .for_each(|(saving, ..)| saving.clone_from(instead));
        for asked in state.asked.values_mut() {
            if let Asked::Rewrite { session: asked, .. } | Asked::Withdraw { session: asked, .. } = asked
                && asked == session
            {
                asked.clone_from(instead);
            }
        }
    }
    dictation::move_to(s, session, instead.as_deref());
}

/// The harness said what became of `message`, so its command has nothing more to tell.
fn forget_sending<H: TextBoxHost>(s: &mut H, message: &str) {
    let this = |asked: &Asked| matches!(asked, Asked::Send { message: sent, .. } if sent == message);
    s.text_box_mut().asked.retain(|_, asked| !this(asked));
}

/// The ids of the messages of people among `messages`.
fn said(messages: &[types::Message]) -> Vec<&str> {
    let of_people = messages.iter().filter_map(|message| match message {
        types::Message::User(said) => Some(&*said.id),
        _ => None,
    });
    of_people.collect()
}

/// The ids of the messages that the harness has in `talk`.
fn ids_of(talk: &types::Talk) -> Vec<String> {
    let waiting = talk.waiting.iter().map(|waiting| &*waiting.message.id);
    said(&talk.messages).into_iter().chain(waiting).map(str::to_owned).collect()
}

fn arrived<H: TextBoxHost>(s: &mut H, session: &str, ids: Vec<&str>) {
    s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.arrived(&ids));
}

/// Whether the harness has the conversation `session`. Its list arrives after the window opened.
fn has_begun<H: TextBoxHost>(s: &H, session: &str) -> bool {
    s.store().session(session).is_some() || s.text_box().draft(session).is_some_and(|draft| draft.begun)
}

/// The agent has read what stands before a reply of its own.
fn forget_read<H: TextBoxHost>(s: &mut H, session: &str) {
    let Some(talk) = s.store().talk(session) else { return };
    let last = talk.messages.iter().rposition(|message| matches!(message, types::Message::Reply(_)));
    let read = talk.messages[..last.unwrap_or(0)].iter().filter_map(|message| match message {
        types::Message::User(said) => Some(&said.id),
        _ => None,
    });
    let waits = |id: &String| talk.waiting.iter().any(|waiting| waiting.message.id == *id);
    let read: std::collections::HashSet<String> = read.filter(|id| !waits(id)).cloned().collect();
    s.text_box_mut().draft_mut(session).into_iter().for_each(|draft| draft.read(|id| read.contains(id)));
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: TextBoxHost>(s: &mut H, update: &tracker::Update, _: &mut Tx) {
    match update {
        tracker::Update::Done(ticket) => {
            let Some((session, _, done)) = s.text_box_mut().saving.remove(ticket) else { return };
            let draft = s.text_box_mut().draft_mut(&session);
            draft.into_iter().for_each(|draft| draft.notice = Some(done.clone()));
        }
        tracker::Update::Refused { ticket, why } => {
            let Some((session, written, _)) = s.text_box_mut().saving.remove(ticket) else { return };
            commands::put_back(s, &session, Written::plain(&written), why.words());
        }
        _ => {}
    }
}

/// Lets go of what was thrown away, and of clicks on rows that stand still again.
fn tick<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let state = s.text_box_mut();
    let mut ticks: Vec<_> = state.drafts.values_mut().map(|draft| draft.tick(now)).collect();
    ticks.extend(state.question.iter_mut().map(|question| (question.rows.tick(now), false)));
    if let Some(next) = ticks.iter().filter_map(|(next, _)| *next).min_by(f64::total_cmp) {
        tx.wake_after(std::time::Duration::from_secs_f64((next - now).max(0.0)));
    }
    ticks.iter().any(|(_, changed)| *changed)
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: TextBoxHost>(s: &mut H, tx: &mut Tx) -> bool {
    files::take_in(s, tx)
        | files::need_pictures(s)
        | dictation::take_in(s)
        | keep::poll(s, tx)
        | submit::send_what_waited(s, tx)
        | tick(s, tx)
        | provider::poll(s, tx)
        | forget_deleted(s)
}

/// Nothing has to say any more where words came from that are gone from here. Returns whether there was one like that.
fn forget_deleted<H: TextBoxHost>(s: &mut H) -> bool {
    let drafts = s.text_box_mut().drafts.values_mut();
    drafts.map(Draft::forget_deleted).filter(|forgot| *forgot).count() > 0
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: TextBoxHost>(s: &mut H, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(session) = s.chat_with_keyboard() else { return false };
    let session = &*session;
    if s.text_box().draft(session).is_none() {
        return false;
    }
    // Escape comes here only when no text box is drawn, such as when a narrow window shows the display.
    let plain = !(ev.mods.cmd || ev.mods.alt || ev.mods.shift || ev.mods.ctrl);
    submit::shortcut(s, session, ev, tx) || (ev.key == rune::Key::Escape && plain && submit::stop(s, session))
}
