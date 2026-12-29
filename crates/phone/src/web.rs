//! The app in the page (`crates/phone/page/start.ts`): how it starts, what it asks of the browser, and what the page tells
//! it.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::mpsc::{Receiver, Sender, channel};

use opencode::Opencode;
use rune::{AppHandle, AppSpec, CpuFirst, Tx};
use serde::Deserialize;
use types::{Agents, Command, Plan, Refusal, Settings, Ticket, Update, Waker};
use wasm_bindgen::prelude::{Closure, JsValue, wasm_bindgen};

use crate::app::{App, Keeper, Outcome, Question, Window};
use crate::records::{Fetcher, Heard, Records};
use crate::view::view;

#[wasm_bindgen(inline_js = r#"
const name = key => `projectile-committing/${key}`;
export function kept(key) { try { return localStorage.getItem(name(key)) ?? undefined; } catch { return undefined; } }
// `start.ts` says so when the phone was removed: what it knew is gone then, and must not come back.
export function keep(key, text) { if (globalThis.phoneRemoved) return true; try { localStorage.setItem(name(key), text); return true; } catch { return false; } }
export function shows(address) { if (location.hash !== address) history.replaceState(null, '', address); }
export function waits(all) { window.dispatchEvent(new CustomEvent('waits', { detail: JSON.parse(all) })); }
export function address() { return location.hash; }
// Lists the tracker's records and then hears each change, again after every break. `tell(what, status, text)`.
export async function listen(tell) {
  let lost = false;
  for (;;) {
    try {
      const list = await fetch('v1/records', { cache: 'no-store' });
      const text = await list.text();
      if (list.status === 401) { window.opencodeAuthRejected?.(); return; }
      if (list.ok || !lost) tell('list', list.status, text);
      lost = !list.ok;
      if (list.ok) {
        const stop = new AbortController();
        // The tracker says something every 15 seconds.
        let quiet = setTimeout(() => stop.abort(), 30000);
        const changes = await fetch(`v1/changes?after=${JSON.parse(text).revision}`, { cache: 'no-store', signal: stop.signal });
        if (!changes.ok) throw new Error(changes.status);
        const reader = changes.body.pipeThrough(new TextDecoderStream()).getReader();
        for (let rest = ''; ;) {
          const { done, value } = await reader.read();
          if (done) break;
          clearTimeout(quiet); quiet = setTimeout(() => stop.abort(), 30000);
          const lines = (rest + value).split('\n');
          rest = lines.pop();
          for (const line of lines) if (line.startsWith('data: ')) tell('changed', 200, line.slice(6));
        }
        clearTimeout(quiet);
      }
    } catch { if (!lost) tell('lost', 0, ''); lost = true; }
    await new Promise(again => setTimeout(again, document.hidden ? 60000 : lost ? 10000 : 1000));
  }
}
export async function limits(tell) {
  try {
    const answer = await fetch('phone/limits', { cache: 'no-store' });
    tell(answer.ok ? await answer.text() : '');
  } catch { tell(''); }
}
export async function colors(tell) {
  try {
    const answer = await fetch('phone/colors', { cache: 'no-store' });
    tell(answer.ok ? await answer.text() : '');
  } catch { tell(''); }
}
export async function questions(tell) {
  try {
    const answer = await fetch('phone/questions', { cache: 'no-store' });
    tell(answer.ok ? await answer.text() : '');
  } catch { tell(''); }
}
export async function answer_question(id, answer, tell) {
  try {
    const body = JSON.stringify({ id, answer });
    const said = await fetch('phone/questions', { method: 'POST', body, headers: { 'content-type': 'application/json' }, signal: AbortSignal.timeout(20000) });
    tell(said.status, await said.text());
  } catch { tell(0, ''); }
}
let before = Promise.resolve();
export function change(ticket, method, id, body, tell) {
  before = before.then(async () => {
    try {
      const answer = await fetch(`v1/records/${id}`, { method, body: body || undefined, headers: { 'content-type': 'application/json' }, signal: AbortSignal.timeout(20000) });
      tell(ticket, answer.status, await answer.text());
    } catch { tell(ticket, 0, ''); }
  });
}
export function page_name() { return globalThis.phonePage.name; }
export function is_page_open(name) { return globalThis.phonePage.isOpen(name); }
export function base() { return new URL('.', location.href).href; }
"#)]
extern "C" {
    fn kept(key: &str) -> Option<String>;
    fn keep(key: &str, text: &str) -> bool;
    fn shows(address: &str);
    fn waits(all: &str);
    fn address() -> String;
    fn base() -> String;
    fn page_name() -> String;
    fn is_page_open(name: &str) -> bool;
    fn listen(tell: &Closure<Happened>);
    fn limits(tell: JsValue);
    fn colors(tell: JsValue);
    fn questions(tell: JsValue);
    fn answer_question(id: &str, answer: &str, tell: JsValue);
    fn change(ticket: f64, method: &str, id: &str, body: &str, tell: &Closure<Answered>);
}

