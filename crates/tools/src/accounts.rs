//! The page of the accounts at services with models: who is signed in, and a way in at every service that the harness knows. A
//! key is typed into a covered field, goes to the harness once, and is wiped here in the same moment.

use std::collections::{BTreeMap, BTreeSet};

use host::{Host as _, Place, Scene};
use look::{Look, Mark, corner, size, space, text};
use rune::{El, TextEdit, Tx, col, el, row, spacer};
use rune_kit::TextInput;
use types::accounts::{Account, Answers, Ask, Asked, From, Goes, Key, KeyIs, Service, SignIn, Told, Way, WayKind};
use types::{Command, Ticket, Update};

use crate::page::{line, section, small_button, words};
use crate::scenes::Window;
use crate::{Run, ToolsHost};

mod providers;
mod report;
use providers::{Named, apart, get_key, named, shown, sorted};
use report::report;

/// What most people have, in the order in which they are offered. The others show to who looks for one.
const FIRST: [&str; 8] =
    ["claude-agent", "opencode", "openai", "anthropic", "google", "github-copilot", "xai", "openrouter"];
/// Its sign-in is that of Claude Code on this computer.
const CLAUDE: &str = "claude-agent";
/// How many that were looked for show at once.
const SHOWN: usize = 12;
/// The square with the letters of a provider.
const LETTERS: f32 = 26.0;
/// Seconds between two looks at how a sign-in in the browser is going.
const LOOK: f64 = 1.0;
const KEPT: &str =
    "is then kept on this computer, unencrypted, in a file that only you can read. Agents aren't given it.";

/// What the page keeps.
#[derive(Default)]
pub(crate) struct State {
    services: Option<Result<Vec<Service>, String>>,
    /// Why the last look didn't work, while an older list still shows. A key may be in the middle of being typed there.
    outdated: Option<String>,
    /// The answer to this is awaited. An older one doesn't count.
    looks: Option<Ticket>,
    /// It was asked since something changed.
    asked: bool,
    search: TextEdit,
    open: Option<Open>,
    /// The account that the user is about to remove.
    removing: Option<String>,
    /// What was done last, for the user.
    done: Option<String>,
    /// Services whose key was saved now, and nobody knows whether it works.
    untried: BTreeSet<String>,
    /// What was asked for last, in words that anybody may read.
    tried: String,
    /// What to paste to somebody who helps, after that went wrong.
    report: Option<String>,
    waits: Option<(Ticket, Doing)>,
    browser: Option<Browser>,
    /// Takes the letter that comes for a field that went with the news, before the window is drawn again. It is thrown away.
    nowhere: Option<TextEdit>,
}

/// A way in that the user picked, and what they typed for it.
struct Open {
    service: String,
    /// Which of its ways.
    at: usize,
    key: TextEdit,
    typed: BTreeMap<String, TextEdit>,
    /// Out of what there is to pick.
    picked: Answers,
    wrong: Option<String>,
    /// The key that the service didn't know, for whoever wants it saved all the same.
    refused: Option<Key>,
    /// The ways that nobody needs at first show too.
    others: bool,
    /// It is on its way to the harness, and closes with the answer. Another answer leaves it open.
    sent: bool,
    /// So many frames until its covered field gets the keyboard. An older field has the same key until this one is drawn.
    fresh: u8,
}

const DRAWN: u8 = 2;

/// What the harness was asked for.
#[derive(Clone, Debug, PartialEq)]
enum Doing {
    /// Afterwards this is said.
    Change(String),
    /// Saves this key.
    Save(String, Key),
    Begin(String),
    HowIs,
    Code,
}

/// A sign-in that the user does in the browser now.
struct Browser {
    service: String,
    sign_in: SignIn,
    code: TextEdit,
    /// As in `Open`.
    fresh: u8,
    /// What was given for it, to cut it out if the service repeats it. It goes with the sign-in.
    given: Option<Key>,
    /// When to look again, on the window's clock.
    next: f64,
}

fn covered() -> TextEdit {
    TextEdit::new("").secure()
}

/// Takes what was typed out of a covered field, which is empty after that, also when there was nothing to take.
fn taken(edit: &mut TextEdit) -> Option<Key> {
    let key = Key::new(&edit.text);
    edit.replace_text(String::new());
    key
}

impl State {
    /// What the user opened last, or typed to find a provider.
    pub(crate) fn closes(&mut self) -> bool {
        let searches = !self.search.text.is_empty();
        if self.removing.take().is_some() || self.open.take().is_some() || self.report.take().is_some() {
            return true;
        }
        self.search = TextEdit::new("");
        searches
    }

    /// Forgets whatever was typed and not sent.
    fn close(&mut self) {
        self.open = None;
        self.removing = None;
    }

    fn service(&self, id: &str) -> Option<&Service> {
        self.services.as_ref()?.as_ref().ok()?.iter().find(|one| one.id == id)
    }

    fn name(&self, id: &str) -> String {
        self.service(id).map_or_else(|| id.to_owned(), |one| shown(one).name)
    }

    /// Names of services and of their ways in, and nothing that the user typed or is called.
    fn tried(&self, ask: &Ask) -> Option<String> {
        let at = |id: &str| format!("{} ({id})", self.name(id));
        let of = |id: &str| {
            let has = |one: &&Service| one.accounts.iter().any(|by| by.id == id);
            let all = self.services.as_ref().and_then(|all| all.as_ref().ok());
            all.and_then(|all| all.iter().find(has)).map_or_else(|| "a service".to_owned(), |one| at(&one.id))
        };
        Some(match ask {
            Ask::Save { service, .. } => format!("to save a key for {}", at(service)),
            Ask::Use { service, way, .. } => format!("to connect {} by {way}", at(service)),
            Ask::Begin { service, way, .. } => format!("to sign in at {} by {way}", at(service)),
            Ask::Remove { account } => format!("to remove an account at {}", of(account)),
            Ask::Prefer { account } => format!("to use an account at {}", of(account)),
            Ask::Again { service, .. } => format!("to look again at {}", at(service)),
            // They belong to what was begun.
            Ask::Look | Ask::HowIs { .. } | Ask::Code { .. } | Ask::Cancel { .. } => return None,
        })
    }

    /// Something is on its way, so no button does more until that is answered.
    fn is_busy(&self) -> bool {
        self.waits.as_ref().is_some_and(|(_, doing)| *doing != Doing::HowIs)
    }
}

fn send<H: ToolsHost>(s: &mut H, ask: Ask, doing: Doing) {
    let state = &mut s.tools_mut().accounts;
    if let Some(tried) = state.tried(&ask) {
        state.tried = tried;
        state.report = None;
    }
    let ticket = s.send(Command::Accounts(ask));
    s.tools_mut().accounts.waits = Some((ticket, doing));
}

/// The page opens. `service` is the one that the user came for.
pub fn open<H: ToolsHost>(s: &mut H, service: Option<&str>) {
    let state = &mut s.tools_mut().accounts;
    state.asked = false;
    state.done = None;
    state.report = None;
    // Whoever left while they looked for a service may come back with a key, which everybody could read there.
    state.search.focused = false;
    if let Some(service) = service {
        state.search = TextEdit::new("");
        let first = state.service(service).and_then(|one| sorted(one).first().map(|(at, _)| *at));
        state.open = Some(Open::new(service, first.unwrap_or_default()));
    }
}

impl Open {
    fn new(service: &str, at: usize) -> Open {
        let service = service.to_owned();
        Open {
            service,
            at,
            key: covered(),
            typed: BTreeMap::new(),
            picked: Answers::new(),
            wrong: None,
            refused: None,
            others: false,
            sent: false,
            fresh: DRAWN,
        }
    }

    fn answers(&self) -> Answers {
        let typed = self.typed.iter().filter(|(_, edit)| !edit.text.trim().is_empty());
        // What is typed wins over what was picked.
        self.picked.clone().into_iter().chain(typed.map(|(name, edit)| (name.clone(), edit.text.clone()))).collect()
    }
}

/// Gives the keyboard to a covered field that was just drawn: whoever pastes right after the click means that one.
/// Returns whether one is still on its way.
fn gives_keyboard(state: &mut State, tx: &mut Tx) -> bool {
    let counts = |fresh: &mut u8| {
        let was = *fresh;
        *fresh = was.saturating_sub(1);
        (was > 0, was == 1)
    };
    if let Some(open) = &state.open {
        let Some(way) = state.service(&open.service).and_then(|one| one.ways.get(open.at)) else { return false };
        let is_key = way.kind == WayKind::Key;
        let (waits, now) = counts(&mut state.open.as_mut().expect("it was just there").fresh);
        if now && is_key {
            tx.focus_when_shown("service-key", false);
        }
        return waits;
    }
    let Some(browser) = &mut state.browser else { return false };
    let has_code = browser.sign_in.needs_code || browser.sign_in.takes_address;
    let (waits, now) = counts(&mut browser.fresh);
    // It opens by itself, so it takes the keyboard from nobody who types.
    if now && has_code && !tx.text_focused() {
        tx.focus_when_shown("sign-in-code", false);
    }
    waits
}

