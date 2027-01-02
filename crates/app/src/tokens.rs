//! What stands on every page while the team has no token that its agents sign in with. The team says it on the line that it asks
//! this window to close on (`team/tokens.ts`), and says again when it changes. How it looks is in `crates/setup`.

use host::{Host as _, Place};
use rune::{El, Tx};
use serde_json::json;
use setup::Missing;

use crate::app::App;

/// What the person hid stays hidden in the next windows too, until something else is so.
const KEPT: &str = "no-github";

/// The team said what is missing, or that nothing is.
pub fn hear(s: &mut App, missing: Option<Missing>) {
    let hidden = s.kept(KEPT).and_then(|kept| kept["hidden"].as_str()).map(str::to_owned);
    // While it is tried again, nothing is known anew.
    if hidden.is_some()
        && !missing.as_ref().is_some_and(|missing| missing.trying || hidden.as_ref() == Some(&missing.says))
    {
        s.keep(KEPT, json!({}));
    }
    s.tokens = missing.filter(|missing| hidden.as_ref() != Some(&missing.says));
}

fn hides(s: &mut App, _: &mut Tx) {
    if let Some(missing) = s.tokens.take() {
        s.keep(KEPT, json!({ "hidden": missing.says }));
    }
}

fn again(s: &mut App, _: &mut Tx) {
    if let Some(Err(why)) = s.team.as_ref().map(|team| team.try_again()) {
        s.say(why);
    }
}

/// Runs before each frame. Returns whether there is something new to draw.
pub fn poll(s: &mut App) -> bool {
    let Some(said) = s.team.as_mut().and_then(|team| team.missing()) else { return false };
    hear(s, said);
    true
}

pub fn view(s: &App) -> Option<El> {
    // When the team ended, nobody tries anything any more.
    let missing = s.tokens.as_ref().filter(|_| !s.team_ended())?;
    Some(setup::missing(s.look(), missing, again, |s: &mut App, tx| s.go(Place::SetUp, tx), hides))
}

#[cfg(test)]
mod tests {
    use rune::{AppSpec, Env};

    use super::*;
    use crate::app::Page;

    /// What the team says, as in `format/`.
    fn said(name: &str) -> Option<Missing> {
        let all: serde_json::Value = serde_json::from_str(include_str!("../../../format/tokens.json")).unwrap();
        serde_json::from_value(all[name].clone()).unwrap()
    }

    #[test]
    fn what_was_hidden_shows_again_only_when_something_else_is_so() {
        let mut app = crate::app::tests::app();
        let [first, other] = ["not_installed", "locked"].map(said);
        let hide = |app: &mut App| {
            let missing = app.tokens.take().unwrap();
            app.keep(KEPT, json!({ "hidden": missing.says }));
        };
        hear(&mut app, first.clone());
        assert_eq!(app.tokens, first);
        hide(&mut app);
        hear(&mut app, first.clone());
        assert_eq!(app.tokens, None);
        hear(&mut app, other.clone());
        assert_eq!(app.tokens, other);
        // Once it was solved, the same is news again.
        hear(&mut app, first.clone());
        hide(&mut app);
        hear(&mut app, said("nothing"));
        hear(&mut app, first.clone());
        assert_eq!(app.tokens, first);
    }

    #[test]
    fn it_stands_on_home_until_the_team_says_that_nothing_is_missing() {
        let mut app = crate::app::tests::app();
        hear(&mut app, said("not_installed"));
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
        host::click(&mut drawn, "tokens-set-up");
        assert_eq!(drawn.state.page, Page::SetUp);
        drawn.update(|s, _| hear(s, said("locked")));
        drawn.frame(1.0);
        assert!(host::words(&mut drawn).contains("may be locked"));
        assert!(!host::words(&mut drawn).contains("Hide"), "what the next start may mend isn't put away for good");
        drawn.update(|s, _| hear(s, said("trying")));
        drawn.frame(2.0);
        assert!(!host::words(&mut drawn).contains("Try again"));
        drawn.update(|s, _| hear(s, said("nothing")));
        drawn.frame(3.0);
        assert!(!host::words(&mut drawn).contains("Proton Pass is asked again"));
    }

    /// The words of `team/control.ts` and `team/start.ts`.
    #[test]
    fn the_button_asks_the_team_and_sends_nothing_else() {
        use std::io::{BufRead as _, BufReader, Write as _};
        use std::os::unix::net::{UnixListener, UnixStream};

        let folder = crate::kept::tests::nowhere();
        std::fs::create_dir_all(&folder).unwrap();
        let control = folder.join("control.sock");
        let team = UnixListener::bind(&control).unwrap();
        let answers = std::thread::spawn(move || {
            let (mut window, _) = team.accept().unwrap();
            let mut asks = String::new();
            BufReader::new(&window).read_line(&mut asks).unwrap();
            window.write_all(b"ok\n").unwrap();
            asks
        });
        let (mut says, line) = UnixStream::pair().unwrap();
        let mut app = crate::app::tests::app();
        let line = std::fs::File::from(std::os::fd::OwnedFd::from(line));
        app.opened_by(Some(crate::team::Team::asking(control, line)), None);
        let (heard, hears) = std::sync::mpsc::channel();
        app.team.as_mut().unwrap().listen(std::sync::Arc::new(move || _ = heard.send(())));
        let locked =
            serde_json::from_str::<serde_json::Value>(include_str!("../../../format/tokens.json")).unwrap()["locked"]
                .clone();
        writeln!(says, "tokens {locked}").unwrap();
        hears.recv().unwrap();
        assert!(poll(&mut app) && !poll(&mut app));
        assert_eq!(app.tokens, said("locked"));
        app.team.as_ref().unwrap().try_again().unwrap();
        let asked = answers.join().unwrap();
        assert_eq!(asked, format!("{{\"kind\":\"tokens\",\"window\":{}}}\n", std::process::id()));
    }
}
