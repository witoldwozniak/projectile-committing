//! What OpenCode's shared views ask of this app: the conversation, the text box, the approvals and questions, the
//! model picker, and popup menus.

use opencode_i18n::t;
use opencode_kit::client::Write;
use opencode_kit::model::{AutomationTrigger, ModelRef, Pending, SessionInfo, Transcript};
use opencode_pickers::{Effort, Kind, ModelAction, PickerHost, Pickers, Selection};
use opencode_ui::popup::{self, Align, Item, Menu, MenuButton as _, Popup, PopupHost};
use rune::{El, KeyEvent, TextEdit, Transition, Tx, spacer};
use rune_knobs::Knobs;
use session_view::TimelineHost;
use session_view::composer::{ComposerHost, is_stop_shortcut_tx};
use session_view::dock::{self, Dock, DockHost};
use session_view::palette::Pal;
use session_view::working::Waiting;

use crate::app::{App, Page, now_ms};
use crate::view::palette;

/// The menu beside "Allow always".
const APPROVE_MENU: &str = "approve-options";

impl TimelineHost for App {
    fn knobs(&self) -> &Knobs {
        &self.knobs
    }
    fn clock(&self) -> f64 {
        self.clock
    }
    fn now_ms(&self) -> i64 {
        now_ms()
    }
    fn active_session_id(&self) -> Option<&str> {
        (self.page == Page::Talk).then(|| self.chat().id.as_str())
    }
    fn is_timeline_visible(&self) -> bool {
        self.page == Page::Talk
    }
    /// `None` until the messages arrived.
    fn with_transcript<R>(&self, session: &str, f: impl FnOnce(&Transcript) -> R) -> Option<R> {
        self.chat_of(session).filter(|chat| chat.loaded).map(|chat| f(&chat.talk))
    }
    fn loading_error(&self, session: &str) -> Option<&str> {
        self.chat_of(session)?.load_problem.as_deref()
    }
    fn retry_loading(&mut self, session: &str, _tx: &mut Tx) {
        self.reload(session);
    }
    fn timeline_busy(&self, transcript: &Transcript) -> bool {
        self.busy(&transcript.session)
    }
    fn is_session_live(&self, session: &str) -> bool {
        self.busy(session)
    }
    fn session_directory(&self, session: &str) -> Option<&str> {
        self.chat_of(session).map(|chat| chat.directory.as_str())
    }
    fn can_open_subagent(&self) -> bool {
        true
    }
    fn open_subagent(&mut self, _parent: &str, child: &str, _title: &str, _agent: &str, tx: &mut Tx) {
        self.open(child, tx);
    }
    fn subagent_waiting(&self, child: &str) -> bool {
        self.requests.iter().any(|request| self.family.descends(request.session(), child))
    }
    fn session_waiting(&self, session: &str) -> Option<Waiting> {
        self.dock_pending(session).first().map(|request| match request {
            Pending::Permission { .. } => Waiting::Approval,
            Pending::Form { .. } => Waiting::Answer,
        })
    }
    fn model_name(&self, model: &ModelRef) -> String {
        self.pickers.model_name(model)
    }
    /// A file of the project shows on the canvas.
    fn open_link(&mut self, url: &str, tx: &mut Tx) {
        opencode_feature_files::open_reply_link(self, url, tx);
    }
    session_view::delegate_view_state!(view);
}

impl ComposerHost for App {
    fn composer_edit(&self) -> &TextEdit {
        &self.chat().edit
    }
    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.chat_mut().edit
    }
    fn composer_busy(&self) -> bool {
        self.busy(&self.chat().id)
    }
    fn composer_send(&mut self, tx: &mut Tx) {
        self.send_message(tx);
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
        self.pickers.open().is_none() && self.busy(&self.chat().id) && is_stop_shortcut_tx(ev, tx) && {
            self.stop(tx);
            true
        }
    }
    fn composer_face(&self, p: &Pal) -> Option<Vec<El>> {
        dock::face(self, p)
    }
    fn composer_face_transition(&self) -> Transition {
        dock::face_transition(&self.knobs)
    }
    fn composer_face_bare(&self) -> bool {
        dock::bare(self)
    }
}

