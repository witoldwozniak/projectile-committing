//! Web pages, in OpenCode's browser pane: a Chromium that runs as a program of its own and hands its picture and its input
//! over (`crates/display/README.md` says where it comes from). This is the only file that knows it.
//!
//! Four kinds of pages, and none can reach what another has:
//!
//! - **The user's** have the sign-ins that the user made here, and keep them.
//! - **The agents'** each run in a private profile that is gone with the tab. They never see the user's.
//! - **A page of the project**, which an agent wrote, gets no sign-ins and no network. Everything it asks for comes to a
//!   [`Gate`] of its own. It gets the files of the project that agents may read, or it runs its scripts, but never both
//!   ([`May`]).
//! - **A page of another part of this app**, such as an editor, has a profile of its own that ends with it. Its address
//!   holds a secret, so it isn't said, stored or sent anywhere.

use rune::time::{SystemTime, UNIX_EPOCH};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::Sender;
use std::time::Duration;

use browser_pane::prompts::{DialogGate, PermissionDecision};
use browser_pane::protocol::{DialogKind, RemoteProxyConfig};
use browser_pane::{BrowserHost, BrowserTab, ContextKind, EmbedKeyOutcome, EngineStatus};
use look::{Look, space, text};
use rune::{El, FileDialogOptions, Ime, Key, KeyEvent, ScrollSpec, TextEdit, Tx, Waker, col, row};
use rune_kit::TextInput;
use rune_theme_opencode::icons;
use serde_json::{Value, json};
use types::agents::DisplayRefusal;
use types::{Command, Item, Profile, Ticket};

use crate::canvas::Ask;
use crate::files::{self, Id};
use crate::gate::{self, Asks, Content, Gate, May};
use crate::kind::Kind;
use crate::{DisplayHost, Focus, Seen, State, frame, offers, opened, shortcuts, trouble};

/// The browser and the user's sign-ins are in `~/.local/state` under this name.
pub const HOME: &str = "projectile-committing";

#[derive(Default)]
pub struct Web {
    /// Made with the first page. Without one, nothing of the browser runs or is looked for.
    host: Option<BrowserHost>,
    pages: HashMap<Page, Open>,
    /// The tabs with a page of the user's that the user opened in this window. Any other waits for a click, whoever put it
    /// on the display.
    allowed: HashSet<(String, String)>,
    /// The session and the tab of the page that opened another one last, until that one is there.
    opens: Option<(String, String)>,
    /// Counts the pages of the project, for a name that no two have.
    count: u64,
    /// What the user chose for pages of the project, where it isn't what the page itself suggests.
    may: HashMap<Id, May>,
    /// The files that pages of the project wait for.
    beside: HashMap<Ticket, Beside>,
    /// The browser can't run here, so links open in the user's own. It is known once a page was opened.
    failed: bool,
    /// The pages of the project that are on screen and didn't open, because this computer refused them a port or a thread,
    /// and why.
    shut: HashMap<Id, String>,
    #[cfg(test)]
    refuses: bool,
    /// The user is asked where to save a file. There is one such window at a time.
    saves: bool,
    /// Stands where the page's picture would, in scenes: they have no browser.
    stand_in: Option<rune::Image>,
    /// And why it would fail to load.
    pub fails: Option<String>,
    /// The window closes, and the pages are asked whether that loses something.
    leaves: Option<Leaving>,
    /// What the browser says itself about a page that can't be shown is open.
    pub more: bool,
}

/// The browser asks for this one by itself.
const ICON: &str = "favicon.ico";

/// A page, by where it stands.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Page {
    /// On a tab of a session.
    Tab(String, String),
    /// A file, wherever it is shown.
    File(Id),
    /// One that another part serves on this computer, by its address.
    Own(String),
}

struct Open {
    /// The browser's own number for it.
    id: u64,
    /// The address field. It follows the page unless the user types in it.
    address: TextEdit,
    typing: bool,
    /// The answer that is typed to the question of the page with this number.
    reply: Option<(u64, TextEdit)>,
    /// The user closes its tab.
    closes: Option<Closes>,
    /// The tab of the page that opened it, in the same session.
    opener: Option<String>,
    /// The number of what [`TELLS_ITS_END`] asked such a page.
    ends: Option<u64>,
    /// The question with a field that it asks, by its number.
    asked: Option<u64>,
    /// The number of what [`IS_THERE`] asked it.
    comes: Option<u64>,
    /// This was entered in the field, and no page of the web has that address.
    refused: Option<String>,
    /// For a file: which content it has.
    version: u64,
    /// For a file: where all that it asks for goes, and the number of its profile.
    gate: Option<(Gate, u64)>,
    /// For a file: what it wanted and didn't get, last of all.
    without: Option<String>,
    /// For a file: it asked for another one while its scripts run.
    wants_files: bool,
    /// For a page of another part: whether it was still loading when it was told to stay ([`STAYS`]).
    stays: Option<bool>,
}

/// Waits until a page that another one opened closes itself. The engine opens it like any page, and such a one can't.
const TELLS_ITS_END: &str = "new Promise((ends) => { window.close = () => ends(true); })";

/// Waits until one can type in a page, which is before its last picture. Says when the page began, in milliseconds since 1970.
const IS_THERE: &str = "new Promise((is) => {
    const says = () => is(location.protocol === 'about:' ? 0 : performance.timeOrigin);
    if (document.readyState === 'loading') addEventListener('DOMContentLoaded', says); else says();
})";

/// Between "×" and the end of a page.
enum Closes {
    /// It was asked whether something in it isn't saved: the number of that question, and until when it can answer.
    Asked(u64, f64),
    /// It says so.
    Unsaved,
    /// It didn't answer. The question may still be answered.
    Hangs(u64),
}

/// The answers of all pages to the end of the window.
struct Leaving {
    /// The numbers of the questions, each with what the page is called.
    waits: Vec<(u64, String)>,
    until: f64,
    unsaved: Vec<String>,
}

/// So many seconds a page has to answer.
const ANSWERS: f64 = 2.0;

/// Goes to `address` in place of the page. One that stands still at a question of its own never gets there, so the browser gives
/// the tab a new page. That one can't go back.
fn leave_for(host: &mut BrowserHost, open: &mut Open, address: &str) {
    let tab = host.tab(open.id).filter(|tab| {
        let asked = tab.prompts.dialog.open();
        matches!(open.closes, Some(Closes::Hangs(_))) || asked.is_some_and(|asked| asked.kind != DialogKind::Leave)
    });
    let old = tab.map(|tab| {
        let asked = tab.prompts.dialog.open().map(|asked| asked.id);
        (tab.context.clone(), tab.prompts.agent_driven, asked)
    });
    let Some((context, is_agents, asked)) = old else { return host.navigate(open.id, address) };
    // The whole browser stands still while a question waits, and nobody could answer it once its page is gone.
    if let Some(asked) = asked {
        host.answer_dialog(open.id, asked, false, String::new(), true);
    }
    // First the new one: without any page the browser ends.
    let new = host.open_tab_with_context(address, Vec::new(), context, false, is_agents);
    host.close_tab(std::mem::replace(&mut open.id, new));
    (open.closes, open.reply) = (None, None);
}

/// Asks a page what a browser asks it before it closes: whether the user would lose something.
const WOULD_ASK: &str = "(() => { const asked = document.createEvent('BeforeUnloadEvent');
asked.initEvent('beforeunload', false, true); window.dispatchEvent(asked);
return asked.defaultPrevented || !!asked.returnValue; })()";

/// A file that a page of the project waits for.
struct Beside {
    page: Id,
    path: String,
    reply: Sender<Content>,
}

impl Beside {
    fn command(&self, session: String) -> Command {
        let (directory, input) = (self.page.0.clone(), json!({"path": self.path}));
        Command::Display { session, directory, method: "beside".to_owned(), input }
    }
}

/// Runs in a page of another part, which stays where it is: what it wants to go to opens like a link. The engine has no other
/// way to say so. A frame of another server can still move the page, and [`own_page`] offers the way back then.
const STAYS: &str = "(() => { const told = Symbol.for('display stays'); if (window[told]) return; window[told] = true;
navigation.addEventListener('navigate', (event) => {
    const to = new URL(event.destination.url);
    const saves = event.downloadRequest !== null && !/^https?:$/.test(to.protocol);
    if (to.origin === location.origin || saves || !event.cancelable) return;
    event.preventDefault();
    window.open(to.href, '_blank', 'noopener');
}) })()";

impl Web {
    /// The user opened the page on this tab, so it may have their sign-ins.
    pub fn allow(&mut self, session: &str, tab: &str) {
        self.allowed.insert((session.to_owned(), tab.to_owned()));
    }

    /// Whether a page opens here, as far as anybody knows.
    pub fn works(&self) -> bool {
        !self.failed
    }

    #[cfg(test)]
    pub fn fail(&mut self) {
        self.failed = true;
    }