/// Runs before each frame. Returns whether something changed that is drawn.
pub(crate) fn poll<H: ToolsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let shows = matches!(s.place(), Place::Accounts(_));
    let state = &mut s.tools_mut().accounts;
    let mut changed = false;
    if shows && !state.asked {
        state.asked = true;
        let ticket = s.send(Command::Accounts(Ask::Look));
        s.tools_mut().accounts.looks = Some(ticket);
    } else if !shows {
        // Nobody sees any more that a key or a code stands there.
        let code = state.browser.as_mut().and_then(|browser| taken(&mut browser.code));
        changed = state.open.is_some() || state.removing.is_some() || code.is_some();
        state.close();
    }
    let now = s.clock();
    let state = &mut s.tools_mut().accounts;
    state.nowhere = None;
    changed |= shows && gives_keyboard(state, tx);
    if state.waits.is_none()
        && let Some(browser) = &mut state.browser
    {
        if browser.next <= now {
            browser.next = now + LOOK;
            let (service, sign_in) = (browser.service.clone(), browser.sign_in.id.clone());
            send(s, Ask::HowIs { service, sign_in }, Doing::HowIs);
        } else {
            tx.wake_after(std::time::Duration::from_secs_f64(browser.next - now));
        }
    }
    changed
}

pub(crate) fn hear<H: ToolsHost>(s: &mut H, update: &Update, tx: &mut Tx) {
    let now = s.clock();
    let state = &mut s.tools_mut().accounts;
    match update {
        Update::AccountsChanged => state.asked = false,
        Update::Accounts { ticket, told: Told::Services(all) } if state.looks == Some(*ticket) => {
            state.looks = None;
            state.services = Some(Ok(all.clone()));
            state.outdated = None;
        }
        Update::Refused { ticket, why } if state.looks == Some(*ticket) => {
            state.looks = None;
            let why = why.words().to_owned();
            match state.services {
                Some(Ok(_)) => state.outdated = Some(why),
                _ => state.services = Some(Err(why)),
            }
        }
        Update::Accounts { ticket, .. } | Update::Done(ticket) | Update::Refused { ticket, .. } => {
            let Some((_, doing)) = state.waits.take_if(|(waits, _)| waits == ticket) else { return };
            answered(state, doing, update, now, tx);
        }
        _ => {}
    }
}

/// The window says by itself why something was refused.
fn answered(state: &mut State, doing: Doing, update: &Update, now: f64, tx: &mut Tx) {
    match (doing, update) {
        (Doing::Change(done), Update::Done(_)) => {
            state.open.take_if(|open| open.sent);
            state.removing = None;
            state.done = Some(done);
            state.asked = false;
        }
        (Doing::Save(service, key), Update::Accounts { told: Told::Key(is), .. }) => {
            let name = state.name(&service);
            if *is == KeyIs::Wrong {
                // Whoever opened another one meanwhile sees it above.
                let says = format!("{name} doesn't know this key, so it wasn't saved. Copy it again, all of it.");
                match state.open.as_mut().filter(|open| open.sent) {
                    Some(open) => {
                        (open.sent, open.refused, open.fresh) = (false, Some(key), DRAWN);
                        open.wrong = Some(says);
                    }
                    None => state.done = Some(says),
                }
                return;
            }
            state.open.take_if(|open| open.sent);
            state.asked = false;
            state.done = Some(match is {
                KeyIs::NotTried { why } => {
                    state.untried.insert(service);
                    let why = if why.is_empty() { String::new() } else { format!(" {why}") };
                    format!(
                        "The key for {name} is saved, but not tried yet.{why} Whether it works shows with the first answer of one of its models."
                    )
                }
                _ => {
                    state.untried.remove(&service);
                    format!("{name} is connected: the key works. Its models can be picked now.")
                }
            });
        }
        (Doing::Begin(service), Update::Accounts { told: Told::SignIn(sign_in), .. }) => {
            state.open.take_if(|open| open.sent);
            // The page has its address too, for a browser that doesn't open.
            let _ = tx.open_url(&sign_in.address);
            let sign_in = sign_in.clone();
            state.browser =
                Some(Browser { service, sign_in, code: covered(), given: None, fresh: DRAWN, next: now + LOOK });
        }
        (Doing::HowIs, Update::Accounts { told: Told::Goes(goes), .. }) => {
            if *goes == Goes::Waits {
                return;
            }
            let Some(browser) = state.browser.take() else { return };
            let name = state.name(&browser.service);
            state.asked = false;
            let without = |why: &str| match &browser.given {
                Some(given) => why.replace(given.reveal(), "…"),
                None => why.to_owned(),
            };
            state.report = match goes {
                Goes::Failed(why) => Some(report(&state.tried, &without(why))),
                Goes::Expired => Some(report(&state.tried, "It took too long.")),
                _ => None,
            };
            state.done = Some(match goes {
                Goes::Failed(why) => format!("The sign-in at {name} didn't work: {}", without(why)),
                Goes::Expired => format!("The sign-in at {name} took too long. Start it again."),
                _ => format!("You are signed in at {name}. Its models can be picked now."),
            });
        }
        // It ended without anybody hearing how, such as with the server.
        (Doing::HowIs, Update::Refused { why, .. }) => {
            state.browser = None;
            state.report = Some(report(&state.tried, why.words()));
        }
        (_, Update::Refused { why, .. }) => {
            if let Some(open) = &mut state.open {
                open.sent = false;
            }
            state.report = Some(report(&state.tried, why.words()));
        }
        _ => {}
    }
}

/// Does what the open way in needs next.
fn go<H: ToolsHost>(s: &mut H) {
    let state = &mut s.tools_mut().accounts;
    if state.is_busy() {
        return;
    }
    let Some(open) = &state.open else { return };
    let Some(way) = state.service(&open.service).and_then(|one| one.ways.get(open.at)).cloned() else { return };
    let (service, name) = (open.service.clone(), state.name(&open.service));
    let open = state.open.as_mut().expect("it was there just now");
    // Taken at once, so that it doesn't stand there while something else is wrong.
    let answers = match way.answers(&open.answers()) {
        Ok(answers) => answers,
        Err(missing) => {
            open.wrong = Some(format!("This is missing: {missing}"));
            return;
        }
    };
    open.wrong = None;
    match way.kind {
        WayKind::Key => match taken(&mut open.key) {
            Some(key) => {
                open.refused = None;
                sent(s);
                let doing = Doing::Save(service.clone(), key.clone());
                send(s, Ask::Save { service, key, answers, anyway: false }, doing);
            }
            None => open.wrong = Some("The key is missing.".into()),
        },
        WayKind::Elsewhere => {
            let way = way.id.expect("only a key has none");
            let done = format!("{name} is connected. If something is missing, it is said above.");
            sent(s);
            send(s, Ask::Use { service, way, answers }, Doing::Change(done));
        }
        WayKind::Browser => {
            let way = way.id.expect("only a key has none");
            // One at a time: the old one would still wait for its page.
            give_up(s);
            sent(s);
            send(s, Ask::Begin { service: service.clone(), way, answers }, Doing::Begin(service));
        }
    }
}

/// Saves the key that the service didn't know: a server of the user's own may stand in for it.
fn save_anyway<H: ToolsHost>(s: &mut H) {
    let state = &mut s.tools_mut().accounts;
    if state.is_busy() {
        return;
    }
    let Some(open) = &state.open else { return };
    let Some(way) = state.service(&open.service).and_then(|one| one.ways.get(open.at)) else { return };
    let Ok(answers) = way.answers(&open.answers()) else { return };
    let open = state.open.as_mut().expect("it was there just now");
    let Some(key) = open.refused.take() else { return };
    open.wrong = None;
    let service = open.service.clone();
    sent(s);
    let doing = Doing::Save(service.clone(), key.clone());
    send(s, Ask::Save { service, key, answers, anyway: true }, doing);
}

/// The open form closes with the answer to what is sent now.
fn sent<H: ToolsHost>(s: &mut H) {
    if let Some(open) = &mut s.tools_mut().accounts.open {
        open.sent = true;
    }
}

/// Ends the sign-in that waits.
fn give_up<H: ToolsHost>(s: &mut H) {
    if let Some(browser) = s.tools_mut().accounts.browser.take() {
        s.send(Command::Accounts(Ask::Cancel { service: browser.service, sign_in: browser.sign_in.id }));
        s.tools_mut().accounts.waits = None;
    }
}

