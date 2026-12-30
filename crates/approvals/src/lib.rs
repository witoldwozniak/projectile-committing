//! What an agent waits for, in the place of the text box: approvals, questions, and the question about a used-up limit. This
//! crate belongs to the "Approvals and questions" part of docs/plan.md.
//!
//! A wrong click costs the most here. So what is allowed, where and for how long always stands in the card, nothing in it
//! is cut without a line that says so, and a click counts only when the card has been there for [`TOO_SOON`] and nobody
//! clicked in that time.
//!
//! Whoever shows it calls [`poll`] before each frame and draws [`view`]. There is nothing else to remember.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::Duration;

use host::{Field, Host, Insert, Place, Scene};
use look::{Ringed as _, corner, space, text};
use question::Given;
use rune::{El, KeyEvent, PresentedOutcome, PressActivation, Tx, col, row};
use rune_core::time::Instant;
use types::{Answer, Ask, Automation, Command, Fits, Questions, Refusal, Request, Ticket, Update, UsedUpBy, tracker};

mod approval;
mod card;
mod question;
mod scenes;
mod time;
mod used_up;

pub use scenes::scenes;

pub use look::motion::TOO_SOON;

/// The kind of [`Field`] that this part has.
const ANSWER: &str = "answer";
/// Seconds after the connection in which the harness has told of every question that still waits.
const ASKED_AGAIN: f64 = 10.0;

/// What stands in the text box's place, since when, and what was picked in it and not sent.
#[derive(Default)]
pub struct State {
    /// Since when each request is known that a duel holds back, and those of which the card says that it lasts.
    held: HashMap<String, Instant>,
    late: HashSet<String>,
    /// Since when the window has the focus.
    front: Option<Instant>,
    /// The sessions on screen, with what stands in the text box's place in each, and since when. Nothing can be pressed in
    /// a session that isn't here.
    places: HashMap<String, Stands>,
    /// When the last press of a button began, and whether it ended. A key has none.
    press: Option<(Instant, bool)>,
    /// By [`Request::id`].
    given: HashMap<String, Given>,
    /// What an earlier window left in the fields of questions that aren't here yet.
    left: Vec<Field>,
    /// When the harness was heard for the first time or again.
    heard: Option<f64>,
    /// By [`used_up::id`].
    plans: HashMap<String, used_up::Plan>,
    /// Sessions that were told how to go on, until the harness answered.
    going: HashMap<Ticket, String>,
    /// The long texts that don't fit, by their key, and whether the end of each is on screen.
    ends: HashMap<String, bool>,
    /// The room for what waits, by the session it stands in.
    rooms: HashMap<String, Room>,
    /// Answers on their way, until the harness took or refused them.
    sent: HashMap<Ticket, Sent>,
    /// Requests whose answer was refused. The harness needn't say that they wait again.
    refused: HashSet<String>,
    /// Requests that can't be allowed as if nothing had happened: these files were changed since the agent asked.
    outdated: HashMap<String, Outdated>,
    /// The approval that shows what "Always allow" covers, because somebody went to that button.
    always: Option<String>,
    /// The thread, or the limit, whose card somebody opened above the text box of a session.
    opened: HashMap<String, String>,
    /// Folders whose models were asked for.
    asked: HashSet<String>,
    /// Counts what changed under the pointer. See [`Stands::turn`].
    turn: u64,
    /// The turn whose frame [`poll`] waits for.
    awaited: Option<u64>,
    /// When and where the last click was, and whether it is the next one of a double click.
    clicked: Option<(Instant, [f32; 2], bool)>,
    /// Where the clock stands, in a test that moves it.
    time: Option<Instant>,
}

/// What stands in the text box's place in a session on screen.
struct Stands {
    /// From [`face`]. `None`: the text box.
    face: Option<String>,
    /// From [`used_up::terms`], when it is about a limit.
    terms: Option<u64>,
    /// The request as it was drawn. It can change: the whole call can come later than the approval.
    request: Option<Request>,
    /// [`types::Approval::fits`], found out once, because a card is drawn often.
    fits: Fits,
    /// What the approval shows to judge by, made once as well.
    evidence: Option<Rc<approval::Evidence>>,
    /// From [`State::outdated`].
    outdated: Outdated,
    /// The [`State::turn`] in which it became what it is.
    turn: u64,
    /// When the display first showed it like that. `None`: nobody has seen it yet. Finding out takes a frame, and more on
    /// a slow computer, which must not shorten the time for reading.
    since: Option<Instant>,
    /// What to say when it changed while it stood there.
    changed: Option<&'static str>,
    /// A card stood there a moment ago, and what stands there now takes no click yet: see [`after`].
    follows: bool,
}

/// What stands in a session from now on, as in [`Stands`].
struct New {
    session: String,
    face: Option<String>,
    terms: Option<u64>,
    request: Option<Request>,
    outdated: Outdated,
}

/// So far apart, two clicks are still at the same spot.
const SAME_SPOT: f32 = 8.0;
/// No two clicks come this close behind each other.
const ONE_CLICK: Duration = Duration::from_millis(10);
/// Nothing that a duel holds back should take as long as this. Then it can be refused.
const LASTS: Duration = Duration::from_secs(10);
const MORE: &str = "This request has changed: more is known now. Read it again.";
const OTHER: &str = "This request has changed: it asks for something else now. Read it again.";

/// Files that somebody changed after an agent asked to change them.
#[derive(Clone, Default, PartialEq)]
struct Outdated {
    files: Vec<String>,
    /// How often an answer was refused for that.
    times: u32,
    /// It is one file, and it was the only one the last time as well. So it is the one that changed since.
    same: bool,
}

/// An answer on its way. It keeps what was typed, because the harness can refuse it when the question is gone already.
struct Sent {
    request: String,
    typed: Option<Typed>,
    /// It didn't get through. Why comes after that, and names only the ticket.
    failed: bool,
}

/// What somebody wrote as an answer, and the session where it was asked.
#[derive(Clone)]
struct Typed {
    session: Option<String>,
    words: String,
    /// Why it goes into the text box.
    why: &'static str,
}

/// Where things were laid out, to find out whether the buttons are on screen. Usually what is above them scrolls when the
/// window gets low. When not even a line of it fits any more, the whole card scrolls, from the command down to the buttons:
/// so nobody gets to a button before the command.
#[derive(Default)]
struct Room {
    /// The top and the height of the foot of the chat.
    foot: Option<(f32, f32)>,
    /// Where the buttons end.
    buttons: Option<f32>,
    /// The height that was too little, while the whole card scrolls.
    low: Option<f32>,
}

impl State {
    /// Whether what will run is in the call that `session` shows. Not when nobody looked.
    fn fits(&self, session: &str) -> Fits {
        self.places.get(session).map_or(Fits::Unsure, |stands| stands.fits)
    }

    fn evidence(&self, session: &str) -> Option<&Rc<approval::Evidence>> {
        self.places.get(session)?.evidence.as_ref()
    }