    /// Lets go of all pages, as when their tabs are closed. Returns whether the user types an address in one.
    #[cfg(test)]
    pub fn let_go(&mut self) -> bool {
        self.pages.drain().any(|(_, open)| open.typing)
    }

    /// From now on, this computer gives pages of the project no port.
    #[cfg(test)]
    pub fn refuse(&mut self) {
        self.refuses = true;
    }

    /// Where all that a page of the project asks for goes.
    fn gate(&self, may: May, waker: &Waker) -> std::io::Result<Gate> {
        #[cfg(test)]
        if self.refuses {
            return Err(std::io::Error::other("Too many open files"));
        }
        Gate::new(may, waker.clone())
    }

    /// The plugin answered. Returns whether it was about a file for a page.
    pub fn brought(&mut self, ticket: Ticket, answer: &Result<Value, DisplayRefusal>) -> bool {
        let words = match answer {
            Ok(answer) => match answer["data"].as_str() {
                Some(data) => {
                    let Some(beside) = self.beside.remove(&ticket) else { return false };
                    // Without a receiver the page is closed, or stopped waiting.
                    let _ = beside.reply.send(Content::Base64(data.to_owned()));
                    return true;
                }
                None => "It arrived without content.",
            },
            Err(DisplayRefusal::NoPlugin) => "It gets such files when you open the app from its icon.",
            Err(DisplayRefusal::Refused(why) | DisplayRefusal::Failed(why)) => why,
        };
        self.not_brought(ticket, words)
    }

    /// The same when there was no answer of the plugin.
    pub fn not_brought(&mut self, ticket: Ticket, why: &str) -> bool {
        let Some(beside) = self.beside.remove(&ticket) else { return false };
        if beside.path != ICON
            && let Some(open) = self.pages.get_mut(&Page::File(beside.page))
        {
            open.without = Some(format!("The page did without {}. {why}", beside.path));
        }
        true
    }

    /// The connection was lost. Pages that waited for a file open anew, because its answer may never come.
    pub fn gap(&mut self) {
        for (_, beside) in std::mem::take(&mut self.beside) {
            self.close(&Page::File(beside.page));
        }
    }

    /// What the page `id` may do. Without scripts of its own it loses nothing with files.
    fn may(&self, id: &Id, text: &str) -> May {
        let suggests = if has_scripts(text) { May::RunScripts } else { May::HaveFiles };
        self.may.get(id).copied().unwrap_or(suggests)
    }

    /// The user chose what the page `id` may do. It opens anew.
    pub fn choose(&mut self, id: Id, may: May) {
        self.may.insert(id.clone(), may);
        self.shut.remove(&id);
        self.close(&Page::File(id));
    }

    fn close(&mut self, page: &Page) {
        let Some(open) = self.pages.remove(page) else { return };
        let asked = self.host_mut().tab(open.id).and_then(|tab| tab.prompts.dialog.open()).map(|asked| asked.id);
        if let Some(asked) = asked {
            self.host_mut().answer_dialog(open.id, asked, false, String::new(), true);
        }
        self.host_mut().close_tab(open.id);
        if let Some((_, count)) = open.gate {
            self.host_mut().drop_context(ContextKind::RemoteServer { server_id: alone(count), proxy: None });
        }
    }

    /// Draws `picture` where a page would be.
    pub fn stand_in(&mut self, picture: &[u8]) {
        let cache = rune::ImageCache::new(std::sync::Arc::new(|| {}));
        let picture = cache.load(picture.to_vec());
        picture.wait().expect("a picture that can be read");
        self.stand_in = Some(picture);
    }

    /// The title of the page that was opened last, and how the browser is.
    #[cfg(test)]
    pub fn says(&self) -> (String, String) {
        let title = self.host.as_ref().and_then(|host| host.tabs().last()).map(|tab| tab.title.clone());
        (title.unwrap_or_default(), format!("{:?}", self.host.as_ref().map(BrowserHost::status)))
    }

    /// Has the page that was opened last go to `address`, whatever it is.
    #[cfg(test)]
    pub fn go(&mut self, address: &str) {
        let id = self.host_mut().tabs().last().expect("a page is open").id;
        self.host_mut().navigate(id, address);
    }

    fn tab(&self, page: &Page) -> Option<&BrowserTab> {
        self.host.as_ref()?.tab(self.pages.get(page)?.id)
    }

    /// What the browser runs for. The surface is drawn only after a page was opened.
    /// The page that was opened last didn't load, and why.
    #[cfg(test)]
    pub fn last_failed(&mut self, why: Option<String>) {
        let id = self.host_mut().tabs().last().expect("a page is open").id;
        self.host_mut().set_tab_load_error(id, why);
    }

    fn host_mut(&mut self) -> &mut BrowserHost {
        self.host.as_mut().expect("a page is open")
    }
}

/// The profile that a page gets in the browser.
fn context(profile: Profile) -> ContextKind {
    match profile {
        Profile::User => ContextKind::Default,
        Profile::Agents => ContextKind::Private,
    }
}

/// The profile of a page that another one opened: the user's only when the other one certainly has it.
fn inherits(opener: Option<&ContextKind>) -> Profile {
    match opener {
        Some(ContextKind::Default) => Profile::User,
        _ => Profile::Agents,
    }
}

/// Whether a page has scripts, as far as its text says. This only decides what it shows first and what is offered: what it
/// may do is up to its [`Gate`].
fn has_scripts(text: &str) -> bool {
    text.to_lowercase().contains("<script")
}

/// What the browser calls the profile of the project's page with this number. No two have the same.
fn alone(count: u64) -> String {
    format!("project-{count}")
}

/// What the user typed as the address of a page. `None`: it's no page of the web.
pub fn address(words: &str) -> Option<String> {
    // It would go to a search engine as words, with the password.
    if offers::names_somebody(words) {
        return None;
    }
    let address = browser_pane::resolve_address(words);
    browser_pane::allowed_destination(&address, &[]).then_some(address)
}

/// Opens what is on screen, hides the rest, and closes what is gone. Returns whether something changed that is drawn.
pub fn poll<H: DisplayHost>(s: &mut H, seen: &[Seen], tx: &mut Tx) -> bool {
    let mut visible = Vec::new();
    for seen in seen {
        match &seen.item {
            Item::Web { address, profile } => {
                let tab = seen.tab.clone().unwrap_or_else(|| "over".to_owned());
                let state = &s.display().web;
                if *profile == Profile::User && !state.allowed.contains(&(seen.session.clone(), tab.clone())) {
                    continue;
                }
                // Another window opened it, and knows its address.
                let Some(address) = s.display().stands_at(&seen.session, &tab, address).map(str::to_owned) else {
                    continue;
                };
                visible.push((Page::Tab(seen.session.clone(), tab), Some((address, *profile))));
            }
            Item::File { path, .. } => {
                let id = (seen.directory.clone(), path.clone());
                if s.display().files.formatted(&id) == Some(Kind::Page) {
                    visible.push((Page::File(id), None));
                }
            }
            _ => {}
        }
    }
    let on_screen = |file: &Id| {
        seen.iter()
            .any(|seen| matches!(&seen.item, Item::File { path, .. } if (&seen.directory, path) == (&file.0, &file.1)))
    };
    let own = s.own_pages().into_iter().filter(|own| on_screen(&own.file));
    visible.extend(own.map(|own| (Page::Own(own.address.clone()), Some((own.address, Profile::Agents)))));
    if visible.is_empty() && s.display().web.pages.is_empty() {
        return false;
    }
    let waker = s.waker();
    let mut changed = false;
    for (page, web) in &visible {
        let is_shut = matches!(page, Page::File(id) if s.display().web.shut.contains_key(id));
        if !s.display().web.pages.contains_key(page) && !is_shut {
            open(s, page, web.as_ref(), &waker);
            changed = true;
        }
    }
    // A page of the project whose file changed opens anew: the engine doesn't ask for one again that it has.
    let changed_files = s.display().web.pages.iter().filter(|(page, open)| match page {
        Page::File(id) => s.display().files.page(id).is_some_and(|(_, version)| version != open.version),
        Page::Tab(..) | Page::Own(_) => false,
    });
    for page in changed_files.map(|(page, _)| page.clone()).collect::<Vec<_>>() {
        s.display_mut().web.close(&page);
        if visible.iter().any(|(one, _)| *one == page) {
            open(s, &page, None, &waker);
        }
        changed = true;
    }
    let gone = gone(s);
    let web = &mut s.display_mut().web;
    // One that comes back to the screen is tried again.
    web.shut.retain(|id, _| visible.iter().any(|(page, _)| matches!(page, Page::File(one) if one == id)));
    for page in gone {
        web.close(&page);
        changed = true;
    }
    // Nothing opened yet when this computer refused the first page.
    let Some(host) = &mut web.host else { return changed };
    let shown: Vec<u64> = visible.iter().filter_map(|(page, _)| web.pages.get(page)).map(|open| open.id).collect();
    if host.visible_tabs() != shown {
        host.set_visible_tabs(&shown);
    }
    changed |= host.poll();
    web.failed = matches!(host.status(), EngineStatus::Failed(_) | EngineStatus::Unsupported);
    let (ticked, wake) = host.tick_prompts(rune::time::Instant::now());
    changed |= ticked | host.reconcile_drawn_viewports(rune::time::Instant::now());
    let wake = wake.into_iter().chain(host.drawn_viewport_wake_at()).min();
    wake.into_iter().for_each(|at| tx.wake_after(at.saturating_duration_since(rune::time::Instant::now())));
    host.sync_hovered_cursor(tx, false, |id| shown.contains(&id));
    stay(host, &mut web.pages);
    changed |= hand_out(s);
    clipboard(s, tx);
    asks(s, tx);
    links(s, tx);
    changed |= closes(s, tx);
    to_question(s, tx);
    addresses(s);
    changed
}

