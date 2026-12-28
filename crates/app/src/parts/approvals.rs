//! The "Approvals and questions" part: OpenCode's, until ours replace them. What may be clicked, and when, is ours.

use approvals::{ApprovalsHost, State};
use opencode_i18n::t;
use opencode_kit::model::{AutomationTrigger, Pending};
use opencode_ui::palette::Pal;
use opencode_ui::popup::{self, Align, Item, Menu, MenuButton as _};
use rune::{El, KeyEvent, Tx};
use session_view::dock::{self, Dock, DockHost};
use types::{Answer, Ask, Questions, Request, Update, tracker};

use crate::app::{App, Page};

/// The menu beside "Allow always".
const APPROVE_MENU: &str = "approve-options";

#[derive(Default)]
pub struct Part {
    pub state: State,
    dock: Dock,
}

impl ApprovalsHost for App {
    fn approvals(&self) -> &State {
        &self.approvals.state
    }
    fn approvals_mut(&mut self) -> &mut State {
        &mut self.approvals.state
    }
}

/// Swaps the text box for the request that waits, and back.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    if s.page == Page::Start {
        return false;
    }
    let changed = ::approvals::poll(s, tx) | dock::permission::sync(s) | dock::question::poll(s, s.clock, tx);
    let face = dock::shown(s);
    if !s.approvals.state.shows(face) {
        return changed;
    }
    popup::dismiss(s, tx);
    dock::morph(s, tx);
    // It gives the keyboard back to the text box, and a thread has none.
    let writes = s.writes();
    s.writing_mut().edit.focused &= writes;
    true
}

/// The window shows something else now.
pub fn moved(s: &mut App) {
    let face = if s.page == Page::Start { None } else { dock::shown(s) };
    s.approvals.state.moved(face);
}

/// Gives the keyboard to the request that waits here, if one does.
pub fn focus(s: &mut App, tx: &mut Tx) -> bool {
    let waits = dock::shown(s).is_some();
    if waits {
        dock::focus(s, tx);
    }
    waits
}

pub fn hear_tracker(s: &mut App, update: &tracker::Update, tx: &mut Tx) {
    ::approvals::hear_tracker(s, update, tx);
}

pub fn hear(s: &mut App, update: &Update, tx: &mut Tx) {
    ::approvals::hear(s, update, tx);
    if let Update::Answered(request) = update {
        s.approvals.dock.forget(request);
    }
}

pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    dock::question_key(s, ev, tx) || ::approvals::key(s, ev, tx)
}

/// The request to answer first in `session`.
pub fn first<'a>(s: &'a App, session: &str) -> Option<&'a Request> {
    approvals::waiting(s, session, s.directory_of(session).unwrap_or_default()).first().copied()
}

/// The request that waits in a thread, which has no text box to stand in for.
pub fn request(s: &App, p: &Pal) -> Option<El> {
    session_view::composer::request_dock(s, p)
}

/// What to say when a question waits whose every field is of a kind OpenCode's client leaves out, such as a link to open.
pub fn trouble(s: &App) -> Option<String> {
    let empty = |request: &&Request| matches!(&request.ask, Ask::Questions(Questions { questions, .. }) if questions.is_empty());
    let waits = approvals::waiting(s, s.here(), &s.writing().directory);
    let words = "An agent asks for something this app can't show, and waits. Answer it in OpenCode's own app.";
    waits.iter().any(empty).then(|| words.to_owned())
}

impl DockHost for App {
    fn dock(&self) -> &Dock {
        &self.approvals.dock
    }
    fn dock_mut(&mut self) -> &mut Dock {
        &mut self.approvals.dock
    }
    fn dock_pending(&self, id: &str) -> Vec<Pending> {
        let ours = approvals::waiting(self, id, self.directory_of(id).unwrap_or_default());
        let shown = |pending: &&Pending| ours.iter().any(|request| request.id == pending.id());
        self.agents.raw_requests().filter(shown).cloned().collect()
    }
    fn dock_parent(&self, id: &str) -> Option<String> {
        self.store.family.parent(id).map(str::to_owned)
    }
    fn dock_session_label(&self, id: &str) -> Option<String> {
        self.store.session(id).map(|session| session.title.clone())
    }
    fn dock_permission_menu(&self, id: &str, trigger: El) -> El {
        let id = id.to_owned();
        trigger
            .key(APPROVE_MENU)
            .expanded(self.projects.popup.open_at(APPROVE_MENU))
            .menu_button(APPROVE_MENU, move |s: &mut App, tx| open_approve_menu(s, &id, tx))
    }
    /// Automations aren't part of this app, and an approval for one says so instead of when it runs.
    fn dock_automation_schedule(&self, _trigger: &AutomationTrigger) -> String {
        "On a schedule set in OpenCode".into()
    }
    fn dock_reply_permission(&mut self, id: &str, decision: &str) {
        let answer = match decision {
            "once" => Answer::Once,
            "always" => Answer::Always,
            "reject" => Answer::Reject,
            other => unreachable!("OpenCode knows no decision {other}"),
        };
        approvals::give(self, id.to_owned(), answer);
    }
    fn dock_submit_form(&mut self, id: &str) {
        if !self.approvals.state.settled() {
            return;
        }
        let form = self.agents.raw_requests().find(|request| request.id() == id);
        let Some(Pending::Form { fields, .. }) = form else { return };
        let Some(answer) = self.approvals.dock.answer(id, fields) else {
            self.problem = Some("Answer the questions first.".into());
            return;
        };
        approvals::give(self, id.to_owned(), Answer::Answers(answer));
    }
    fn dock_dismiss_form(&mut self, id: &str) {
        approvals::give(self, id.to_owned(), Answer::Dismiss);
    }
    fn dock_waiting(&self, id: &str) -> bool {
        self.store.request(id).is_some()
    }
    fn dock_busy(&self, id: &str) -> bool {
        self.store.answering(id)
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
