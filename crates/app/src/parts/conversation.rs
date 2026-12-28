//! The "Conversation" part. What implements OpenCode's `TimelineHost` stays until its text box and approvals are replaced
//! too: they build on it.

use conversation::{ConversationHost, State};
use display::DisplayHost as _;
use opencode_kit::model::{ModelRef, Transcript};
use opencode_ui::palette::Pal;
use rune::{El, KeyEvent, Tx, col};
use rune_knobs::Knobs;
use session_view::TimelineHost;
use session_view::working::Waiting;
use types::{Ask, Command, Item, Update, tracker};

use crate::app::{App, Page, now_ms};

#[derive(Default)]
pub struct Part {
    state: State,
    /// What OpenCode's views are tuned with. All of them ask for it.
    pub knobs: Knobs,
}

impl ConversationHost for App {
    fn conversation(&self) -> &State {
        &self.conversation.state
    }
    fn conversation_mut(&mut self) -> &mut State {
        &mut self.conversation.state
    }
    fn tab_name(&self, item: &Item) -> String {
        ::display::name_of(item)
    }
    fn has_tab(&self, session: &str, item: &Item) -> bool {
        let name = self.tab_name(item);
        let canvas = self.display().canvases.get(session);
        canvas.is_some_and(|canvas| canvas.tabs().any(|tab| ::display::name_of(&tab.item) == name))
    }
}

pub use ::conversation::shows_itself;

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::conversation::hear(s, update, tx);
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::conversation::hear_tracker(s, update, tx);
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    ::conversation::poll(s, tx)
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    ::conversation::key(s, ev, tx)
}

/// The messages of `session`, under `header`.
pub fn view(s: &App, p: &Pal, session: &str, header: El) -> El {
    let messages = ::conversation::view(s, session);
    col().key(format!("talk-{session}")).grow(1.0).min_h(0.0).w_full().fill(p.bg_base).child(header).child(messages)
}

impl TimelineHost for App {
    fn knobs(&self) -> &Knobs {
        &self.conversation.knobs
    }
    fn clock(&self) -> f64 {
        self.clock
    }
    fn now_ms(&self) -> i64 {
        now_ms()
    }
    fn active_session_id(&self) -> Option<&str> {
        (self.page == Page::Talk).then(|| self.here())
    }
    fn is_timeline_visible(&self) -> bool {
        self.page == Page::Talk
    }
    /// `None` until the messages arrived.
    fn with_transcript<R>(&self, session: &str, f: impl FnOnce(&Transcript) -> R) -> Option<R> {
        self.agents.raw_transcript(session).map(f)
    }
    fn loading_error(&self, session: &str) -> Option<&str> {
        self.store.talk(session)?.problem.as_deref()
    }
    fn retry_loading(&mut self, session: &str, _tx: &mut Tx) {
        self.ask(Command::Reload { session: session.to_owned() });
    }
    fn timeline_busy(&self, transcript: &Transcript) -> bool {
        self.store.works(&transcript.session)
    }
    fn is_session_live(&self, session: &str) -> bool {
        self.store.works(session)
    }
    fn session_directory(&self, session: &str) -> Option<&str> {
        self.directory_of(session)
    }
    fn can_open_subagent(&self) -> bool {
        true
    }
    fn open_subagent(&mut self, _parent: &str, child: &str, _title: &str, _agent: &str, tx: &mut Tx) {
        self.open(child, tx);
    }
    fn subagent_waiting(&self, child: &str) -> bool {
        let asks = |asker: &String| self.store.family.descends(asker, child);
        self.store.requests().iter().any(|request| request.session.as_ref().is_some_and(asks))
    }
    fn session_waiting(&self, session: &str) -> Option<Waiting> {
        super::approvals::first(self, session).map(|request| match request.ask {
            Ask::Approval(_) => Waiting::Approval,
            Ask::Questions(_) => Waiting::Answer,
        })
    }
    fn model_name(&self, model: &ModelRef) -> String {
        let choice = types::ModelChoice { provider: model.provider.clone(), id: model.id.clone(), effort: None };
        let catalog = self.store.catalog(&self.writing().directory).and_then(|catalog| catalog.as_ref().ok());
        catalog.and_then(|catalog| catalog.model(&choice)).map_or_else(|| choice.id.clone(), |model| model.name.clone())
    }
    /// A file of the project shows on the canvas.
    fn open_link(&mut self, url: &str, tx: &mut Tx) {
        let (session, other) = (self.here().to_owned(), tx.mods().ctrl || tx.mods().cmd);
        super::display::follow(self, &session, url, None, other, tx);
    }
    session_view::delegate_view_state!(view);
}