fn open<H: DisplayHost>(s: &mut H, page: &Page, address: Option<&(String, Profile)>, waker: &Waker) {
    let State { web, files, .. } = s.display_mut();
    let may = match page {
        Page::File(file) => web.may(file, files.page(file).map_or("", |(text, _)| text)),
        Page::Tab(..) | Page::Own(_) => May::RunScripts,
    };
    let mut gate = None;
    if let Page::File(file) = page {
        match web.gate(may, waker) {
            Ok(made) => gate = Some(made),
            Err(why) => {
                web.shut.insert(file.clone(), why.to_string());
                return;
            }
        }
    }
    let host = web.host.get_or_insert_with(|| {
        // Without this it would share its folder, and so the sign-ins, with OpenCode's own app.
        if let Some(home) = crate::engine::home() {
            browser_pane::installer::set_home(home);
        }
        let mut host = BrowserHost::new();
        host.set_waker(waker.clone());
        host.set_color_scheme(true);
        host
    });
    let mut way = None;
    let id = match (page, address) {
        // The user drives it, so it isn't held back like one that an agent opened.
        (Page::Own(address), _) => host.open_tab_with_context(address, Vec::new(), ContextKind::Private, false, false),
        (_, Some((address, profile))) => {
            host.open_tab_with_context(address, Vec::new(), context(*profile), false, *profile == Profile::Agents)
        }
        (Page::File(file), None) => {
            let made = gate.take().expect("it was just made");
            let proxy = RemoteProxyConfig {
                host: "127.0.0.1".to_owned(),
                port: made.port(),
                username: Some(made.user()),
                password: Some(made.password()),
                realm: Some(gate::REALM.to_owned()),
            };
            web.count += 1;
            let alone = ContextKind::RemoteServer { server_id: alone(web.count), proxy: Some(proxy) };
            way = Some((made, web.count));
            host.open_tab_with_context(&gate::address(&file.1), Vec::new(), alone, false, true)
        }
        (Page::Tab(..), None) => unreachable!("a tab has an address"),
    };
    let version = match page {
        Page::File(id) => files.page(id).map_or(0, |(_, version)| version),
        Page::Tab(..) | Page::Own(_) => 0,
    };
    let open = Open {
        id,
        address: TextEdit::default(),
        typing: false,
        reply: None,
        closes: None,
        opener: match page {
            Page::Tab(session, _) => web.opens.take_if(|(of, ..)| of == session).map(|(_, tab)| tab),
            _ => None,
        },
        ends: None,
        asked: None,
        comes: None,
        refused: None,
        version,
        gate: way,
        without: None,
        wants_files: false,
        stays: None,
    };
    web.pages.insert(page.clone(), open);
}

/// The pages whose tab was closed. A display that isn't here, or a session that isn't open, says nothing about its own.
fn gone<H: DisplayHost>(s: &H) -> Vec<Page> {
    let state = s.display();
    let own: HashSet<String> = s.own_pages().into_iter().map(|own| own.address).collect();
    let there = |page: &&Page| match page {
        // It may have something to finish after its tab was closed, and the part that serves it knows when it has.
        Page::Own(address) => own.contains(address),
        Page::Tab(session, tab) => {
            state.canvases.get(session).is_none_or(|canvas| canvas.tabs().any(|one| one.id == *tab))
        }
        Page::File((directory, path)) => {
            let shows = |canvas: &crate::Canvas| {
                canvas.tabs().any(|tab| matches!(&tab.item, Item::File { path: one, .. } if one == path))
            };
            let over = state
                .over
                .as_ref()
                .is_some_and(|(_, item)| matches!(item, Item::File { path: one, .. } if one == path));
            let here = s.here().filter(|session| s.directory(session).as_deref() == Some(directory));
            over || here.and_then(|session| state.canvases.get(&session)).is_none_or(shows)
        }
    };
    state.web.pages.keys().filter(|page| !there(page)).cloned().collect()
}

/// Answers what the pages of the project ask for: each its own text at once, and the plugin brings the other files.
fn hand_out<H: DisplayHost>(s: &mut H) -> bool {
    let State { web, files, .. } = s.display_mut();
    let (mut changed, mut wanted) = (false, Vec::new());
    for (page, open) in &mut web.pages {
        let (Page::File(id), Some((gate, _))) = (page, &open.gate) else { continue };
        for asks in gate.asks() {
            match asks {
                Asks::File(path, reply) if path == id.1 => {
                    let text = files.page(id).map(|(text, _)| Content::Text(text.to_owned()));
                    let _ = text.map(|text| reply.send(text));
                }
                // Dropping the sender refuses it.
                Asks::File(path, _) if gate.may == May::RunScripts => {
                    if path != ICON {
                        changed |= !open.wants_files;
                        open.wants_files = true;
                        open.without = Some(format!("The page did without {path}, because its scripts run."));
                    }
                }
                Asks::File(path, reply) => wanted.push(Beside { page: id.clone(), path, reply }),
                Asks::Unanswered(why) => {
                    changed = true;
                    open.without = Some(format!("This computer couldn't answer all that the page asked for: {why}"));
                }
                Asks::Out(host) => {
                    let words = Some(format!("The page wanted something from {host}. {ALONE}"));
                    changed |= open.without != words;
                    open.without = words;
                }
            }
        }
    }
    for beside in wanted {
        let ticket = s.send(beside.command(s.here().unwrap_or_default()));
        s.display_mut().web.beside.insert(ticket, beside);
    }
    changed
}

/// Why a page of the project gets nothing from the web, nor opens anything there.
const ALONE: &str = "Pages of the project stay without the internet, so that they can't send your files out.";

/// What a page copied goes to the system's clipboard. On Wayland the browser can't do that itself.
fn clipboard<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let copied: Vec<_> = s.display_mut().web.host_mut().drain_copied_texts().collect();
    for copied in copied {
        let (tab, cut, write) = (copied.tab_id, copied.cut_token, copied.write_token);
        tx.copy_then(copied.text, move |s: &mut H, ok, _| {
            let Some(host) = &mut s.display_mut().web.host else { return };
            if let Some(token) = cut.filter(|_| ok.is_ok()) {
                host.confirm_cut(tab, token);
            }
            if let Some(token) = write {
                host.confirm_clipboard_write(tab, token, ok.is_ok());
            }
        });
    }
}

/// Tells pages of other parts to stay where they are, as soon as they are there and again once they are whole.
fn stay(host: &mut BrowserHost, pages: &mut HashMap<Page, Open>) {
    for (page, open) in pages {
        let Page::Own(address) = page else { continue };
        let Some(tab) = host.tab(open.id).filter(|tab| server(&tab.url) == server(address)) else { continue };
        if open.stays == Some(tab.loading) {
            continue;
        }
        open.stays = Some(tab.loading);
        let script = json!({"expression": STAYS});
        // Before the engine is there, no page is.
        if let Ok(request) = host.send_cdp(open.id, "Runtime.evaluate", script, None) {
            host.cancel_cdp(request);
        }
    }
}

/// The server that `address` leads to.
fn server(address: &str) -> Vec<String> {
    address.split('/').take(3).map(|part| part.to_lowercase().replace("localhost", "127.0.0.1")).collect()
}