    fn low(&self, session: &str) -> bool {
        self.rooms.get(session).is_some_and(|room| room.low.is_some())
    }

    /// Whether the end of what the buttons cover was scrolled to, in the card about `request` in `session`.
    fn covers_read(&self, session: &str, request: &str) -> bool {
        // When the whole card scrolls, its own end counts: the buttons come after what they cover.
        let key = if self.low(session) { format!("all-in-{session}") } else { format!("covers-{request}") };
        self.ends.get(&key) != Some(&false)
    }

    fn room(&mut self, session: &str) -> &mut Room {
        self.rooms.entry(session.to_owned()).or_default()
    }

    /// Whether what stands in `session` has been there long enough to be read before it was clicked. Never when
    /// [`poll`] wasn't told that `session` is on screen.
    pub fn settled_in(&self, session: &str) -> bool {
        self.places.get(session).and_then(|stands| stands.since).is_some_and(|since| self.old(since))
    }

    /// Whether a duel has held the request back for so long that something may be wrong.
    fn lasts(&self, request: &str) -> bool {
        self.held.get(request).is_some_and(|since| self.now() >= *since + LASTS)
    }

    fn now(&self) -> Instant {
        self.time.unwrap_or_else(Instant::now)
    }

    fn old(&self, since: Instant) -> bool {
        self.now() >= since + TOO_SOON
    }

    /// Somebody clicked, or pressed a key on what stands in `session`. When that came too soon to be meant for it, the time for
    /// reading begins anew: whoever goes on clicking while one card follows another reads none of them.
    fn hurried(&mut self, session: &str) {
        let now = self.now();
        // Before the first frame with it there is nothing to begin anew.
        if let Some(since) = self.places.get_mut(session).and_then(|stands| stands.since.as_mut()) {
            let stood = now.saturating_duration_since(*since);
            look::motion::press_counts(since, now, stood);
        }
    }

    /// Somebody clicked at `at` in the window.
    fn clicks(&mut self, session: &str, at: [f32; 2]) {
        let now = self.now();
        let near = |[x, y]: [f32; 2]| (x - at[0]).abs() <= SAME_SPOT && (y - at[1]).abs() <= SAME_SPOT;
        let again = self.clicked.filter(|(_, there, _)| near(*there)).is_some_and(|(when, _, again)| {
            // Each chat on screen hears of the same click.
            let same = now.saturating_duration_since(when) < ONE_CLICK;
            if same { again } else { now < when + TOO_SOON }
        });
        self.clicked = Some((now, at, again));
        self.hurried(session);
    }

    /// The place of `session` has this top and height in the window. Its card stands at its end. When that moves, because
    /// something below it came, went or got another height, a click that was meant for what lay there could hit the card. So the
    /// time begins anew.
    fn lies(&mut self, session: &str, (top, height): (f32, f32)) {
        let before = self.room(session).foot.replace((top, height));
        let moved = before.is_some_and(|(y, h)| (y + h - top - height).abs() > 1.0);
        let now = self.now();
        if let Some(since) = self.places.get_mut(session).and_then(|stands| stands.since.as_mut()).filter(|_| moved) {
            *since = now;
        }
    }

    /// Nobody has read what stands there, as far as is known.
    fn unread(&mut self) {
        self.turn += 1;
        self.places.values_mut().for_each(|stands| (stands.turn, stands.since) = (self.turn, None));
    }

    /// The display shows what stands there since `turn`.
    fn shown(&mut self, turn: u64) {
        let now = self.now();
        let seen = self.places.values_mut().filter(|stands| stands.turn <= turn && stands.since.is_none());
        seen.for_each(|stands| stands.since = Some(now));
    }

    /// The window has the focus now, or lost it. What stands there may have changed since the person last looked.
    fn focus(&mut self, focused: bool) {
        if focused != self.front.is_some() {
            self.front = focused.then(|| self.now());
            self.unread();
        }
    }

    /// For tests: the clock stands still from now on, and what stands there has been on the display for `time`.
    pub fn shown_for(&mut self, time: Duration) {
        let now = self.now();
        let since = Some(now.checked_sub(time).expect("the clock is older than that"));
        self.time = Some(now);
        self.front = self.front.and(since);
        self.places.values_mut().for_each(|stands| stands.since = since);
    }

    /// For tests: moves the clock that [`Self::shown_for`] stopped.
    pub fn pass(&mut self, time: Duration) {
        self.time = Some(self.time.expect("the clock was stopped") + time);
    }

    fn choice(&mut self, request: &str, question: &str) -> Option<&mut question::Choice> {
        self.given.get_mut(request)?.choice_mut(question)
    }

    fn goes_on(&self, session: &str) -> bool {
        self.going.values().any(|going| going == session)
    }
}

/// The window, as this part sees it.
pub trait ApprovalsHost: Host {
    fn approvals(&self) -> &State;
    fn approvals_mut(&mut self) -> &mut State;
    /// Whether `request` doesn't stand in the chat of `session`, although it would, because another chat that is nearer to
    /// whoever asks is on screen beside it.
    fn stands_elsewhere(&self, _session: &str, _request: &Request) -> bool {
        false
    }
    /// Whether `session` has a text box. A thread has one only while it asks the user something.
    fn has_text_box(&self, session: &str) -> bool {
        self.store().family.parent(session).is_none()
    }
    /// The user typed while a card had the keyboard in the place of the text box of `session`. They were in the middle of a
    /// message, so that goes on. Returns whether the key did something there.
    fn typed(&mut self, _session: &str, _ev: &KeyEvent) -> bool {
        false
    }
}

/// Names the place above the text box of `session` where what a thread waits for stands, once somebody opened it. In
/// [`State::places`] it is one like the text box's own, which has the name of the session.
fn above(session: &str) -> String {
    format!("{session}{ABOVE}")
}

const ABOVE: &str = "+threads";

/// The session of a place, and whether it is the one above the text box.
fn session_of(place: &str) -> (&str, bool) {
    place.strip_suffix(ABOVE).map_or((place, false), |session| (session, true))
}

/// All requests that can be answered in `session`, which works in `directory`: its own and those of its threads, in the order
/// they came.
pub fn all<'a, H: ApprovalsHost>(s: &'a H, session: &str, directory: &str) -> Vec<&'a Request> {
    let store = s.store();
    let here = |request: &&Request| store.shows(session, directory, request) && !s.stands_elsewhere(session, request);
    store.requests().iter().filter(here).collect()
}

/// Whoever waits: a thread, or a tool that belongs to no conversation.
fn who(request: &Request) -> &str {
    request.session.as_deref().unwrap_or_default()
}

