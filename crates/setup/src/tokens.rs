//! The line on top of every page while the team has no token that its agents sign in with: what is missing, and what to do. It covers
//! nothing, and goes once the token is there.

use look::{Look, size, space, text};
use rune::{El, Tx, row};
use serde::Deserialize;

/// What the team says about it (`team/tokens.ts`, `format/tokens.json`). No token is in it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Missing {
    /// In words for the person.
    pub says: String,
    /// It is just tried again, and the person has nothing to do.
    pub trying: bool,
    /// It can be tried again.
    pub again: bool,
    /// The page "Set up" gets the one for GitHub.
    pub set_up: bool,
    /// The person may live with it, so the line can be put away.
    pub hides: bool,
}

/// What a button of the line does.
type Does<S> = fn(&mut S, &mut Tx);

/// The buttons are "Try again", "Set it up" and "Hide", each where it helps.
pub fn missing<S: 'static>(look: &Look, missing: &Missing, again: Does<S>, set_up: Does<S>, hide: Does<S>) -> El {
    // Yellow is for what needs the person.
    let color = if missing.trying { look.muted } else { look.waits };
    let words = rune::text(missing.says.clone()).font(text::SMALL).color(color).selectable(true).wrap_anywhere();
    let button = |shows: bool, key: &str, label: &str, does: Does<S>| {
        shows.then(|| look::button(look, key, label).h(size::LOW).px(space::S).on_press(does))
    };
    let buttons = [
        button(missing.again, "tokens-again", "Try again", again),
        button(missing.set_up, "tokens-set-up", "Set it up", set_up),
        button(missing.hides, "tokens-hide", "Hide", hide),
    ];
    let line = row().key("tokens").role("status").w_full().px(space::L).py(space::XS).gap(space::S);
    line.items_center().justify_center().child(words.shrink().min_w(0.0)).children(buttons.into_iter().flatten())
}