impl DockHost for App {
    fn dock(&self) -> &Dock {
        &self.dock
    }
    fn dock_mut(&mut self) -> &mut Dock {
        &mut self.dock
    }
    fn dock_pending(&self, id: &str) -> Vec<Pending> {
        self.requests.iter().filter(|request| self.shows(id, request)).cloned().collect()
    }
    fn dock_parent(&self, id: &str) -> Option<String> {
        self.family.parent(id).map(str::to_owned)
    }
    fn dock_session_label(&self, id: &str) -> Option<String> {
        self.sessions.get(id).map(|info| info.title.to_string())
    }
    fn dock_permission_menu(&self, id: &str, trigger: El) -> El {
        let id = id.to_owned();
        trigger
            .key(APPROVE_MENU)
            .expanded(self.popup.open_at(APPROVE_MENU))
            .menu_button(APPROVE_MENU, move |s: &mut App, tx| open_approve_menu(s, &id, tx))
    }
    /// Automations aren't part of this app, and an approval for one says so instead of when it runs.
    fn dock_automation_schedule(&self, _trigger: &AutomationTrigger) -> String {
        "On a schedule set in OpenCode".into()
    }
    fn dock_reply_permission(&mut self, id: &str, decision: &str) {
        // The second click of a double click must not answer the request that just took the first one's place.
        if !self.face_settled() {
            return;
        }
        if let Some(request) = self.requests.send(id) {
            let session = request.session().to_owned();
            self.write(Write::Permission { session, request: id.to_owned(), decision: decision.to_owned() });
        }
    }
    fn dock_submit_form(&mut self, id: &str) {
        if !self.face_settled() {
            return;
        }
        let Some(Pending::Form { fields, .. }) = self.requests.get(id) else { return };
        let Some(answer) = self.dock.answer(id, fields) else {
            self.problem = Some("Answer the questions first.".into());
            return;
        };
        if let Some(Pending::Form { session, directory, .. }) = self.requests.send(id) {
            self.write(Write::Form { session, form: id.to_owned(), answer, directory });
        }
    }
    fn dock_dismiss_form(&mut self, id: &str) {
        if !self.face_settled() {
            return;
        }
        if let Some(Pending::Form { session, directory, .. }) = self.requests.send(id) {
            self.write(Write::CancelForm { session, form: id.to_owned(), directory });
        }
    }
    fn dock_waiting(&self, id: &str) -> bool {
        self.requests.waits(id)
    }
    fn dock_busy(&self, id: &str) -> bool {
        self.requests.is_sent(id)
    }
}

fn open_approve_menu(s: &mut App, id: &str, tx: &mut Tx) {
    let menu = Menu::new(t!("rune.permission.options"))
        .item(Item::new("once", t!("ui.permission.allowOnce")))
        .above()
        .align(Align::End)
        .gap(6.0);
    let id = id.to_owned();
    popup::open_drawn(s, menu, APPROVE_MENU, tx, move |s, picked, tx| {
        // The menu closes when another request takes the place of the one it was opened for.
        if let Some(decision) = picked.filter(|_| dock::shown(s).as_ref() == Some(&id)) {
            dock::permission::decide(s, &id, decision, tx);
        }
    });
}

impl PopupHost for App {
    fn popup(&self) -> &Popup<App> {
        &self.popup
    }
    fn popup_mut(&mut self) -> &mut Popup<App> {
        &mut self.popup
    }
    fn knobs(&self) -> &Knobs {
        &self.knobs
    }
    fn clock(&self) -> f64 {
        self.clock
    }
    fn project_badge(&self, p: &Pal, home: &str) -> Option<El> {
        Some(self.project_icon(p, home, 16.0))
    }
}

impl App {
    /// The icon of the project in the folder `home`: its own image, or its first letter on a color.
    pub fn project_icon(&self, p: &Pal, home: &str, size: f32) -> El {
        let mut project = match self.projects.at(home) {
            Some(project) => project_icon::Project::from(project),
            None => project_icon::Project::named(self.projects.name(home)),
        };
        if project.color.is_empty() {
            // The taskbar shows no names, so gray letters would look alike.
            project.color = letter_color(home);
        }
        self.icons.view(&palette(p), project, size)
    }
}

/// OpenCode's icon colors, without gray.
const COLORS: [&str; 8] = ["orange", "yellow", "cyan", "green", "red", "pink", "blue", "purple"];

/// The color of a project nobody chose one for. The same folder always gets the same one.
fn letter_color(home: &str) -> &'static str {
    let sum = home
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3));
    COLORS[(sum >> 32) as usize % COLORS.len()]
}

/// The agent and model that the server says a session runs with.
pub fn running(info: &SessionInfo) -> Selection {
    Selection {
        model: info.model.as_deref().cloned().unwrap_or_default(),
        agent: info.agent.as_str().to_owned(),
        effort: Effort::Chosen,
    }
}

impl PickerHost for App {
    fn knobs(&self) -> &Knobs {
        &self.knobs
    }
    fn composer_edit_mut(&mut self) -> &mut TextEdit {
        &mut self.chat_mut().edit
    }
    fn pickers(&self) -> &Pickers {
        &self.pickers
    }
    fn pickers_mut(&mut self) -> &mut Pickers {
        &mut self.pickers
    }
    fn picker_scope(&self) -> String {
        self.chat().id.clone()
    }
    fn picker_draft(&self) -> bool {
        self.info().is_none()
    }
    fn picker_running(&self) -> Option<Selection> {
        self.info().map(running)
    }
    fn picker_fallback_model(&self) -> Option<ModelRef> {
        self.pickers.fallback_model()
    }
    fn picker_model_opening(&mut self, _tx: &mut Tx) {
        self.load_catalog();
    }
    /// No "Manage models": which models it hides would be forgotten when the window closes.
    fn picker_model_actions(&self) -> Vec<ModelAction> {
        Vec::new()
    }
    fn picker_uses_drawer(&self, _kind: Kind) -> bool {
        false
    }
}