/// The requests to answer in `place`, in the order they came. Only those of the session itself take the text box's place.
/// Above it stand those of the thread that was opened there. The one that stands there already stays first: an older one can
/// come back from another chat, and takes no card away from whoever reads or answers it.
pub fn waiting<'a, H: ApprovalsHost>(s: &'a H, place: &str, directory: &str) -> Vec<&'a Request> {
    let (session, is_above) = session_of(place);
    let opened = s.approvals().opened.get(session);
    let mut waiting = all(s, session, directory);
    waiting.retain(|request| match is_above {
        true => who(request) != session && opened.is_some_and(|opened| opened == who(request)),
        false => who(request) == session,
    });
    let stands = s.approvals().places.get(place).and_then(|stands| stands.request.as_ref());
    if let Some(at) = stands.and_then(|stands| waiting.iter().position(|request| request.id == stands.id)) {
        waiting[..=at].rotate_right(1);
    }
    waiting
}

/// The limits that stopped `session` or a thread that it started.
fn all_used_up<'a, H: ApprovalsHost>(s: &'a H, session: &str) -> Vec<UsedUpBy<'a>> {
    let store = s.store();
    let mut found = store.used_up();
    found.retain(|by| by.sessions.iter().any(|stopped| store.family.descends(&stopped.id, session)));
    found
}

/// Whether the card about a limit stands in the text box's place in `session`: when it stopped that one itself, until the person
/// says "Not now".
fn takes_the_place<H: ApprovalsHost>(s: &H, session: &str, by: &UsedUpBy) -> bool {
    let later = s.approvals().plans.get(&used_up::id(by.used_up)).is_some_and(|plan| plan.later.contains(session));
    !later && by.sessions.iter().any(|stopped| stopped.id == session)
}

fn has_reset<H: ApprovalsHost>(s: &H, by: &UsedUpBy) -> bool {
    matches!(used_up::renews(s, by), used_up::Renews::Did(_))
}

/// Those of them that stand in `place`, as for [`waiting`].
fn used_up<'a, H: ApprovalsHost>(s: &'a H, place: &str) -> Vec<UsedUpBy<'a>> {
    let (session, is_above) = session_of(place);
    let opened = s.approvals().opened.get(session);
    let mut found = all_used_up(s, session);
    found.retain(|by| {
        let own = takes_the_place(s, session, by);
        if is_above { !own && opened.is_some_and(|opened| *opened == used_up::id(by.used_up)) } else { own }
    });
    found
}

/// Names what stands in the text box's place in `session`. `None`: the text box does. When the name changes, something else
/// is under the pointer.
pub fn face<H: ApprovalsHost>(s: &H, session: &str, directory: &str) -> Option<String> {
    let first = waiting(s, session, directory).first().map(|request| request.id.clone());
    first.or_else(|| used_up(s, session).first().map(named))
}

/// Names a limit with the threads that it stopped: one that joins changes what the button does.
fn named(by: &UsedUpBy) -> String {
    let sessions = by.sessions.iter().map(|session| &*session.id);
    [&*used_up::id(by.used_up)].into_iter().chain(sessions).collect::<Vec<_>>().join(" ")
}

/// Whether Rune's path of an element leads to a card, or to something on one.
pub fn is_card(path: &str) -> bool {
    card::leads_here(path)
}

/// The key of the field for an answer in one's own words that Rune's path `path` leads into. It is the same in whichever
/// chat the question stands.
pub fn answer_field(path: &str) -> Option<String> {
    question::field_at(path)
}

/// No field for an answer takes the keyboard when it is drawn again, but the one that Rune's path `path` leads into.
pub fn unfocus_answers<H: ApprovalsHost>(s: &mut H, path: &str) {
    let field = answer_field(path);
    for (request, given) in &mut s.approvals_mut().given {
        given.unfocus(|question| field.as_ref() != Some(&question::field_key(request, question)));
    }
}

/// Lets a key that writes words go on in the answer that Rune's path `path` led to, while its field moves to another chat and
/// nothing has the keyboard. Returns whether the question still waits for it.
pub fn write_on<H: ApprovalsHost>(s: &mut H, path: &str, ev: &KeyEvent) -> bool {
    let Some(field) = answer_field(path) else { return false };
    let asked = s.store().requests().iter().find_map(|request| {
        let is = |question: &&types::Question| question::field_key(&request.id, &question.key) == field;
        let questions = questions_of(request);
        let question = questions.questions.iter().find(is)?;
        Some((request.id.clone(), question.key.clone(), question.kind))
    });
    let Some((request, question, kind)) = asked.filter(|(request, ..)| !on_its_way(s, request)) else { return false };
    s.approvals_mut().choice(&request, &question).is_some_and(|given| {
        given.key(ev, kind);
        true
    })
}

/// What can be written in the card about `request`.
fn questions_of(request: &Request) -> Cow<'_, Questions> {
    match &request.ask {
        Ask::Questions(questions) => Cow::Borrowed(questions),
        Ask::Approval(_) => Cow::Owned(question::instead()),
    }
}

/// The key of the card that stands there, to give it the keyboard.
pub fn card<H: ApprovalsHost>(s: &H, session: &str, directory: &str) -> Option<String> {
    let first = waiting(s, session, directory).first().map(|request| request.id.clone());
    let id = first.or_else(|| used_up(s, session).first().map(|by| used_up::id(by.used_up)))?;
    Some(card::key(&id))
}

