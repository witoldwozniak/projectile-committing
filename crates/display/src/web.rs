//! Web pages, in OpenCode's browser pane: a Chromium that runs as a program of its own and hands its picture and its input
//! over (`crates/display/README.md` says where it comes from). This is the only file that knows it.
//!
//! Four kinds of pages, and none can reach what another has:
//!
//! - **The user's** have the sign-ins that the user made here, and keep them.
//! - **The agents'** each run in a private profile that is gone with the tab. They never see the user's.
//! - **A page of the project**, which an agent wrote, runs alone: it gets no sign-ins, no file but itself, and no network
//!   but for one way that the engine leaves open (`crates/display/README.md`, "The browser").
//!   Everything it asks for comes to [`answer`], and only the page itself is handed out.
//! - **A page of another part of this app**, such as an editor, has a profile of its own that ends with it. Its address
//!   holds a secret, so it isn't said, stored or sent anywhere.

use std::collections::{HashMap, HashSet};

use browser_pane::prompts::PermissionDecision;
use browser_pane::{
    BrowserHost, BrowserTab, ContextKind, EmbedKeyOutcome, EngineStatus, PreviewFetchRequest, PreviewSpec,
};
use look::{Look, space, text};
use rune::{El, FileDialogOptions, Ime, Key, KeyEvent, TextEdit, Tx, Waker, col, row};
use rune_kit::TextInput;
use rune_theme_opencode::icons;
use types::{Item, Profile};

use crate::files::{self, Id};
use crate::kind::{self, Kind};
use crate::{DisplayHost, Seen, State, frame};

/// The name under which a page of the project knows itself.
const ITSELF: &str = "page.html";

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
    /// Counts the pages of the project, for a name that no two have.
    count: u64,
    /// The browser can't run here, so links open in the user's own. It is known once a page was opened.
    failed: bool,
    /// The user is asked where to save a file. There is one such window at a time.
    saves: bool,
    /// Stands where the page's picture would, in scenes: they have no browser.
    stand_in: Option<rune::Image>,
}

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
    /// For a file: which content it has.
    version: u64,
    /// For a page of another part: whether it was still loading when it was told to stay ([`STAYS`]).
    stays: Option<bool>,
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

/// What the user typed as the address of a page. `None`: it's no page of the web.
pub fn address(words: &str) -> Option<String> {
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
                let Some(address) = s.display().mine.address(address).map(str::to_owned) else { continue };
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
        if !s.display().web.pages.contains_key(page) {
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
        let web = &mut s.display_mut().web;
        let before = web.pages.remove(&page).expect("listed from there");
        web.host_mut().close_tab(before.id);
        if visible.iter().any(|(one, _)| *one == page) {
            open(s, &page, None, &waker);
        }
        changed = true;
    }
    let gone = gone(s);
    let State { web, files, .. } = s.display_mut();
    let host = web.host.as_mut().expect("a page is open");
    for page in gone {
        let open = web.pages.remove(&page).expect("listed from there");
        host.close_tab(open.id);
        changed = true;
    }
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
    for request in host.drain_preview_fetches() {
        let page = web.pages.iter().find(|(_, open)| open.id == request.tab_id).map(|(page, _)| page);
        let text = page.and_then(|page| match page {
            Page::File(id) => files.page(id).map(|(text, _)| text),
            Page::Tab(..) | Page::Own(_) => None,
        });
        answer(host, &request, text);
    }
    stay(host, &mut web.pages);
    clipboard(s, tx);
    asks(s, tx);
    links(s, tx);
    addresses(s);
    changed
}