/// Asks where to save a file, and says no to what a page asks for and nothing here can show yet: the camera, a sign-in by
/// the browser's own window. A page that waited for an answer would stand still.
fn asks<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let host = s.display_mut().web.host_mut();
    let mut refused = Vec::new();
    let waits = host.tabs().iter().map(|tab| {
        let permission = tab.prompts.permission.active().map(|asked| (asked.request.id, asked.request.origin.clone()));
        let sign_in = tab.prompts.auth.active().map(|asked| asked.challenge.id);
        (tab.id, permission, sign_in)
    });
    for (tab, permission, sign_in) in waits.collect::<Vec<_>>() {
        if let Some((id, origin)) = permission
            && host.answer_permission(tab, id, PermissionDecision::Dismiss)
        {
            refused.push(format!("{origin} asked for a permission that pages don't get here."));
        }
        if let Some(id) = sign_in
            && host.answer_auth(tab, id, None)
        {
            refused.push(
                "The page asks for a name and a password in a window of the browser. Open it in your own.".to_owned(),
            );
        }
    }
    // The user's own browser can't open a page of another part, so its files are saved here.
    let web = &mut s.display_mut().web;
    let host = web.host.as_mut().expect("a page is open");
    while !web.saves
        && let Some(file) = host.pop_download_save_request()
    {
        if web.pages.iter().any(|(page, open)| open.id == file.tab_id && matches!(page, Page::Own(_))) {
            web.saves = true;
            let name = Some(browser_pane::policy::sanitize_download_name(&file.name));
            let options = FileDialogOptions { title: "Save the file".into(), file_name: name, ..Default::default() };
            tx.save_file(options, move |s: &mut H, chosen, _| {
                let web = &mut s.display_mut().web;
                web.saves = false;
                let path = chosen.as_ref().ok().cloned().flatten();
                let name = path.as_ref().map(|path| path.to_str().map(str::to_owned));
                web.host_mut().answer_download_save(file.tab_id, file.id, name.clone().flatten());
                if let Err(why) = chosen {
                    s.say(format!("{} wasn't saved: {why}", file.name));
                } else if name == Some(None) {
                    s.say(format!("{} wasn't saved: the browser can't write to that name.", file.name));
                }
            });
        } else {
            host.answer_download_save(file.tab_id, file.id, None);
            refused.push(format!("{} wasn't saved. Open the page in your own browser to download it.", file.name));
        }
    }
    refused.into_iter().for_each(|problem| s.say(problem));
}

/// Opens what a page opened: another page in the same profile as a tab, mail in the user's program.
fn links<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let host = s.display_mut().web.host_mut();
    let popups: Vec<_> = host.drain_popup_opens().collect();
    let apps: Vec<_> = host.drain_app_links().collect();
    for popup in popups {
        let web = &s.display().web;
        let opener = web.pages.iter().find(|(_, open)| open.id == popup.opener_tab_id).map(|(page, _)| page.clone());
        let context = web.host.as_ref().and_then(|host| host.tab(popup.opener_tab_id)).map(|tab| &tab.context);
        let profile = inherits(context);
        match opener {
            Some(Page::Tab(session, tab)) => {
                s.display_mut().web.opens = Some((session.clone(), tab));
                // Whoever clicked on a link goes on in the page that it opens.
                if !popup.background && tx.focus_within(&format!("{SURFACE}{}", popup.opener_tab_id)) {
                    opened::by_user(s, &session, &Item::Web { address: popup.url.clone(), profile });
                }
                opened(s, &session, popup.url, profile);
            }
            Some(Page::Own(address)) => own_link(s, &address, &popup.url, tx),
            Some(page @ Page::File(_)) => wanted(s, &page, &popup.url),
            None => {}
        }
    }
    for (tab, link) in apps {
        let web = &s.display().web;
        let from = web.pages.iter().find(|(_, open)| open.id == tab).map(|(page, _)| page.clone());
        match from {
            Some(page) if !may_write_mail(&page) => wanted(s, &page, &link),
            _ if link.starts_with("mailto:") => s.open_outside(&link, tx),
            _ => {}
        }
    }
}

/// Whether a click on an address of mail in this page opens the user's program. The engine gives none for a page of the
/// project, and neither does this: the mail could have anything in it that the page has read.
fn may_write_mail(page: &Page) -> bool {
    !matches!(page, Page::File(_))
}

/// A page of the project wanted to open `link`. Its address could have anything in it that the page has read.
fn wanted<H: DisplayHost>(s: &mut H, page: &Page, link: &str) {
    let open = s.display_mut().web.pages.get_mut(page).expect("listed from there");
    open.without = Some(format!("The page wanted to open {link}. {ALONE}"));
}

/// Shows what a page opened. Its address may have a code for a sign-in in it, so the next window doesn't get it.
pub fn opened<H: DisplayHost>(s: &mut H, session: &str, address: String, profile: Profile) {
    crate::put_there(s, session, Item::Web { address, profile }, host::Beside::Tab, true);
}

/// Follows a link that the user clicked in a page of this app, which is at `address`. It goes where their links go.
pub fn own_link<H: DisplayHost>(s: &mut H, address: &str, link: &str, tx: &mut Tx) {
    let Some(session) = s.here() else { return };
    let leads = crate::leads(link, None, "");
    // An address of this app has a secret in it, which isn't for another profile or browser.
    if !matches!(leads, crate::Leads::Web(_) | crate::Leads::Mail(_)) || server(link) == server(address) {
        s.say("A link was left alone, because it leads neither to the web nor to mail.".to_owned());
        return;
    }
    s.follow(&session, link, None, false, tx);
}

/// The window closes: asks each page whether it has something to lose. [`unsaved`] has the answer.
pub fn ask_all<H: DisplayHost>(s: &mut H) {
    let until = s.clock() + ANSWERS;
    let web = &mut s.display_mut().web;
    let mut waits = Vec::new();
    if let Some(host) = web.host.as_mut().filter(|host| matches!(host.status(), EngineStatus::Ready)) {
        for (page, open) in &web.pages {
            let Some(tab) = host.tab(open.id).filter(|_| matches!(page, Page::Tab(..))) else { continue };
            if tab.load_error.is_some() || tab.refusal.is_some() {
                continue;
            }
            let name = if tab.title.trim().is_empty() { tab.url.clone() } else { tab.title.clone() };
            let script = json!({"expression": WOULD_ASK, "returnByValue": true});
            if let Ok(request) = host.send_cdp(open.id, "Runtime.evaluate", script, None) {
                waits.push((request, name));
            }
        }
    }
    web.leaves = Some(Leaving { waits, until, unsaved: Vec::new() });
}

/// What the pages are called that said they have something to lose. `None`: not all have answered yet. One that doesn't
/// answer in time has said nothing.
pub fn unsaved<H: DisplayHost>(s: &mut H) -> Option<Vec<String>> {
    let now = s.clock();
    let web = &mut s.display_mut().web;
    let leaves = web.leaves.as_mut()?;
    if let Some(host) = &mut web.host {
        // An answer waits behind these, and nobody reads them.
        host.clear_cdp_events();
        leaves.waits.retain(|(request, name)| {
            let answer = host.take_cdp_response(*request);
            if matches!(&answer, Some(Ok(answer)) if answer["result"]["value"] == true) {
                leaves.unsaved.push(name.clone());
            }
            answer.is_none()
        });
    }
    if !leaves.waits.is_empty() && now < leaves.until {
        return None;
    }
    leaves.unsaved.sort();
    web.leaves.take().map(|leaves| leaves.unsaved)
}

/// "×" on the tab of a page. Returns whether the page is asked first, and the tab stays until then.
pub fn asks_first<H: DisplayHost>(s: &mut H, session: &str, tab: &str) -> bool {
    let until = s.clock() + ANSWERS;
    let web = &mut s.display_mut().web;
    let Some(open) = web.pages.get_mut(&Page::Tab(session.to_owned(), tab.to_owned())) else { return false };
    if open.closes.is_some() {
        // The second click of two came before anybody could read what is asked.
        return true;
    }
    let host = web.host.as_mut().expect("a page is open");
    let shows = host.tab(open.id).is_some_and(|tab| tab.load_error.is_none() && tab.refusal.is_none());
    if !shows || !matches!(host.status(), EngineStatus::Ready) {
        return false;
    }
    // It stands still until its own question is answered, and the whole browser with it.
    if let Some(asked) = host.tab(open.id).and_then(|tab| tab.prompts.dialog.open()).map(|asked| asked.id) {
        host.answer_dialog(open.id, asked, false, String::new(), true);
        return false;
    }
    let script = json!({"expression": WOULD_ASK, "returnByValue": true});
    let Ok(request) = host.send_cdp(open.id, "Runtime.evaluate", script, None) else { return false };
    open.closes = Some(Closes::Asked(request, until));
    true
}

/// Whoever is in a page that asks something with a field goes on in that field.
fn to_question<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let web = &mut s.display_mut().web;
    let host = web.host.as_ref().expect("a page is open");
    for open in web.pages.values_mut() {
        let asked = host.tab(open.id).and_then(|tab| tab.prompts.dialog.open());
        let asked = asked.filter(|asked| asked.kind == DialogKind::Prompt).map(|asked| asked.id);
        if open.asked == asked {
            continue;
        }
        open.asked = asked;
        if asked.is_some() && tx.focus_within(&format!("{SURFACE}{}", open.id)) {
            tx.focus_when_shown(format!("web-answer-{}", open.id), false);
        }
    }
}