/// What the threads of `session` wait for, to be drawn above its text box: a line for each, which opens what it waits for. A
/// thread never takes the text box away, because somebody may be writing in it.
pub fn threads<H: ApprovalsHost>(s: &H, session: &str, directory: &str) -> Option<El> {
    let look = s.look();
    let requests = all(s, session, directory);
    let requests: Vec<&Request> = requests.into_iter().filter(|request| who(request) != session).collect();
    let mut threads: Vec<&str> = Vec::new();
    for request in &requests {
        if !threads.contains(&who(request)) {
            threads.push(who(request));
        }
    }
    let opened = s.approvals().opened.get(session).map(String::as_str);
    let mut lines = Vec::new();
    for thread in threads {
        let mut its = requests.iter().filter(|request| who(request) == thread);
        let first = its.next().expect("it has one");
        let name = if thread.is_empty() { "A tool".to_owned() } else { format!("# {}", s.name(thread)) };
        lines.push((thread.to_owned(), name, first.words(), its.count()));
    }
    for by in all_used_up(s, session) {
        if !takes_the_place(s, session, &by) {
            let words = match by.sessions.len() {
                1 if has_reset(s, &by) => "stopped by a limit that has reset, and can continue now".to_owned(),
                count if has_reset(s, &by) => {
                    format!("and {} more stopped by a limit that has reset, and can continue now", count - 1)
                }
                1 => "stopped, because a limit is used up".to_owned(),
                count => format!("and {} more stopped, because a limit is used up", count - 1),
            };
            let is_own = by.sessions.iter().any(|stopped| stopped.id == session);
            let name = if is_own { session } else { &by.sessions[0].id };
            lines.push((used_up::id(by.used_up), format!("# {}", s.name(name)), words, 0));
        }
    }
    if lines.is_empty() {
        return None;
    }
    let count = lines.len();
    let line = |(whose, name, words, more): (String, String, String, usize)| {
        let is_open = opened == Some(&*whose);
        let chat = session.to_owned();
        let key = format!("thread-waits-{session}-{whose}");
        let words = card::plain(&words).replace('\n', " ");
        let about = format!("{} {words}", card::plain(&name));
        let name = rune::text(card::plain(&name)).font(text::NAME).color(look.text).truncate().shrink().min_w(48.0);
        // In a narrow place the name matters more: who waits, before for what.
        let words = rune::text(words).font(text::BODY).color(look.muted).truncate().shrink_by(100.0).min_w(0.0);
        let more = (more > 0)
            .then(|| rune::text(format!("{more} more")).font(text::SMALL).color(look.waits).nowrap().shrink_by(0.0));
        let does = rune::text(if is_open { "Hide" } else { "Look" });
        let does = does.font(text::SMALL).color(look.link).nowrap().shrink_by(0.0);
        row()
            .key(key)
            .role("button")
            .label(about)
            .expanded(is_open)
            .focusable(true)
            .ring(look)
            .w_full()
            .min_h(look.row)
            .shrink_by(0.0)
            .items_center()
            .gap(space::S)
            .px(space::M)
            .radius(corner::ROW)
            .hover(look.hover)
            // Whoever writes in the text box below it goes on there.
            .preserve_focus_on_press(true)
            .on_press(move |s: &mut H, _: &mut Tx| {
                let State { opened, places, .. } = s.approvals_mut();
                match opened.get(&chat) == Some(&whose) {
                    // Nothing took them by surprise, so what is there next takes a click at once.
                    true => _ = (opened.remove(&chat), places.remove(&above(&chat))),
                    false => _ = opened.insert(chat.clone(), whose.clone()),
                }
            })
            .child(card::waits(look, &format!("{session}-{count}")))
            .child(name)
            // Open, the card says it.
            .children((!is_open).then_some(words))
            .child(rune::spacer())
            .children(more)
            .child(does)
    };
    let lines = col().w_full().shrink_by(0.0).children(lines.into_iter().map(line));
    let lines = lines.max_h(LINES * look.row).scroll(rune::ScrollSpec::default()).key(format!("threads-of-{session}"));
    let card = opened.and_then(|_| view(s, &above(session), directory));
    let all = col().w_full().min_h(0.0).shrink().fill(look.chat);
    Some(all.child(col().w_full().shrink_by(0.0).px(space::S).child(lines)).children(card))
}

/// So many threads that wait are in sight at once.
const LINES: f32 = 3.5;

/// Whether a card stands in the text box's place in `session`, or did a moment ago. Then nothing around it may glide: a button
/// must not pass under the pointer on its way.
pub fn holds_still<H: ApprovalsHost>(s: &H, session: &str) -> bool {
    s.approvals().places.get(session).is_some_and(|stands| stands.face.is_some() || stands.follows)
}

/// `foot` as it stands in `session` where no card stands, such as the text box. When it takes the place of a card, the second
/// click of a double click on that card would hit it, for example the button that lets the agent do everything. So it stands in
/// its place at once, instead of gliding there under the pointer, and none of its buttons takes a click for [`TOO_SOON`]. A click
/// that begins there only brings the keyboard, which `focus` does: somebody wants to write. The keyboard works all the time.
pub fn after<H: ApprovalsHost>(s: &H, session: &str, foot: El, focus: fn(&mut H, &str, &mut Tx)) -> El {
    let place = col().key(format!("in-place-{session}")).w_full().min_h(0.0).shrink().child(foot);
    // Only together with what is around it: inside of something that glides, it would jump away and glide back.
    let place = if holds_still(s, session) { place.instant_changes() } else { place };
    let covers = |place: &str| s.approvals().places.get(place).is_some_and(|stands| stands.follows);
    // The card of a thread stood right above it, and messages move there.
    let above = above(session);
    let stood = s.approvals().rooms.get(&above).and_then(|room| room.foot).filter(|_| covers(&above));
    let moved = stood.map(|(_, high)| cover::<H>(&above, |_, _, _| ()).absolute(0.0, -high).h(high));
    let here = covers(session).then(|| cover::<H>(session, focus).absolute(0.0, 0.0).h_full());
    place.children(moved).children(here)
}

/// Lies over what took the place of the card in `place`, and takes the clicks.
fn cover<H: ApprovalsHost>(place: &str, focus: fn(&mut H, &str, &mut Tx)) -> El {
    let (clicked, pressed) = (place.to_owned(), place.to_owned());
    let cover = rune::el().key(format!("cover-{place}")).w_full().a11y_hidden().preserve_focus_on_press(true);
    let cover = cover.on_any_press(move |s: &mut H, _, ev, _| {
        s.approvals_mut().clicks(&clicked, [ev.window_x, ev.window_y]);
    });
    cover.on_press(move |s: &mut H, tx: &mut Tx| {
        // It asks for the frame again that shows what stands there, when that one got lost.
        meant(s, &pressed, tx);
        // Rune counts anew when something else lies under the pointer.
        if !s.approvals().clicked.is_some_and(|(.., again)| again) {
            focus(s, &pressed, tx);
        }
    })
}

/// What stands in the text box's place in `session`. `None`: nothing waits there, so the text box is drawn. It can be drawn
/// for a thread on the display and in the chat at once.
pub fn view<H: ApprovalsHost>(s: &H, session: &str, directory: &str) -> Option<El> {
    let look = s.look();
    let requests = waiting(s, session, directory);
    let limits = used_up(s, session);
    let card = match (requests.first(), limits.first()) {
        (Some(request), _) => match &request.ask {
            Ask::Approval(approval) => approval::view(s, session, request, approval),
            Ask::Questions(questions) => question::view(s, session, request, questions),
        },
        (None, Some(by)) => used_up::view(s, session, by),
        (None, None) => return None,
    };
    let after = requests.get(1).map(|next| {
        let who = next.session.as_deref().map_or_else(|| "a tool".to_owned(), |asker| s.name(asker));
        format!("Next, {who}: {}", next.words())
    });
    let after = after.or_else(|| {
        limits.get(usize::from(requests.is_empty())).map(|by| {
            let what = if has_reset(s, by) { "has reset" } else { "is used up" };
            format!("Next: a limit {what}")
        })
    });
    let more = requests.len() + limits.len() - 1;
    let line = after.map(|next| {
        let count = rune::text(format!("{more} more")).font(text::SMALL).color(look.waits).nowrap().shrink_by(0.0);
        let next = rune::text(card::plain(&next).replace('\n', " ")).font(text::SMALL).color(look.muted);
        let next = next.truncate().shrink().min_w(0.0);
        row().w_full().shrink_by(0.0).gap(space::S).px(space::M).child(count).child(next)
    });
    // One card is higher than the next. The buttons must not glide from the one place to the other under the pointer.
    let foot = col().key(format!("waits-in-{session}")).instant_changes().w_full().min_h(0.0).shrink().fill(look.chat);
    let place = session.to_owned();
    let foot = foot.on_layout(move |s: &mut H, [_, y, _, h]| s.approvals_mut().lies(&place, (y, h)));
    let (clicked, pressed) = (session.to_owned(), session.to_owned());
    // Any click in the window counts as one, also beside the buttons.
    let foot = foot.on_any_press(move |s: &mut H, _, ev, _| {
        s.approvals_mut().clicks(&clicked, [ev.window_x, ev.window_y]);
    });
    let foot = foot.on_key_preview(move |s: &mut H, _, _: &mut Tx| {
        s.approvals_mut().hurried(&pressed);
        false
    });
    if !s.approvals().low(session) {
        return Some(foot.gap(space::XS).padding(space::S).children(line).child(card));
    }
    let key = format!("all-in-{session}");
    let end = s.approvals().ends.get(&key).is_none_or(|end| *end);
    let all = col().w_full().shrink_by(0.0).gap(space::XS).padding(space::S).children(line).child(card);
    let area = col().key(key.clone()).w_full().min_h(0.0).shrink().scroll(rune::ScrollSpec::default());
    let area = area.on_at_bottom(card::at_bottom::<H>(key)).child(all);
    let more = card::more(look, end, if end { "The end" } else { "More below, the buttons are at the end" }, "");
    Some(foot.child(area).child(col().w_full().shrink_by(0.0).px(space::M).child(more)))
}