fn open<H: DisplayHost>(s: &mut H, page: &Page, address: Option<&(String, Profile)>, waker: &Waker) {
    let State { web, files, .. } = s.display_mut();
    let host = web.host.get_or_insert_with(|| {
        // Without this it would share its folder, and so the sign-ins, with OpenCode's own app.
        if let Some(home) = rune::dirs::AppDirs::new(HOME) {
            browser_pane::installer::set_home(home);
        }
        let mut host = BrowserHost::new();
        host.set_waker(waker.clone());
        host.set_color_scheme(true);
        host
    });
    let id = match (page, address) {
        // The user drives it, so it isn't held back like one that an agent opened.
        (Page::Own(address), _) => host.open_tab_with_context(address, Vec::new(), ContextKind::Private, false, false),
        (_, Some((address, profile))) => {
            host.open_tab_with_context(address, Vec::new(), context(*profile), false, *profile == Profile::Agents)
        }
        (Page::File(_), None) => {
            web.count += 1;
            let alone = PreviewSpec::Artifact { artifact_id: format!("art_{}", web.count), path: ITSELF.to_owned() };
            host.open_preview_tab(&format!("artifact://art_{}/{ITSELF}", web.count), alone, true)
        }
        (Page::Tab(..), None) => unreachable!("a tab has an address"),
    };
    let version = match page {
        Page::File(id) => files.page(id).map_or(0, |(_, version)| version),
        Page::Tab(..) | Page::Own(_) => 0,
    };
    web.pages.insert(page.clone(), Open { id, address: TextEdit::default(), typing: false, version, stays: None });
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

/// Hands a page of the project out to itself. It gets nothing else, whatever it asks for.
fn answer(host: &BrowserHost, request: &PreviewFetchRequest, text: Option<&str>) {
    let responder = host.preview_responder().for_generation(request.engine_gen);
    let id = request.req_id;
    let Some(text) = text.filter(|_| is_itself(&request.path)) else {
        responder.send_head(id, false, 404, "text/plain".to_owned(), None, None);
        return;
    };
    let bytes = text.as_bytes().to_vec();
    let length = Some(bytes.len() as u64);
    if !responder.send_head(id, true, 200, "text/html; charset=utf-8".to_owned(), length, None) {
        return;
    }
    let (head, alive) = (request.method.eq_ignore_ascii_case("HEAD"), host.preview_alive(request.tab_id));
    // The browser takes a large page piece by piece, and nothing here waits for it.
    let sent = std::thread::Builder::new().name("display-page".to_owned()).spawn(move || {
        let pieces = if head { &[] } else { &bytes[..] };
        let ok =
            pieces.chunks(48 * 1024).all(|piece| responder.send_chunk(id, piece.len(), kind::base64(piece), &alive));
        responder.send_end(id, ok);
    });
    sent.expect("the system starts a thread");
}

/// Whether a page asks for itself: `/api/experimental/artifacts/art_1/view/page.html`, as the browser names it.
fn is_itself(path: &str) -> bool {
    let rest = path.strip_prefix("/api/experimental/artifacts/art_").and_then(|rest| rest.split_once("/view/"));
    rest.is_some_and(|(number, file)| number.bytes().all(|byte| byte.is_ascii_digit()) && file == ITSELF)
}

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
        let script = serde_json::json!({"expression": STAYS});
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
            Some(Page::Tab(session, _)) => {
                opened(s, &session, popup.url, profile);
            }
            Some(Page::Own(address)) => own_link(s, &address, &popup.url, tx),
            Some(Page::File(_)) | None => {}
        }
    }
    for (_, link) in apps {
        if link.starts_with("mailto:") {
            s.open_outside(&link, tx);
        }
    }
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

/// The address fields follow their pages.
fn addresses<H: DisplayHost>(s: &mut H) {
    let web = &mut s.display_mut().web;
    let host = web.host.as_ref().expect("a page is open");
    for open in web.pages.values_mut().filter(|open| !open.typing) {
        let address = host.tab(open.id).map(|tab| &*tab.url).unwrap_or_default();
        if open.address.text != address {
            open.address = TextEdit::new(address);
        }
    }
}