/// Closes the tabs whose pages have nothing to lose, and those of pages that closed themselves. Returns whether something is
/// asked now.
fn closes<H: DisplayHost>(s: &mut H, tx: &mut Tx) -> bool {
    let now = s.clock();
    let web = &mut s.display_mut().web;
    let host = web.host.as_mut().expect("a page is open");
    // An answer waits behind these, and nobody reads them.
    host.clear_cdp_events();
    let (mut changed, mut ends) = (false, Vec::new());
    for (page, open) in &mut web.pages {
        let Page::Tab(session, tab) = page else { continue };
        if let (Some(opener), Some(shown)) = (&open.opener, host.tab(open.id)) {
            let loads = shown.loading;
            match open.ends.and_then(|request| host.take_cdp_response(request)) {
                Some(Ok(answer)) if answer["result"]["value"] == true => {
                    ends.push((session.clone(), tab.clone(), Some(opener.clone())));
                }
                // It went on to another address, which is asked anew.
                Some(_) => open.ends = None,
                None => {}
            }
            if open.ends.is_none() && !loads {
                let script = json!({"expression": TELLS_ITS_END, "awaitPromise": true, "returnByValue": true});
                open.ends = host.send_cdp(open.id, "Runtime.evaluate", script, None).ok();
            }
        }
        let (request, until) = match open.closes {
            Some(Closes::Asked(request, until)) => (request, Some(until)),
            Some(Closes::Hangs(request)) => (request, None),
            Some(Closes::Unsaved) | None => continue,
        };
        if let Some(answer) = host.take_cdp_response(request) {
            // Whoever can't say it has nothing to lose.
            if answer.is_ok_and(|answer| answer["result"]["value"] == true) {
                open.closes = Some(Closes::Unsaved);
                changed = true;
            } else {
                ends.push((session.clone(), tab.clone(), None));
            }
        } else if let Some(until) = until {
            if now >= until {
                open.closes = Some(Closes::Hangs(request));
                changed = true;
            } else {
                tx.wake_after(Duration::from_secs_f64(until - now));
            }
        }
    }
    let gone: Vec<u64> = host.drain_closed_tabs().map(|(id, _)| id).collect();
    let by_itself = |open: &Open| gone.contains(&open.id);
    let closed: Vec<Page> =
        web.pages.iter().filter(|(_, open)| by_itself(open)).map(|(page, _)| page.clone()).collect();
    for page in closed {
        let open = web.pages.remove(&page).expect("listed from there");
        if let Page::Tab(session, tab) = page {
            ends.push((session, tab, open.opener));
        }
    }
    for (session, tab, opener) in ends {
        if opener.is_none() {
            shortcuts::close_asked(s, &session, &tab);
        }
        // A window for a sign-in, say. They go on where they came from, and it doesn't come back.
        if let Some(opener) = opener {
            opened::close(s, &session, &tab);
            let canvas = s.display().canvases.get(&session);
            let item = canvas.and_then(|canvas| canvas.tabs().find(|one| one.id == opener)).map(|one| one.item.clone());
            if let Some(item) = item {
                s.display_mut().canvases.open(&session, &opener);
                crate::ask(s, &session, Ask::Open { tab: opener });
                opened::by_user(s, &session, &item);
            }
        }
        changed = true;
    }
    changed
}

/// What is asked before a tab closes.
fn closing<H: DisplayHost>(s: &H, session: &str, tab: &str, open: &Open) -> Option<El> {
    let look: &Look = s.look();
    let (words, stays) = match open.closes.as_ref()? {
        Closes::Asked(..) => return None,
        Closes::Unsaved => ("This page says that you have changes in it that aren't saved.", "Stay"),
        Closes::Hangs(_) => ("This page doesn't respond. It can be that something in it isn't saved.", "Wait"),
    };
    let page = Page::Tab(session.to_owned(), tab.to_owned());
    let stay = look::button(look, "web-stay", stays).on_press(move |s: &mut H, tx: &mut Tx| {
        let Some(open) = s.display_mut().web.pages.get_mut(&page) else { return };
        open.closes = None;
        // They go on in it.
        tx.focus(format!("{SURFACE}{}", open.id), false);
    });
    let (session, tab) = (session.to_owned(), tab.to_owned());
    let close = look::button(look, "web-close", "Close it").on_press(move |s: &mut H, _: &mut Tx| {
        shortcuts::close_asked(s, &session, &tab);
    });
    let words = rune::text(words.to_owned()).font(text::BODY).color(look.text).wrap();
    Some(question(look, "web-closing").child(words.w_full()).child(answers(vec![close, stay])))
}

/// Where a question about a page stands, above it.
fn question(look: &Look, key: &str) -> El {
    let area = col().key(key.to_owned()).role("alert").w_full().shrink_by(0.0).gap(space::S);
    area.px(space::M).py(space::S).fill(look.raised)
}

fn answers(buttons: Vec<El>) -> El {
    row().w_full().shrink_by(0.0).justify_end().flex_wrap().gap(space::S).children(buttons)
}

/// The address fields follow their pages, and the next window will too.
fn addresses<H: DisplayHost>(s: &mut H) {
    let state = s.display_mut();
    let host = state.web.host.as_ref().expect("a page is open");
    let stand = state.web.pages.iter().filter_map(|(page, open)| {
        let Page::Tab(session, tab) = page else { return None };
        let at = host.tab(open.id).filter(|at| !at.loading && at.load_error.is_none())?;
        let tabs = state.canvases.get(session)?.tabs();
        let item = tabs.filter(|one| one.id == *tab).find_map(|one| match &one.item {
            Item::Web { address, .. } => Some(address.clone()),
            _ => None,
        });
        Some((session.clone(), tab.clone(), item?, at.url.clone()))
    });
    for (session, tab, item, at) in stand.collect::<Vec<_>>() {
        state.went(&session, &tab, &item, &at);
    }
    let web = &mut s.display_mut().web;
    let host = web.host.as_ref().expect("a page is open");
    for open in web.pages.values_mut().filter(|open| !open.typing) {
        let address = host.tab(open.id).map(|tab| &*tab.url).unwrap_or_default();
        if open.address.text != address {
            // Whoever is in it stays there. Without the keyboard, what they type next would be for something else.
            let focused = open.address.focused;
            open.address = TextEdit::new(address);
            open.address.focused = focused;
        }
    }
}

/// A page of the web on a tab.
/// What the page on the tab `tab` calls itself.
pub fn title<H: DisplayHost>(s: &H, session: &str, tab: &str) -> Option<String> {
    let shown = s.display().web.tab(&Page::Tab(session.to_owned(), tab.to_owned()))?;
    // A page can call itself anything, at any length.
    let title: String = shown.title.trim().chars().take(TITLE).collect();
    (!title.is_empty()).then(|| look::unseen::spelled(&title))
}

/// The address of the page on the tab `tab`, wherever it went.
pub fn address_of<H: DisplayHost>(s: &H, session: &str, tab: &str) -> Option<String> {
    let shown = s.display().web.tab(&Page::Tab(session.to_owned(), tab.to_owned()))?;
    (!shown.url.is_empty()).then(|| shown.url.clone())
}

/// So many letters of a page's title are on its tab.
const TITLE: usize = 80;

