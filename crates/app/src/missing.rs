//! What stands on every page while a program beside the window isn't there: the work tracker, or the one that delivers to
//! agents. One sentence for both, and what the person can do. The rest is for whoever looks for the reason.

use host::Host as _;
use look::{Ringed, corner, size, space, text};
use rune::{El, Tx, col, row};

use crate::app::App;
use crate::parts::projects;

#[derive(Default)]
pub struct Part {
    /// The reasons show.
    more: bool,
    /// The sentence that was folded away. Another one shows again.
    folded: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    pub says: String,
    /// Why, and where the logs are.
    pub why: String,
}

pub fn missing(s: &App) -> Option<Missing> {
    let (tracker, delivery) = (s.tracker_away(), projects::delivery::away(s));
    let fails = match (tracker, delivery) {
        (None, None) => return None,
        (Some(_), _) => "Tasks, reactions, replies and reminders don't work right now.",
        (None, Some(_)) => "Reactions and replies don't reach the agents right now.",
    };
    // The team starts both, and starts them again. When that doesn't help, the reason comes first.
    let reason = match tracker {
        // Without the program that delivers, nobody starts the tracker.
        Some(_) => projects::delivery::tracker_fails(s).map(str::to_owned).or_else(|| projects::delivery::fails(s)),
        None => projects::delivery::fails(s),
    };
    let does = match reason {
        _ if !s.has_team() => "Close the app and open it from its icon.",
        Some(_) => "The app tries to fix it every half a minute, and \"More\" says what is wrong.",
        None => "The app is trying to fix it.",
    };
    let reason = reason.map(|reason| look::unseen::spelled(&reason));
    let delivery = delivery.map(|why| format!("The program that brings them to the agents {why}."));
    let reasons: Vec<&str> = reason.as_deref().into_iter().chain(tracker).chain(delivery.as_deref()).collect();
    let logs = "The logs are delivery.log and tracker.log in ~/.local/share/projectile-committing.";
    Some(Missing { says: format!("{fails} {does}"), why: format!("{} {logs}", reasons.join(" ")) })
}

pub fn view(s: &App) -> Option<El> {
    let look = s.look();
    let Missing { says, why } = missing(s)?;
    let line = |words: String| rune::text(words).font(text::SMALL).color(look.muted).selectable(true).wrap_anywhere();
    let button = |key: &str, words: &str| {
        rune::el()
            .key(key.to_owned())
            .role("button")
            .label(words.to_owned())
            .focusable(true)
            .shrink_by(0.0)
            // For a finger all of the row, and with a mouse no higher than a line.
            .min_h(if look.icon >= size::TOUCH { look.icon } else { size::LOW })
            .center()
            .px(space::S)
            .radius(corner::ROW)
            .hover(look.hover)
            .press(look.selected)
            .ring(look)
            .child(rune::text(words.to_owned()).font(text::SMALL).color(look.text).wrap().shrink().min_w(0.0))
    };
    let around = col().key("missing").w_full().px(space::L).py(space::XS).gap(space::XS).role("status");
    if s.missing.folded.as_ref() == Some(&says) {
        let show = button("missing-show", "Some things don't work right now");
        let show = show.on_press(|s: &mut App, _: &mut Tx| s.missing.folded = None);
        return Some(around.items_center().child(show));
    }
    let more = button("missing-more", if s.missing.more { "Less" } else { "More" });
    let more = more.expanded(s.missing.more).on_press(|s: &mut App, _: &mut Tx| s.missing.more = !s.missing.more);
    let folds = says.clone();
    let fold = button("missing-fold", "Hide")
        .on_press(move |s: &mut App, _: &mut Tx| s.missing = Part { more: false, folded: Some(folds.clone()) });
    let first = row().w_full().gap(space::XS).items_center().justify_center();
    let first = first.child(line(says).shrink().min_w(0.0)).child(more).child(fold);
    let why = s.missing.more.then(|| line(why).w_full());
    Some(around.child(first).children(why))
}

#[cfg(test)]
mod tests {
    use rune::{AppSpec, Env};

    #[test]
    fn what_does_not_start_says_why_and_not_that_it_starts_by_itself() {
        use delivery::windows::About;
        let mut app = crate::app::tests::app();
        app.opened_by(Some(crate::team::Team::gone(crate::kept::tests::nowhere())), None);
        app.loses_the_tracker("Nobody answers.");
        let says = |app: &crate::app::App| super::missing(app).unwrap().says;
        let why = |app: &crate::app::App| super::missing(app).unwrap().why;
        assert!(says(&app).ends_with("The app is trying to fix it."), "{}", says(&app));
        app.projects.delivery.has(&[(About::NoTracker, "What they need stops. It says: No room\u{202e}.")]);
        assert!(says(&app).ends_with("every half a minute, and \"More\" says what is wrong."), "{}", says(&app));
        assert!(why(&app).starts_with("What they need stops. It says: No room⟨U+202E⟩."), "{}", why(&app));
        assert_eq!(app.trouble(), [""; 0], "it is said once");
        app.projects.delivery.has(&[]);
        app.projects.delivery.does_not_start("The file is broken.");
        assert!(why(&app).contains("right after each start. It says: The file is broken."), "{}", why(&app));
    }

    #[test]
    fn the_sentence_can_be_folded_away_and_another_one_shows_again() {
        let mut app = crate::app::tests::app();
        app.projects.delivery.is_away("isn't running");
        let size = (900.0, 600.0);
        let spec = AppSpec {
            fonts: look::FONTS,
            families: look::FAMILIES,
            ..AppSpec::new("test", size, || unreachable!("the state is made above"), crate::view::view)
        };
        let mut drawn = spec.with_state(app).headless_runtime(size, Env::new(true, 1.0));
        drawn.frame(0.0);
        let shows = "don't reach the agents right now";
        assert!(host::words(&mut drawn).contains(shows) && !host::words(&mut drawn).contains("delivery.log"));
        host::click(&mut drawn, "missing-more");
        assert!(host::words(&mut drawn).contains("isn't running. The logs are delivery.log"));
        host::click(&mut drawn, "missing-fold");
        assert!(!host::words(&mut drawn).contains(shows));
        host::click(&mut drawn, "missing-show");
        assert!(host::words(&mut drawn).contains(shows));

        host::click(&mut drawn, "missing-fold");
        drawn.update(|s, _| s.loses_the_tracker("Nobody answers."));
        drawn.frame(0.1);
        assert!(host::words(&mut drawn).contains("Tasks, reactions, replies"), "more is missing now");
    }
}