/// What JavaScript calls with a ticket, a status and a text.
type Answered = dyn FnMut(f64, u16, String);
/// What it calls with the kind of the news, a status and a text.
type Happened = dyn FnMut(String, u16, String);

struct Browser;

impl Keeper for Browser {
    fn read(&self, name: &str) -> Option<String> {
        kept(name)
    }
    fn write(&mut self, name: &str, text: &str) -> Result<(), String> {
        keep(name, text).then_some(()).ok_or_else(|| "The phone has no room to keep this.".to_owned())
    }
}

/// What a request brings back, and the end that hears of it.
type Line<T> = (Sender<T>, Receiver<T>);

/// What programs on the computer know, as far as the phone's server tells of it.
struct Computer {
    colors: Line<BTreeMap<String, u8>>,
    questions: Line<Option<Vec<Question>>>,
    answered: Line<(String, Outcome)>,
}

/// What the phone's server said about an answer.
fn answered(status: u16, text: &str) -> Outcome {
    let said: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
    match (status, said["open"].as_bool()) {
        (200, Some(true)) => Outcome::Heard,
        (200, Some(false)) => Outcome::Late,
        (0, _) => Outcome::Failed("The computer can't be reached, so your answer may not have got through.".into()),
        _ => {
            let why = said["message"].as_str().unwrap_or("The computer didn't say why.");
            Outcome::Failed(format!("Your answer didn't get through. {why}"))
        }
    }
}

impl Window for Computer {
    fn ask_for_colors(&mut self, waker: Waker) {
        let answers = self.colors.0.clone();
        colors(Closure::once_into_js(move |text: String| {
            // The server says in its log why there are none. The phone's own colors do as well.
            if let Ok(colors) = serde_json::from_str(&text) {
                answers.send(colors).unwrap_or(());
                waker();
            }
        }));
    }

    fn colors(&mut self) -> Option<BTreeMap<String, u8>> {
        self.colors.1.try_iter().last()
    }

    fn ask_for_questions(&mut self, waker: Waker) {
        #[derive(Deserialize)]
        struct All {
            questions: Vec<Question>,
        }
        let answers = self.questions.0.clone();
        questions(Closure::once_into_js(move |text: String| {
            let all: Option<All> = serde_json::from_str(&text).ok();
            answers.send(all.map(|all| all.questions)).unwrap_or(());
            waker();
        }));
    }

    fn questions(&mut self) -> Option<Option<Vec<Question>>> {
        self.questions.1.try_iter().last()
    }

    fn answer(&mut self, id: &str, answer: &str, waker: Waker) {
        let (answers, of) = (self.answered.0.clone(), id.to_owned());
        let tell = Closure::once_into_js(move |status: u16, text: String| {
            answers.send((of, answered(status, &text))).unwrap_or(());
            waker();
        });
        answer_question(id, answer, tell);
    }

    fn answered(&mut self) -> Vec<(String, Outcome)> {
        self.answered.1.try_iter().collect()
    }
}

/// OpenCode, but for the limits of subscriptions: only programs on the computer know them, so its server is asked.
struct Harness {
    opencode: Opencode,
    /// Tickets for the limits, away from those of `opencode`.
    tickets: u64,
    waker: Option<Waker>,
    answers: (Sender<Update>, Receiver<Update>),
}

#[derive(Deserialize)]
struct Limits {
    plans: Vec<Plan>,
    problem: Option<String>,
}

impl Agents for Harness {
    fn connect(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.opencode.connect(waker);
    }

    fn send(&mut self, command: Command) -> Ticket {
        let (Command::Limits, Some(waker)) = (&command, self.waker.clone()) else { return self.opencode.send(command) };
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        let answers = self.answers.0.clone();
        let tell = Closure::once_into_js(move |text: String| {
            let read: Option<Limits> = serde_json::from_str(&text).ok();
            let missing = "The limits can't be read on the computer.".to_owned();
            let problem = read.as_ref().map_or(Some(missing), |read| read.problem.clone());
            let all = read.map(|read| Update::Limits(read.plans));
            let refused = problem.map(|why| Update::Refused { ticket, why: Refusal::Failed(why) });
            all.into_iter().chain(refused).for_each(|update| answers.send(update).unwrap_or(()));
            waker();
        });
        limits(tell);
        ticket
    }

