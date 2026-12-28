//! What an agent waits for, in the place of the text box. This crate belongs to the "Approvals and questions" part of
//! docs/plan.md. The window still shows OpenCode's approvals and questions (`crates/app/src/parts/approvals.rs`), guarded
//! by the [`State`] here, and the view here is the shape that ours get.

use std::time::{Duration, Instant};

use host::{Host, Scene};
use look::{corner, size, space, text};
use rune::{El, KeyEvent, Tx, col, el, row};
use types::{Answer, Ask, Command, Request, Update, tracker};

mod scenes;

pub use scenes::scenes;

/// A click this soon after an approval appeared was meant for what stood there before it.
pub const TOO_SOON: Duration = Duration::from_millis(400);

/// What stands in the text box's place, and since when.
#[derive(Default)]
pub struct State {
    shown: Option<String>,
    since: Option<Instant>,
}

impl State {
    /// `request` stands there now, or `None`: the text box does. Returns whether that is new.
    pub fn shows(&mut self, request: Option<String>) -> bool {
        let new = request != self.shown;
        if new {
            self.shown = request;
            self.since = Some(Instant::now());
        }
        new
    }

    /// Something else is under the pointer now, so a click on its way isn't meant for it.
    pub fn moved(&mut self, request: Option<String>) {
        self.shown = request;
        self.since = Some(Instant::now());
    }

    /// Whether what stands there has been there long enough to be read before it was clicked.
    pub fn settled(&self) -> bool {
        self.since.is_none_or(|since| since.elapsed() >= TOO_SOON)
    }

    /// For tests: what stands there has been there for long.
    pub fn grow_old(&mut self) {
        self.since = Instant::now().checked_sub(TOO_SOON);
    }
}

/// The window, as this part sees it.
pub trait ApprovalsHost: Host {
    fn approvals(&self) -> &State;
    fn approvals_mut(&mut self) -> &mut State;
}

/// The requests to answer in `session`, which works in `directory`, in the order they came.
pub fn waiting<'a, H: ApprovalsHost>(s: &'a H, session: &str, directory: &str) -> Vec<&'a Request> {
    let store = s.store();
    store.requests().iter().filter(|request| store.shows(session, directory, request)).collect()
}

/// The request that stands in the text box's place in `session`. `None`: nothing waits there, so the text box is drawn.
/// It can be drawn for a thread on the display and in the chat at once, so every key in it has to name the request.
pub fn view<H: ApprovalsHost>(s: &H, session: &str, directory: &str) -> Option<El> {
    let look = s.look();
    let request = waiting(s, session, directory).first().copied()?;
    let words = rune::text(request.words()).font(text::BODY).color(look.text).wrap_anywhere();
    let answer = |key: &str, says: &str, answer: Answer| {
        let id = request.id.clone();
        look::button(look, &format!("{key}-{id}"), says)
            .on_press(move |s: &mut H, _: &mut Tx| give(s, id.clone(), answer.clone()))
    };
    let answers = match &request.ask {
        Ask::Approval(_) => {
            vec![answer("reject", "Reject", Answer::Reject), answer("once", "Allow once", Answer::Once)]
        }
        Ask::Questions(_) => vec![answer("dismiss", "Dismiss", Answer::Dismiss)],
    };
    let card = col()
        .key(format!("request-{}", request.id))
        .role("alert")
        .w_full()
        .gap(space::M)
        .padding(space::L)
        .radius(corner::ROW)
        .border(size::LINE, look.waits)
        .fill(look.raised)
        .child(words)
        .child(row().w_full().justify_end().gap(space::S).children(answers));
    Some(el().w_full().padding(space::S).fill(look.chat).child(card))
}

/// Answers `request`, unless the click came too soon to be meant for it.
pub fn give<H: ApprovalsHost>(s: &mut H, request: String, answer: Answer) {
    // The second click of a double click must not answer the request that just took the first one's place.
    if s.approvals().settled() && !s.store().answering(&request) {
        s.send(Command::Answer { request, answer });
    }
}

/// Takes in what the store doesn't keep, such as an answer that was refused.
pub fn hear<H: ApprovalsHost>(_: &mut H, _: &Update, _: &mut Tx) {}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ApprovalsHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// Runs before each frame. Returns whether something changed that is drawn.
pub fn poll<H: ApprovalsHost>(_: &mut H, _: &mut Tx) -> bool {
    false
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ApprovalsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
