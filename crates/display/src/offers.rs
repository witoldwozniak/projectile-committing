//! What can be opened and made. It fills an empty display, and "+" shows it above what is there.

use host::keys::{self, Shortcut};
use look::{Kind, Look, Mark, Ringed, space, text};
use rune::{El, Icon, Tx, col, icon, row};
use rune_kit::TextInput;
use rune_theme_opencode::icons;
use types::agents::Since;
use types::{Item, Session, State as Doing};

use crate::{DisplayHost, changes, recent, shortcuts, terminals, web};

/// The key of the field for the address of a web page.
pub const ADDRESS: &str = "display-address";

/// Says that what was entered as an address leads to no page, as long as it stands in the field. That is asked for also when
/// nobody types, so that says nothing.
pub fn wrong_address(look: &Look, refused: Option<&str>, typed: &str) -> Option<El> {
    refused.filter(|refused| *refused == typed)?;
    let words = if names_somebody(typed) {
        "This address can't be opened here, because a name or a password stands before the site. Take out what is before the \
         \u{201c}@\u{201d}. It wasn't sent anywhere."
    } else {
        "This address can't be opened here. Pages of the web can."
    };
    let words = rune::text(words.to_owned());
    let line = row().key("address-wrong").role("alert").w_full().shrink_by(0.0).px(space::M).py(space::XS);
    Some(line.child(words.font(text::SMALL).color(look.waits).wrap().grow(1.0).min_w(0.0)))
}

/// Whether something stands before the site, such as in "name:password@site". What stands there can let somebody in, and can have
/// a space or a "/" in it.
pub fn names_somebody(typed: &str) -> bool {
    let typed = typed.trim();
    let before = |words: &str| words.split_once('@').map(|(before, _)| before.to_owned()).filter(|one| !one.is_empty());
    let site = |words: &str| words.split(['/', '?', '#']).next().unwrap_or_default().to_owned();
    if let Some((_, rest)) = typed.split_once("://") {
        return before(&site(rest)).is_some();
    }
    let alone = typed.split_whitespace().next().and_then(|word| before(&site(word))).is_some();
    let colon = typed.split_once(':').filter(|(name, _)| site(name) == *name);
    let after_colon = colon.and_then(|(_, rest)| before(rest)).is_some_and(|secret| {
        // A port, or words to look for. With a space it is no address, so it would be looked for.
        let after = secret.trim_start_matches(|letter: char| letter.is_ascii_digit());
        let is_port = after.len() < secret.len() && after.starts_with('/') && !secret.contains(' ');
        !is_port && !secret.starts_with(' ')
    });
    alone || after_colon
}

/// Above something it leaves room for that, and scrolls when it has more.
const ABOVE: f32 = 360.0;
/// How wide a list is, and the two columns of tiles.
const LIST: f32 = 336.0;

/// What other parts add. Each is a row or a tile of `look`, with what it does.
#[derive(Default)]
pub struct More {
    /// What can be opened.
    pub opens: Vec<El>,
    /// What can be made: [`look::tile`].
    pub makes: Vec<El>,
    /// What matters less and is only there when there is something: [`look::quiet_entry`].
    pub ends: Vec<El>,
}

/// The session whose offers are on screen.
pub fn offers<H: DisplayHost>(s: &H) -> Option<String> {
    let session = s.here()?;
    let state = s.display();
    let is_empty = state.canvases.get(&session)?.tabs().next().is_none();
    (is_empty || state.plus.contains_key(&session)).then_some(session)
}

/// What isn't saved in this folder and has no tab.
fn left<H: DisplayHost>(s: &H, directory: &str) -> Vec<String> {
    [s.left(directory), s.display().files.stuck_in(directory)].concat()
}

/// Whether the display of `session` has something for the user, or they opened it. `None` until it is known.
pub fn is_open<H: DisplayHost>(s: &H, session: &str) -> Option<bool> {
    let state = s.display();
    if state.asked_for.contains(session) || state.canvases.shows(session) {
        return Some(true);
    }
    if state.canvases.missing(session).is_some() {
        // It says why it can't show anything only to whoever looks for something there.
        return Some(false);
    }
    let canvas = state.canvases.get(session)?;
    let has_left = || s.directory(session).is_some_and(|directory| !left(s, &directory).is_empty());
    Some(canvas.tabs().next().is_some() || has_left())
}

