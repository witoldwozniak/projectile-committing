//! The way back to where the person was, as in a browser: Alt+Left and the mouse's button for it lead back, Alt+Right and its other
//! one forward again. On a page that stands over what they were doing, such as "Set up", Escape closes what is open on it, then
//! the page.

use host::{Host as _, Place};
use look::{Ringed as _, corner, size, space, text};
use rune::{El, Key, KeyEvent, Mods, PointerButton, Tx, row};
use rune_theme_opencode::icons;

use crate::app::App;
use crate::keyboard;

const ALT: Mods = Mods { alt: true, ..Mods::NONE };

/// So many are remembered.
const MOST: usize = 64;

#[derive(Default)]
pub struct Back {
    /// Where the person was before, the last one at the end.
    places: Vec<Place>,
    /// Where they came back from, the last one at the end.
    ahead: Vec<Place>,
    /// They go back or forward now, which is no new way.
    goes: bool,
}

/// Whether this is a page that Escape leaves.
fn is_page(place: &Place) -> bool {
    matches!(place, Place::Usage | Place::Settings | Place::Setup(_) | Place::SetUp | Place::Accounts(_))
}

fn is_same(one: &Place, other: &Place) -> bool {
    match (one, other) {
        // Which provider was meant doesn't matter.
        (Place::Accounts(_), Place::Accounts(_)) => true,
        (Place::Session(session), Place::Message(on)) => *session == on.session,
        _ => one == other,
    }
}

fn remember(places: &mut Vec<Place>, place: Place) {
    if places.last().is_some_and(|last| is_same(last, &place)) {
        return;
    }
    places.push(place);
    if places.len() > MOST {
        places.remove(0);
    }
}

/// Called with where they are, before they go to `to`.
pub fn goes(s: &mut App, to: &Place) {
    let from = s.place();
    if s.back.goes || is_same(&from, to) {
        return;
    }
    remember(&mut s.back.places, from);
    s.back.ahead.clear();
}

/// The last of `places` that is still there and isn't where they are.
fn last(s: &mut App, places: fn(&mut Back) -> &mut Vec<Place>) -> Option<Place> {
    while let Some(place) = places(&mut s.back).pop() {
        if can_lead(s, &place) {
            return Some(place);
        }
    }
    None
}

/// Whether `place` is still there and isn't where they are.
fn can_lead(s: &App, place: &Place) -> bool {
    // What was written there keeps a deleted one, and it stands elsewhere by then.
    let gone = |session: &str| s.store.is_gone(session) || !s.can_open(session);
    !matches!(place, Place::Session(session) if gone(session)) && !is_same(&s.place(), place)
}

fn lead(s: &mut App, place: Place, tx: &mut Tx) {
    s.back.goes = true;
    s.go(place, tx);
    ::projects::came_back(s);
    s.back.goes = false;
}

/// The button that leads back, over a page that has none. It says where to.
pub fn way(s: &App) -> El {
    let look = s.look();
    let words = match s.back.places.iter().rev().find(|place| can_lead(s, place)) {
        Some(Place::Settings) => "Settings".to_owned(),
        Some(Place::Usage) => "Usage".to_owned(),
        Some(Place::Home) => "Home".to_owned(),
        Some(Place::SetUp) => "Set up".to_owned(),
        Some(Place::Accounts(_)) => "AI providers".to_owned(),
        Some(Place::Setup(_)) => "Environment".to_owned(),
        Some(Place::Session(session)) => format!("#{}", s.name(session)),
        Some(_) => "Back".to_owned(),
        // After a start on the page it leads to their conversation.
        None => s.info().map_or("Home".to_owned(), |session| format!("#{}", s.name(&session.id))),
    };
    let says = if words == "Back" { "Back (Escape)".to_owned() } else { format!("Back to {words} (Escape)") };
    let arrow = rune::icon(&icons::ARROW_LEFT, size::SMALL_SIGN).color(look.muted);
    let words = rune::text(words).font(text::SMALL).color(look.muted).truncate().min_w(0.0).shrink();
    let button = row()
        .key("back")
        .role("button")
        .label(says.clone())
        .help(says)
        .focusable(true)
        .max_w_full()
        .h(size::LOW)
        .items_center()
        .gap(space::XS)
        .px(space::S)
        .radius(corner::ROW)
        .hover(look.selected)
        .ring(look)
        .on_press(back)
        .child(arrow)
        .child(words);
    row().w_full().shrink_by(0.0).px(space::M).pt(space::S).child(button)
}

