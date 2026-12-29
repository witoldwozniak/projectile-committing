//! A small window that asks before the team is stopped, when something is at work. `team/start.ts` opens it for "Stop the
//! team" in the icon's menu, and says what is at work. The answer is how the program ends.

use look::{Look, size, space, text};
use rune::{AppSpec, ColorScheme, Cx, El, ScrollSpec, Tx, col, row};

use crate::app::NAME;

/// The argument that asks for this window. What is at work follows, each in words for the person.
const FLAG: &str = "--stop";
/// How the program ends when the team may be stopped. Success means that it goes on, because a window that closes ends the
/// program with that. Any other end means that nobody could be asked.
const STOPS: i32 = 10;

struct Question {
    works: Vec<String>,
    look: Look,
    /// Ends the program with the answer: whether the team stops.
    answer: fn(bool, &mut Tx),
}

/// What `args` say is at work, if they ask for this window.
pub fn asked(args: &[String]) -> Option<Vec<String>> {
    args.split_first().filter(|(flag, _)| *flag == FLAG).map(|(_, works)| works.to_vec())
}

/// Asks, and ends the program with [`STOPS`] if the team may be stopped. Who closes the window hasn't said so.
pub fn ask(works: Vec<String>) {
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        ..AppSpec::new(NAME, (520.0, 300.0), || unreachable!("the state is made below"), view)
    };
    let answer = |stops: bool, tx: &mut Tx| if stops { std::process::exit(STOPS) } else { tx.quit() };
    let question = Question { works, look: Look::dark(), answer };
    // The title bar too.
    spec.with_state(question).color_scheme(ColorScheme::Dark).run();
}

fn stays(s: &mut Question, tx: &mut Tx) {
    (s.answer)(false, tx);
}

fn view(s: &Question, cx: &mut Cx<Question>) -> El {
    // As in the main window.
    cx.press_on_return();
    let look = &s.look;
    let line = |what: &String| {
        // A command can have several lines, and an agent can have written it.
        let words = what.split_whitespace().collect::<Vec<_>>().join(" ");
        rune::text(format!("• {}", look::unseen::spelled(&words))).font(text::BODY).color(look.text).truncate()
    };
    let works = col().w_full().gap(space::XS).children(s.works.iter().map(line));
    let works = col().key("works").w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default()).child(works);
    // It has the keyboard first, so that nobody stops the team by an Enter that was meant for something else.
    let stay = look::button(look, "stopping-stay", "Keep working").autofocus().on_press(stays);
    let stop = look::button(look, "stopping-anyway", "Stop anyway").fill(look.selected);
    let stop = stop.on_press(|s: &mut Question, tx: &mut Tx| (s.answer)(true, tx));
    col()
        .key("stopping")
        .role("alertdialog")
        .label("Stop the team?")
        .w_full()
        .h_full()
        .padding(space::XL)
        .gap(space::M)
        .fill(look.raised)
        // Gives the keyboard to the button that asks for it. Escape stops nothing either.
        .modal_tx(false, stays)
        .child(rune::text("Stop the team?").font(text::HEADING).color(look.text))
        .child(works)
        .child(look::line_across(look).h(size::LINE))
        .child(rune::text("Stopping cuts all of this off.").font(text::SMALL).color(look.muted).wrap())
        .child(row().w_full().gap(space::S).child(rune::spacer()).child(stay).child(stop))
}

#[cfg(test)]
mod tests {
    use rune::{Key, KeyEvent, Mods};

    use super::*;

    thread_local! {
        static ANSWER: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }

    #[test]
    fn what_is_at_work_may_look_like_an_option() {
        let args = |words: &[&str]| words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>();
        assert_eq!(asked(&args(&["--stop", "--new, in a terminal", "b"])), Some(args(&["--new, in a terminal", "b"])));
        assert_eq!((asked(&args(&["--new", "--stop"])), asked(&[])), (None, None));
    }

    #[test]
    fn only_the_button_that_says_so_stops_the_team() {
        for (key, click, expected) in [
            (Some(Key::Enter), None, false),
            (Some(Key::Escape), None, false),
            (None, Some("stopping-stay"), false),
            (None, Some("stopping-anyway"), true),
        ] {
            ANSWER.set(None);
            let works =
                ["An agent, in #Fix the lamp", "sleep 9\u{202e}\nrm door, in a terminal"].map(str::to_owned).into();
            let mut drawn = host::draw(
                Question { works, look: Look::dark(), answer: |stops, _| ANSWER.set(Some(stops)) },
                (520.0, 300.0),
                view,
            );
            let words = host::words(&mut drawn);
            assert!(words.contains("#Fix the lamp") && words.contains("rm door, in a terminal"), "{words}");
            assert!(!words.contains('\u{202e}'), "{words}");
            key.iter().for_each(|key| drawn.key(KeyEvent { key: key.clone(), mods: Mods::NONE }));
            click.iter().for_each(|key| host::click(&mut drawn, key));
            drawn.frame(1.0 / 60.0);
            assert_eq!(ANSWER.get(), Some(expected), "{key:?} {click:?}");
        }
    }
}
