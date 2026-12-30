//! What stands on every page while the team has no token for GitHub: why agents can't push or merge, and a button to the page
//! that gets one. The team says it when it opens the window (`team/start.ts`).

use host::{Host as _, Place};
use look::{size, space, text};
use rune::{El, Tx, row};
use serde_json::json;

use crate::app::App;

/// The row of the page "Set up" about it (`team/setup/accounts.ts`).
const ROW: &str = "github_token";

/// Why there is none, in words for the person.
pub fn says() -> Option<String> {
    std::env::var("PROJECTILE_COMMITTING_NO_GITHUB").ok().filter(|says| !says.is_empty())
}

/// What the user hid stays hidden in the next windows too, until something else is so.
const KEPT: &str = "no-github";

/// The window opens, and `says` is why there is none.
pub fn begin(s: &mut App, says: Option<String>) {
    let hidden = s.kept(KEPT).and_then(|kept| kept["hidden"].as_str()).map(str::to_owned);
    if hidden.is_some() && hidden != says {
        s.keep(KEPT, json!({}));
    }
    s.no_github = says.filter(|says| hidden.as_ref() != Some(says));
}

fn hides(s: &mut App) {
    if let Some(says) = s.no_github.take() {
        s.keep(KEPT, json!({ "hidden": says }));
    }
}

/// Runs before each frame. Returns whether it is over.
pub fn poll(s: &mut App) -> bool {
    s.no_github.is_some() && s.setting_up.is_there(ROW) && s.no_github.take().is_some()
}

pub fn view(s: &App) -> Option<El> {
    let look = s.look();
    let words = rune::text(s.no_github.clone()?).font(text::SMALL).color(look.waits).selectable(true).wrap_anywhere();
    let set_up = look::button(look, "no-github-set-up", "Set it up").h(size::LOW).px(space::S);
    let set_up = set_up.on_press(|s: &mut App, tx: &mut Tx| s.go(Place::SetUp, tx));
    let hide = look::button(look, "no-github-hide", "Hide").h(size::LOW).px(space::S);
    let hide = hide.on_press(|s: &mut App, _: &mut Tx| hides(s));
    let line = row().key("no-github").role("status").w_full().px(space::L).py(space::XS).gap(space::S);
    Some(line.items_center().justify_center().child(words.shrink().min_w(0.0)).child(set_up).child(hide))
}

#[cfg(test)]
mod tests {
    use rune::{AppSpec, Env};

    use crate::app::Page;

    #[test]
    fn what_was_hidden_shows_again_only_when_something_else_is_so() {
        let mut app = crate::app::tests::app();
        let [first, other] =
            ["pass-cli isn't installed.", "Proton Pass is signed out."].map(|says| Some(says.to_owned()));
        super::begin(&mut app, first.clone());
        assert_eq!(app.no_github, first);
        super::hides(&mut app);
        super::begin(&mut app, first.clone());
        assert_eq!(app.no_github, None);
        super::begin(&mut app, other.clone());
        assert_eq!(app.no_github, other);
        // Once it was solved, the same is news again.
        super::begin(&mut app, first.clone());
        super::hides(&mut app);
        super::begin(&mut app, None);
        super::begin(&mut app, first.clone());
        assert_eq!(app.no_github, first);
    }

    #[test]
    fn it_stands_on_home_and_leads_to_the_page_until_there_is_a_token() {
        let mut app = crate::app::tests::app();
        app.no_github = Some("Agents can't push or merge yet: pass-cli isn't installed.".into());
        app.page = Page::Start;
        let size = (900.0, 600.0);
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
        drawn.frame(0.0);
        assert!(host::words(&mut drawn).contains("can't push or merge yet"));
        host::click(&mut drawn, "no-github-set-up");
        assert_eq!(drawn.state.page, Page::SetUp);
        for (state, stays) in [("unknown", true), ("missing", true), ("there", false)] {
            let row = serde_json::json!({"id": "github_token", "group": "extra", "title": "GitHub", "why": "", "state": state});
            let rows = serde_json::from_value(serde_json::json!({"tell": "rows", "rows": [row]})).unwrap();
            drawn.update(|s, _| {
                setup::hear(s, rows);
                super::poll(s);
            });
            assert_eq!(drawn.state.no_github.is_some(), stays, "{state}");
        }
    }
}