/// The user opened it for something, which is there now. Without that it closes again.
pub fn poll(state: &mut crate::State) {
    let canvases = &state.canvases;
    let has_tabs = |session: &str| canvases.get(session).is_some_and(|canvas| canvas.tabs().next().is_some());
    state.asked_for.retain(|session| !has_tabs(session));
}

/// The user opens the display of `session`, also while nothing is on it.
pub fn open<H: DisplayHost>(s: &mut H, session: &str) {
    s.display_mut().asked_for.insert(session.to_owned());
    s.bring_forward();
}

/// They leave it again. It stays open while something is on it.
pub fn leave<H: DisplayHost>(s: &mut H, session: &str) {
    s.display_mut().asked_for.remove(session);
}

/// Asks how much has changed, once the rows are on screen. What runs in terminals is asked for in `terminals.rs`.
pub fn need<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let Some(session) = offers(s) else { return };
    if s.store().offline.is_some() {
        return;
    }
    if let Some(directory) = s.directory(&session) {
        changes::need(s, &changes::Id::Since(directory, Since::LastCommit), tx);
    }
}

pub fn view<H: DisplayHost>(s: &H, session: &str, is_empty: bool) -> El {
    let look: &Look = s.look();
    let more = s.more(session, is_empty);
    let part = |key: &str, words: &str, entries: Vec<El>| {
        let heading = look::entries_heading(look, words);
        (!entries.is_empty()).then(|| col().key(key.to_owned()).w_full().child(heading).children(entries))
    };
    let open = [
        vec![changed(s, session, is_empty), files(s, session, is_empty), browser(s, session, is_empty)],
        wrong_address(look, s.display().refused.as_deref(), &s.display().address.text).into_iter().collect(),
        shells(s, session, is_empty),
        more.opens,
    ];
    let open = col().key("open").w_full().children(open.concat());
    let make = (!more.makes.is_empty()).then(|| {
        let heading = look::entries_heading(look, "Make something new");
        let tiles = more.makes.into_iter().map(|tile| tile.w(LIST / 2.0));
        let tiles = row().key("tiles").w_full().flex_wrap().children(tiles);
        col().key("make").w_full().child(heading).child(tiles)
    });
    let ends = col().key("ends").w_full().children(more.ends);
    let list = |key: &str| col().key(key.to_owned()).w_full().max_w(LIST).gap(space::L);
    let first = list("first").children(unsaved(s, session, is_empty)).child(open);
    let second = list("second").children(recent::group(s, session)).children(make);
    let second = second.children(part("threads", "Threads", threads(s, session))).child(ends);
    // Beside each other above something, where there is room, and below each other on a page of their own.
    let lists = row().key("lists").w_full().flex_wrap().gap(space::L);
    let lists = lists.max_w(if is_empty { LIST } else { 2.0 * LIST + space::L }).child(first).child(second);
    let all = recent::all(s, session);
    let is_all = all.is_some();
    // The same elements in both places: whoever types an address goes on when an agent shows something.
    let within = col().key("within").w_full().shrink_by(0.0).items_center().px(space::M);
    let within = match all {
        Some(all) => within.child(col().key("lists").w_full().max_w(LIST).child(all)),
        None => within.child(lists),
    };
    let sheet = col().key("display-sheet").w_full().min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false });
    let sheet = recent::watch::<H>(sheet, session, recent::At::Page);
    if is_empty {
        let within = within.min_h_frac(1.0).py(space::XL);
        // The search stays at the top, however few rows are left below it.
        let within = if is_all { within } else { within.center() };
        sheet.h(0.0).grow(1.0).fill(look.chat).child(within)
    } else {
        let sheet = sheet.shrink_by(1.0).max_h(ABOVE).fill(look.side);
        sheet.child(within.py(space::M)).transition(look::motion::arrive())
    }
}