/// Leads back. Without anything to go back to, such as after a start on a page, they get to their conversation.
pub fn back(s: &mut App, tx: &mut Tx) {
    let here = s.place();
    let talk = || s.info().map_or(Place::Home, |session| Place::Session(session.id.clone()));
    let instead = is_page(&here).then(talk);
    let Some(place) = last(s, |back| &mut back.places).or(instead) else { return };
    remember(&mut s.back.ahead, here);
    lead(s, place, tx);
}

fn forward(s: &mut App, tx: &mut Tx) {
    let here = s.place();
    let Some(place) = last(s, |back| &mut back.ahead) else { return };
    remember(&mut s.back.places, here);
    lead(s, place, tx);
}

/// One of the mouse's buttons that isn't for clicks, on which nothing under it took it.
pub fn button(s: &mut App, button: PointerButton, tx: &mut Tx) -> bool {
    match button {
        // What lies over the window has to be closed first.
        PointerButton::Back | PointerButton::Forward if keyboard::covered(s) => {}
        PointerButton::Back => back(s, tx),
        PointerButton::Forward => forward(s, tx),
        _ => return false,
    }
    true
}

/// A key that nothing else took.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if keyboard::covered(s) {
        return false;
    }
    match (&ev.key, ev.mods) {
        (Key::Left, ALT) | (Key::BrowserBack, _) => back(s, tx),
        (Key::Right, ALT) | (Key::BrowserForward, _) => forward(s, tx),
        (Key::Escape, Mods::NONE) if is_page(&s.place()) => {
            let closed = match s.place() {
                Place::Setup(_) | Place::Accounts(_) => tools::closes(s),
                Place::SetUp => setup::closes(s),
                _ => false,
            };
            if !closed {
                back(s, tx);
            }
        }
        _ => return false,
    }
    true
}