fn give_code<H: ToolsHost>(s: &mut H) {
    let state = &mut s.tools_mut().accounts;
    let Some(browser) = &mut state.browser else { return };
    let Some(code) = taken(&mut browser.code) else { return };
    let (service, sign_in) = (browser.service.clone(), browser.sign_in.id.clone());
    browser.given = Some(code.clone());
    // How it went comes with the next look.
    send(s, Ask::Code { service, sign_in, code }, Doing::Code);
}

/// Signs in to Claude Code, which does that itself and opens the browser.
fn claude() -> Run {
    Run {
        name: "Sign in to Claude".into(),
        command: "claude auth login".into(),
        by_hand: "run `claude auth login` in a terminal of your own".into(),
    }
}

/// The services that the page offers, for a search from elsewhere. Until it was opened once these are the best known.
pub fn names<H: ToolsHost>(s: &H) -> String {
    match &s.tools().accounts.services {
        Some(Ok(all)) => all.iter().map(|service| &*service.name).collect::<Vec<_>>().join(" "),
        _ => "Anthropic Claude OpenAI ChatGPT Google Gemini GitHub Copilot OpenRouter OpenCode xAI Groq".into(),
    }
}

pub fn view<H: ToolsHost>(s: &H) -> El {
    let look = s.look();
    let state = &s.tools().accounts;
    let title = words("AI providers".into(), text::HEADING, look.text).role("heading").truncate().shrink();
    let head = row().w_full().h(size::HEADING).items_center().px(space::XL).shrink_by(0.0).child(title);
    let done = state.done.clone().map(|done| {
        let done = words(done, text::BODY, look.text).w_full().wrap_anywhere();
        el().key("accounts-done")
            .role("status")
            .w_full()
            .padding(space::M)
            .radius(corner::ROW)
            .fill(look.raised)
            .child(done)
    });
    let back = state.done.is_some().then(|| {
        let says = if s.store().all_conversations().is_empty() { "Back" } else { "Back to your conversation" };
        look::button(look, "back-to-talk", says)
            .fill(look.accent)
            .self_start()
            .on_press(|s: &mut H, tx: &mut Tx| s.back(tx))
    });
    let failed = |why: String| words(why, text::BODY, look.failed).role("alert").w_full().wrap();
    // It has a key, so what stands below keeps its place when this comes or goes.
    let outdated = state
        .outdated
        .as_ref()
        .map(|why| failed(format!("This page may be out of date. {why}")).key("accounts-outdated"));
    let body = match &state.services {
        None => vec![("asking", words("Looking for AI providers…".into(), text::BODY, look.muted))],
        Some(Err(why)) => {
            vec![("unknown", failed(format!("The AI providers can't be shown right now: {why}")))]
        }
        Some(Ok(all)) => vec![("signed-in", signed_in(s, all)), ("others", others(s, all))],
    };
    let above: Vec<El> = outdated.into_iter().chain(done).chain(back).chain(to_paste(s)).chain(waiting(s)).collect();
    let above = (!above.is_empty()).then(|| col().w_full().gap(space::XL).children(above));
    let parts =
        body.into_iter().map(|(key, content)| look::Part { key: format!("accounts-{key}"), about: 400.0, content });
    let parts = parts.collect();
    let scrolls = look::page(look, s.pages(), H::pages, "accounts-scroll", above, None, parts);
    col()
        .key("accounts-page")
        .w_full()
        .h_full()
        .fill(look.chat)
        .child(head)
        .child(look::line_across(look))
        .child(scrolls.min_h(0.0))
}

/// What somebody who helps needs to know, to read before it is copied.
fn to_paste<H: ToolsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let report = s.tools().accounts.report.clone()?;
    let head = words("To ask for help, paste this".into(), text::NAME, look.text).role("heading");
    let about = "What looks like a key, a code or an address is left out. Read it before you send it: a name can still stand in it.";
    let about = words(about.into(), text::SMALL, look.muted).w_full().wrap();
    let shown = words(report.clone(), text::SMALL, look.text).key("accounts-report").w_full().wrap_anywhere();
    let copy =
        small_button(look, "copy-report", "Copy it").on_press(move |_: &mut H, tx: &mut Tx| tx.copy(report.clone()));
    let close = small_button(look, "close-report", "Close")
        .on_press(|s: &mut H, _: &mut Tx| s.tools_mut().accounts.report = None);
    let buttons = row().w_full().gap(space::S).child(copy).child(close);
    let panel = col().key("to-paste").role("group").w_full().padding(space::M).gap(space::S);
    let panel = panel.radius(corner::ROW).border(size::LINE, look.line).fill(look.sunken);
    Some(panel.child(head).child(about).child(shown).child(buttons))
}

/// The sign-in that waits for the browser.
fn waiting<H: ToolsHost>(s: &H) -> Option<El> {
    let look = s.look();
    let state = &s.tools().accounts;
    let browser = state.browser.as_ref()?;
    let SignIn { address, says, notice, needs_code, takes_address, .. } = &browser.sign_in;
    let name = state.name(&browser.service);
    let head = words(format!("Sign in at {name} in your browser"), text::NAME, look.text).role("heading");
    let small = |says: String| words(says, text::SMALL, look.muted).w_full().wrap_anywhere();
    let to = address.clone();
    let again = small_button(look, "open-sign-in", "Open the page again").on_press(move |s: &mut H, tx: &mut Tx| {
        if let Err(why) = tx.open_url(&to) {
            s.say(format!("The browser doesn't open: {why}. Copy the address instead."));
        }
    });
    let to = address.clone();
    let copy = small_button(look, "copy-sign-in", "Copy its address")
        .on_press(move |_: &mut H, tx: &mut Tx| tx.copy(to.clone()));
    let stop = small_button(look, "stop-sign-in", "Give up").on_press(|s: &mut H, _: &mut Tx| give_up(s));
    let buttons = row().w_full().items_center().gap(space::S).child(again).child(copy).child(spacer()).child(stop);
    let hint = if *needs_code {
        Some("The code from the page")
    } else {
        takes_address.then_some("Only if the browser ends at a page that doesn't open: the address of that page")
    };
    let code = hint.map(|hint| {
        let field = secret(
            look,
            "sign-in-code",
            hint,
            &browser.code,
            |s: &mut H| {
                let State { browser, nowhere, .. } = &mut s.tools_mut().accounts;
                browser.as_mut().map_or_else(|| nowhere.insert(covered()), |browser| &mut browser.code)
            },
            give_code,
        );
        let give = look::button(look, "give-code", "Go on").on_press(|s: &mut H, _: &mut Tx| give_code(s));
        row().w_full().items_center().gap(space::S).child(field).child(give)
    });
    let panel = col().key("sign-in").role("group").w_full().padding(space::M).gap(space::S);
    let panel = panel.radius(corner::ROW).border(size::LINE, look.line).fill(look.sunken);
    Some(panel.child(head).child(small(says.clone())).children(notice.clone().map(small)).children(code).child(buttons))
}

fn signed_in<H: ToolsHost>(s: &H, all: &[Service]) -> El {
    let look = s.look();
    let with = all.iter().filter(|one| !one.accounts.is_empty());
    let mut rows: Vec<El> =
        with.flat_map(|one| one.accounts.iter().enumerate().map(|(at, by)| account(s, one, by, at))).collect();
    if rows.is_empty() {
        let none = "None is connected, so no agent can answer yet. Connect one.";
        rows.push(words(none.into(), text::BODY, look.waits).w_full().wrap());
    }
    let about =
        "Agents answer with the models of these. You can add and remove one at any time, also while agents work.";
    section(look, "Connected", about, rows, None)
}