/// A row that shows `item` on a tab.
fn opens<H: DisplayHost>(entry: El, session: &str, item: Item) -> El {
    let session = session.to_owned();
    entry.on_press(move |s: &mut H, tx: &mut Tx| crate::show(s, &session, item.clone(), host::Beside::Tab, tx))
}

fn changed<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> El {
    let look: &Look = s.look();
    let since = changes::Id::Since(s.directory(session).unwrap_or_default(), Since::LastCommit);
    let counts = s.display().changes.counts(&since).filter(|counts| *counts != (0, 0));
    let says = match counts {
        Some((more, less)) => format!("Changes, {more} lines added, {less} removed"),
        None => "Changes".to_owned(),
    };
    let counts = counts.map(|(more, less)| {
        let more = (more > 0).then(|| look::detail(format!("+{more}"), look.done));
        let less = (less > 0).then(|| look::detail(format!("−{less}"), look.failed));
        row().gap(space::S).children(more).children(less)
    });
    let entry = look::entry(look, "open-changes", &says, &look::CHANGES, "Changes", roomy).children(counts);
    let entry = entry.child(key_of(look, keys::CHANGES));
    opens::<H>(entry, session, Item::Changes { since: Since::LastCommit })
}

fn files<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> El {
    let look: &Look = s.look();
    let entry = look::entry(look, "open-files", "Files", &icons::FOLDER, "Files", roomy);
    let entry = entry.child(key_of(look, keys::FILES));
    opens::<H>(entry, session, Item::Folder { path: String::new() })
}

/// The address is typed into the row itself, where the others say what is behind them.
fn browser<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> El {
    let look: &Look = s.look();
    let session = session.to_owned();
    let field = TextInput::new(&s.display().address)
        .label("Address of a web page")
        .placeholder("Address")
        .plain()
        .width(None)
        .on_edit(|s: &mut H| &mut s.display_mut().address)
        .on_submit(move |s: &mut H, tx: &mut Tx| {
            let state = s.display_mut();
            let Some(address) = web::address(&state.address.text) else {
                state.refused = Some(state.address.text.clone()).filter(|typed| !typed.trim().is_empty());
                return;
            };
            state.address = rune::TextEdit::default();
            let page = Item::Web { address, profile: types::Profile::User };
            crate::show(s, &session, page, host::Beside::Tab, tx);
        })
        .build(&look.kit())
        .key(ADDRESS);
    let name = rune::text("Browser").font(text::BODY).color(look.text).nowrap();
    row()
        .key("open-browser")
        .w_full()
        .h(look::entry_height(look, roomy))
        .shrink_by(0.0)
        .items_center()
        .gap(space::M)
        .px(space::S)
        .radius(look::corner::ROW)
        .hover(look.hover)
        .ring_within(look)
        .cursor(rune::Cursor::Text)
        .on_press(|_: &mut H, tx: &mut Tx| tx.focus(ADDRESS, false))
        .child(line_icon(look, &icons::GLOBE))
        .child(name)
        // The field has room of its own before the words.
        .child(row().grow(1.0).min_w(0.0).ml(-space::S).child(field))
        .child(look::detail(keys::ADDRESS.shown(), look.muted))
}

/// The key that does the same as a row, at its right end.
fn key_of(look: &Look, key: Shortcut) -> El {
    let words = look::detail(key.shown(), look.muted);
    row().grow(1.0).min_w(0.0).shrink_by(1000.0).child(rune::spacer()).child(words)
}

fn line_icon(look: &Look, glyph: &'static Icon) -> El {
    icon(glyph, 20.0).color(look.muted).shrink_by(0.0)
}

/// Starts a new one, and those that run.
fn shells<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> Vec<El> {
    let look: &Look = s.look();
    let of = session.to_owned();
    let new = look::entry(look, "open-terminal", "New terminal", &icons::TERMINAL, "New terminal", roomy);
    let new = new.child(key_of(look, keys::NEW_TERMINAL));
    let new = new.on_press(move |s: &mut H, tx: &mut Tx| shortcuts::start(s, &of, tx));
    let latest = shortcuts::latest(s, session).map(|one| &*one.id);
    // What ended, such as a sign-in, stays on its tab.
    let running = terminals::called(s, session).into_iter().filter(|(one, _)| one.runs).map(|(one, name)| {
        let entry = look::quiet_entry(look, &format!("open-terminal-{}", one.id), &format!("Terminal {name}"), &name);
        let entry = entry.children((latest == Some(&*one.id)).then(|| key_of(look, keys::TERMINAL)));
        opens::<H>(entry, session, Item::Terminal { name: one.name.clone(), id: Some(one.id.clone()) })
    });
    std::iter::once(new).chain(running).collect()
}

