//! Updates of the app: the program behind them (`team/update/run.ts`), and the restart into a version that was built. `team/start.ts`
//! says to every window how to start that program, and starts the app anew when a window ends with [`RESTARTS`].

use std::time::{Duration, Instant};

use host::{Host as _, Place};
use look::Look;
use rune::Tx;
use serde::{Deserialize, Serialize};
use serde_json::json;
use types::Time;
use updates::{Ask, State, Tell, UpdatesHost};

use crate::app::{App, Page, now_ms};
use crate::beside::{Named, Program};
use crate::closing;

/// How the window ends when the app starts anew.
pub const RESTARTS: i32 = 12;
/// What this part keeps for the next window.
const KEPT: &str = "updates";
const LATER: &str = "later";
const BACK: &str = "back";
/// A window that opens later than this isn't the one after a restart: something kept it from opening.
const SOON: Time = 15 * 60 * 1000;
/// How long the window looks for the conversation that was open.
const LISTS: Duration = Duration::from_secs(20);

const PROGRAM: Named = Named {
    what: "What updates the app",
    variable: "PROJECTILE_COMMITTING_UPDATE",
    again: "\"Look now\" starts it anew.",
};

/// Where the user was before the restart.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Back {
    at: Time,
    /// The conversation or thread that was open last. The button for the restart stands on other pages. `None`: none was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    session: Option<String>,
    /// As large as the window was, in the points of the desktop.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    size: Option<(f32, f32)>,
    #[serde(default)]
    maximized: bool,
}

#[derive(Default)]
pub struct Part {
    state: State,
    program: Option<Program<Tell>>,
    begun: bool,
    /// A conversation was open in this window.
    talked: bool,
    /// What the last window left, until it is done.
    back: Option<Back>,
    /// Home was shown at the last frame, and the window had the focus.
    home: bool,
    focused: bool,
    /// The user came to Home since the program was asked what stands.
    came_home: bool,
    /// How many answers to "what stands" are still to come. They come before the answer to a look that was asked after them.
    asked: u32,
    since: Option<Instant>,
    maximized: bool,
    /// The command of another program than the one that the team names.
    #[cfg(test)]
    pub instead: Option<String>,
}

impl Part {
    fn command(&self) -> Option<String> {
        #[cfg(test)]
        if self.instead.is_some() {
            return self.instead.clone();
        }
        PROGRAM.command()
    }
}

impl UpdatesHost for App {
    fn look(&self) -> &Look {
        host::Host::look(self)
    }
    fn now(&self) -> Time {
        now_ms()
    }
    fn updates(&self) -> &State {
        &self.updating.state
    }
    fn updates_mut(&mut self) -> &mut State {
        &mut self.updating.state
    }
    fn ask_updates(&mut self, ask: Ask) {
        let waker = self.waker.clone();
        let part = &mut self.updating;
        if part.program.is_none() {
            let started = part
                .command()
                .ok_or_else(|| {
                    "This window can't look for updates, because it wasn't opened from the app's icon. Close it and open the app from there.".into()
                })
                .and_then(|command| Program::start(PROGRAM, &command, waker.ok_or("The window isn't ready yet.")?));
            match started {
                Ok(program) => part.program = Some(program),
                Err(why) => return updates::breaks(self, why),
            }
        }
        let program = part.program.as_mut().expect("it was just started");
        match program.ask(&ask) {
            Ok(()) => part.asked += u32::from(ask == Ask::Stands),
            Err(why) => {
                (part.program, part.asked) = (None, 0);
                updates::breaks(self, why);
            }
        }
    }
    fn keep_later(&mut self, until: Time) {
        self.keep(KEPT, json!({ LATER: until }));
    }
    fn open_set_up(&mut self, tx: &mut Tx) {
        self.go(Place::SetUp, tx);
    }
    fn restart(&mut self, tx: &mut Tx) {
        closing::restarts(self, tx);
    }
}