/// An empty text box has no words to move by, so Alt+Left and Alt+Right lead back and forward from there, too.
pub fn from_empty_box(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let leads = matches!((&ev.key, ev.mods), (Key::Left | Key::Right, ALT));
    let is_empty = || {
        let draft = keyboard::writes_to(tx).and_then(|chat| s.text_box.state.draft(&chat));
        draft.is_some_and(|draft| draft.edit.focused && draft.edit.text.is_empty())
    };
    leads && is_empty() && key(s, ev, tx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Page;

    const ESCAPE: KeyEvent = KeyEvent { key: Key::Escape, mods: Mods::NONE };

    #[test]
    fn whoever_closes_a_page_is_back_where_they_were() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        let talk = app.place();
        assert!(matches!(talk, Place::Session(_)));
        for place in [Place::SetUp, Place::Accounts(None), Place::Settings, Place::Usage] {
            app.go(place, tx);
            assert!(key(&mut app, &ESCAPE, tx));
            assert_eq!(app.place(), talk);
        }
        // Through two pages, and the same one twice.
        for place in [Place::SetUp, Place::Accounts(None), Place::Accounts(Some("openai".into()))] {
            app.go(place, tx);
        }
        let back = KeyEvent { key: Key::Left, mods: ALT };
        key(&mut app, &back, tx);
        assert_eq!(app.page, Page::SetUp);
        key(&mut app, &back, tx);
        assert_eq!(app.place(), talk);
        // In a conversation Escape is somebody else's.
        assert!(!key(&mut app, &ESCAPE, tx));
    }

    #[test]
    fn a_page_behind_the_settings_has_a_button_back_to_them() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        app.go(Place::Settings, tx);
        app.go(Place::Setup(None), tx);
        let mut drawn = host::draw(app, (1200.0, 800.0), crate::view::view);
        assert!(host::words(&mut drawn).contains("Back to Settings (Escape)"));
        host::click(&mut drawn, "back");
        assert_eq!(drawn.state.place(), Place::Settings);
        assert!(drawn.find("back").is_none(), "it has its button on the strip");
    }

    #[test]
    fn the_button_names_the_place_that_it_leads_to_when_the_last_one_is_gone() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        app.store.apply(types::Update::Session(Box::new(types::Session {
            id: "ses_b".into(),
            directory: "/work".into(),
            ..Default::default()
        })));
        app.go(Place::Settings, tx);
        app.go(Place::Session("ses_b".into()), tx);
        assert_eq!(app.place(), Place::Session("ses_b".into()));
        app.go(Place::Accounts(None), tx);
        app.store.apply(types::Update::Gone("ses_b".into()));
        let mut drawn = host::draw(app, (1200.0, 800.0), crate::view::view);
        assert!(host::words(&mut drawn).contains("Back to Settings (Escape)"));
        host::click(&mut drawn, "back");
        assert_eq!(drawn.state.place(), Place::Settings);
    }

    #[test]
    fn escape_closes_what_is_open_on_the_page_first() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        app.go(Place::Accounts(Some("openai".into())), tx);
        key(&mut app, &ESCAPE, tx);
        assert_eq!(app.page, Page::Accounts);
        key(&mut app, &ESCAPE, tx);
        assert_eq!(app.page, Page::Talk);
    }

    #[test]
    fn the_way_leads_back_and_forward_again_through_conversations_too() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        let new = |id: &str| {
            types::Update::Session(Box::new(types::Session {
                id: id.into(),
                directory: "/work".into(),
                ..types::Session::default()
            }))
        };
        ["ses_a", "ses_b", "ses_c"].iter().for_each(|id| app.store.apply(new(id)));
        let at = |id: &str| Place::Session(id.into());
        let first = app.place();
        for place in [Place::Home, at("ses_a"), at("ses_b"), at("ses_b"), Place::Usage, at("ses_c")] {
            app.go(place, tx);
        }
        let press = |app: &mut App, which| assert!(button(app, which, &mut Tx::default()));
        for wanted in [Place::Usage, at("ses_b"), at("ses_a")] {
            press(&mut app, PointerButton::Back);
            assert_eq!(app.place(), wanted);
        }
        for wanted in [at("ses_b"), Place::Usage, at("ses_c"), at("ses_c")] {
            press(&mut app, PointerButton::Forward);
            assert_eq!(app.place(), wanted);
        }
        // Another way ends the one ahead, and a conversation that is gone is passed over.
        press(&mut app, PointerButton::Back);
        press(&mut app, PointerButton::Back);
        app.go(Place::Settings, tx);
        press(&mut app, PointerButton::Forward);
        assert_eq!(app.place(), Place::Settings);
        app.store.apply(types::Update::Gone("ses_b".into()));
        for wanted in [at("ses_a"), Place::Home, first.clone(), first] {
            press(&mut app, PointerButton::Back);
            assert_eq!(app.place(), wanted);
        }
    }

    #[test]
    fn what_lies_over_the_window_is_closed_before_the_mouse_leads_back() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        app.go(Place::Home, tx);
        app.go(Place::Usage, tx);
        // The dialog of a window that waits to close.
        app.closing = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(5));
        assert!(keyboard::covered(&app));
        assert!(button(&mut app, PointerButton::Back, tx));
        assert_eq!(app.place(), Place::Usage);
        app.closing = None;
        assert!(button(&mut app, PointerButton::Back, tx));
        assert_eq!(app.place(), Place::Home);
    }
}