pub fn view<H: DisplayHost>(s: &H, session: &str, tab: &str, address: &str, profile: Profile) -> El {
    let look: &Look = s.look();
    let web = &s.display().web;
    let page = Page::Tab(session.to_owned(), tab.to_owned());
    let Some(address) = s.display().stands_at(session, tab, address) else {
        return frame::note(
            look,
            "A page of yours",
            "It was opened in another window, and only that one knows its address.",
        );
    };
    if profile == Profile::User && !web.allowed.contains(&(session.to_owned(), tab.to_owned())) {
        let allowed = (session.to_owned(), tab.to_owned());
        let open = look::button(look, "web-allow", "Open the page").on_press(move |s: &mut H, _: &mut Tx| {
            s.display_mut().web.allow(&allowed.0, &allowed.1);
        });
        let words = format!("{address} opens with your sign-ins, so it waits for you.");
        return frame::note(look, "A page of yours", &words).child(open);
    }
    let Some(open) = web.pages.get(&page) else { return col() };
    let shown = web.tab(&page);
    let press = |key: &str, says: &str, glyph, can: bool, act: fn(&mut BrowserHost, u64)| {
        let id = open.id;
        let button = look::icon_button(look, key, says, glyph);
        if can {
            button.on_press(move |s: &mut H, _: &mut Tx| act(s.display_mut().web.host_mut(), id))
        } else {
            button.opacity(0.4)
        }
    };
    let (back, forward) = shown.map_or((false, false), |tab| (tab.can_go_back, tab.can_go_forward));
    let field = {
        let (edited, typed, sent) = (page.clone(), page.clone(), page.clone());
        TextInput::new(&open.address)
            .label("Address")
            .on_edit_opt(move |s: &mut H| {
                let open = s.display_mut().web.pages.get_mut(&edited)?;
                open.typing = true;
                Some(&mut open.address)
            })
            .on_focus_change(move |s: &mut H, focused, _: &mut Tx| {
                s.display_mut().web.pages.get_mut(&typed).into_iter().for_each(|open| open.typing = focused);
            })
            .on_submit(move |s: &mut H, tx: &mut Tx| {
                let State { web, .. } = s.display_mut();
                let Some(open) = web.pages.get_mut(&sent) else { return };
                let Some(to) = self::address(&open.address.text) else {
                    open.refused = Some(open.address.text.clone());
                    return;
                };
                open.typing = false;
                let host = web.host.as_mut().expect("a page is open");
                leave_for(host, open, &to);
                // What they type next is for the page, and never for the address, whatever comes of the page.
                open.address.focused = false;
                tx.blur();
                again(s, &sent);
            })
            .build(&look.kit())
            .key(format!("address-{tab}"))
    };
    let whose = match profile {
        Profile::User if crate::engine::window() > 1 => format!("Sign-ins of window {}", crate::engine::window()),
        Profile::User => "Your sign-ins".to_owned(),
        Profile::Agents => "Without your sign-ins".to_owned(),
    };
    let outside = {
        let address = shown.map_or(address, |tab| &tab.url).to_owned();
        look::icon_button(look, "web-outside", "Open in your own browser", &icons::SQUARE_ARROW_TOP_RIGHT)
            .on_press(move |s: &mut H, tx: &mut Tx| s.open_outside(&address, tx))
    };
    let bar = frame::bar(look)
        .px(space::S)
        .gap(space::XS)
        .child(press("web-back", "Back", &icons::ARROW_LEFT, back, |host, id| host.back(id)))
        .child(press("web-forward", "Forward", &icons::ARROW_RIGHT, forward, |host, id| host.forward(id)))
        .child(press("web-reload", "Load again", &icons::REFRESH, true, |host, id| host.reload(id)))
        .child(field.grow(1.0).min_w(0.0))
        .child(rune::text(whose).font(text::SMALL).color(look.muted).nowrap())
        .child(outside);
    col()
        .w_full()
        .h_full()
        .child(bar)
        .children(offers::wrong_address(look, open.refused.as_deref(), &open.address.text))
        .children(closing(s, session, tab, open))
        .children(shown.and_then(|tab| dialog(s, &page, tab)))
        .children(shown.and_then(|tab| refused(look, tab)))
        .child(col().key("page-area").w_full().grow(1.0).min_h(0.0).child(surface(s, &page)))
}

/// A page of the project, on the display of `session`.
pub fn page<H: DisplayHost>(s: &H, session: &str, id: &files::Id) -> El {
    let page = Page::File(id.clone());
    let web = &s.display().web;
    let open = web.pages.get(&page);
    let without = open.and_then(|open| open.without.clone());
    let refused = || web.tab(&page).filter(|tab| tab.refusal.is_some() && stands(tab)).map(|_| REFUSED.to_owned());
    let text = s.display().files.page(id).map_or("", |(text, _)| text);
    let has_scripts = has_scripts(text);
    // It has its files or its scripts, and the user says which when it wants both.
    let may = open.and_then(|open| Some(open.gate.as_ref()?.0.may)).unwrap_or_else(|| web.may(id, text));
    let (off, other) = match may {
        May::HaveFiles if has_scripts => (
            Some("With its files, its scripts don't run. A local server gives it both.".to_owned()),
            Some(("Run its scripts", May::RunScripts)),
        ),
        May::RunScripts if open.is_some_and(|open| open.wants_files) => {
            (None, Some(("Show its files, without scripts", May::HaveFiles)))
        }
        _ => (None, None),
    };
    let button = other.map(|(words, may)| {
        let (look, id): (&Look, _) = (s.look(), id.clone());
        look::button(look, "web-may", words)
            .h(look.icon)
            .on_press(move |s: &mut H, _: &mut Tx| s.display_mut().web.choose(id.clone(), may))
    });
    let serve = button.is_some().then(|| {
        let (session, path) = (session.to_owned(), id.1.clone());
        look::button(s.look(), "web-serve", "Ask for a server").h(s.look().icon).on_press(move |s: &mut H, tx: &mut Tx| {
            let words = format!(
                "Please serve `{path}` with a local server and open it on the display from there, so that it has its files \
                 and its scripts."
            );
            s.insert(&session, host::Insert::Text(words), tx);
        })
    });
    let words = without.or_else(refused).or(off);
    let line = words.map(|words| line(s.look(), words).children(button).children(serve));
    let said = web.tab(&page).and_then(|tab| dialog(s, &page, tab));
    let area = col().key("page-area").w_full().grow(1.0).min_h(0.0).child(surface(s, &page));
    col().w_full().h_full().children(line).children(said).child(area)
}

/// Whether there is a page to show, also when it wanted to go somewhere that isn't opened. The engine keeps it then.
fn stands(tab: &BrowserTab) -> bool {
    tab.preview.is_some() || !(tab.url.is_empty() || tab.url == "about:blank")
}

const REFUSED: &str = "This page wanted to open another app or an address that isn't opened here. It was left alone.";

/// Says that the page wanted to go where it can't, such as to another app. It stays where it is.
fn refused(look: &Look, tab: &BrowserTab) -> Option<El> {
    tab.refusal.as_ref().filter(|_| stands(tab)).map(|_| line(look, REFUSED.to_owned()))
}

/// What a page wanted, over it. A page may have written a part of it, so it stays on one line.
fn line(look: &Look, words: String) -> El {
    let words = words.replace(char::is_control, " ");
    let words = rune::text(words).font(text::SMALL).color(look.muted).truncate();
    // Wide enough for the longest of ours. Without room for that, the buttons go below it.
    let words = words.grow(1.0).min_w(350.0);
    let line = row()
        .key("web-refused")
        .flex_wrap()
        .w_full()
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .px(space::M)
        .py(space::XS)
        .fill(look.side);
    line.child(words)
}

/// Undo, redo, "select all" and those of the clipboard as keys that the page itself gets. The pane takes them for commands
/// of the browser, which know only text: an editor with steps, shapes or cells of its own would never hear of them. A text
/// field in the page still does the same with the key, but for the clipboard: the page has to do that with the window's
/// help, because on Wayland the browser's own clipboard isn't the user's. Written as text, the pane hands a key on.
fn for_the_page(pressed: &KeyEvent) -> Option<KeyEvent> {
    let Key::Command(letter) = pressed.key else { return None };
    let ours = matches!(letter.to_ascii_lowercase(), 'z' | 'a' | 'c' | 'x' | 'v') && !pressed.mods.alt;
    ours.then(|| KeyEvent { key: Key::Text(letter.to_string()), ..pressed.clone() })
}

/// A page that another part of the app serves on this computer, drawn in its view of a file. It is one of
/// [`DisplayHost::own_pages`]. `title` names it for a screen reader and when it doesn't load.
pub fn own_page<H: DisplayHost>(s: &H, address: &str, title: &str) -> El {
    let page = Page::Own(address.to_owned());
    let tab = s.display().web.tab(&page);
    if let Some(tab) = tab.filter(|tab| stands(tab) && server(&tab.url) != server(address)) {
        let (id, address) = (tab.id, address.to_owned());
        let back = look::button(s.look(), "web-back", "Back to the editor").on_press(move |s: &mut H, _: &mut Tx| {
            s.display_mut().web.host_mut().navigate(id, &address);
        });
        return frame::note(s.look(), "Another page took the place of the editor", "").child(back);
    }
    let said = tab.and_then(|tab| dialog(s, &page, tab));
    let area = col().key("own-page").w_full().grow(1.0).min_h(0.0).child(surface(s, &page));
    let area = area.on_key_preview(move |s: &mut H, pressed: &KeyEvent, tx: &mut Tx| {
        let Some(key) = for_the_page(pressed) else { return false };
        let web = &mut s.display_mut().web;
        let (Some(host), Some(open)) = (&mut web.host, web.pages.get(&page)) else { return false };
        host.embed_key(open.id, &key, true, tx) == EmbedKeyOutcome::Handled
    });
    col().w_full().h_full().role("region").label(title.to_owned()).children(said).child(area)
}

/// Hands a key to the page at `address`, wherever the focus is. Returns whether the page is there for it.
pub fn own_key<H: DisplayHost>(s: &mut H, address: &str, pressed: &KeyEvent, tx: &mut Tx) -> bool {
    let web = &mut s.display_mut().web;
    let page = Page::Own(address.to_owned());
    let (Some(host), Some(open)) = (&mut web.host, web.pages.get(&page)) else { return false };
    let key = for_the_page(pressed);
    host.embed_key(open.id, key.as_ref().unwrap_or(pressed), true, tx) == EmbedKeyOutcome::Handled
}

