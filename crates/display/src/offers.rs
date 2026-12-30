//! What can be opened and made. It fills an empty display, and "+" shows it above what is there.

use look::{Kind, Look, Ringed, space, text};
use rune::{El, Icon, Tx, col, icon, row};
use rune_kit::TextInput;
use rune_theme_opencode::icons;
use types::agents::{Since, Terminal};
use types::{Command, Item};

use crate::{DisplayHost, changes, web};
use look::unseen::spelled;

/// The key of the field for the address of a web page.
pub const ADDRESS: &str = "display-address";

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

/// Asks for what the rows say, once they are on screen: how much has changed, and what runs in terminals.
pub fn need<H: DisplayHost>(s: &mut H, tx: &mut Tx) {
    let Some(session) = offers(s) else { return };
    if s.store().offline.is_some() {
        return;
    }
    if let Some(directory) = s.directory(&session) {
        changes::need(s, &changes::Id::Since(directory, Since::LastCommit), tx);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if s.display_mut().terminals.asks(&session) {
        crate::request(s, Command::Terminals { session }, crate::Asked::Terminals);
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
        terminals(s, session, is_empty),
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
    let second = list("second").children(make).children(part("threads", "Threads", threads(s, session))).child(ends);
    // Beside each other above something, where there is room, and below each other on a page of their own.
    let lists = row().key("lists").w_full().flex_wrap().gap(space::L);
    let lists = lists.max_w(if is_empty { LIST } else { 2.0 * LIST + space::L }).child(first).child(second);
    let words = "Open something to see it here. The agent can too.";
    let words = is_empty.then(|| {
        let words = rune::text(words).font(text::SMALL).color(look.muted).wrap();
        col().w_full().max_w(LIST).px(space::S).pt(space::XL).child(words)
    });
    // The same elements in both places: whoever types an address goes on when an agent shows something.
    let within = col().key("within").w_full().shrink_by(0.0).items_center().px(space::M).child(lists).children(words);
    let sheet = col().key("display-sheet").w_full().min_h(0.0).scroll(rune::ScrollSpec { stick_bottom: false });
    if is_empty {
        sheet.h(0.0).grow(1.0).fill(look.chat).child(within.min_h_frac(1.0).center().py(space::XL))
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
    opens::<H>(entry, session, Item::Changes { since: Since::LastCommit })
}

fn files<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> El {
    let entry = look::entry(s.look(), "open-files", "Files", &icons::FOLDER, "Files", roomy);
    opens::<H>(entry, session, Item::Folder { path: String::new() })
}

/// The address is typed into the row itself, where the others say what is behind them.
fn browser<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> El {
    let look: &Look = s.look();
    let session = session.to_owned();
    let field = TextInput::new(&s.display().address)
        .label("Address of a web page")
        .placeholder("Type an address")
        .plain()
        .width(None)
        .on_edit(|s: &mut H| &mut s.display_mut().address)
        .on_submit(move |s: &mut H, tx: &mut Tx| {
            let words = std::mem::take(&mut s.display_mut().address).text.clone();
            let Some(address) = web::address(&words) else { return };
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
}

fn line_icon(look: &Look, glyph: &'static Icon) -> El {
    icon(glyph, 20.0).color(look.muted).shrink_by(0.0)
}

/// Starts a new one, and those that run.
fn terminals<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> Vec<El> {
    let look: &Look = s.look();
    let all = s.store().talk(session).map(|talk| talk.terminals.as_slice()).unwrap_or_default();
    let next = (1..).map(|at| format!("Terminal {at}")).find(|name| all.iter().all(|one| one.name != *name));
    let (of, name) = (session.to_owned(), next.expect("there is always a next number"));
    let new = look::entry(look, "open-terminal", "New terminal", &icons::TERMINAL, "New terminal", roomy);
    let new = new.on_press(move |s: &mut H, tx: &mut Tx| {
        s.send(Command::StartTerminal { session: of.clone(), name: name.clone(), command: None });
        crate::show(s, &of, Item::Terminal { name: name.clone() }, host::Beside::Tab, tx);
    });
    // What ended, such as a sign-in, stays on its tab.
    let running: Vec<&Terminal> = all.iter().filter(|one| one.runs).collect();
    let running = running.iter().zip(short_names(&running)).map(|(one, name)| {
        let entry = look::quiet_entry(look, &format!("open-terminal-{}", one.id), &format!("Terminal {name}"), &name);
        opens::<H>(entry, session, Item::Terminal { name: one.name.clone() })
    });
    std::iter::once(new).chain(running).collect()
}

/// What to call each: by its program or its folder. Two of the same get a number.
fn short_names(terminals: &[&Terminal]) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for terminal in terminals {
        let short = spelled(short(&terminal.name));
        let mut all = std::iter::once(short.clone()).chain((2..).map(|at| format!("{short} {at}")));
        names.push(all.find(|name| !names.contains(name)).expect("there is always another number"));
    }
    names
}

/// Many shells call their terminal "name@computer:~/Work/project", or only by the folder. Its last part says enough.
fn short(name: &str) -> &str {
    let who = |who: &str| who.contains('@') && !who.contains(char::is_whitespace);
    let place = match name.split_once(':') {
        Some((before, place)) if who(before) => place.trim(),
        _ => name.trim(),
    };
    if !place.starts_with(['/', '~']) {
        return if place.is_empty() { name } else { place };
    }
    let last = place.trim_end_matches('/').rsplit('/').next().unwrap_or_default();
    if last.is_empty() { place } else { last }
}

fn threads<H: DisplayHost>(s: &H, session: &str) -> Vec<El> {
    let threads = s.store().threads(session);
    let threads = threads.iter().map(|thread| {
        let name = format!("# {}", s.name(&thread.id));
        let entry = look::quiet_entry(s.look(), &format!("open-chat-{}", thread.id), &name, &name).pl(space::S);
        opens::<H>(entry, session, Item::Chat { session: thread.id.clone() })
    });
    threads.collect()
}

/// What the user typed and no file has. It opens over the window, because a deleted file can't have a tab.
fn unsaved<H: DisplayHost>(s: &H, session: &str, roomy: bool) -> Option<El> {
    let look: &Look = s.look();
    let directory = s.directory(session)?;
    let left = [s.left(&directory), s.display().files.stuck_in(&directory)].concat();
    if left.is_empty() {
        return None;
    }
    let left = left.into_iter().map(|path| {
        let (folder, name) = path.rsplit_once('/').unwrap_or(("", &path));
        let says = format!("{path}, not saved");
        let entry = look::entry(look, &format!("open-left-{path}"), &says, Kind::Document.glyph(), name, roomy);
        let entry = entry.child(look::detail(folder.to_owned(), look.muted));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_called_by_its_folder_or_its_program() {
        for (name, wanted) in [
            ("keeper@tower:~/Work/lighthouse", "lighthouse"),
            ("keeper@tower: ~/Work/two words/", "two words"),
            ("keeper@tower:~", "~"),
            ("keeper@tower:/", "/"),
            ("~/Work/lighthouse", "lighthouse"),
            ("Terminal 1", "Terminal 1"),
            ("vim docs/guide.md", "vim docs/guide.md"),
            ("mail me@example.org: hello", "mail me@example.org: hello"),
            ("keeper@tower:", "keeper@tower:"),
        ] {
            assert_eq!(short(name), wanted);
        }
        let terminal = |name: &str| Terminal { id: String::new(), name: name.into(), runs: true };
        let all = ["a@b:~/x", "a@b:/tmp/x", "x 2", "sh"].map(terminal);
        assert_eq!(short_names(&all.iter().collect::<Vec<_>>()), ["x", "x 2", "x 2 2", "sh"]);
    }
}