/// The threads that work or need the user, those that need them first. The others stand in the list of channels. While somebody
/// is at the page with the pointer, those that stood there stay in their places, and no other one comes.
pub fn at_work<'a, H: DisplayHost>(s: &'a H, session: &str) -> Vec<(&'a Session, Doing)> {
    let store = s.store();
    let threads = store.threads(session);
    // Nothing is asked about a conversation without threads.
    let asks = if threads.is_empty() { Vec::new() } else { store.questions() };
    let doing = |thread: &Session| {
        let is_asked = asks.iter().any(|(.., of)| *of == Some(&*thread.id));
        if is_asked { Doing::Waits } else { store.state(&thread.id, None) }
    };
    let mut threads: Vec<(&Session, Doing)> = threads.into_iter().map(|thread| (thread, doing(thread))).collect();
    if let Some(held) = s.display().recent.held_threads() {
        let place = |thread: &Session| held.iter().position(|id| *id == thread.id);
        threads.retain(|(thread, _)| place(thread).is_some());
        threads.sort_by_key(|(thread, _)| place(thread));
    } else {
        threads.retain(|(_, doing)| matches!(doing, Doing::Waits | Doing::Works));
        threads.sort_by_key(|(_, doing)| *doing);
    }
    threads
}

fn threads<H: DisplayHost>(s: &H, session: &str) -> Vec<El> {
    let look = s.look();
    let threads = at_work(s, session).into_iter().map(|(thread, doing)| {
        let doing = match doing {
            Doing::Waits => Some((Mark::Waits, "needs you")),
            Doing::Works => Some((Mark::Works, "working")),
            _ => None,
        };
        // The title is the agent's or the user's words, so letters that nobody sees are spelled out.
        let name = format!("# {}", look::unseen::spelled(&s.name(&thread.id)));
        let says = doing.map_or_else(|| name.clone(), |(_, state)| format!("{name}, {state}"));
        let entry = look::quiet_entry(look, &format!("open-chat-{}", thread.id), &says, &name).pl(space::S);
        let entry = entry.children(doing.map(|(mark, state)| look::mark(look, mark, state).shrink_by(0.0)));
        opens::<H>(entry, session, Item::Chat { session: thread.id.clone() })
    });
    threads.collect()
}

/// What the user typed and no file has. It opens over the window, because a deleted file can't have a tab.
fn unsaved<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> Option<El> {
    let look: &Look = s.look();
    let directory = s.directory(session)?;
    let left = left(s, &directory);
    if left.is_empty() {
        return None;
    }
    let left = left.into_iter().map(|path| {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        // The path is a file the agent named, so letters that nobody sees are spelled out where it shows. The key and the
        // item keep the path as it is.
        let (shown, name, folder) =
            (look::unseen::spelled(&path), look::unseen::spelled(name), look::unseen::spelled(folder));
        let says = format!("{shown}, not saved");
        let entry = look::entry(look, &format!("open-left-{path}"), &says, Kind::Document.glyph(), &name, roomy);
        let entry = entry.child(look::detail(folder, look.muted));
        let (session, item) = (session.to_owned(), Item::File { path, lines: None });
        entry.on_press(move |s: &mut H, tx: &mut Tx| {
            crate::show(s, &session, item.clone(), host::Beside::Over, tx);
        })
    });
    let words = rune::text("Not saved, needs you").role("heading").font(text::NAME).color(look.waits);
    let heading = row().px(space::S).py(space::S).child(words);
    let left: Vec<El> = left.collect();
    Some(
        col()
            .key("unsaved")
            .role("group")
            .w_full()
            .pb(space::XS)
            .radius(look::corner::ROW)
            .fill(look.raised)
            .child(heading)
            .children(left),
    )
}