/// The agent that asks, by the name that stands above its messages.
fn asker<H: ApprovalsHost>(s: &H, request: &Request) -> String {
    let Some(asker) = request.session.as_deref() else { return "A tool".to_owned() };
    let agent = s.store().session(asker).and_then(|session| session.agent.as_deref());
    agent.map_or_else(|| "The agent".to_owned(), |agent| s.store().agent_name(asker, agent))
}

/// Who asks, and for what kind of thing.
fn asks<H: ApprovalsHost>(s: &H, session: &str, request: &Request, verb: &str, what: Option<El>) -> El {
    let look = s.look();
    let name = asker(s, request);
    // A thread's request also stands in the conversation that started it.
    let thread = request.session.as_deref().filter(|asker| *asker != session);
    let thread = thread.map(|thread| card::words(look, format!("in # {}", card::name(&s.name(thread)))).shrink());
    let color = look.tint(&name).name;
    let name = card::title(look, card::name(&name)).color(color);
    row()
        .w_full()
        .shrink_by(0.0)
        .items_center()
        .flex_wrap()
        .gap(space::S)
        .child(card::waits(look, &request.id))
        .child(name.shrink())
        .children(thread)
        .child(card::words(look, verb).shrink())
        .children(what)
}

/// Whether an answer to `request` is on its way, also before the harness has said so.
fn on_its_way<H: ApprovalsHost>(s: &H, request: &str) -> bool {
    let state = s.approvals();
    let sent = state.sent.values().any(|sent| sent.request == request && !sent.failed);
    sent || (s.store().answering(request) && !state.refused.contains(request))
}

/// Whether the buttons about `request` in `session` can be used.
fn usable<H: ApprovalsHost>(s: &H, session: &str, request: &str) -> bool {
    s.approvals().places.contains_key(session) && !on_its_way(s, request)
}

/// Whether a click in what waits in `session` was meant for it.
fn meant<H: ApprovalsHost>(s: &mut H, session: &str, tx: &mut Tx) -> bool {
    // It only brought the window to the front, and nobody could read the card before. Linux and browsers can't tell: there
    // the first click since then is "unknown", however long ago that was, so the time decides.
    let only_front = match tx.press_activation() {
        Some(PressActivation::Activating) => true,
        Some(PressActivation::Unknown) => s.approvals().front.is_none_or(|since| !s.approvals().old(since)),
        Some(PressActivation::Ordinary) | None => false,
    };
    if only_front {
        s.approvals_mut().unread();
        await_frame(s, tx);
        return false;
    }
    // The second click of a double click must not answer the request that just took the first one's place, and neither must
    // a button that was held down while the card changed.
    let began = s.approvals_mut().press.take();
    let state = s.approvals();
    let Some(since) = state.places.get(session).and_then(|stands| stands.since) else {
        // The frame that shows it may have got lost, so another is asked for.
        s.approvals_mut().awaited = None;
        await_frame(s, tx);
        return false;
    };
    state.old(since) && began.is_none_or(|(began, _)| began >= since + TOO_SOON)
}

/// Shows what "Always allow" of `request` covers, or hides it again. The buttons do something else then, so they have to be
/// read anew.
fn open_always<H: ApprovalsHost>(s: &mut H, session: &str, request: &str, open: bool, tx: &mut Tx) {
    if !meant(s, session, tx) {
        return;
    }
    let state = s.approvals_mut();
    state.always = open.then(|| request.to_owned());
    // Where it was scrolled to before says nothing.
    state.ends.remove(&format!("covers-{request}"));
    state.unread();
    await_frame(s, tx);
}

/// Lets what took the place of a card be clicked once it has been there for [`TOO_SOON`]. Returns whether there was any.
fn uncover(state: &mut State, tx: &mut Tx) -> bool {
    let now = state.now();
    let mut uncovered = false;
    for stands in state.places.values_mut().filter(|stands| stands.follows) {
        let left = stands.since.map_or(TOO_SOON, |since| (since + TOO_SOON).saturating_duration_since(now));
        if left.is_zero() {
            (stands.follows, uncovered) = (false, true);
        } else {
            tx.wake_after(left);
        }
    }
    uncovered
}

/// Escape goes back from what "Always allow" of `request` covers.
fn close_always<H: ApprovalsHost>(s: &mut H, request: &str, tx: &mut Tx) {
    s.approvals_mut().always.take_if(|open| open == request);
    s.approvals_mut().unread();
    await_frame(s, tx);
}

/// Asks to be told when the display shows what is new. Returns whether it had to.
fn await_frame<H: ApprovalsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let state = s.approvals_mut();
    let turn = state.turn;
    if state.awaited == Some(turn) || state.places.values().all(|stands| stands.since.is_some()) {
        return false;
    }
    state.awaited = Some(turn);
    tx.after_presented(move |s: &mut H, outcome, _| {
        match outcome {
            PresentedOutcome::Presented(_) => s.approvals_mut().shown(turn),
            // The window went away. The focus, or a click, asks again: by itself this could go round in a covered window.
            PresentedOutcome::Discarded => {}
        }
    });
    true
}

/// What an approval would allow. The rest of it only explains that.
fn allows(request: &Request) -> Option<(&[String], &[String], Option<&Automation>)> {
    match &request.ask {
        Ask::Approval(approval) => Some((&approval.resources, &approval.always, approval.automation.as_ref())),
        Ask::Questions(_) => None,
    }
}