fn account<H: ToolsHost>(s: &H, service: &Service, by: &Account, at: usize) -> El {
    let look = s.look();
    let state = &s.tools().accounts;
    let how = match by.from {
        From::Key => "with an API key".to_owned(),
        From::Browser => "signed in".to_owned(),
        From::Elsewhere if service.id == CLAUDE => "with Claude Code on this computer".to_owned(),
        From::Elsewhere => "with another program on this computer".to_owned(),
        From::Variable => format!("with the variable {}", by.id),
    };
    let is_own = by.from != From::Variable;
    let Named { name: provider, .. } = shown(service);
    let label = (is_own && by.label != service.name && by.label != provider)
        .then(|| words(by.label.clone(), text::BODY, look.muted).truncate().shrink());
    let untried = (by.from == From::Key && at == 0 && state.untried.contains(&service.id))
        .then(|| look::mark(look, Mark::Quiet, "not tried yet"));
    let used = (at == 0 && service.accounts.len() > 1).then(|| look::badge(look, "used"));
    let id = by.id.clone();
    let prefer = (at > 0 && is_own).then(|| {
        let (id, name) = (id.clone(), format!("{} is used at {provider} from now on.", by.label));
        small_button(look, &format!("prefer-{id}"), "Use this one").on_press(move |s: &mut H, _: &mut Tx| {
            if !s.tools().accounts.is_busy() {
                send(s, Ask::Prefer { account: id.clone() }, Doing::Change(name.clone()));
            }
        })
    });
    let is_claude = service.id == CLAUDE;
    let signs = is_claude.then(|| {
        small_button(look, "claude-sign-in", "Sign in to Claude…")
            .on_press(|s: &mut H, tx: &mut Tx| s.terminal(claude(), tx))
    });
    let again = (is_claude && at == 0).then(|| {
        let id = id.clone();
        small_button(look, "claude-again", "Check again").on_press(move |s: &mut H, _: &mut Tx| {
            if !s.tools().accounts.is_busy() {
                let done = "Claude Code is asked again who is signed in and which models there are.";
                send(s, Ask::Again { service: CLAUDE.into(), account: id.clone() }, Doing::Change(done.into()));
            }
        })
    });
    let update = (is_claude && at == 0).then(|| {
        let update = small_button(look, "claude-update", "Update Claude Code…");
        let update = update.help("Newer Claude models come with a newer Claude Code.");
        update.on_press(|s: &mut H, tx: &mut Tx| s.go(Place::SetUp, tx))
    });
    let leaving = state.removing.as_ref() == Some(&id);
    let asks = id.clone();
    let remove = (is_own && !leaving).then(|| {
        small_button(look, &format!("remove-{id}"), "Remove…")
            .on_press(move |s: &mut H, _: &mut Tx| s.tools_mut().accounts.removing = Some(asks.clone()))
    });
    // Those of Claude need a line of their own.
    let below =
        is_claude.then(|| row().w_full().flex_wrap().gap(space::XS).children(signs).children(again).children(update));
    let line = line(look, &format!("account-{id}"))
        .child(look::project(look, &apart(&provider), LETTERS))
        .child(words(provider.clone(), text::BODY, look.text).nowrap())
        .children(label)
        .child(words(how, text::SMALL, look.muted).truncate().shrink())
        .children(used)
        .children(untried)
        .child(spacer())
        .children(prefer)
        .children(remove);
    let trouble = by.trouble.clone().map(|why| {
        // There is a button for the command.
        let why = if is_claude { why.replace(" Run `claude auth login`.", "") } else { why };
        let tried = format!("an account at {provider} ({}) that is connected", service.id);
        let to_paste = report(&tried, &why);
        let help = small_button(look, &format!("help-{}", by.id), "Ask for help…")
            .on_press(move |s: &mut H, _: &mut Tx| s.tools_mut().accounts.report = Some(to_paste.clone()));
        let why = words(why, text::SMALL, look.waits).role("alert").grow(1.0).min_w(0.0).wrap_anywhere();
        row().w_full().items_center().gap(space::S).child(why).child(help)
    });
    let sure = leaving.then(|| {
        let still = match by.from {
            From::Key => format!(
                "The app deletes the key. It still works at {provider}: delete it there too if nobody needs it."
            ),
            From::Elsewhere => {
                "The app doesn't use that program any more. The program itself stays signed in.".to_owned()
            }
            _ => format!("The app deletes its sign-in at {provider}."),
        };
        let done = format!("{} is removed.", by.label);
        let yes =
            small_button(look, &format!("remove-for-good-{id}"), "Remove").on_press(move |s: &mut H, _: &mut Tx| {
                if !s.tools().accounts.is_busy() {
                    send(s, Ask::Remove { account: id.clone() }, Doing::Change(done.clone()));
                }
            });
        let no = small_button(look, "keep-account", "Keep")
            .on_press(|s: &mut H, _: &mut Tx| s.tools_mut().accounts.removing = None);
        let says = words(still, text::SMALL, look.text).grow(1.0).min_w(0.0).wrap();
        row().w_full().items_center().gap(space::S).child(says).child(no).child(yes)
    });
    // Tab goes on in here after a button that is gone.
    col()
        .key(format!("about-{}", by.id))
        .w_full()
        .gap(space::XS)
        .child(line)
        .children(trouble)
        .children(below)
        .children(sure)
}

/// Every provider that can be connected.
fn others<H: ToolsHost>(s: &H, all: &[Service]) -> El {
    let look = s.look();
    let state = &s.tools().accounts;
    let search = state.search.text.trim().to_lowercase();
    let is_open = |one: &Service| state.open.as_ref().is_some_and(|open| open.service == one.id);
    // Claude Code is there once, whoever is signed in with it.
    let offered = |one: &&Service| !one.ways.is_empty() && (one.id != CLAUDE || one.accounts.is_empty());
    let offered: Vec<&Service> = all.iter().filter(offered).collect();
    let mut found: Vec<&Service> = if search.is_empty() {
        FIRST.iter().filter_map(|id| offered.iter().find(|one| one.id == *id).copied()).collect()
    } else {
        let mut found: Vec<&Service> = offered
            .iter()
            .filter(|one| {
                let names = [shown(one).name, one.name.clone(), one.id.clone()];
                names.iter().any(|name| name.to_lowercase().contains(&search))
            })
            .copied()
            .collect();
        found.sort_by_key(|one| !shown(one).name.to_lowercase().starts_with(&search));
        found
    };
    let more = found.len().saturating_sub(SHOWN);
    found.truncate(SHOWN);
    // The one that is filled in now doesn't go away while somebody searches.
    if let Some(open) =
        offered.iter().find(|one| is_open(one)).filter(|open| !found.iter().any(|one| one.id == open.id))
    {
        found.insert(0, open);
    }
    let mut rows: Vec<El> = found.iter().map(|one| offer(s, one)).collect();
    let note = |says: String| words(says, text::SMALL, look.muted).w_full().wrap();
    if search.is_empty() {
        rows.push(note(format!("{} more. Type a name to find one.", offered.len() - found.len())));
    } else if found.is_empty() {
        rows.push(note(format!("There is no provider called \"{}\".", state.search.text.trim())));
    } else if more > 0 {
        rows.push(note(format!("{more} more have this in their name.")));
    }
    let field = TextInput::new(&state.search)
        .label("Find a provider")
        .placeholder("Find a provider")
        .width(None)
        .on_edit(|s: &mut H| &mut s.tools_mut().accounts.search)
        .build(&look.kit())
        .key("find-service");
    rows.insert(0, el().w_full().child(field));
    let about = "With a subscription that you have, or with an API key that is paid by use.";
    section(look, "Connect a provider", about, rows, None)
}

/// A provider with one button. What it opens has the ways in.
fn offer<H: ToolsHost>(s: &H, service: &Service) -> El {
    let look = s.look();
    let open = s.tools().accounts.open.as_ref().filter(|open| open.service == service.id);
    let Named { name, about } = shown(service);
    let first = sorted(service).first().map_or(0, |(at, _)| *at);
    let id = service.id.clone();
    let is_open = open.is_some();
    let says = if is_open {
        "Close"
    } else if service.accounts.is_empty() {
        "Connect"
    } else {
        "Connect another"
    };
    let connect = small_button(look, &format!("way-{id}-{first}"), says).label(format!("{says}: {name}"));
    let connect = connect.on_press(move |s: &mut H, _: &mut Tx| {
        let state = &mut s.tools_mut().accounts;
        state.done = None;
        state.open = (!is_open).then(|| Open::new(&id, first));
    });
    let line = line(look, &format!("service-{}", service.id))
        .child(look::project(look, &apart(&name), LETTERS))
        .child(words(name, text::BODY, look.text).nowrap())
        .child(words(about, text::SMALL, look.muted).truncate().shrink())
        .child(spacer())
        .child(connect);
    let panel = open.and_then(|open| Some(way_in(s, service, service.ways.get(open.at)?, open)));
    // Tab goes on in here when a key is saved and its field goes.
    col().key(format!("ways-into-{}", service.id)).w_full().gap(space::XS).child(line).children(panel)
}

/// The ways into a provider with more than one: that with a subscription first, and what is old behind a button.
fn ways<H: ToolsHost>(s: &H, service: &Service, open: &Open) -> Option<El> {
    let look = s.look();
    let all = sorted(service);
    if all.len() < 2 {
        return None;
    }
    let old = |at: usize| service.ways.get(at).is_some_and(|way| named(service, way).old);
    let others = open.others || old(open.at);
    let buttons = all.iter().filter(|(at, _)| others || !old(*at)).map(|(at, way)| {
        let (id, at) = (service.id.clone(), *at);
        let is_on = open.at == at;
        let button = small_button(look, &format!("pick-way-{at}"), &named(service, way).says).a11y_selected(is_on);
        let button = if is_on { button.fill(look.selected) } else { button };
        button.on_press(move |s: &mut H, _: &mut Tx| {
            if !is_on {
                s.tools_mut().accounts.open = Some(Open { others, ..Open::new(&id, at) });
            }
        })
    });
    let more = (!others && all.iter().any(|(at, _)| old(*at))).then(|| {
        small_button(look, "other-ways", "Other ways").on_press(|s: &mut H, _: &mut Tx| {
            if let Some(open) = &mut s.tools_mut().accounts.open {
                open.others = true;
            }
        })
    });
    Some(row().key("ways").w_full().flex_wrap().gap(space::XS).children(buttons).children(more))
}