/// A page of the web on a tab.
pub fn view<H: DisplayHost>(s: &H, session: &str, tab: &str, address: &str, profile: Profile) -> El {
    let look: &Look = s.look();
    let web = &s.display().web;
    let page = Page::Tab(session.to_owned(), tab.to_owned());
    let Some(address) = s.display().mine.address(address) else {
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
            .on_edit(move |s: &mut H| &mut s.display_mut().web.pages.get_mut(&edited).expect("it is drawn").address)
            .on_focus_change(move |s: &mut H, focused, _: &mut Tx| {
                s.display_mut().web.pages.get_mut(&typed).into_iter().for_each(|open| open.typing = focused);
            })
            .on_submit(move |s: &mut H, _: &mut Tx| {
                let web = &mut s.display_mut().web;
                let Some(open) = web.pages.get_mut(&sent) else { return };
                open.typing = false;
                if let Some(to) = self::address(&open.address.text) {
                    let id = open.id;
                    web.host_mut().navigate(id, &to);
                }
            })
            .build(&look.kit())
            .key(format!("address-{tab}"))
    };
    let whose = match profile {
        Profile::User => "Your sign-ins",
        Profile::Agents => "Without your sign-ins",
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
        .children(shown.and_then(|tab| dialog(s, tab)))
        .children(shown.and_then(|tab| refused(look, tab)))
        .child(col().key("page-area").w_full().grow(1.0).min_h(0.0).child(surface(s, &page)))
}

/// A page of the project.
pub fn page<H: DisplayHost>(s: &H, id: &files::Id) -> El {
    let page = Page::File(id.clone());
    let refused = s.display().web.tab(&page).and_then(|tab| refused(s.look(), tab));
    let area = col().w_full().grow(1.0).min_h(0.0).child(surface(s, &page));
    col().w_full().h_full().children(refused).child(area)
}

/// Whether there is a page to show, also when it wanted to go somewhere that isn't opened. The engine keeps it then.
fn stands(tab: &BrowserTab) -> bool {
    tab.preview.is_some() || !(tab.url.is_empty() || tab.url == "about:blank")
}

/// Says that the page wanted to go where it can't, such as to another app. It stays where it is.
fn refused(look: &Look, tab: &BrowserTab) -> Option<El> {
    tab.refusal.as_ref().filter(|_| stands(tab))?;
    let words = "This page wanted to open another app or an address that isn't opened here. It was left alone.";
    let words = rune::text(words).font(text::SMALL).color(look.muted).truncate();
    let line = row().key("web-refused").w_full().shrink_by(0.0).px(space::M).py(space::XS).fill(look.side);
    Some(line.child(words))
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
    let area = col().key("own-page").w_full().grow(1.0).min_h(0.0).child(surface(s, &page));
    let area = area.on_key_preview(move |s: &mut H, pressed: &KeyEvent, tx: &mut Tx| {
        let Some(key) = for_the_page(pressed) else { return false };
        let web = &mut s.display_mut().web;
        let (Some(host), Some(open)) = (&mut web.host, web.pages.get(&page)) else { return false };
        host.embed_key(open.id, &key, true, tx) == EmbedKeyOutcome::Handled
    });
    let said = tab.and_then(|tab| dialog(s, tab));
    col().w_full().h_full().role("region").label(title.to_owned()).children(said).child(area)
}

/// What a page says with `alert`, `confirm` or `prompt`. The page stands still until it's answered.
fn dialog<H: DisplayHost>(s: &H, tab: &BrowserTab) -> Option<El> {
    let look: &Look = s.look();
    let asked = tab.prompts.dialog.open()?;
    let (id, asked_id) = (tab.id, asked.id);
    let answer = |key: &str, words: &str, yes: bool| {
        look::button(look, key, words).h(look.icon).on_press(move |s: &mut H, _: &mut Tx| {
            s.display_mut().web.host_mut().answer_dialog(id, asked_id, yes, String::new(), false);
        })
    };
    let words = rune::text(format!("The page says: {}", asked.message)).font(text::BODY).color(look.text).wrap();
    let bar = row().w_full().shrink_by(0.0).items_center().gap(space::S).px(space::M).py(space::S).fill(look.raised);
    let bar = bar.key("web-dialog").role("alert").child(words.grow(1.0).min_w(0.0));
    Some(bar.child(answer("web-no", "Cancel", false)).child(answer("web-yes", "OK", true)))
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
    let (Some(host), Some(open)) = (&web.host, web.pages.get(page)) else {
        return frame::note(look, "Opening the page…", "");
    };
    let id = open.id;
    let tab = host.tab(id);
    if let Some(why) = tab.filter(|tab| !stands(tab)).and_then(|tab| tab.refusal.as_ref()) {
        return frame::note(look, "The browser doesn't open this page", why);
    }
    if let Some(why) = tab.and_then(|tab| tab.load_error.as_ref()) {
        // The reason may name the address.
        let why = if matches!(page, Page::Own(_)) { "Close the tab and open it again." } else { why };
        return frame::note(look, "The page didn't load", why);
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
            let again = look::button(look, "web-again", "Try again")
                .on_press(|s: &mut H, _: &mut Tx| s.display_mut().web.host_mut().start_install());
            let note = frame::note(look, "The built-in browser can't run", &format!("{why} {OUTSIDE}"));
            return note.child(row().gap(space::S).child(again).children(outside(s, page)));
        }
        EngineStatus::Unchecked | EngineStatus::NotInstalled | EngineStatus::Installed | EngineStatus::Connecting => {
            return frame::note(look, "Starting the browser…", "");
        }
    }
    let scale = s.display().scale.max(1.0);
    let surface = host.surface_el_with_read(
        format!("page-{id}"),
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
    fn a_page_of_the_project_gets_itself_and_nothing_else() {
        assert!(is_itself("/api/experimental/artifacts/art_12/view/page.html"));
        for path in [
            "/api/experimental/artifacts/art_12/view/../page.html",
            "/api/experimental/artifacts/art_12/view/.env",
            "/api/experimental/artifacts/art_12/view/",
            "/api/experimental/artifacts/art_x/view/page.html",
            "/api/fs/read/page.html",
            "page.html",
        ] {
            assert!(!is_itself(path), "{path}");
        }
    }

    #[test]
    fn an_address_leads_to_the_web_or_nowhere() {
        assert_eq!(address("https://example.org/a").as_deref(), Some("https://example.org/a"));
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