/// Answers `request`, which stands in `session`, unless the click wasn't meant for it.
pub fn give<H: ApprovalsHost>(s: &mut H, session: &str, request: &str, answer: Answer, tx: &mut Tx) {
    // Only what stood there can be answered, and not what it became since the last frame.
    let drawn = s.approvals().places.get(session).and_then(|stands| stands.request.as_ref());
    let same = drawn.is_some_and(|drawn| drawn.id == request && s.store().request(request) == Some(drawn));
    if !meant(s, session, tx) || !same || on_its_way(s, request) {
        return;
    }
    // Whoever doesn't want to answer lets go of what they typed.
    s.approvals_mut().refused.remove(request);
    let mut typed = if answer == Answer::Dismiss { None } else { typed(s, request) };
    let answer = match (answer, &typed) {
        // As it stands there now, also when the last letter came after the button was drawn.
        (Answer::Reject, Some(typed)) => Answer::RejectWith(typed.words.clone()),
        // The agent hears why it has to redo it, and what they want.
        (Answer::RejectWith(why), Some(typed)) => Answer::RejectWith(format!("{why}\n{}", typed.words)),
        (answer, _) => answer,
    };
    if matches!(answer, Answer::Once | Answer::Always | Answer::Anyway)
        && let Some(typed) = typed.take()
    {
        s.approvals_mut().given.remove(request);
        give_back(s, Typed { why: ALLOWED, ..typed }, tx);
    }
    let ticket = s.send(Command::Answer { request: request.to_owned(), answer });
    let waits: HashSet<String> = s.store().requests().iter().map(|request| request.id.clone()).collect();
    let sent = &mut s.approvals_mut().sent;
    // The harness needn't say that it took an answer.
    sent.retain(|_, sent| waits.contains(&sent.request));
    sent.insert(ticket, Sent { request: request.to_owned(), typed, failed: false });
}

/// What is written for questions and went nowhere yet, for the next window.
pub fn fields(state: &State) -> Vec<Field> {
    let of = |(request, given): (&String, &Given)| -> Vec<Field> {
        let session = given.session.as_deref().unwrap_or_default();
        given.written().filter_map(|(key, words)| Field::new(&[ANSWER, session, request, key], words)).collect()
    };
    state.given.iter().flat_map(of).chain(state.left.iter().cloned()).collect()
}

/// Takes what an earlier window left. It goes into its field as soon as the harness tells of the question. `Err`: this part
/// has no such field.
pub fn take_field(state: &mut State, field: Field) -> Result<(), String> {
    if !matches!(field.of()[..], [ANSWER, _, _, _]) {
        return Err(format!("nobody knows the field {:?}", field.of));
    }
    state.left.push(field);
    Ok(())
}

/// Puts what an earlier window left into the fields of the questions that are here. When a question still isn't here after
/// [`ASKED_AGAIN`], it is gone, and the words go into the text box as they do when that happens in front of the person.
fn hand_out<H: ApprovalsHost>(s: &mut H, tx: &mut Tx) {
    if s.approvals().left.is_empty() {
        return;
    }
    let asked: HashMap<String, Questions> =
        s.store().requests().iter().map(|request| (request.id.clone(), questions_of(request).into_owned())).collect();
    let state = s.approvals_mut();
    let mut left = Vec::new();
    for field in std::mem::take(&mut state.left) {
        let [_, _, request, key] = field.of()[..] else { unreachable!("take_field looked") };
        let question = asked.get(request).and_then(|all| all.questions.iter().find(|question| question.key == key));
        match question.zip(state.given.get_mut(request)) {
            Some((question, given)) => {
                let there = given.written().find(|(known, _)| *known == key).map_or("", |(_, there)| there);
                let words = field.before(there);
                given.write(question, &words);
            }
            None => left.push(field),
        }
    }
    state.left = left;
    let (clock, Some(heard)) = (s.clock(), s.approvals().heard) else { return };
    if clock < heard + ASKED_AGAIN {
        return tx.wake_after(Duration::from_secs_f64(heard + ASKED_AGAIN - clock));
    }
    let gone = |field: &Field| {
        let session = Some(field.of[1].clone()).filter(|session| !session.is_empty());
        text_box_of(s, session.as_deref()).map(|root| (root, session))
    };
    // Where nobody sees them yet, they wait.
    let (gone, left): (Vec<_>, Vec<_>) = s.approvals().left.iter().cloned().partition(|field| gone(field).is_some());
    s.approvals_mut().left = left;
    let mut all: Vec<Typed> = Vec::new();
    for field in gone {
        let session = Some(field.of[1].clone()).filter(|session| !session.is_empty());
        let why = if field.of[3] == question::INSTEAD { REQUEST } else { QUESTION };
        match all.iter_mut().find(|typed| typed.session == session && typed.why == why) {
            Some(typed) => typed.words = format!("{}\n{}", typed.words, field.words),
            None => all.push(Typed { session, words: field.words, why }),
        }
    }
    all.into_iter().for_each(|typed| give_back(s, typed, tx));
}

/// What was typed for the questions of `request`, also when another answer is picked now.
fn typed<H: ApprovalsHost>(s: &H, request: &str) -> Option<Typed> {
    let given = s.approvals().given.get(request)?;
    let why = if given.is_for(&question::instead()) { REQUEST } else { QUESTION };
    Some(Typed { session: given.session.clone(), words: given.typed()?, why })
}

const QUESTION: &str =
    "The question is gone. It was answered in another window or on the phone, or the agent no longer waits for it.";
const REQUEST: &str =
    "The request is gone. It was answered in another window or on the phone, or the agent no longer waits for it.";
/// They wrote what to do instead, and then allowed it all the same.
const ALLOWED: &str = "You allowed it.";

/// The session that is open.
fn here<H: ApprovalsHost>(s: &H) -> Option<String> {
    match s.place() {
        Place::Session(here) => Some(here),
        _ => None,
    }
}

/// The session whose text box takes the words that were meant for one that asked, if it has one by now. A thread seldom has a
/// text box, and its conversation has one only when it was opened.
fn text_box_of<H: ApprovalsHost>(s: &H, session: Option<&str>) -> Option<String> {
    let here = here(s);
    let session = session.or(here.as_deref())?;
    let own = s.has_text_box(session) && s.draft(session).is_some();
    let root = if own { session } else { s.store().root(session) };
    (here.as_deref() == Some(root) || s.draft(root).is_some()).then(|| root.to_owned())
}

/// Puts what was typed for a question that is gone into the text box, and says so. `dev/whole.ts` looks for these words, to
/// see that nobody reads them after an answer that was taken.
fn give_back<H: ApprovalsHost>(s: &mut H, typed: Typed, tx: &mut Tx) {
    let Typed { session, words, why } = typed;
    let here = here(s);
    match text_box_of(s, session.as_deref()) {
        Some(root) => {
            s.insert(&root, Insert::Text(words), tx);
            let whose = if here.as_ref() == Some(&root) { "the text box" } else { "the text box of its channel" };
            s.say(format!("{why} What you wrote is in {whose}."));
        }
        None => {
            s.say(format!("{why} You wrote: {words}"));
        }
    }
}

/// Whether the card says what `update` says, so that the window needn't. Ask before [`hear`].
pub fn shows_itself<H: ApprovalsHost>(s: &H, update: &Update) -> bool {
    let sent = |ticket: &Ticket| s.approvals().sent.contains_key(ticket);
    matches!(update, Update::Refused { ticket, why: Refusal::Outdated { .. } } if sent(ticket))
}