/// What is typed for a way in, and the button that does it.
fn way_in<H: ToolsHost>(s: &H, service: &Service, way: &Way, open: &Open) -> El {
    let look = s.look();
    let answers = open.answers();
    let mut so_far = Answers::new();
    let mut fields = Vec::new();
    for asked in &way.asks {
        if asked.applies(&so_far) {
            fields.push(question(s, asked, open));
            if let Some(said) = answers.get(&asked.name).or(asked.usual.as_ref()) {
                so_far.insert(asked.name.clone(), said.clone());
            }
        }
    }
    let Named { name, .. } = shown(service);
    let (about, does) = match way.kind {
        WayKind::Key => (
            format!("The key is tried at {name}, where that costs nothing. It {KEPT}"),
            "Save the key",
        ),
        WayKind::Browser => (
            format!("Opens a page of {name} in your browser. Your sign-in {KEPT}"),
            "Open the page",
        ),
        WayKind::Elsewhere if service.id == CLAUDE => (
            "Uses your Claude subscription through the Claude Code on this computer (2.1.248 or newer), with whoever is signed in there. This app never reads \
             that sign-in. If nobody is signed in yet, a button for it shows after this."
                .to_owned(),
            "Use Claude Code",
        ),
        WayKind::Elsewhere => ("Uses the sign-in of another program on this computer. The app doesn't copy it.".to_owned(), "Use it"),
    };
    let key = (way.kind == WayKind::Key).then(|| {
        secret(
            look,
            "service-key",
            "The key",
            &open.key,
            |s: &mut H| {
                let State { open, nowhere, .. } = &mut s.tools_mut().accounts;
                open.as_mut().map_or_else(|| nowhere.insert(covered()), |open| &mut open.key)
            },
            go,
        )
    });
    // Where one gets a key, and for a wrong one what else can be done.
    let page = (way.kind == WayKind::Key).then(|| get_key(&service.id)).flatten().map(|page| {
        small_button(look, "get-key", &format!("Get a key at {name}")).on_press(move |s: &mut H, tx: &mut Tx| {
            if let Err(why) = tx.open_url(page) {
                s.say(format!("The browser doesn't open: {why}. The page is {page}."));
            }
        })
    });
    let anyway = open.refused.is_some().then(|| {
        let help = "For an address of your own that stands in for this provider.";
        small_button(look, "save-anyway", "Save it anyway").help(help).on_press(|s: &mut H, _: &mut Tx| save_anyway(s))
    });
    let has_more = page.is_some() || anyway.is_some();
    let more = has_more.then(|| row().w_full().flex_wrap().gap(space::S).children(page).children(anyway));
    let wrong = open.wrong.clone().map(|wrong| words(wrong, text::SMALL, look.failed).role("alert").w_full().wrap());
    let busy = s.tools().accounts.is_busy();
    let act = look::button(look, "do-way", if busy { "One moment…" } else { does })
        .fill(look.accent)
        .on_press(|s: &mut H, _: &mut Tx| go(s));
    let last = row().w_full().items_center().gap(space::S);
    let last = match key {
        Some(key) => last.child(key).child(act),
        None => last.child(act),
    };
    let about = words(about, text::SMALL, look.muted).w_full().wrap();
    let panel = col()
        .key("way-in")
        .role("group")
        .w_full()
        .padding(space::M)
        .gap(space::S)
        .radius(corner::ROW)
        .fill(look.sunken);
    panel.children(ways(s, service, open)).child(about).children(fields).child(last).children(wrong).children(more)
}

fn question<H: ToolsHost>(s: &H, asked: &Asked, open: &Open) -> El {
    let look = s.look();
    let title = if asked.needed { asked.title.clone() } else { format!("{} (not needed)", asked.title) };
    let about = asked.about.clone().map(|about| words(about, text::SMALL, look.muted).w_full().wrap());
    let picked = open.picked.get(&asked.name);
    let choices = asked.choices.iter().map(|(value, says)| {
        let (name, value) = (asked.name.clone(), value.clone());
        let button = small_button(look, &format!("pick-{name}-{value}"), says);
        let button = if picked == Some(&value) { button.fill(look.selected) } else { button };
        button.on_press(move |s: &mut H, _: &mut Tx| {
            if let Some(open) = &mut s.tools_mut().accounts.open {
                open.typed.remove(&name);
                open.picked.insert(name.clone(), value.clone());
            }
        })
    });
    let choices = (!asked.choices.is_empty()).then(|| row().w_full().flex_wrap().gap(space::XS).children(choices));
    let field = asked.open.then(|| {
        let name = asked.name.clone();
        let edit = open.typed.get(&name).cloned().unwrap_or_else(|| TextEdit::new(""));
        let hint = asked.usual.clone().or_else(|| asked.hint.clone()).unwrap_or_default();
        TextInput::new(&edit)
            .label(asked.title.clone())
            .placeholder(hint)
            .width(None)
            .on_edit(move |s: &mut H| {
                let State { open, nowhere, .. } = &mut s.tools_mut().accounts;
                let Some(open) = open else { return nowhere.insert(covered()) };
                open.typed.entry(name.clone()).or_insert_with(|| TextEdit::new(""))
            })
            .on_submit(|s: &mut H, _: &mut Tx| go(s))
            .build(&look.kit())
            .key(format!("answer-{}", asked.name))
    });
    col()
        .w_full()
        .gap(space::XS)
        .child(words(title, text::BODY, look.text).w_full().wrap())
        .children(about)
        .children(choices)
        .children(field)
}

/// A covered field.
fn secret<H: ToolsHost>(
    look: &Look,
    key: &'static str,
    hint: &str,
    edit: &TextEdit,
    of: impl Fn(&mut H) -> &mut TextEdit + 'static,
    done: impl Fn(&mut H) + 'static,
) -> El {
    assert!(edit.is_secure(), "a key is only typed into a covered field");
    let field = TextInput::new(edit)
        .secure()
        .label(hint.to_owned())
        .placeholder(hint.to_owned())
        .width(None)
        .on_edit(of)
        .on_submit(move |s: &mut H, _: &mut Tx| done(s))
        .build(&look.kit())
        .key(key);
    el().grow(1.0).min_w(0.0).child(field)
}

// Scenes

fn way(id: Option<&str>, kind: WayKind, label: &str, asks: Vec<Asked>) -> Way {
    Way { id: id.map(str::to_owned), kind, label: label.into(), asks }
}

pub(crate) fn services() -> Vec<Service> {
    let one = |id: &str, name: &str, ways| Service { id: id.into(), name: name.into(), ways, accounts: Vec::new() };
    let key = || way(None, WayKind::Key, "API key", Vec::new());
    let page = |id: &str, label: &str| way(Some(id), WayKind::Browser, label, Vec::new());
    let asked =
        |name: &str, title: &str| Asked { name: name.into(), title: title.into(), needed: true, ..Asked::default() };
    let hub = Asked {
        choices: vec![("github.com".into(), "GitHub.com".into()), ("enterprise".into(), "GitHub Enterprise".into())],
        ..asked("kind", "Which GitHub?")
    };
    let server = Asked {
        open: true,
        hint: Some("company.ghe.com".into()),
        only_if: vec![("kind".into(), true, "enterprise".into())],
        ..asked("server", "The address of your GitHub Enterprise")
    };
    let mut all = vec![
        one("anthropic", "Anthropic", vec![key()]),
        one(
            "claude-agent",
            "Claude Agent",
            vec![way(Some("claude-login"), WayKind::Elsewhere, "Claude Agent", Vec::new())],
        ),
        one(
            "github-copilot",
            "GitHub Copilot",
            vec![way(Some("device"), WayKind::Browser, "Login with GitHub Copilot", vec![hub, server])],
        ),
        one("google", "Gemini API key", vec![way(None, WayKind::Key, "Gemini API key", Vec::new())]),
        one(
            "openai",
            "OpenAI",
            vec![
                page("chatgpt", "Sign in with ChatGPT"),
                page("codex-browser", "Codex browser (legacy)"),
                page("codex-device", "Codex device code (legacy)"),
                key(),
            ],
        ),
        one(
            "opencode",
            "OpenCode",
            vec![page("device", "OpenCode account"), way(None, WayKind::Key, "API key (service account)", Vec::new())],
        ),
        one("openrouter", "OpenRouter", vec![key()]),
        one(
            "xai",
            "xAI",
            vec![
                page("device", "SuperGrok Subscription"),
                way(None, WayKind::Key, "Manually enter API Key", Vec::new()),
            ],
        ),
    ];
    all.extend(
        ["Alibaba", "Azure", "Cerebras", "Cohere", "DeepInfra", "Groq", "Mistral"]
            .map(|name| one(&name.to_lowercase(), name, vec![key()])),
    );
    all
}