    fn poll(&mut self) -> Vec<Update> {
        self.opencode.poll().into_iter().chain(self.answers.1.try_iter()).collect()
    }

    fn session_id(&self) -> String {
        self.opencode.session_id()
    }

    fn message_id(&self) -> String {
        self.opencode.message_id()
    }
}

/// The browser's `fetch`, for the tracker.
#[derive(Default)]
struct Fetch {
    answers: Option<Closure<Answered>>,
    /// They live as long as the page.
    changes: Option<Closure<Happened>>,
}

impl Fetcher for Fetch {
    fn listen(&mut self, heard: Sender<Heard>, waker: Waker) {
        // The app holds the other end, and never goes before the page does.
        let (answers, wakes) = (heard.clone(), waker.clone());
        self.answers = Some(Closure::new(move |ticket: f64, status, text| {
            answers.send(Heard::Answer(Ticket(ticket as u64), status, text)).unwrap_or(());
            wakes();
        }));
        let told = Closure::new(move |what: String, status, text| {
            let news = match &*what {
                "list" => Heard::List(status, text),
                "changed" => Heard::Changed(text),
                _ => Heard::Lost,
            };
            heard.send(news).unwrap_or(());
            waker();
        });
        listen(self.changes.insert(told));
    }

    fn change(&mut self, ticket: Ticket, method: &'static str, id: &str, body: String) {
        let answers = self.answers.as_ref().expect("the app listens before it changes anything");
        change(ticket.0 as f64, method, id, &body, answers);
    }
}

thread_local! {
    static RUNNING: RefCell<Option<AppHandle<App>>> = const { RefCell::new(None) };
    static TOLD: RefCell<Told> = const { RefCell::new(Told { address: String::new(), waiting: None }) };
}

/// What the page was told last.
struct Told {
    address: String,
    waiting: Option<crate::app::Waiting>,
}

pub fn ready() {}

/// Starts the app on the whole page. `settings` are the window's, as `crates/phone-server` gives them, and `scale` is how
/// much larger than usual the user wants text to be.
#[wasm_bindgen]
pub fn start(settings: &str, scale: f32) -> Result<(), String> {
    let settings: Settings = serde_json::from_str(settings).map_err(|problem| problem.to_string())?;
    // The page's cookie signs its requests in, so there is no password here. In a browser this names a server without
    // looking for it.
    let mut server = opencode::find_server()?;
    server.base = base().trim_end_matches('/').to_owned();
    let tracker = Records::new(Fetch::default());
    // Tickets that JavaScript can't hold exactly are never reached from here.
    let (tickets, answers) = (1 << 40, channel());
    let harness = Harness { opencode: Opencode::new(server), tickets, waker: None, answers };
    let page = (page_name(), is_page_open as fn(&str) -> bool);
    let mut app = App::new(Box::new(harness), Box::new(tracker), settings, Box::new(Browser), page);
    app.hear_from(Box::new(Computer { colors: channel(), questions: channel(), answered: channel() }));
    app.enlarge(scale);
    app.follow_address(&address());
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        setup: Some(App::connect),
        poll: Some(poll),
        on_key: Some(App::key),
        ..AppSpec::new("Projectile Committing", (390.0, 844.0), || unreachable!("the state is made above"), view)
    };
    let spec = spec.with_state(app).cpu_first(CpuFirst::Only).on_visibility(|s, visible, _| s.see(visible));
    let app = spec.on_quit(|s, _| s.see(false));
    RUNNING.set(Some(app.handle()));
    // The colors of code load later, and then it is drawn again.
    let colors = app.handle();
    rune_kit::syntax::set_web_waker(move || colors.update(|_, tx| tx.wake_after(std::time::Duration::ZERO)));
    app.try_run()
}

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    let changed = s.poll(now, tx);
    TOLD.with_borrow_mut(|told| {
        let address = s.address();
        if told.address != address {
            shows(&address);
            told.address = address;
        }
        // Notifications about what was answered elsewhere go away. That can be told only once everything is known.
        let waiting = s.waiting();
        if waiting.is_some() && told.waiting != waiting {
            waits(&serde_json::to_string(&waiting).expect("text is JSON"));
            told.waiting = waiting;
        }
    });
    changed
}

/// Opens the place that a notification leads to.
#[wasm_bindgen]
pub fn open(address: String) {
    RUNNING.with_borrow(|running| {
        let Some(running) = running else { return };
        running.update(move |s, _| s.follow_address(&address));
    });
}
