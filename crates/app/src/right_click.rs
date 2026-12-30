//! The menus of the other mouse button on text, links and text fields, such as "Copy" and "Paste". Rune fills them. On
//! Linux there are no menus of the system for it to show, so it hands them to the window, and this draws them.

use host::Host as _;
use rune::{El, PopupMenuRequest, Tx};
use rune_kit::Menu;

use crate::app::App;

pub fn asked(s: &mut App, menu: PopupMenuRequest, tx: &mut Tx) {
    if menu.menu().entries().is_empty() {
        s.right_click = None;
        return tx.resolve_popup_menu(None);
    }
    s.right_click = Some(menu);
}

/// The open menu, above everything else.
pub fn layer(s: &App) -> Vec<El> {
    let mut layer = Vec::new();
    if let Some(menu) = &s.right_click {
        let menu = Menu::from_popup_menu("right-click", menu, |s: &mut App, picked, tx: &mut Tx| {
            s.right_click = None;
            tx.resolve_popup_menu(picked);
        });
        // It has no button that it comes out of.
        let _ = menu.build(&s.look().kit(), &mut layer);
    }
    layer
}

#[cfg(test)]
mod tests {
    use rune::{AppSpec, Env, Key, KeyEvent, Mods, Runtime};

    use super::*;
    use crate::kept::Kept;
    use crate::launch::{Conversation, Launch};

    const SIZE: (f32, f32) = (1200.0, 700.0);

    /// The window with a draft, as `main` sets it up on Linux.
    fn drawn() -> Runtime<App> {
        let (agents, _) = opencode::testing::opencode();
        let mut app = App::new(Launch {
            agents,
            tracker: Box::new(tracker::Nowhere::default()),
            directory: "/work".into(),
            conversation: Conversation::New("ses_new".into()),
            start: false,
            by_chance: false,
            kept: Kept::read(crate::kept::tests::nowhere()).unwrap(),
        });
        app.attach(std::sync::Arc::new(|| {}));
        app.problem = Some("Something is wrong".into());
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", SIZE, || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(SIZE, Env::new(true, 1.0));
        drawn.set_on_popup_menu(Some(asked));
        drawn.window_focus(true);
        frames(&mut drawn);
        drawn
    }

    fn frames(drawn: &mut Runtime<App>) {
        (0..30).for_each(|_| {
            drawn.frame(1.0 / 60.0);
        });
    }

    fn press(drawn: &mut Runtime<App>, key: Key) {
        drawn.key(KeyEvent { key, mods: Mods::NONE });
        frames(drawn);
    }

    /// The beginning of the first element that `is` fits.
    fn place(drawn: &Runtime<App>, is: impl Fn(&rune::ElementInfo) -> bool) -> (f32, f32) {
        let [x, y, _, h] = drawn.elements().into_iter().find(is).expect("it is drawn").rect;
        (x + 12.0, y + h / 2.0)
    }

    fn says(words: &'static str) -> impl Fn(&rune::ElementInfo) -> bool {
        move |element| element.text.as_deref().is_some_and(|text| text.starts_with(words))
    }

    fn right_click(drawn: &mut Runtime<App>, (x, y): (f32, f32)) {
        drawn.pointer_move(x, y);
        drawn.secondary_down(x, y);
        drawn.secondary_up(x, y);
        frames(drawn);
    }

    #[test]
    fn text_can_be_copied_from_its_menu() {
        let mut drawn = drawn();
        let at = place(&drawn, says("Something is wrong"));
        right_click(&mut drawn, at);
        assert!(host::words(&mut drawn).contains("Copy"), "{}", host::words(&mut drawn));
        press(&mut drawn, Key::Escape);
        assert!(drawn.state.right_click.is_none() && !host::words(&mut drawn).contains("Copy"));

        // A word is selected with two clicks.
        for _ in 0..2 {
            drawn.pointer_down(at.0, at.1);
            drawn.pointer_up(at.0, at.1);
        }
        right_click(&mut drawn, at);
        let (x, y) = place(&drawn, says("Copy"));
        drawn.pointer_move(x, y);
        drawn.pointer_down(x, y);
        drawn.pointer_up(x, y);
        frames(&mut drawn);
        assert!(drawn.state.right_click.is_none(), "it closes");
        assert_eq!(drawn.take_copy_request().expect("a word was selected").to_string(), "Something");
    }

    #[test]
    fn a_text_field_has_a_menu_too() {
        let mut drawn = drawn();
        let at = place(&drawn, |element| matches!(element.role, "textbox" | "textarea"));
        right_click(&mut drawn, at);
        let words = host::words(&mut drawn);
        assert!(words.contains("Paste") && words.contains("Select All"), "{words}");
    }
}