fn account_of(id: &str, label: &str, from: From) -> Account {
    Account { id: id.into(), label: label.into(), from, trouble: None }
}

/// The page with these services, and nothing typed.
pub(crate) fn stage(look: Look, services: Vec<Service>) -> Window {
    let mut stage = crate::scenes::stage(look);
    stage.place = Place::Accounts(None);
    stage.tools_mut().accounts.services = Some(Ok(services));
    stage.tools_mut().accounts.asked = true;
    stage
}

/// Several are signed in, and one doesn't work.
pub(crate) fn several(look: Look) -> Window {
    let mut all = services();
    let mut give = |id: &str, accounts: Vec<Account>| {
        all.iter_mut().find(|one| one.id == id).expect("it is there").accounts = accounts
    };
    let old = "Claude Code isn't signed in. Run `claude auth login`.";
    give(
        "claude-agent",
        vec![Account { trouble: Some(old.into()), ..account_of("cred_claude", "Claude Agent", From::Elsewhere) }],
    );
    give("openai", vec![account_of("cred_work", "Work", From::Browser), account_of("cred_home", "OpenAI", From::Key)]);
    give("groq", vec![account_of("GROQ_API_KEY", "$GROQ_API_KEY", From::Variable)]);
    stage(look, all)
}

fn typing(look: Look) -> Window {
    let mut stage = stage(look, services());
    let mut open = Open::new("anthropic", 0);
    open.key.insert("sk-lamp-oil-4711");
    stage.tools_mut().accounts.open = Some(open);
    stage
}

fn not_a_key(look: Look) -> Window {
    let mut stage = typing(look);
    let state = &mut stage.tools_mut().accounts;
    let open = state.open.as_mut().expect("a key is typed");
    let key = taken(&mut open.key).expect("a key is typed");
    open.sent = true;
    let told = Update::Accounts { ticket: Ticket(1), told: Told::Key(KeyIs::Wrong) };
    answered(state, Doing::Save("anthropic".into(), key), &told, 0.0, &mut Tx::default());
    stage
}

fn many_ways(look: Look) -> Window {
    let mut stage = stage(look, services());
    stage.tools_mut().accounts.open = Some(Open::new("openai", 0));
    stage
}

fn connected(look: Look) -> Window {
    let mut all = services();
    all.iter_mut().find(|one| one.id == "anthropic").expect("it is there").accounts =
        vec![account_of("cred_new", "Anthropic", From::Key)];
    let mut stage = stage(look, all);
    let key = Key::new("sk-lamp-oil-4711").expect("it isn't empty");
    let told = Update::Accounts { ticket: Ticket(1), told: Told::Key(KeyIs::Works) };
    let state = &mut stage.tools_mut().accounts;
    answered(state, Doing::Save("anthropic".into(), key), &told, 0.0, &mut Tx::default());
    state.asked = true;
    stage
}

/// The services were asked for again meanwhile.
fn outdated(look: Look) -> Window {
    let mut stage = typing(look);
    stage.tools_mut().accounts.outdated = Some(
        "The agents can't be reached right now, because the part of the app that runs them didn't answer in time."
            .into(),
    );
    stage
}

fn asking(look: Look) -> Window {
    let mut stage = stage(look, services());
    let mut open = Open::new("github-copilot", 0);
    open.picked.insert("kind".into(), "enterprise".into());
    open.wrong = Some("This is missing: The address of your GitHub Enterprise".into());
    stage.tools_mut().accounts.open = Some(open);
    stage
}

fn in_the_browser(look: Look) -> Window {
    let mut stage = several(look);
    let sign_in = SignIn {
        id: "con_1".into(),
        address: "https://auth.openai.com/oauth/authorize?state=1".into(),
        says: "Complete authorization in your browser. This window will close automatically.".into(),
        notice: None,
        needs_code: false,
        takes_address: true,
    };
    let next = stage.clock() + 1e9;
    stage.tools_mut().accounts.browser =
        Some(Browser { service: "openai".into(), sign_in, code: covered(), given: None, fresh: 0, next });
    stage
}

/// A sign-in that failed, with what to paste about it.
fn went_wrong(look: Look) -> Window {
    let mut stage = stage(look, services());
    let state = &mut stage.tools_mut().accounts;
    let why = "Token exchange failed: 401 Unauthorized (invalid_grant) for someone@example.com";
    state.done = Some(format!("The sign-in at OpenAI didn't work: {why}"));
    state.report = Some(report("to sign in at OpenAI (openai) by chatgpt", why));
    stage
}

pub(crate) fn drawn(s: &Window, cx: &mut rune::Cx<Window>) -> El {
    s.pages.room(cx.window_size().0);
    view(s)
}

