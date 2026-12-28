//! The "Text box" part: OpenCode's text box and pickers, until ours replace them. They write into our own drafts.

use std::collections::HashMap;

use opencode_kit::model::ModelRef;
use opencode_pickers::{Effort, Kind, ModelAction, PickerCatalog, PickerHost, Pickers, Selection, same_model};
use opencode_ui::palette::Pal;
use rune::{El, KeyEvent, TextEdit, Transition, Tx, spacer};
use rune_knobs::Knobs;
use session_view::composer::{ComposerHost, is_stop_shortcut_tx};
use session_view::dock;
use text_box::{State, TextBoxHost};
use types::{Command, ModelChoice, Session, Update, tracker};

use crate::app::App;

#[derive(Default)]
pub struct Part {
    pub state: State,
    pub pickers: Pickers,
    /// The agents and models on offer in the directories that aren't open.
    catalogs: HashMap<String, PickerCatalog>,
    /// Why the agents and models on offer may be out of date.
    pub problem: Option<String>,
}

impl TextBoxHost for App {
    fn text_box(&self) -> &State {
        &self.text_box.state
    }
    fn text_box_mut(&mut self) -> &mut State {
        &mut self.text_box.state
    }
}

/// The text box of the open conversation, or the request that waits in its place.
pub fn view(s: &App, p: &Pal) -> El {
    session_view::composer::dock(s, p)
}

/// The picker that is open, over the window.
pub fn layer(s: &App, p: &Pal) -> Vec<El> {
    opencode_pickers::view::layer(s, p)
}

/// A key that nothing with the focus took: first for a picker that is open.
pub fn picker_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    s.text_box.pickers.open().is_some() && PickerHost::picker_key(s, ev, tx)
}

/// Then, when nothing else wanted it, to stop the agent or to open a picker.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.store.works(s.here()) && is_stop_shortcut_tx(ev, tx) {
        s.stop(tx);
        return true;
    }
    let picked = s.writes() && dock::shown(s).is_none() && PickerHost::picker_key(s, ev, tx);
    picked || ::text_box::key(s, ev, tx)
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::text_box::hear_tracker(s, update, tx);
}

pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    ::text_box::poll(s, tx)
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    text_box::hear(s, update, tx);
    match update {
        Update::Connected => load_catalog(s),
        // One for a directory that was open before is asked for again when that opens.
        Update::Catalog { directory, catalog } if *directory == s.writing().directory => {
            s.text_box.problem = catalog.as_ref().err().cloned();
            if let Some(answers) = s.agents.raw_catalog(directory).filter(|_| catalog.is_ok()) {
                let pickers = &mut s.text_box.pickers;
                pickers.load_providers(&answers.providers);
                pickers.load_config(&answers.config);
                pickers.load_live(&answers.models, &answers.agents);
            }
        }
        Update::Session(_) => drop_settled_picks(s),
        _ => {}
    }
}

fn load_catalog(s: &mut App) {
    let directory = s.writing().directory.clone();
    s.ask(Command::Catalog { directory });
}

/// The window shows a session in `directory` now, and showed one in `before`.
pub fn moved(s: &mut App, before: String, directory: &str) {
    // What was on offer elsewhere may not exist here.
    let here = s.text_box.catalogs.remove(directory).unwrap_or_default();
    let there = std::mem::replace(&mut *s.text_box.pickers.catalog, here);
    s.text_box.catalogs.insert(before, there);
    s.text_box.problem = None;
    load_catalog(s);
}

/// The agent and the model that the next message goes out with, when the person picked some.
pub fn choice(s: &App) -> (Option<String>, Option<ModelChoice>) {
    let (agent, model) = s.picked_choice();
    (agent, model.map(ours))
}

fn ours(model: ModelRef) -> ModelChoice {
    let effort = Some(model.variant).filter(|effort| !effort.is_empty());
    ModelChoice { provider: model.provider, id: model.id, effort }
}