/// Takes in what the store doesn't keep, such as an answer that was refused.
pub fn hear<H: ApprovalsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    match update {
        Update::Connected => s.approvals_mut().heard = Some(s.clock()),
        // An answer that got through stays in `sent`: only then is it known to be ours when the request is over, which the
        // harness says after this.
        Update::Done(ticket) => _ = s.approvals_mut().going.remove(ticket),
        // The window says why. An approval that still waits can be answered again, and so can a question.
        Update::Refused { ticket, why } => {
            s.approvals_mut().going.remove(ticket);
            let sent = s.approvals_mut().sent.remove(ticket);
            if let (Some(sent), Refusal::Outdated { files, .. }) = (&sent, why) {
                let outdated = s.approvals_mut().outdated.entry(sent.request.clone()).or_default();
                // Also when the names are the same: the harness counts what is in the files now as told.
                let same = files.len() == 1 && outdated.files == *files;
                *outdated = Outdated { files: files.clone(), times: outdated.times + 1, same };
            }
            s.approvals_mut().refused.extend(sent.iter().map(|sent| sent.request.clone()));
            let gone = sent.filter(|sent| s.store().request(&sent.request).is_none());
            if let Some(typed) = gone.and_then(|sent| sent.typed) {
                give_back(s, typed, tx);
            }
        }
        // It didn't get through, so what was typed is only in the card again.
        Update::Answering { request, sent: false } => {
            let sent = s.approvals_mut().sent.values_mut().filter(|sent| sent.request == *request);
            sent.for_each(|sent| (sent.failed, sent.typed) = (true, None));
        }
        Update::Answered(request) => {
            let ours = s.approvals().sent.values().any(|sent| sent.request == *request && !sent.failed);
            if let Some(typed) = typed(s, request).filter(|_| !ours) {
                give_back(s, typed, tx);
            }
            s.approvals_mut().given.remove(request);
        }
        _ => {}
    }
}

/// Takes in what the tracker says about a change of this part. New records are in the store already.
pub fn hear_tracker<H: ApprovalsHost>(_: &mut H, _: &tracker::Update, _: &mut Tx) {}

/// What [`poll`] has to know of the window.
#[derive(Default)]
pub struct OnScreen {
    /// The sessions whose chat is on screen, each with the folder it works in. Empty on a page without one.
    pub sessions: Vec<(String, String)>,
    /// Whether the window has the focus.
    pub focused: bool,
}

/// What [`poll`] found.
#[derive(Default)]
pub struct Polled {
    /// Something changed that is drawn.
    pub changed: bool,
    /// The sessions on screen where a card came, went or made way for another.
    pub swapped: Vec<String>,
}

/// Runs before each frame. Without it no button of a card can be pressed: a click counts only when the card has been on
/// screen for [`TOO_SOON`] in a window with the focus, and this is how that is known.
pub fn poll<H: ApprovalsHost>(s: &mut H, on_screen: OnScreen, tx: &mut Tx) -> Polled {
    let OnScreen { sessions, focused } = on_screen;
    s.approvals_mut().focus(focused);
    // A press that ended without a click isn't one that a key goes on with.
    let state = s.approvals_mut();
    state.press = state.press.filter(|(_, ended)| !ended);
    let folded = fold(s);
    let above = sessions.iter().map(|(session, directory)| (above(session), directory.clone())).collect::<Vec<_>>();
    let (changed, mut swapped) = places(s, sessions.into_iter().chain(above).collect());
    // The keyboard stays with the text box, whatever stands above it.
    swapped.retain(|place| !session_of(place).1);
    let changed = changed | folded;
    let changed = rooms(s.approvals_mut()) | changed | await_frame(s, tx);
    let uncovered = uncover(s.approvals_mut(), tx);
    if changed {
        // So that a card that comes by itself fades in.
        tx.animated();
    }
    keep_answers(s);
    wake_at_reset(s, tx);
    hand_out(s, tx);
    ask_for_models(s);
    let changed = look_at_held(s, tx) | changed | uncovered;
    Polled { changed, swapped }
}

/// Opens `request`, of a thread of `session` or of no conversation, above the text box there.
pub fn open<H: ApprovalsHost>(s: &mut H, session: &str, request: &str) {
    let Some(whose) = s.store().request(request).map(|request| who(request).to_owned()) else { return };
    s.approvals_mut().opened.insert(session.to_owned(), whose);
}

/// The requests of the thread that somebody opened above the text box of `session`.
pub fn opened<'a, H: ApprovalsHost>(s: &'a H, session: &str, directory: &str) -> Vec<&'a Request> {
    waiting(s, &above(session), directory)
}

/// Closes what was opened above a text box once whoever it was waits for nothing any more. One whose card moved to its own chat
/// comes back open, because somebody may be in the middle of an answer. Returns whether there was any.
fn fold<H: ApprovalsHost>(s: &mut H) -> bool {
    let store = s.store();
    let waits: HashSet<String> = store.requests().iter().map(|request| who(request).to_owned()).collect();
    let limits: HashSet<String> = store.used_up().iter().map(|by| used_up::id(by.used_up)).collect();
    let opened = &mut s.approvals_mut().opened;
    let before = opened.len();
    opened.retain(|_, whose| waits.contains(whose) || limits.contains(whose));
    opened.len() < before
}

/// Counts how long a duel holds requests back. Returns whether one has just lasted too long.
fn look_at_held<H: ApprovalsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let held = s.store().requests().iter().filter(|request| types::blind::held(request).is_some());
    let held: Vec<String> = held.map(|request| request.id.clone()).collect();
    let state = s.approvals_mut();
    let now = state.now();
    state.held.retain(|id, _| held.contains(id));
    let mut late = false;
    for id in held {
        let since = *state.held.entry(id.clone()).or_insert(now);
        match (since + LASTS).checked_duration_since(now).filter(|left| !left.is_zero()) {
            Some(left) => tx.wake_after(left),
            None => late |= state.late.insert(id),
        }
    }
    let State { held, late: told, .. } = state;
    told.retain(|id| held.contains_key(id));
    if late {
        // A button comes that nobody has seen yet, so a click that was on its way isn't meant for it.
        state.unread();
        await_frame(s, tx);
    }
    late
}