pub(crate) fn scenes() -> Vec<Scene> {
    let scene = |name, about, size, stage: fn(Look) -> Window| Scene::new(name, about, size, stage, drawn);
    vec![
        scene("accounts/none", "Nobody is signed in anywhere yet", (900.0, 560.0), |look| stage(look, services())),
        scene("accounts/key", "A key is typed for a service", (900.0, 760.0), typing),
        scene("accounts/key-wrong", "The provider doesn't know the key", (900.0, 760.0), not_a_key),
        scene("accounts/ways", "A provider with several ways", (900.0, 820.0), many_ways),
        scene("accounts/connected", "A key works, and the way back", (900.0, 620.0), connected),
        scene("accounts/outdated", "The same while a new look didn't work", (900.0, 720.0), outdated),
        scene("accounts/asks", "A service that wants to know more first", (900.0, 760.0), asking),
        scene("accounts/browser", "A sign-in that waits for the browser", (900.0, 900.0), in_the_browser),
        scene("accounts/wrong", "A sign-in that didn't work", (900.0, 760.0), went_wrong),
        scene("accounts/several", "Several accounts, one of them with trouble", (900.0, 760.0), several),
        scene("accounts/narrow", "The same in a narrow window", (420.0, 900.0), several),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use host::{Done, words as said_on};
    use rune::{ClipboardContent, Runtime};
    use types::Refusal;

    const SIZE: (f32, f32) = (900.0, 1600.0);
    const KEY: &str = "sk-lamp-oil-4711";

    fn page(stage: Window) -> Runtime<Window> {
        host::draw(stage, SIZE, drawn)
    }

    /// What opens takes a moment, and a click in the middle of that lands elsewhere.
    fn click(drawn: &mut Runtime<Window>, key: &str) {
        host::click(drawn, key);
        (0..60).for_each(|_| _ = drawn.frame(1.0 / 60.0));
    }

    fn asked(drawn: &Runtime<Window>) -> Vec<Ask> {
        let asks = drawn.state.done.iter().filter_map(|done| match done {
            Done::Sent(Command::Accounts(ask)) => Some(ask.clone()),
            _ => None,
        });
        asks.collect()
    }

    fn answer(drawn: &mut Runtime<Window>, update: impl FnOnce(Ticket) -> Update) {
        let (ticket, _) = drawn.state.tools().accounts.waits.clone().expect("something was asked for");
        let update = update(ticket);
        drawn.update(|s, tx| crate::hear(s, &update, tx));
        drawn.frame(0.0);
    }

    fn became(is: KeyIs) -> impl FnOnce(Ticket) -> Update {
        move |ticket| Update::Accounts { ticket, told: Told::Key(is) }
    }

    fn type_key(drawn: &mut Runtime<Window>, field: &str, text: &str) {
        click(drawn, field);
        drawn.paste_content(ClipboardContent::new(text));
        drawn.frame(0.0);
    }

    #[test]
    fn a_key_goes_to_the_harness_once_and_shows_nowhere() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-anthropic-0");
        type_key(&mut drawn, "service-key", &format!(" {KEY}\n"));
        assert!(!said_on(&mut drawn).contains("lamp-oil"));
        assert_eq!(asked(&drawn), []);
        click(&mut drawn, "do-way");
        let save = |anyway| Ask::Save {
            service: "anthropic".into(),
            key: Key::new(KEY).unwrap(),
            answers: Answers::new(),
            anyway,
        };
        assert_eq!(asked(&drawn), [save(false)]);
        // It is gone from here before the harness said anything, and a second click sends nothing.
        assert_eq!(drawn.state.tools().accounts.open.as_ref().unwrap().key.text, "");
        click(&mut drawn, "do-way");
        assert_eq!(asked(&drawn).len(), 1);
        assert!(!format!("{:?}", drawn.state.done).contains("lamp-oil"));
        answer(&mut drawn, became(KeyIs::Works));
        let said = said_on(&mut drawn);
        assert!(said.contains("Anthropic is connected: the key works."), "{said}");
        assert!(drawn.state.tools().accounts.open.is_none());
        // The list is read again.
        drawn.update(|s, tx| _ = poll(s, tx));
        assert_eq!(asked(&drawn)[1..], [Ask::Look]);
        click(&mut drawn, "back-to-talk");
        assert!(matches!(drawn.state.done.last(), Some(Done::Went(_))));
    }

    #[test]
    fn a_key_that_the_provider_does_not_know_is_said_and_is_saved_only_when_the_user_insists() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-anthropic-0");
        type_key(&mut drawn, "service-key", KEY);
        click(&mut drawn, "do-way");
        answer(&mut drawn, became(KeyIs::Wrong));
        let said = said_on(&mut drawn);
        assert!(said.contains("Anthropic doesn't know this key, so it wasn't saved."), "{said}");
        assert!(
            said.contains("Get a key at Anthropic") && !said.contains("lamp-oil") && !said.contains("Back"),
            "{said}"
        );
        // The list isn't read again, because nothing changed.
        assert!(drawn.state.tools().accounts.asked);
        click(&mut drawn, "save-anyway");
        let key = Key::new(KEY).unwrap();
        let save = Ask::Save { service: "anthropic".into(), key, answers: Answers::new(), anyway: true };
        assert_eq!(asked(&drawn).last(), Some(&save));
        answer(&mut drawn, became(KeyIs::NotTried { why: String::new() }));
        assert!(said_on(&mut drawn).contains("The key for Anthropic is saved, but not tried yet. Whether it works"));
        // It is said beside the account too, until another key works.
        let mut all = services();
        all[0].accounts = vec![account_of("cred_new", "Anthropic", From::Key)];
        drawn.state.tools_mut().accounts.services = Some(Ok(all));
        drawn.update(|s, _| s.tools_mut().accounts.done = None);
        drawn.frame(0.0);
        assert!(said_on(&mut drawn).contains("not tried yet"));
        // Whoever closes it leaves no key behind.
        for leave in ["way-openrouter-0", "way-anthropic-0"] {
            click(&mut drawn, "way-anthropic-0");
            type_key(&mut drawn, "service-key", KEY);
            click(&mut drawn, "do-way");
            answer(&mut drawn, became(KeyIs::Wrong));
            click(&mut drawn, leave);
            let open = drawn.state.tools().accounts.open.as_ref();
            assert!(open.is_none_or(|open| open.refused.is_none()));
        }
    }

    #[test]
    fn old_ways_show_to_who_looks_for_them() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-openai-0");
        let said = said_on(&mut drawn);
        assert!(said.contains("With your ChatGPT subscription") && !said.contains("Codex"), "{said}");
        click(&mut drawn, "other-ways");
        click(&mut drawn, "pick-way-2");
        assert_eq!(drawn.state.tools().accounts.open.as_ref().unwrap().at, 2);
        assert!(said_on(&mut drawn).contains("Codex device code"));
        click(&mut drawn, "pick-way-3");
        assert!(drawn.find("service-key").is_some());
    }

    #[test]
    fn a_key_that_was_refused_or_not_sent_stays_nowhere() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-anthropic-0");
        click(&mut drawn, "do-way");
        assert!(said_on(&mut drawn).contains("The key is missing."));
        assert_eq!(asked(&drawn), []);
        type_key(&mut drawn, "service-key", KEY);
        click(&mut drawn, "do-way");
        answer(&mut drawn, |ticket| Update::Refused { ticket, why: Refusal::Failed("No.".into()) });
        assert_eq!(drawn.state.tools().accounts.open.as_ref().unwrap().key.text, "");
        // Whoever leaves the page leaves no key on it, and picking something else takes it too.
        type_key(&mut drawn, "service-key", KEY);
        click(&mut drawn, "way-openrouter-0");
        assert_eq!(drawn.state.tools().accounts.open.as_ref().unwrap().key.text, "");
        type_key(&mut drawn, "service-key", KEY);
        drawn.state.place = Place::Home;
        drawn.update(|s, tx| assert!(poll(s, tx)));
        assert!(drawn.state.tools().accounts.open.is_none());
        assert_eq!(asked(&drawn).len(), 1);
    }

    #[test]
    fn what_a_service_wants_to_know_is_asked_first() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-github-copilot-0");
        click(&mut drawn, "do-way");
        assert!(said_on(&mut drawn).contains("This is missing: Which GitHub?"));
        click(&mut drawn, "pick-kind-enterprise");
        assert!(said_on(&mut drawn).contains("The address of your GitHub Enterprise"));
        type_key(&mut drawn, "answer-server", "lamps.ghe.com");
        click(&mut drawn, "do-way");
        let answers = [("kind", "enterprise"), ("server", "lamps.ghe.com")].map(|(a, b)| (a.to_owned(), b.to_owned()));
        let begin = Ask::Begin { service: "github-copilot".into(), way: "device".into(), answers: answers.into() };
        assert_eq!(asked(&drawn), [begin]);
    }

    fn sign_in(id: &str, needs_code: bool) -> SignIn {
        SignIn {
            id: id.into(),
            address: format!("https://auth.example/{id}"),
            says: "Look there.".into(),
            notice: None,
            needs_code,
            takes_address: false,
        }
    }

    #[test]
    fn a_sign_in_in_the_browser_is_followed_to_its_end() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-openai-0");
        click(&mut drawn, "do-way");
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::SignIn(sign_in("con_1", true)) });
        assert!(said_on(&mut drawn).contains("Sign in at OpenAI in your browser"));
        type_key(&mut drawn, "sign-in-code", KEY);
        assert!(!said_on(&mut drawn).contains("lamp-oil"));
        click(&mut drawn, "give-code");
        let (service, id) = ("openai".to_owned(), "con_1".to_owned());
        let code = Ask::Code { service: service.clone(), sign_in: id.clone(), code: Key::new(KEY).unwrap() };
        assert_eq!(asked(&drawn).last(), Some(&code));
        answer(&mut drawn, Update::Done);
        let look = |drawn: &mut Runtime<Window>| {
            drawn.state.tools_mut().accounts.browser.as_mut().unwrap().next = 0.0;
            drawn.update(|s, tx| _ = poll(s, tx));
        };
        look(&mut drawn);
        assert_eq!(asked(&drawn).last(), Some(&Ask::HowIs { service, sign_in: id }));
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::Goes(Goes::Waits) });
        assert!(said_on(&mut drawn).contains("Sign in at OpenAI in your browser"));
        look(&mut drawn);
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::Goes(Goes::Done) });
        let said = said_on(&mut drawn);
        assert!(said.contains("You are signed in at OpenAI.") && !said.contains("in your browser"), "{said}");
    }

    #[test]
    fn whatever_goes_wrong_can_be_pasted_without_a_secret() {
        let pasted = |drawn: &Runtime<Window>| drawn.state.tools().accounts.report.clone();
        let failed = |ticket| Update::Refused { ticket, why: Refusal::Failed(format!("401 for {KEY}")) };
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-anthropic-0");
        type_key(&mut drawn, "service-key", KEY);
        click(&mut drawn, "do-way");
        answer(&mut drawn, failed);
        let said = said_on(&mut drawn);
        assert!(said.contains("Tried: to save a key for Anthropic (anthropic)"), "{said}");
        assert!(said.contains("Answer: 401 for [left out]") && !said.contains("lamp-oil"), "{said}");
        click(&mut drawn, "copy-report");
        let copied = drawn.take_copy_request().expect("it was copied").to_string();
        assert_eq!(Some(copied), pasted(&drawn));
        // What is tried next has a report of its own, at each step.
        for goes in [Some(Goes::Failed(format!("No {KEY}"))), Some(Goes::Expired), None] {
            click(&mut drawn, "way-openai-0");
            click(&mut drawn, "do-way");
            assert_eq!(pasted(&drawn), None);
            answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::SignIn(sign_in("con_1", false)) });
            drawn.state.tools_mut().accounts.browser.as_mut().unwrap().next = 0.0;
            drawn.update(|s, tx| _ = poll(s, tx));
            answer(&mut drawn, |ticket| match goes {
                Some(goes) => Update::Accounts { ticket, told: Told::Goes(goes) },
                None => failed(ticket),
            });
            let report = pasted(&drawn).expect("something to paste");
            assert!(report.contains("to sign in at OpenAI (openai) by chatgpt") && !report.contains(KEY), "{report}");
        }
        // An account that doesn't work has one too, without what the user calls it.
        let mut drawn = page(several(Look::dark()));
        click(&mut drawn, "help-cred_claude");
        let report = pasted(&drawn).expect("something to paste");
        assert!(report.contains("Claude (claude-agent)") && report.contains("isn't signed in"), "{report}");
        assert!(!said_on(&mut drawn).contains("claude auth login"));
        click(&mut drawn, "close-report");
        assert_eq!(pasted(&drawn), None);
    }

    #[test]
    fn a_code_stays_nowhere_when_the_page_is_left_or_the_service_repeats_it() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-openai-0");
        click(&mut drawn, "do-way");
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::SignIn(sign_in("con_1", true)) });
        type_key(&mut drawn, "sign-in-code", "lampoil");
        drawn.state.place = Place::Home;
        drawn.update(|s, tx| assert!(poll(s, tx)));
        assert_eq!(drawn.state.tools().accounts.browser.as_ref().unwrap().code.text, "");
        drawn.state.place = Place::Accounts(None);
        drawn.frame(0.0);
        type_key(&mut drawn, "sign-in-code", "lampoil");
        click(&mut drawn, "give-code");
        answer(&mut drawn, Update::Done);
        drawn.state.tools_mut().accounts.browser.as_mut().unwrap().next = 0.0;
        drawn.update(|s, tx| _ = poll(s, tx));
        let why = Goes::Failed("The code lampoil is too old.".into());
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::Goes(why) });
        let said = said_on(&mut drawn);
        assert!(said.contains("is too old") && !said.contains("lampoil"), "{said}");
    }

    #[test]
    fn a_key_that_is_typed_stays_when_something_else_is_done() {
        let mut drawn = page(several(Look::dark()));
        click(&mut drawn, "prefer-cred_home");
        click(&mut drawn, "way-anthropic-0");
        type_key(&mut drawn, "service-key", KEY);
        answer(&mut drawn, Update::Done);
        assert_eq!(drawn.state.tools().accounts.open.as_ref().expect("still open").key.text, KEY);
        // After its own answer it closes.
        click(&mut drawn, "do-way");
        answer(&mut drawn, became(KeyIs::Works));
        assert!(drawn.state.tools().accounts.open.is_none());
    }

    #[test]
    fn a_second_sign_in_ends_the_first_and_giving_up_ends_it_too() {
        let mut drawn = page(stage(Look::dark(), services()));
        let cancel = |id: &str| Ask::Cancel { service: "openai".into(), sign_in: id.into() };
        for id in ["con_1", "con_2"] {
            click(&mut drawn, "way-openai-0");
            click(&mut drawn, "do-way");
            answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::SignIn(sign_in(id, false)) });
        }
        assert!(asked(&drawn).contains(&cancel("con_1")) && !asked(&drawn).contains(&cancel("con_2")));
        click(&mut drawn, "stop-sign-in");
        assert_eq!(asked(&drawn).last(), Some(&cancel("con_2")));
        assert!(drawn.state.tools().accounts.browser.is_none());
    }

    #[test]
    fn an_account_goes_only_after_a_second_click_and_a_variable_never() {
        let mut drawn = page(several(Look::dark()));
        let said = said_on(&mut drawn);
        for wanted in
            ["Claude Code isn't signed in", "with the variable GROQ_API_KEY", "with Claude Code on this computer"]
        {
            assert!(said.contains(wanted), "{wanted} is missing from:\n{said}");
        }
        click(&mut drawn, "remove-cred_home");
        assert!(said_on(&mut drawn).contains("It still works at OpenAI"));
        assert_eq!(asked(&drawn), []);
        click(&mut drawn, "keep-account");
        click(&mut drawn, "prefer-cred_home");
        assert_eq!(asked(&drawn), [Ask::Prefer { account: "cred_home".into() }]);
        answer(&mut drawn, Update::Done);
        click(&mut drawn, "remove-cred_home");
        click(&mut drawn, "remove-for-good-cred_home");
        assert_eq!(asked(&drawn).last(), Some(&Ask::Remove { account: "cred_home".into() }));
        assert!(drawn.presented("remove-GROQ_API_KEY").is_none() && drawn.presented("prefer-GROQ_API_KEY").is_none());
        click(&mut drawn, "claude-sign-in");
        assert_eq!(
            drawn.state.part.ran.iter().map(|run| run.command.as_str()).collect::<Vec<_>>(),
            ["claude auth login"]
        );
    }

    #[test]
    fn claude_code_is_asked_again_and_its_newer_version_is_one_click_away() {
        let mut drawn = page(several(Look::dark()));
        click(&mut drawn, "claude-again");
        let again = Ask::Again { service: "claude-agent".into(), account: "cred_claude".into() };
        assert_eq!(asked(&drawn), [again]);
        answer(&mut drawn, Update::Done);
        assert!(said_on(&mut drawn).contains("Claude Code is asked again"));
        click(&mut drawn, "claude-update");
        assert!(drawn.state.done.contains(&Done::Went(Place::SetUp)));
    }

    #[test]
    fn one_of_the_many_is_found_by_its_name() {
        let mut drawn = page(stage(Look::dark(), services()));
        assert!(drawn.presented("way-mistral-0").is_none());
        assert!(said_on(&mut drawn).contains("7 more. Type a name"));
        type_key(&mut drawn, "find-service", "mist");
        assert!(drawn.presented("way-mistral-0").is_some() && drawn.presented("way-openai-0").is_none());
        type_key(&mut drawn, "find-service", "x");
        assert!(said_on(&mut drawn).contains("no provider called"));
    }

    /// Letters, one after the other, for whatever has the keyboard.
    fn writes(drawn: &mut Runtime<Window>, text: &str) {
        for letter in text.chars() {
            let key = rune::KeyEvent { key: rune::Key::Text(letter.to_string()), mods: rune::Mods::NONE };
            drawn.key(key.clone());
            drawn.key_up(key);
            (0..3).for_each(|_| _ = drawn.frame(1.0 / 60.0));
        }
    }

    /// The service answers late, while the user types the key for another one. None of it may go to the first.
    #[test]
    fn a_key_stays_in_its_field_when_a_sign_in_elsewhere_goes_on() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-openai-0");
        click(&mut drawn, "do-way");
        click(&mut drawn, "way-anthropic-0");
        click(&mut drawn, "service-key");
        writes(&mut drawn, "sk-lamp");
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::SignIn(sign_in("con_1", true)) });
        writes(&mut drawn, "-oil");
        let typed = |drawn: &Runtime<Window>| {
            let state = &drawn.state.tools().accounts;
            let key = state.open.as_ref().map(|open| open.key.text.clone());
            (key, state.browser.as_ref().map(|browser| browser.code.text.clone()))
        };
        assert_eq!(typed(&drawn), (Some("sk-lamp-oil".into()), Some(String::new())));
        // It ends, and says so above.
        drawn.state.tools_mut().accounts.browser.as_mut().unwrap().next = 0.0;
        drawn.update(|s, tx| _ = poll(s, tx));
        answer(&mut drawn, |ticket| Update::Accounts { ticket, told: Told::Goes(Goes::Expired) });
        writes(&mut drawn, "-4711");
        assert_eq!(typed(&drawn), (Some(KEY.into()), None));
        // Another window signs somebody in, so the page has a row more.
        let mut all = services();
        all[0].accounts = vec![account_of("cred_new", "New", From::Key)];
        drawn.state.tools_mut().accounts.looks = Some(Ticket(900));
        drawn.update(|s, tx| {
            crate::hear(s, &Update::Accounts { ticket: Ticket(900), told: Told::Services(all) }, tx);
        });
        writes(&mut drawn, "!");
        assert_eq!(typed(&drawn), (Some(format!("{KEY}!")), None));
    }

    /// The key of one is on its way, and the user types the next one.
    #[test]
    fn a_key_stays_in_its_field_when_another_is_saved() {
        let mut drawn = page(stage(Look::dark(), services()));
        click(&mut drawn, "way-anthropic-0");
        type_key(&mut drawn, "service-key", "sk-first");
        click(&mut drawn, "do-way");
        click(&mut drawn, "way-openrouter-0");
        click(&mut drawn, "service-key");
        writes(&mut drawn, "sk-lamp");
        answer(&mut drawn, became(KeyIs::Works));
        writes(&mut drawn, "-oil");
        let open = drawn.state.tools().accounts.open.as_ref().expect("it is still open");
        assert_eq!((&*open.service, &*open.key.text), ("openrouter", "sk-lamp-oil"));
    }
}
