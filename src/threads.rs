//! The heading of a conversation, with the list that switches between it and the threads it started.

use opencode_ui::focus::FocusExt as _;
use opencode_ui::popup::{self, Item, Menu, MenuButton as _};
use opencode_ui::style::{DOCK_SIDE, HEADER_H, UI, UI_MED, dock_w};
use rune::{El, Tx, col, icon, row, spacer, text};
use rune_theme_opencode::icons;
use session_view::composer;
use session_view::palette::Pal;

use crate::app::App;
use crate::view::{button, icon_button, state_mark, state_words};

const SWITCH: &str = "threads";
/// The menu item that starts a conversation. No session has this id.
const NEW: &str = "new";

/// `alone`: the window has no room for the canvas beside the chat.
pub fn header(s: &App, p: &Pal, alone: bool) -> El {
    let session = &s.chat().id;
    let name = s.name(session);
    let switch = row()
        .key(SWITCH)
        .role("button")
        .label(format!("{name}: switch to another thread"))
        .focusable(true)
        .focus_inset(p)
        .expanded(s.popup.open_at(SWITCH))
        .min_w(0.0)
        .h(28.0)
        .items_center()
        .gap(4.0)
        .px(8.0)
        .radius(6.0)
        .hover(p.hover)
        .press(p.pressed)
        .child(text(name).font(UI_MED).color(p.text).truncate())
        .child(icon(&icons::CHEVRON_DOWN, 16.0).color(p.icon_muted))
        .menu_button(SWITCH, open_menu);
    let canvas = alone.then(|| {
        icon_button(p, "show-canvas", "Show the canvas", &icons::LAYOUT_LEFT)
            .on_press(|s: &mut App, _: &mut Tx| s.canvas_first = true)
    });
    let new = icon_button(p, "new-conversation", "New conversation", &icons::NEW_SESSION).on_press(start_new);
    row()
        .key("heading")
        .w_full()
        .h(HEADER_H)
        .items_center()
        .gap(4.0)
        .px(12.0)
        .child(text(s.projects.name(s.home()).to_owned()).font(UI).color(p.muted).nowrap())
        .child(text("/").font(UI).color(p.faint))
        .child(switch)
        .child(state_mark(p, s.state(session)))
        .child(spacer())
        .children(canvas)
        .child(new)
}

fn start_new(s: &mut App, tx: &mut Tx) {
    let home = s.home().to_owned();
    s.open_new(home, tx);
}

fn open_menu(s: &mut App, tx: &mut Tx) {
    let menu = menu(s);
    popup::open_drawn(s, menu, SWITCH, tx, |s, picked, tx| match picked {
        Some(NEW) => start_new(s, tx),
        Some(session) => s.open(session, tx),
        None => {}
    });
}

fn menu(s: &App) -> Menu {
    let open = &s.chat().id;
    let root = s.root(open);
    let item = |session: &str, words: &'static str| {
        let here = session == open;
        Item::new(session, s.name(session)).checked(here).note(if here { "You're here" } else { words })
    };
    let mut menu = Menu::new("Threads").min_width(280.0).rows_before_scroll(14.0);
    menu = menu.item(item(root, state_words(s.state(root))).medium());
    menu = menu.items(s.threads(root).into_iter().map(|info| item(&info.id, state_words(s.state(&info.id)))));
    if let Some(words) = s.threads_note(root) {
        menu = menu.item(Item::new("loading", words).detail());
    }
    let drafts = s.drafts(s.home()).into_iter().map(|chat| &*chat.id);
    let others = drafts.chain(s.conversations(s.home()).into_iter().map(|info| &*info.id));
    let mut others = others.filter(|id| *id != root).peekable();
    if others.peek().is_some() {
        menu = menu.separator().group("Other conversations");
        menu = menu.items(others.map(|id| item(id, state_words(s.whole_state(id)))));
    }
    menu.separator().item(Item::new(NEW, "New conversation").icon(&icons::NEW_SESSION))
}

/// What stands under a thread. Its coordinator tells it what to do, so there's no text box, as in OpenCode's own app.
pub fn foot(s: &App, p: &Pal) -> El {
    let foot = col().key("dock").w_full().center().px(DOCK_SIDE).pb(DOCK_SIDE);
    if let Some(request) = composer::request_dock(s, p) {
        return foot.child(request);
    }
    let session = &s.chat().id;
    let root = s.root(session).to_owned();
    let stop = s.busy(session).then(|| button(p, "stop-thread", "Stop", App::stop));
    let back = (root != *session && s.can_open(&root)).then(|| {
        button(p, "to-coordinator", "Open the conversation", move |s: &mut App, tx: &mut Tx| s.open(&root, tx))
    });
    let words = "This thread gets its work from the conversation that started it.";
    let bar = row()
        .key("thread-bar")
        .w_full()
        .max_w(dock_w())
        .items_center()
        .gap(8.0)
        .px(12.0)
        .py(8.0)
        .radius(10.0)
        .fill(p.layer1)
        .border(1.0, p.border_muted)
        .child(text(words).font(UI).color(p.muted).wrap().grow(1.0).min_w(0.0))
        .children(stop)
        .children(back);
    foot.child(bar)
}