/// What a page asks in its own words. It stands still until that is answered.
fn dialog<H: DisplayHost>(s: &H, page: &Page, tab: &BrowserTab) -> Option<El> {
    let look: &Look = s.look();
    let asked = tab.prompts.dialog.open()?;
    let (id, asked_id, kind) = (tab.id, asked.id, asked.kind);
    let answer = |key: &str, words: &str, yes: bool, stop: bool| {
        let page = page.clone();
        look::button(look, key, words).on_press(move |s: &mut H, tx: &mut Tx| reply(s, &page, asked_id, yes, stop, tx))
    };
    let (says, no, yes) = match kind {
        DialogKind::Alert => ("The page says:", None, "OK"),
        DialogKind::Confirm => ("The page asks:", Some("Cancel"), "OK"),
        DialogKind::Prompt => ("The page asks for an answer:", Some("Cancel"), "Send"),
        DialogKind::Leave => ("This page says that you have changes in it that aren't saved.", Some("Stay"), "Leave"),
    };
    let says = rune::text(says.to_owned()).font(text::BODY).color(look.text).wrap();
    let words = (kind != DialogKind::Leave && !asked.message.is_empty()).then(|| {
        let words = rune::text(asked.message.clone()).font(text::BODY).color(look.text).wrap().selectable(true);
        // However much it says, the buttons are below it.
        col().key("web-says").w_full().min_h(0.0).shrink_by(1.0).scroll(ScrollSpec::default()).child(words.w_full())
    });
    let field = (kind == DialogKind::Prompt).then(|| {
        let typed = s.display().web.pages.get(page).and_then(|open| open.reply.as_ref());
        let suggested = TextEdit::new(&asked.default_text);
        let edit = typed.filter(|(of, _)| *of == asked_id).map_or(&suggested, |(_, edit)| edit);
        let (edited, sent, first) = (page.clone(), page.clone(), asked.default_text.clone());
        TextInput::new(edit)
            .label("Your answer")
            .width(None)
            .on_edit_opt(move |s: &mut H| {
                let reply = &mut s.display_mut().web.pages.get_mut(&edited)?.reply;
                reply.take_if(|(of, _)| *of != asked_id);
                Some(&mut reply.get_or_insert_with(|| (asked_id, TextEdit::new(&first))).1)
            })
            .on_submit(move |s: &mut H, tx: &mut Tx| reply(s, &sent, asked_id, true, false, tx))
            .build(&look.kit())
            .key(format!("web-answer-{id}"))
    });
    let again = matches!(tab.prompts.dialog, DialogGate::Open { repeat: true, .. });
    let stop = again.then(|| answer("web-stop", "Stop this page from asking", false, true));
    let buttons = stop.into_iter().chain(no.map(|no| answer("web-no", no, false, false)));
    let buttons = buttons.chain([answer("web-yes", yes, true, false)]).collect();
    let area = question(look, "web-dialog").max_h_frac(2.0 / 3.0).child(says).children(words);
    Some(area.children(field).child(answers(buttons)))
}

/// Answers the question of a page, which goes on then, and so does the user in it.
fn reply<H: DisplayHost>(s: &mut H, page: &Page, asked: u64, yes: bool, stop: bool, tx: &mut Tx) {
    let web = &mut s.display_mut().web;
    let Some(open) = web.pages.get_mut(page) else { return };
    let host = web.host.as_mut().expect("a page is open");
    let suggested = host.tab(open.id).and_then(|tab| tab.prompts.dialog.open()).map(|asked| asked.default_text.clone());
    let typed = open.reply.take().filter(|(of, _)| *of == asked).map(|(_, edit)| edit.text.clone());
    host.answer_dialog(open.id, asked, yes, typed.or(suggested).unwrap_or_default(), stop);
    tx.focus(format!("{SURFACE}{}", open.id), false);
}

/// What happens without the built-in browser.
const OUTSIDE: &str = "Until it does, links open in your own browser.";

/// Opens the page in the user's own browser. A page of the project has no address to open there.
fn outside<H: DisplayHost>(s: &H, page: &Page) -> Option<El> {
    let address = s.display().web.tab(page).filter(|_| matches!(page, Page::Tab(..)))?.url.clone();
    let button = look::button(s.look(), "web-outside", "Open it in your browser");
    Some(button.on_press(move |s: &mut H, tx: &mut Tx| s.open_outside(&address, tx)))
}

/// The page's picture, or why there is none.
fn surface<H: DisplayHost>(s: &H, page: &Page) -> El {
    let look: &Look = s.look();
    let web = &s.display().web;
    if let Some(picture) = &web.stand_in {
        return col().w_full().h_full().pixels_fit(picture.pixels(), rune::SurfaceFit::Fill);
    }
    if let Some(why) = &web.fails {
        return trouble::view(s, &trouble::of_page(why), why, vec![look::button(look, "web-again", "Try again")]);
    }
    if let Page::File(id) = page
        && let Some(why) = web.shut.get(id)
    {
        let id = id.clone();
        let again = look::button(look, "web-again", "Try again")
            .on_press(move |s: &mut H, _: &mut Tx| _ = s.display_mut().web.shut.remove(&id));
        let words = format!("This computer refused what the page needs to run: {why}");
        return frame::note(look, "This page can't be shown", &words).child(again);
    }
    let (Some(host), Some(open)) = (&web.host, web.pages.get(page)) else {
        return frame::note(look, "Opening the page…", "");
    };
    let id = open.id;
    let tab = host.tab(id);
    if let Some(why) = tab.filter(|tab| !stands(tab)).and_then(|tab| tab.refusal.as_ref()) {
        let words = "Only pages of the web open here, and no address with a name or a password in it.".to_owned();
        return trouble::view(s, &("This page doesn't open here", words), why, Vec::new());
    }
    if let Some(why) = tab.and_then(|tab| tab.load_error.as_ref()) {
        // It went on to an address that it can't reach.
        if let Page::File(_) = page {
            let page = page.clone();
            let again = look::button(look, "web-again", "Show the page again")
                .on_press(move |s: &mut H, _: &mut Tx| s.display_mut().web.close(&page));
            return frame::note(look, "The page went to another one that didn't load", ALONE).child(again);
        }
        // The reason may name the address.
        if let Page::Own(_) = page {
            return frame::note(look, "The page didn't load", "Close the tab and open it again.");
        }
        let this = page.clone();
        let again = look::button(look, "web-again", "Try again").on_press(move |s: &mut H, _: &mut Tx| {
            s.display_mut().web.host_mut().reload(id);
            self::again(s, &this);
        });
        let buttons = [again].into_iter().chain(outside(s, page)).collect();
        return trouble::view(s, &trouble::of_page(why), why, buttons);
    }
    match host.status() {
        EngineStatus::Ready => {}
        EngineStatus::Downloading { downloaded_bytes, total_bytes } => {
            let mb = |bytes: u64| bytes.div_ceil(1_000_000);
            let of = total_bytes.map(|total| format!(" of {}", mb(total))).unwrap_or_default();
            let words = format!("{}{of} MB. This happens once.", mb(downloaded_bytes));
            return frame::note(look, "Getting the browser…", &words);
        }
        EngineStatus::Verifying => return frame::note(look, "Checking the browser…", ""),
        EngineStatus::Paused(why) => return frame::note(look, "Getting the browser…", why.describe()),
        EngineStatus::Unsupported => {
            let note = frame::note(look, "There is no built-in browser for this computer", OUTSIDE);
            return note.children(outside(s, page));
        }
        EngineStatus::Failed(why) => {
            let this = page.clone();
            let again = look::button(look, "web-again", "Try again").on_press(move |s: &mut H, _: &mut Tx| {
                s.display_mut().web.host_mut().start_install();
                self::again(s, &this);
            });
            let says = ("The built-in browser can't run", format!("{} {OUTSIDE}", trouble::of_browser(&why.fault)));
            return trouble::view(s, &says, &why.to_string(), [again].into_iter().chain(outside(s, page)).collect());
        }
        EngineStatus::Unchecked | EngineStatus::NotInstalled | EngineStatus::Installed | EngineStatus::Connecting => {
            return frame::note(look, "Starting the browser…", "");
        }
    }
    let scale = s.display().scale.max(1.0);
    let surface = host.surface_el_with_read(
        format!("{SURFACE}{id}"),
        id,
        id,
        scale,
        1.0,
        |s: &H| s.display().web.host.as_ref().expect("a page is open"),
        |s: &mut H| s.display_mut().web.host_mut(),
        |s: &mut H, id| {
            s.display_mut().web.host_mut().focus_tab(id);
        },
    );
    surface.w_full().h_full()
}

