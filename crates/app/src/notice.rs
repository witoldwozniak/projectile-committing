//! A small window with a message, for problems that come up without a terminal to say them in: `team/start.ts` opens it
//! when it was started from the app menu.

use look::Look;
use rune::{AppSpec, ColorScheme, Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};

use crate::app::NAME;
use crate::larger::Small;

/// The argument that asks for this window. The message follows it, and then what else the window has.
pub const FLAG: &str = "--problem";
/// The user can have it tried again.
const AGAIN: &str = "--again";
/// What a program wrote follows. It is folded away until the user wants to see it.
const MORE: &str = "--more";
/// How the program ends when the user wants it tried again. Success means that the window was closed.
const TRIES: i32 = 13;

const SIZE: (f32, f32) = (560.0, 320.0);

/// What to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Problem {
    message: String,
    again: bool,
    more: Option<String>,
}

struct Notice {
    problem: Problem,
    /// The end of the log is unfolded.
    open: bool,
    look: Look,
    size: Small,
    /// Ends the program because the user wants it tried again.
    again: fn(),
}

/// The problem that `args` ask to show, if they ask for one.
pub fn asked(args: &[String]) -> Option<Result<Problem, String>> {
    let (_, words) = args.split_first().filter(|(flag, _)| *flag == FLAG)?;
    let (message, again, more) = match words {
        [message] => (message, false, None),
        [message, again] if again == AGAIN => (message, true, None),
        [message, flag, more] if flag == MORE => (message, false, Some(more)),
        [message, again, flag, more] if again == AGAIN && flag == MORE => (message, true, Some(more)),
        _ => return Some(Err(format!("{FLAG} takes one message, in quotes, then {AGAIN} and {MORE} with a text."))),
    };
    Some(Ok(Problem { message: message.clone(), again, more: more.cloned() }))
}

fn window() -> AppSpec<Notice> {
    AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        on_key: Some(on_key),
        poll: Some(|s: &mut Notice, _, tx| s.size.fit(tx)),
        ..AppSpec::new(NAME, SIZE, || unreachable!("the state is made by whoever opens it"), view)
    }
}

pub fn show(problem: Problem) {
    let again = || std::process::exit(TRIES);
    let notice = Notice { problem, open: false, look: Look::dark(), size: Small::as_chosen(SIZE), again };
    // The title bar too.
    window().with_state(notice).color_scheme(ColorScheme::Dark).run();
}

fn on_key(s: &mut Notice, ev: &KeyEvent, tx: &mut Tx) -> bool {
    // With more than one button, Enter presses the one that has the keyboard.
    let closes = ev.key == Key::Escape || ev.key == Key::Enter && !s.problem.again && s.problem.more.is_none();
    if closes {
        tx.quit();
    }
    closes
}

fn view(s: &Notice, cx: &mut Cx<Notice>) -> El {
    // As in the main window.
    cx.press_on_return();
    s.size.draw(cx);
    let look = &s.look;
    look::rings(look, cx);
    let message =
        text(s.problem.message.clone()).key("message").font(look::text::BODY).color(look.text).wrap_anywhere();
    let message = message.selectable(true);
    let close = look::button(look, "close", "Close").on_press(|_: &mut Notice, tx: &mut Tx| tx.quit());
    let more = s.problem.more.as_ref().map(|_| {
        look::button(look, "more", if s.open { "Less" } else { "More" })
            .on_press(|s: &mut Notice, _: &mut Tx| s.open = !s.open)
    });
    let again = s.problem.again.then(|| {
        look::button(look, "again", "Try again").autofocus().on_press(|s: &mut Notice, _: &mut Tx| (s.again)())
    });
    let log = s.problem.more.as_ref().filter(|_| s.open).map(|log| {
        // An agent can have had a part in what a program wrote.
        let log = text(look::unseen::spelled(log)).key("log").font(look::text::CODE).color(look.muted).wrap_anywhere();
        log.selectable(true)
    });
    col()
        .key("notice")
        .w_full()
        .h_full()
        .fill(look.chat)
        // Gives the keyboard to the button that asks for it.
        .modal_tx(false, |_: &mut Notice, tx: &mut Tx| tx.quit())
        .child(
            col()
                .key("words")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .px(24.0)
                .py(24.0)
                .scroll(ScrollSpec::default())
                .role("alert")
                .gap(look::space::L)
                .child(message)
                .children(log),
        )
        .child(
            row()
                .w_full()
                .px(24.0)
                .py(16.0)
                .gap(look::space::S)
                .children(more)
                .child(rune::spacer())
                .child(close)
                .children(again),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    thread_local! {
        static AGAINS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    fn notice(problem: Problem, larger: Option<u16>) -> Notice {
        let again = || AGAINS.set(AGAINS.get() + 1);
        Notice { problem, open: false, look: Look::dark(), size: Small::new(SIZE, larger, 1.0), again }
    }

    #[test]
    fn it_can_be_tried_again_and_the_log_unfolds() {
        let all = ["--problem", "It is dark.", "--again", "--more", "no\u{202e}lamp"];
        let problem = asked(&args(&all)).unwrap().unwrap();
        let mut drawn = host::draw(notice(problem, None), SIZE, view);
        assert!(!host::words(&mut drawn).contains("lamp"));
        host::click(&mut drawn, "more");
        let words = host::words(&mut drawn);
        assert!(words.contains("no⟨U+202E⟩lamp") && words.contains("Less"), "{words}");
        host::click(&mut drawn, "more");
        assert!(!host::words(&mut drawn).contains("lamp"));
        AGAINS.set(0);
        host::click(&mut drawn, "again");
        assert_eq!(AGAINS.get(), 1);
        // Somebody who only wants to go on presses Enter.
        let problem = Problem { message: "It is dark.".into(), again: true, more: None };
        let mut drawn = host::draw(notice(problem, None), SIZE, view);
        assert!(!host::words(&mut drawn).contains("More"));
        drawn.key(KeyEvent { key: Key::Enter, mods: rune::Mods::NONE });
        drawn.frame(0.1);
        assert_eq!(AGAINS.get(), 2);
    }

    /// The window asks for its room by itself, and once for each size.
    #[test]
    fn it_grows_with_what_is_in_it() {
        let notice = notice(Problem { message: "The lamp is out.".into(), ..Problem::default() }, Some(200));
        let mut drawn = window().with_state(notice).headless_runtime(SIZE, rune::Env::new(true, 1.0));
        (0..3).for_each(|_| _ = drawn.frame(0.1));
        assert_eq!((drawn.zoom(), drawn.state.size.room()), (2.0, None), "it was asked for already");
    }

    #[test]
    fn a_message_may_look_like_an_option() {
        let said = |message: &str| Problem { message: message.into(), ..Problem::default() };
        assert_eq!(asked(&args(&["--problem", "--new isn't\nknown"])), Some(Ok(said("--new isn't\nknown"))));
    }

    #[test]
    fn other_arguments_open_the_conversation() {
        assert_eq!(asked(&args(&["--new", "/work"])), None);
        assert_eq!(asked(&[]), None);
    }

    #[test]
    fn a_problem_without_one_message_is_refused() {
        assert!(asked(&args(&["--problem"])).unwrap().is_err());
        assert!(asked(&args(&["--problem", "one", "two"])).unwrap().is_err());
        assert!(asked(&args(&["--problem", "one", "--more"])).unwrap().is_err());
    }
}
