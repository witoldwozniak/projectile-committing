//! Pages that stand over what the person was doing, such as "Set up": Escape closes what is open on one, then the page, and leads
//! back to where they were. Alt+Left goes back at once.

use host::{Host as _, Place};
use look::{Ringed as _, corner, size, space, text};
use rune::{El, Key, KeyEvent, Mods, Tx, row};
use rune_theme_opencode::icons;

use crate::app::App;

/// So many are remembered.
const MOST: usize = 16;

/// Where the person was before the page that is open, the last one at the end.
#[derive(Default)]
pub struct Back {
    places: Vec<Place>,
    /// They go back now, which is no way to remember.
    goes: bool,
}

/// Whether this is a page that one comes back from.
fn is_page(place: &Place) -> bool {
    matches!(place, Place::Usage | Place::Settings | Place::Setup(_) | Place::SetUp | Place::Accounts(_))
}

fn is_same(one: &Place, other: &Place) -> bool {
    match (one, other) {
        // Which provider was meant doesn't matter.
        (Place::Accounts(_), Place::Accounts(_)) => true,
        _ => one == other,
    }
}

/// Called with where they are, before they go to `to`.
pub fn goes(s: &mut App, to: &Place) {
    let from = s.place();
    let Back { places, goes } = &mut s.back;
    if *goes || is_same(&from, to) {
        return;
    }
    if !is_page(to) {
        return places.clear();
    }
    places.push(from);
    if places.len() > MOST {
        places.remove(0);
    }
}

/// Leaves the page. Without anything to go back to, such as after a start on it, they get to their conversation.
pub fn back(s: &mut App, tx: &mut Tx) {
    let place = s.back.places.pop();
    let talk = || s.info().map_or(Place::Home, |session| Place::Session(session.id.clone()));
    let place = place.unwrap_or_else(talk);
    s.back.goes = true;
    s.go(place, tx);
    s.back.goes = false;
}

/// The button that leads back, over a page that has none. It says where to.
pub fn button(s: &App) -> El {
    let look = s.look();
    let words = match s.back.places.last() {
        Some(Place::Settings) => "Settings".to_owned(),
        Some(Place::Usage) => "Usage".to_owned(),
        Some(Place::Home) => "Home".to_owned(),
        Some(Place::SetUp) => "Set up".to_owned(),
        Some(Place::Accounts(_)) => "AI providers".to_owned(),
        Some(Place::Setup(_)) => "Environment".to_owned(),
        Some(Place::Session(session)) => format!("#{}", s.name(session)),
        _ => "Back".to_owned(),
    };
    let says = format!("Back to {words} (Escape)");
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

/// A key that nothing else took.
pub fn key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if !is_page(&s.place()) {
        return false;
    }
    match (&ev.key, ev.mods) {
        (Key::Escape, Mods::NONE) => {
            let closed = match s.place() {
                Place::Setup(_) | Place::Accounts(_) => tools::closes(s),
                Place::SetUp => setup::closes(s),
                _ => false,
            };
            if !closed {
                back(s, tx);
            }
            true
        }
        (Key::Left, mods) if mods == (Mods { alt: true, ..Mods::NONE }) => {
            back(s, tx);
            true
        }
        _ => false,
    }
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
        let back = KeyEvent { key: Key::Left, mods: Mods { alt: true, ..Mods::NONE } };
        key(&mut app, &back, tx);
        assert_eq!(app.page, Page::SetUp);
        key(&mut app, &back, tx);
        assert_eq!(app.place(), talk);
        // In a conversation the key is somebody else's.
        assert!(!key(&mut app, &ESCAPE, tx) && !key(&mut app, &back, tx));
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
    fn escape_closes_what_is_open_on_the_page_first() {
        let mut app = crate::app::tests::app();
        let tx = &mut Tx::default();
        app.go(Place::Accounts(Some("openai".into())), tx);
        key(&mut app, &ESCAPE, tx);
        assert_eq!(app.page, Page::Accounts);
        key(&mut app, &ESCAPE, tx);
        assert_eq!(app.page, Page::Talk);
    }
}
