//! The "Voice" part in the window: the program that listens and speaks, and where its bar, its button, its sign and its
//! settings are. What they look like is in `crates/voice-view`, and the program in `crates/voice`.

use std::any::Any;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};

use delivery::windows::Said;
use host::Host as _;
use look::{size, space, text};
use rune::{El, KeyEvent, Tx, col, row};
use text_box::dictation;
use types::{Prompt, Update};
use voice_view::{State, VoiceHost};
use voice_wire::one::{self, Only, Taken, Who};
use voice_wire::{Ask, Program, State as Now, Tell};

use crate::app::App;

/// The program's file, which is installed beside the window's own.
const PROGRAM: &str = "projectile-committing-voice";

#[derive(Default)]
pub struct Part {
    pub state: State,
    /// It starts when it is first asked for something.
    program: Option<Program>,
    /// Another program than the one beside this one.
    #[cfg(test)]
    pub instead: Option<PathBuf>,
    /// The last thing it told, when that was a problem.
    problem: Option<String>,
    /// Whether the program that delivers knows that somebody talks.
    talks: bool,
    dictates: Dictates,
    /// The thread that was switched to voice in the last frame.
    was: Option<String>,
    /// The thread that had the card in the last frame.
    had_card: Option<String>,
}

impl Part {
    /// Where the program has to be.
    fn place(&self) -> Result<PathBuf, String> {
        #[cfg(test)]
        if let Some(instead) = &self.instead {
            return Ok(instead.clone());
        }
        let own = std::env::current_exe().map_err(|why| format!("Voice can't be found: {why}"))?;
        Ok(own.with_file_name(PROGRAM))
    }

    fn file(&self) -> Result<PathBuf, String> {
        let file = self.place()?;
        if file.exists() {
            return Ok(file);
        }
        Err(format!(
            "Voice isn't installed. Its program {PROGRAM} has to be in the folder of this one, {}. Everything else \
             works without it.",
            file.parent().unwrap_or(&file).display()
        ))
    }
}

/// Whether it is only of use to a program that runs already. When that has ended, nobody waits for it any more.
fn goes_on(ask: &Ask) -> bool {
    match ask {
        Ask::Stop
        | Ask::Hold { .. }
        | Ask::Answer { .. }
        | Ask::AnswerDone { .. }
        | Ask::Idle
        | Ask::Doing { .. }
        | Ask::Read { .. }
        | Ask::Settled
        | Ask::Cancel { .. } => true,
        // The settings ask this first of all, to hear which voices there are.
        Ask::Quiet
        | Ask::Listen { .. }
        | Ask::Choose { .. }
        | Ask::Install { .. }
        | Ask::Remove { .. }
        | Ask::Add { .. }
        | Ask::Sample { .. } => false,
    }
}

/// The section of the settings with the voices, by its key there.
pub const SECTION: &str = "settings-of-voice";

impl VoiceHost for App {
    fn voice(&self) -> &State {
        &self.voice.state
    }
    fn voice_mut(&mut self) -> &mut State {
        &mut self.voice.state
    }
    fn voice_settings(&mut self, tx: &mut Tx) {
        self.go(host::Place::Settings, tx);
        // The settings show one section at a time.
        ::projects::show_setting(self, SECTION.into());
    }
    fn ask_voice(&mut self, ask: Ask) {
        if matches!(ask, Ask::Listen { .. }) {
            // Only one of the two listens. What was dictated so far stays in its text box.
            if dictation::goes_on(self) {
                dictation::leave(self);
            }
            // Also from one that was thrown away before, which Hex may still be busy with.
            self.voice.dictates.end();
        }
        if self.voice.program.is_none() {
            if goes_on(&ask) {
                return;
            }
            let wake = self.waker();
            match self.voice.file().and_then(|file| Program::start(&file, move || wake())) {
                Ok(program) => (self.voice.program, self.voice.problem) = (Some(program), None),
                Err(why) => return ended(self, why),
            }
        }
        let program = self.voice.program.as_mut().expect("it was started above");
        if let Err(why) = program.ask(&ask) {
            // What it said last can tell why.
            hear_program(self, &mut Tx::default());
            if self.voice.program.is_some() {
                ended(self, why);
            }
        }
    }
    fn lacks_program(&self) -> Option<String> {
        // When even its own place can't be found, asking the program says why.
        let place = self.voice.place().ok().filter(|place| !place.exists())?;
        Some(place.parent().unwrap_or(&place).display().to_string())
    }
    fn message(&mut self, session: &str, text: String) -> Prompt {
        let text_box::Picked { agent, model, permissions } = text_box::goes_with(self, session);
        Prompt { id: self.message_id(), text, agent, model, permissions, ..Prompt::default() }
    }
}