/// The page at `address` on the display of `session`, when it is on screen: the browser's number for it.
fn in_front<H: DisplayHost>(s: &H, session: &str, address: &str, profile: Profile) -> Option<u64> {
    let state = s.display();
    // The user's own pages stand on the display with a name in place of their address.
    let is = |item: &Item| {
        matches!(item, Item::Web { address: one, profile: whose }
            if *whose == profile && (one == address || state.mine.address(one) == Some(address)))
    };
    let seen = crate::seen(s).into_iter().find(|seen| seen.session == session && is(&seen.item))?;
    let page = Page::Tab(seen.session, seen.tab.unwrap_or_else(|| "over".to_owned()));
    Some(state.web.pages.get(&page)?.id)
}

/// Whether the page that the user opened at `since` can be typed in although it still loads.
fn is_there(host: &mut BrowserHost, open: &mut Open, since: SystemTime) -> bool {
    let answer = open.comes.and_then(|request| host.take_cdp_response(request));
    if open.comes.is_none() || answer.is_some() {
        let script = json!({"expression": IS_THERE, "awaitPromise": true, "returnByValue": true});
        open.comes = host.send_cdp(open.id, "Runtime.evaluate", script, None).ok();
    }
    let began = answer.and_then(Result::ok).and_then(|answer| answer["result"]["value"].as_f64());
    let since = since.duration_since(UNIX_EPOCH).expect("it is after 1970").as_secs_f64() * 1000.0;
    // The one before it on the same tab may still be there. The address was sent a moment before this began.
    began.is_some_and(|began| began > since - 100.0)
}

/// A page that doesn't load says so no earlier than this after it was opened.
const FAILS: Duration = Duration::from_secs(1);

/// The user goes on in what `page` shows next. The tab knows what it is, also after it went elsewhere.
fn again<H: DisplayHost>(s: &mut H, page: &Page) {
    let Page::Tab(session, tab) = page else { return };
    let seen = crate::seen(s)
        .into_iter()
        .find(|seen| seen.session == *session && seen.tab.as_deref().unwrap_or("over") == tab);
    let item = seen.map(|seen| seen.item);
    item.into_iter().for_each(|item| opened::by_user(s, session, &item));
}

/// Gives the keyboard to a page that the user opened at `since`, once one can type in it. Until it has it, this is asked again.
pub fn focus<H: DisplayHost>(
    s: &mut H,
    session: &str,
    address: &str,
    profile: Profile,
    since: SystemTime,
    tx: &mut Tx,
) -> Focus {
    let Some(id) = in_front(s, session, address, profile) else { return Focus::Later };
    if has_keyboard(s, session, address, profile, tx) {
        return Focus::Has;
    }
    let web = &mut s.display_mut().web;
    let host = web.host.as_mut().expect("a page is open");
    let open = web.pages.values_mut().find(|open| open.id == id).expect("it is in front");
    if !matches!(host.status(), EngineStatus::Ready) {
        return Focus::Later;
    }
    let is_there = is_there(host, open, since);
    match host.tab(id) {
        Some(tab) if tab.load_error.is_some() || tab.refusal.is_some() => {
            // It can still be about the page before, or the last try.
            let is_new = since.elapsed().is_ok_and(|passed| passed >= FAILS);
            return if tab.loading || !is_new { Focus::Later } else { Focus::None };
        }
        Some(tab) if !tab.loading || is_there => {
            host.focus_tab(id);
            tx.focus(format!("{SURFACE}{id}"), false);
        }
        _ => {}
    }
    Focus::Later
}

/// The same for the page with the editor of `file`, which says itself when it is ready.
pub fn focus_own<H: DisplayHost>(s: &H, file: &Id, tx: &mut Tx) {
    let own = s.own_pages().into_iter().find(|own| own.file == *file);
    if let Some(open) = own.and_then(|own| s.display().web.pages.get(&Page::Own(own.address))) {
        tx.focus(format!("{SURFACE}{}", open.id), false);
    }
}

pub fn has_keyboard<H: DisplayHost>(s: &H, session: &str, address: &str, profile: Profile, tx: &Tx) -> bool {
    in_front(s, session, address, profile).is_some_and(|id| tx.focus_within(&format!("{SURFACE}{id}")))
}

/// The key of what the browser draws, before the number of its tab.
const SURFACE: &str = "page-";

/// Whether Rune's path of an element leads to a page of the browser, which has a keyboard of its own.
pub fn leads_here(path: &str) -> bool {
    let number = |tab: &str| !tab.is_empty() && tab.bytes().all(|byte| byte.is_ascii_digit());
    path.split('/').any(|part| part.strip_prefix(SURFACE).is_some_and(number))
}

/// Letters that are put together before they arrive, such as accents and Chinese, go to the page that has the keyboard.
pub fn ime<H: DisplayHost>(s: &mut H, ime: &Ime) -> bool {
    s.display_mut().web.host.as_mut().is_some_and(|host| host.ime(ime))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    #[test]
    fn an_editor_gets_the_keys_that_the_pane_would_keep() {
        let ctrl = Mods { ctrl: true, cmd: true, ..Mods::NONE };
        let gets = |letter, mods| {
            for_the_page(&KeyEvent { key: Key::Command(letter), mods }).map(|key| (key.key.clone(), key.mods))
        };
        let shift = Mods { shift: true, ..ctrl };
        for (letter, mods) in [('z', ctrl), ('z', shift), ('a', ctrl), ('c', ctrl), ('x', ctrl), ('v', ctrl)] {
            assert_eq!(gets(letter, mods), Some((Key::Text(letter.to_string()), mods)));
        }
        // It hands on all others by itself.
        for letter in ['s', 'f'] {
            assert_eq!(gets(letter, ctrl), None);
        }
    }

    #[test]
    fn only_the_user_gets_the_profile_with_sign_ins() {
        assert_eq!(context(Profile::User), ContextKind::Default);
        assert!(context(Profile::Agents).is_isolated());
    }

    #[test]
    fn a_file_for_a_page_is_asked_for_as_the_format_says() {
        let example = include_str!("../../../format/display/beside.json");
        let example: Value = serde_json::from_str(example).unwrap();
        let (reply, content) = std::sync::mpsc::channel();
        let page = ("/work/lighthouse".to_owned(), "docs/page.html".to_owned());
        let beside = Beside { page, path: "docs/map.svg".to_owned(), reply };
        let Command::Display { method, input, .. } = beside.command(String::new()) else { unreachable!() };
        assert_eq!((method.as_str(), &input), ("beside", &example["request"]["body"]["input"]));
        let mut web = Web::default();
        web.beside.insert(Ticket(1), beside);
        assert!(!web.brought(Ticket(2), &Ok(json!({}))), "that is about something else");
        assert!(web.brought(Ticket(1), &Ok(example["response"]["body"]["output"].clone())));
        assert!(matches!(content.recv(), Ok(Content::Base64(data)) if data == "PHN2Zy8+"));
    }

    #[test]
    fn a_page_of_the_project_writes_no_mail() {
        assert!(!may_write_mail(&Page::File(("/work".into(), "docs/page.html".into()))));
        assert!(
            may_write_mail(&Page::Tab("ses_a".into(), "1".into())) && may_write_mail(&Page::Own("http://a/".into()))
        );
    }

    #[test]
    fn what_a_browser_has_for_itself_is_no_address() {
        for odd in [
            "ada:4711@localhost:8091/plain",
            "ada:4711@example.org",
            " ada:47@11@example.org/a b",
            "ada:pa/4711@example.org",
            "ada:47 11@example.org",
            "ada:47/1 1@example.org",
            "4711@example.org/a",
            "ada@example.org",
            "about:config",
            "javascript:1",
            "data:text/html,hi",
            "chrome://version",
        ] {
            assert_eq!(address(odd), None, "{odd}");
        }
    }

    #[test]
    fn an_address_leads_to_the_web_or_nowhere() {
        assert_eq!(address("https://example.org/a").as_deref(), Some("https://example.org/a"));
        for with in
            ["https://example.org/a:b@c", "https://example.org/?at=12:30@home", "example.org/a:b@c", "example.org/@ada"]
        {
            assert!(address(with).is_some_and(|address| address.contains("//example.org/")), "{with}");
        }
        assert!(address("lamp: who is ada@example.org").is_some_and(|address| address.contains("search")));
        assert!(address("localhost:8091/@ada").is_some_and(|address| address.ends_with("localhost:8091/@ada")));
        assert!(address("example.org").is_some_and(|address| address.starts_with("http")));
        for odd in ["file:///etc/passwd", "javascript:alert(1)", "chrome://settings", "https://me:secret@example.org"] {
            assert!(address(odd).is_none_or(|address| !address.starts_with(odd)), "{odd}");
        }
    }

    #[test]
    fn a_pop_up_of_an_agents_page_never_gets_the_users_profile() {
        assert_eq!(inherits(Some(&ContextKind::Default)), Profile::User);
        let artifact = ContextKind::Artifact { artifact_id: "art_1".into() };
        for other in [Some(&ContextKind::Private), Some(&artifact), None] {
            assert_eq!(inherits(other), Profile::Agents, "{other:?}");
        }
    }
}