/// Whether closing the window would stop a build.
pub fn builds(s: &App) -> bool {
    s.updating.state.is_building()
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    s.updating.maximized = tx.window_maximized();
    s.updating.talked |= s.page == Page::Talk;
    let mut changed = goes_back(s, tx);
    // Home itself, and not the pages beside it. The focus counts too, for a window that was on Home all the time.
    let home = s.place() == Place::Home;
    let was_home = std::mem::replace(&mut s.updating.home, home);
    let was_focused = std::mem::replace(&mut s.updating.focused, s.focused);
    s.updating.came_home |= home && (!was_home || (s.focused && !was_focused));
    // Without a team there is nobody to ask, and then nothing is said before the user looks at the page.
    if !s.updating.begun && s.waker.is_some() && s.updating.command().is_some() {
        (s.updating.begun, s.updating.came_home) = (true, false);
        updates::begin(s);
    } else if s.updating.came_home && s.updating.begun && s.updating.program.is_none() {
        // A version can be ready that this window didn't build: another window of the team did, or it was ready a moment after
        // this one asked. The card is on Home, so what stands is read again when the user comes there, after an answer that
        // is still to come. That asks nobody outside of this computer.
        s.updating.came_home = false;
        updates::begin(s);
    }
    while let Some(tell) = s.updating.program.as_ref().and_then(Program::heard) {
        changed = true;
        match tell {
            // A look that was asked after it is still to be answered.
            Ok(Tell::Stands(stands)) if s.updating.asked > 0 => {
                s.updating.asked -= 1;
                updates::stands(s, *stands);
            }
            Ok(tell) => updates::hear(s, tell),
            Err(why) => {
                (s.updating.program, s.updating.asked) = (None, 0);
                updates::breaks(s, why);
            }
        }
        // It takes memory, and nobody needs it until the next question.
        if !s.updating.state.is_busy() && s.updating.asked == 0 {
            s.updating.program = None;
        }
    }
    // By itself it looks only while the user is there, and never when things that can wait have to.
    let looks = s.kept.settings().look_for_updates && s.focused && !::projects::rests(s) && !s.updating.state.is_busy();
    if looks && let Some(due) = updates::due(s) {
        let wait = due - now_ms();
        if wait <= 0 {
            updates::look(s);
        } else {
            tx.wake_after(Duration::from_millis(wait.max(1000) as u64));
        }
    }
    changed
}

/// The window closes for good. Keeps where the user is for the window after the restart.
pub fn quit(s: &mut App) {
    if !s.restarting {
        return;
    }
    let session = s.updating.talked.then(|| s.here().to_owned());
    let larger = s.display.larger.get();
    let size = s.display.window.get().map(|[width, height]| (width * larger, height * larger));
    let back = Back { at: now_ms(), session, size, maximized: s.updating.maximized };
    let back = serde_json::to_value(back).expect("all keys are text");
    let kept = json!({ LATER: s.updating.state.later(), BACK: back });
    s.keep(KEPT, kept);
}

/// Takes what the last window kept, right after this one was made. Returns how large it was before a restart.
pub fn begin(s: &mut App) -> Option<(f32, f32)> {
    let kept = s.kept.part(KEPT)?.clone();
    s.updating.state.put_away(kept[LATER].as_i64().unwrap_or_default());
    // Nobody else comes back to it.
    let taken = s.kept.take(KEPT, |entries| entries.remove(BACK));
    let back = match taken {
        Ok(back) => back?,
        Err(problem) => {
            s.say(problem);
            return None;
        }
    };
    let back: Back = serde_json::from_value(back).ok()?;
    if !(0..SOON).contains(&(now_ms() - back.at)) {
        return None;
    }
    let size = back.size;
    s.updating.back = Some(back);
    size
}

/// Brings the user back to where they were before the restart, once the server has said what there is. Whoever goes somewhere
/// before that stays there.
fn goes_back(s: &mut App, tx: &mut Tx) -> bool {
    let Some(back) = &s.updating.back else { return false };
    let first = s.updating.since.is_none();
    let since = *s.updating.since.get_or_insert_with(Instant::now);
    if first && back.maximized && !tx.window_maximized() {
        tx.toggle_maximized();
    }
    let Some(session) = back.session.clone().filter(|_| s.page == Page::Start && since.elapsed() < LISTS) else {
        s.updating.back = None;
        return false;
    };
    if s.text_box.state.draft(&session).is_none() && s.store.session(&session).is_none() {
        tx.wake_after(Duration::from_millis(100));
        return false;
    }
    s.updating.back = None;
    s.go(Place::Session(session), tx);
    true
}

#[cfg(test)]
mod tests;