/// Nobody listens or speaks any more, and the user hears why.
fn ended(s: &mut App, why: String) {
    s.voice.program = None;
    let tx = &mut Tx::default();
    voice_view::hear_voice(s, Tell::State { state: Now::Off }, tx);
    voice_view::hear_voice(s, Tell::Microphone { open: false }, tx);
    voice_view::hear_voice(s, Tell::InstallEnded { what: String::new() }, tx);
    let why = s.voice.problem.take().map_or(why.clone(), |problem| format!("{problem} {why}"));
    s.say(why);
}

/// Takes in what the program told. Returns whether there was anything.
fn hear_program(s: &mut App, tx: &mut Tx) -> bool {
    let mut any = false;
    while let Some(program) = &mut s.voice.program {
        match program.hear() {
            Ok(tells) if tells.is_empty() => break,
            Ok(tells) => {
                for tell in tells {
                    s.voice.problem = match &tell {
                        Tell::Problem { text } => Some(text.clone()),
                        _ => None,
                    };
                    voice_view::hear_voice(s, tell, tx);
                }
            }
            Err(why) => ended(s, why),
        }
        any = true;
    }
    any
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    voice_view::hear(s, update, tx);
}

pub fn shows_itself(s: &App, update: &Update) -> bool {
    voice_view::shows_itself(s, update)
}

pub fn hear_tracker(s: &mut App, update: &types::tracker::Update, tx: &mut Tx) {
    voice_view::hear_tracker(s, update, tx);
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let changed = hear_program(s, tx) | voice_view::poll(s, tx);
    // No sound of the app's comes while somebody talks or the microphone is on: it would be heard there, because the voice
    // knows only its own sound.
    let voice = &s.voice.state;
    let talks = voice.talks() || voice.microphone_is_on() || dictation::goes_on(s);
    if std::mem::replace(&mut s.voice.talks, talks) != talks {
        s.projects.delivery.say(Said::Talks(talks));
    }
    // The text box is back, and with it the keyboard.
    let now = s.voice.state.session().map(str::to_owned);
    let was = std::mem::replace(&mut s.voice.was, now.clone());
    let back = was.filter(|_| now.is_none());
    // A press that switched nothing on leaves the keyboard there too, and so does the button that closes the card.
    let card = s.voice.state.card().map(str::to_owned);
    let had = std::mem::replace(&mut s.voice.had_card, card.clone());
    let pressed = if card == had { None } else { card.or(had) };
    let back = back.or(pressed).filter(|there| s.chats().contains(there));
    if let Some(there) = back
        && !super::approvals::waits(s, &there)
        && !crate::keyboard::is_in_display(s)
        && let Some(draft) = s.text_box.state.draft_mut(&there)
    {
        draft.edit.focused = true;
        text_box::focus(&there, tx);
    }
    changed
}

/// The key that is held to talk works everywhere in the window.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    voice_view::key(s, ev, tx)
}

/// A key was let go, wherever the keyboard is.
pub fn key_up(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    voice_view::key_up(s, ev, tx)
}

/// The window got or lost the focus.
pub fn looks(s: &mut App, focused: bool) {
    voice_view::focus(s, focused);
}

/// The window closes, and the microphone with it.
pub fn quit(s: &mut App) {
    s.voice.program = None;
}

/// Closes the microphone, because the window closes. What the user had begun to say still comes, and so does their choice to
/// keep the window open.
pub fn end(s: &mut App, tx: &mut Tx) {
    voice_view::end(s, tx);
}

/// Whether `session` is switched to voice, so that the bar stands in the place of its text box.
pub fn is_on(s: &App, session: &str) -> bool {
    s.voice.state.session() == Some(session)
}

pub use voice_view::{card, view};

/// The line for every place where the bar isn't, while voice is on. With the microphone closed it says so, and otherwise it
/// is free for [`sign`]. It is there all the time, so that the page doesn't jump whenever a key is held. `bar`: the bar is on
/// screen.
pub fn line(s: &App, bar: bool) -> Option<El> {
    let look = s.look();
    let state = &s.voice.state;
    let words = state.session().filter(|_| !state.microphone_is_on()).map(|there| {
        let words = format!("Voice is on in “{}”. The microphone is closed.", s.name(there));
        rune::text(words).font(text::SMALL).color(look.muted).truncate().min_w(0.0)
    });
    if bar || words.is_none() && !state.microphone_is_on() {
        return None;
    }
    let line = row().w_full().h(LINE).items_center().justify_end().px(space::S).fill(look.side).children(words);
    Some(col().key("voice-line").w_full().shrink_by(0.0).child(line).child(look::line_across(look)))
}