/// The agent and model that a session runs with.
fn running(session: &Session) -> Selection {
    let theirs = |model: &ModelChoice| ModelRef {
        id: model.id.clone(),
        provider: model.provider.clone(),
        variant: model.effort.clone().unwrap_or_default(),
    };
    Selection {
        model: session.model.as_ref().map(theirs).unwrap_or_default(),
        agent: session.agent.clone().unwrap_or_default(),
        effort: Effort::Chosen,
    }
}

/// Lets go of the agent and model picked here once the harness says a conversation runs with them, so a later change
/// made elsewhere shows.
fn drop_settled_picks(s: &mut App) {
    let pickers = &s.text_box.pickers;
    let settled = |session: &&String| {
        let runs = s.store.session(session).map(running);
        let picked = pickers.selections.get(session).map(|pick| s.with_inherited(pick.clone()));
        runs.zip(picked).is_some_and(|(now, pick)| now.agent == pick.agent && same_model(&now.model, &pick.model))
    };
    let opened = s.text_box.state.drafts().map(|draft| &draft.session);
    let settled: Vec<String> = opened.filter(settled).cloned().collect();
    settled.iter().for_each(|session| s.text_box.pickers.selections.remove(session));
}

impl ComposerHost for App {
    fn composer_edit(&self) -> &TextEdit {
        &self.writing().edit
    }
    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.writing_mut().edit
    }
    fn composer_busy(&self) -> bool {
        self.store.works(self.here())
    }
    fn composer_send(&mut self, tx: &mut Tx) {
        if let Some(id) = self.post() {
            let session = self.here().to_owned();
            session_view::composer::land(self, &session, &id, "prompt", tx);
        }
    }
    fn composer_stop(&mut self, tx: &mut Tx) {
        self.stop(tx);
    }
    fn composer_placeholder(&self) -> String {
        "Ask anything".into()
    }
    fn composer_toolbar_items(&self, p: &Pal, _scope: &str, _queues: bool) -> Vec<El> {
        let mut items = opencode_pickers::view::triggers(self, p);
        items.push(spacer().key("room").h(28.0).min_w(0.0));
        items
    }
    fn composer_on_key(&mut self, ev: &KeyEvent, tx: &mut Tx) -> bool {
        let free = self.text_box.pickers.open().is_none();
        free && self.store.works(self.here()) && is_stop_shortcut_tx(ev, tx) && {
            self.stop(tx);
            true
        }
    }
    fn composer_face(&self, p: &Pal) -> Option<Vec<El>> {
        dock::face(self, p)
    }
    fn composer_face_transition(&self) -> Transition {
        dock::face_transition(&self.conversation.knobs)
    }
    fn composer_face_bare(&self) -> bool {
        dock::bare(self)
    }
}

impl PickerHost for App {
    fn knobs(&self) -> &Knobs {
        &self.conversation.knobs
    }
    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.writing_mut().edit
    }
    fn pickers(&self) -> &Pickers {
        &self.text_box.pickers
    }
    fn pickers_mut(&mut self) -> &mut Pickers {
        &mut self.text_box.pickers
    }
    fn picker_scope(&self) -> String {
        self.here().to_owned()
    }
    fn picker_draft(&self) -> bool {
        self.info().is_none()
    }
    fn picker_running(&self) -> Option<Selection> {
        self.info().map(running)
    }
    fn picker_fallback_model(&self) -> Option<ModelRef> {
        self.text_box.pickers.fallback_model()
    }
    fn picker_model_opening(&mut self, _tx: &mut Tx) {
        load_catalog(self);
    }
    /// No "Manage models": which models it hides would be forgotten when the window closes.
    fn picker_model_actions(&self) -> Vec<ModelAction> {
        Vec::new()
    }
    fn picker_uses_drawer(&self, _kind: Kind) -> bool {
        false
    }
}