/// Notes what stands in each session on screen. Returns whether any of it changed, and the sessions where another card
/// stands now, or one that asks for something else. When it only tells more, the keyboard stays where it is.
fn places<H: ApprovalsHost>(s: &mut H, sessions: Vec<(String, String)>) -> (bool, Vec<String>) {
    let news = |(session, directory): &(String, String)| {
        let request = waiting(s, session, directory).first().copied();
        let face = face(s, session, directory);
        let terms = if request.is_some() { None } else { used_up(s, session).first().map(|by| used_up::terms(s, by)) };
        let known = s.approvals().places.get(session);
        // This happens before every frame, and a request can be very large: only one that is new is copied.
        let outdated = request.and_then(|request| s.approvals().outdated.get(&request.id));
        let outdated = outdated.cloned().unwrap_or_default();
        let same = known.is_some_and(|known| {
            known.face == face
                && known.terms == terms
                && known.request.as_ref() == request
                && known.outdated == outdated
        });
        (!same).then(|| {
            let (session, request, outdated) = (session.clone(), request.cloned(), outdated);
            New { session, face, terms, request, outdated }
        })
    };
    let news: Vec<New> = sessions.iter().filter_map(news).collect();
    let State { places, rooms, turn, always, .. } = s.approvals_mut();
    let next = *turn + 1;
    let stays = |session: &String| sessions.iter().any(|(here, _)| here == session);
    places.retain(|session, _| stays(session));
    rooms.retain(|session, _| stays(session));
    let (mut changed, mut swapped) = (false, Vec::new());
    for New { session, face, terms, request, outdated } in news {
        let known = places.get(&session);
        let same_face = known.is_some_and(|known| known.face == face);
        let before = known.and_then(|known| known.request.as_ref()).filter(|_| same_face);
        let other = before.zip(request.as_ref()).is_some_and(|(before, now)| allows(before) != allows(now));
        let told = known.and_then(|known| known.changed).filter(|_| same_face);
        let tells = if other || told == Some(OTHER) { OTHER } else { MORE };
        let tells = before.is_some().then_some(tells);
        // A session that comes on screen with its text box has nothing new to tell.
        if other || known.map_or(face.is_some(), |known| known.face != face) {
            swapped.push(session.clone());
        }
        // What was read of it isn't what would be allowed now.
        if other || known.is_some_and(|known| known.outdated != outdated) {
            always.take_if(|open| request.as_ref().is_some_and(|request| request.id == *open));
        }
        changed |= known.is_some() || face.is_some();
        // The next card may fit. The foot tells its place again only when that changes.
        if let Some(room) = rooms.get_mut(&session) {
            (room.low, room.buttons) = (None, None);
        }
        let follows = face.is_none() && known.is_some_and(|known| known.face.is_some() || known.follows);
        let (fits, evidence) = match request.as_ref().map(|request| &request.ask) {
            Some(Ask::Approval(approval)) => {
                let fits = approval.fits();
                (fits, Some(Rc::new(approval::Evidence::new(approval, fits, &outdated))))
            }
            _ => (Fits::Yes, None),
        };
        places.insert(
            session,
            Stands { face, terms, request, fits, evidence, outdated, turn: next, since: None, changed: tells, follows },
        );
        *turn = next;
    }
    // Whoever comes back to it reads the request first.
    let is_shown =
        |open: &str| places.values().any(|one| one.request.as_ref().is_some_and(|request| request.id == open));
    always.take_if(|open| !is_shown(open));
    (changed, swapped)
}

/// Changes to a card that scrolls as a whole when its buttons didn't fit, and back when there is more room.
fn rooms(state: &mut State) -> bool {
    let State { rooms, places, ends, turn, .. } = state;
    let mut changed = false;
    for (session, room) in rooms {
        let Some((top, height)) = room.foot else { continue };
        let low = match (room.low, room.buttons) {
            (Some(little), _) if height > little + 1.0 => None,
            (None, Some(buttons)) if buttons + card::UNDER > top + height + 1.0 => Some(height),
            _ => continue,
        };
        (room.low, room.buttons) = (low, None);
        ends.remove(&format!("all-in-{session}"));
        // Something else is under the pointer now.
        if let Some(Stands { face: Some(face), since, turn: from, .. }) = places.get_mut(session) {
            // What scrolled by itself tells anew where it stands.
            ends.retain(|key, _| !key.ends_with(&format!("-{face}")));
            *turn += 1;
            (*from, *since) = (*turn, None);
        }
        changed = true;
    }
    changed
}

/// Makes room for the answers to what waits, and lets go of the others.
fn keep_answers<H: ApprovalsHost>(s: &mut H) {
    let new = s.store().requests().iter().filter_map(|request| {
        let (questions, given) = (questions_of(request), s.approvals().given.get(&request.id));
        let same = given.is_some_and(|given| given.is_for(&questions));
        (!same).then(|| (request.id.clone(), Given::new(request.session.clone(), &questions)))
    });
    let new: Vec<(String, Given)> = new.collect();
    let waits: HashSet<String> = s.store().requests().iter().map(|request| request.id.clone()).collect();
    let ids = |by: UsedUpBy| by.sessions.iter().map(|session| session.id.clone()).collect();
    let limits: HashMap<String, HashSet<String>> =
        s.store().used_up().into_iter().map(|by| (used_up::id(by.used_up), ids(by))).collect();
    let state = s.approvals_mut();
    state.given.retain(|request, _| waits.contains(request));
    state.refused.retain(|request| waits.contains(request));
    state.outdated.retain(|request, _| waits.contains(request));
    state.always.take_if(|open| !waits.contains(open));
    for (request, mut new) in new {
        // What was typed stays when the harness tells a request anew.
        state.given.remove(&request).into_iter().for_each(|old| new.take_over(old));
        state.given.insert(request, new);
    }
    state.plans.retain(|limit, plan| limits.get(limit).map(|stopped| plan.keep(stopped)).is_some());
    let State { ends, places, .. } = state;
    ends.retain(|key, _| {
        let of = |id: &String| key.strip_suffix(&**id).is_some_and(|rest| rest.ends_with('-'));
        waits.iter().any(of) || limits.keys().any(of) || places.keys().any(of)
    });
}

/// Comes back when a limit renews: the card and the line say something else then.
fn wake_at_reset<H: ApprovalsHost>(s: &H, tx: &mut Tx) {
    let ends = s.store().used_up().into_iter().filter_map(|by| match used_up::renews(s, &by) {
        used_up::Renews::At(at) => u64::try_from(at - s.now()).ok(),
        used_up::Renews::Did(_) | used_up::Renews::Unknown => None,
    });
    // A computer that slept in the meantime didn't count that time.
    if let Some(left) = ends.min().map(Duration::from_millis) {
        tx.wake_after(left.min(LOOK_AGAIN));
    }
}

const LOOK_AGAIN: Duration = Duration::from_secs(60);

/// Asks for the models that threads can go on with, once for each folder.
fn ask_for_models<H: ApprovalsHost>(s: &mut H) {
    let store = s.store();
    let stopped = store.used_up().into_iter().flat_map(|by| by.sessions).map(|session| &session.directory);
    let missing = stopped.filter(|directory| store.catalog(directory).is_none());
    let missing: HashSet<String> =
        missing.filter(|directory| !s.approvals().asked.contains(*directory)).cloned().collect();
    for directory in missing {
        s.approvals_mut().asked.insert(directory.clone());
        s.send(Command::Catalog { directory });
    }
}

/// A key that nothing with the focus took. Returns whether it did something.
pub fn key<H: ApprovalsHost>(_: &mut H, _: &KeyEvent, _: &mut Tx) -> bool {
    false
}