/// How high the line is.
const LINE: f32 = 34.0;

/// Says that the microphone is on, above everything that can be open in the window, and closes it with one click, also beside
/// a dialog. `covered`: something lies over the page. Then it stands at the left, where dialogs have the least, and otherwise
/// in the line.
pub fn sign(s: &App, bar: bool, covered: bool) -> Option<El> {
    let sign = voice_view::sign(s).filter(|_| covered || !bar)?.border(size::LINE, s.look().line);
    let place = row().key("voice-above").h(LINE).max_w(320.0).items_center().modal_exempt(true);
    let (left, right) = if covered { (Some(space::S), None) } else { (None, Some(space::S)) };
    Some(place.pin(left, Some(0.0), right, None).child(sign))
}

/// Why nobody can dictate now.
pub fn no_dictation(s: &App) -> Option<String> {
    let state = &s.voice.state;
    match state.session() {
        Some(there) => Some(format!(
            "Voice is on in “{}” and has the microphone. Choose “Switch to typing” there to dictate.",
            s.name(there)
        )),
        None => state.microphone_is_on().then(|| "The microphone is being closed. Try again in a moment.".into()),
    }
}

/// The lock for the dictations of this window. Hex can take long to end one that was thrown away, and the next one or voice
/// must not wait for that: nobody hears that one any more.
#[derive(Clone, Default)]
pub struct Dictates(Arc<Own>);

#[derive(Default)]
struct Own {
    /// Held by whoever takes the lock, which can wait for another window. So only a thread beside the window waits for this.
    takes: Mutex<()>,
    held: Mutex<Weak<Mutex<Option<Only>>>>,
    /// How often this window switched to voice.
    ends: AtomicU64,
}

impl Dictates {
    /// Voice listens in this window now, and no dictation from before keeps it from that.
    fn end(&self) {
        self.0.ends.fetch_add(1, Ordering::SeqCst);
        if let Some(held) = lock(&self.0.held).upgrade() {
            lock(&held).take();
        }
    }

    /// Has voice in every other window stop before somebody dictates here. What is dictated would otherwise go to its agent.
    fn first(&self, path: PathBuf) -> dictation::First {
        let (own, ends) = (self.0.clone(), self.0.ends.load(Ordering::SeqCst));
        Arc::new(move || {
            let _alone = lock(&own.takes);
            let is_over = || own.ends.load(Ordering::SeqCst) != ends;
            // Nobody hears why.
            let over = || Err("This window switched to voice.".to_owned());
            if is_over() {
                return over();
            }
            let before = lock(&own.held).upgrade().filter(|held| lock(held).is_some());
            if let Some(held) = before {
                return Ok(Box::new(held) as Box<dyn Any>);
            }
            let only = match one::take(&path, &Who::Dictation, one::PATIENCE, |_| {})? {
                Taken::Here(only) => only,
                Taken::Elsewhere(Who::Dictation) => return Err("You dictate in another window already.".into()),
                Taken::Elsewhere(Who::Voice(name)) => {
                    let with = if name.is_empty() { String::new() } else { format!(" with “{name}”") };
                    return Err(format!(
                        "Voice is on in the window{with}, and doesn't stop. Switch it off there to dictate."
                    ));
                }
            };
            let held = Arc::new(Mutex::new(Some(only)));
            let mut now = lock(&own.held);
            // It is asked while that is locked, so that `end` either came before or finds what is held.
            if is_over() {
                return over();
            }
            *now = Arc::downgrade(&held);
            Ok(Box::new(held))
        })
    }
}

/// A thread that panicked with it leaves nothing half done in there.
fn lock<T>(what: &Mutex<T>) -> MutexGuard<'_, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn before_dictation(s: &App) -> dictation::First {
    s.voice.dictates.first(one::beside(&s.kept.folder().join("voice.json")))
}

/// For the settings page.
pub fn words(s: &App) -> String {
    voice_view::words(s)
}

pub fn settings(s: &App) -> El {
    voice_view::settings(s)
}

#[cfg(test)]
mod tests;
