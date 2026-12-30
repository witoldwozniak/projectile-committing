//! A small window that asks before the team is stopped, when something is at work. `team/start.ts` opens it for "Stop the
//! team" in the icon's menu, and says what is at work. The answer is how the program ends.

use look::{Look, size, space, text};
use rune::{AppSpec, ColorScheme, Cx, El, ScrollSpec, Tx, col, row};

use crate::app::NAME;
use crate::larger::Small;

/// The argument that asks for this window. What is at work follows, each in words for the person.
const FLAG: &str = "--stop";
/// How the program ends when the team may be stopped. Success means that it goes on, because a window that closes ends the
/// program with that. Any other end means that nobody could be asked.
const STOPS: i32 = 10;

const SIZE: (f32, f32) = (520.0, 300.0);
/// In a window lower than this, all but the buttons scrolls, or the list would have no room. Some desktops don't make a window
/// as large as it asks.
const LOW: f32 = 240.0;

struct Question {
    works: Vec<String>,
    look: Look,
    size: Small,
    /// Ends the program with the answer: whether the team stops.
    answer: fn(bool, &mut Tx),
}

/// What `args` say is at work, if they ask for this window.
pub fn asked(args: &[String]) -> Option<Vec<String>> {
    args.split_first().filter(|(flag, _)| *flag == FLAG).map(|(_, works)| works.to_vec())
}

fn window() -> AppSpec<Question> {
    AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        poll: Some(|s: &mut Question, _, tx| s.size.fit(tx)),
        ..AppSpec::new(NAME, SIZE, || unreachable!("the state is made by whoever opens it"), view)
    }
}

/// Asks, and ends the program with [`STOPS`] if the team may be stopped. Who closes the window hasn't said so.
pub fn ask(works: Vec<String>) {
    let answer = |stops: bool, tx: &mut Tx| if stops { std::process::exit(STOPS) } else { tx.quit() };
    let question = Question { works, look: Look::dark(), size: Small::as_chosen(SIZE), answer };
    // The title bar too.
    window().with_state(question).color_scheme(ColorScheme::Dark).run();
}

fn stays(s: &mut Question, tx: &mut Tx) {
    (s.answer)(false, tx);
}

fn view(s: &Question, cx: &mut Cx<Question>) -> El {
    // As in the main window.
    cx.press_on_return();
    s.size.draw(cx);
    let look = &s.look;
    look::rings(look, cx);
    let line = |what: &String| {
        // A command can have several lines, and an agent can have written it.
        let words = what.split_whitespace().collect::<Vec<_>>().join(" ");
        rune::text(format!("• {}", look::unseen::spelled(&words))).font(text::BODY).color(look.text).truncate()
    };
    let works = col().w_full().gap(space::XS).children(s.works.iter().map(line));
    // It has the keyboard first, so that nobody stops the team by an Enter that was meant for something else.
    let stay = look::button(look, "stopping-stay", "Keep working").autofocus().on_press(stays);
    let stop = look::button(look, "stopping-anyway", "Stop anyway").fill(look.selected);
    let stop = stop.on_press(|s: &mut Question, tx: &mut Tx| (s.answer)(true, tx));
    let title = rune::text("Stop the team?").font(text::HEADING).color(look.text);
    let cuts = rune::text("Stopping cuts all of this off.").font(text::SMALL).color(look.muted).wrap();
    let scrolls = |what: El| what.w_full().grow(1.0).min_h(0.0).scroll(ScrollSpec::default());
    let says = if cx.window_size().1 < LOW {
        let all = col().w_full().gap(space::S).child(title).child(works.key("works")).child(cuts);
        vec![scrolls(col().key("says").child(all))]
    } else {
        vec![title, scrolls(col().key("works").child(works)), look::line_across(look).h(size::LINE), cuts]
    };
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
        .children(says)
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
            let size = Small::new(SIZE, None, 1.0);
            let answer = |stops, _: &mut Tx| ANSWER.set(Some(stops));
            let mut drawn = host::draw(Question { works, look: Look::dark(), size, answer }, SIZE, view);
            let words = host::words(&mut drawn);
            assert!(words.contains("#Fix the lamp") && words.contains("rm door, in a terminal"), "{words}");
            assert!(!words.contains('\u{202e}'), "{words}");
            key.iter().for_each(|key| drawn.key(KeyEvent { key: key.clone(), mods: Mods::NONE }));
            click.iter().for_each(|key| host::click(&mut drawn, key));
            drawn.frame(1.0 / 60.0);
            assert_eq!(ANSWER.get(), Some(expected), "{key:?} {click:?}");
        }
    }

    /// Its size follows what is in it, so the question, what is at work and both buttons are there as with the usual size.
    #[test]
    fn everything_has_room_also_when_it_is_larger() {
        let places = |chose| {
            let works = vec!["An agent, in #Fix the lamp".to_owned()];
            let size = Small::new(SIZE, chose, 1.0);
            let mut drawn = host::draw(Question { works, look: Look::dark(), size, answer: |_, _| {} }, SIZE, view);
            if let Some(room) = drawn.state.size.room() {
                drawn.set_viewport(room, 1.0);
            }
            drawn.frame(0.1);
            assert_eq!(drawn.state.size.room(), None, "the user may make it smaller again");
            let keys = ["works", "stopping-stay", "stopping-anyway"];
            (drawn.zoom(), keys.map(|key| drawn.presented(key).expect("it is drawn").0.map(f32::round)))
        };
        let (usual, large) = (places(None), places(Some(200)));
        assert_eq!((usual.0, large.0), (1.0, 2.0));
        assert_eq!(usual.1, large.1);
    }

    /// The window asks for its room by itself, and once for each size.
    #[test]
    fn it_grows_with_what_is_in_it() {
        let question = Question {
            works: Vec::new(),
            look: Look::dark(),
            size: Small::new(SIZE, Some(200), 1.0),
            answer: |_, _| {},
        };
        let mut drawn = window().with_state(question).headless_runtime(SIZE, rune::Env::new(true, 1.0));
        (0..3).for_each(|_| _ = drawn.frame(0.1));
        assert_eq!((drawn.zoom(), drawn.state.size.room()), (2.0, None), "it was asked for already");
    }

    /// A desktop that puts windows side by side gives it what it likes.
    #[test]
    fn a_window_without_its_room_still_says_what_is_at_work() {
        let works = (0..9).map(|at| format!("An agent, in #Fix lamp {at}")).collect();
        let question =
            Question { works, look: Look::dark(), size: Small::new(SIZE, Some(200), 1.0), answer: |_, _| {} };
        let mut drawn = host::draw(question, SIZE, view);
        drawn.frame(0.1);
        let place = |key: &str| drawn.presented(key).expect("it is drawn").0;
        let ([_, says, _, high], [_, list, ..], [_, stay, _, tall]) =
            (place("says"), place("works"), place("stopping-stay"));
        assert!(list + 20.0 <= says + high, "the first line is in sight: {list} {says} {high}");
        assert!(says + high <= stay && stay + tall <= SIZE.1 / 2.0, "and so are the buttons: {stay} {tall}");
    }
}
