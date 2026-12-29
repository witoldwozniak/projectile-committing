//! A small window with a message, for problems that come up without a terminal to say them in: `team/start.ts` opens it
//! when it was started from the app menu.

use look::Look;
use rune::{AppSpec, ColorScheme, Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};

use crate::app::NAME;
use crate::larger::Small;

/// The argument that asks for this window. The message follows it.
pub const FLAG: &str = "--problem";

const SIZE: (f32, f32) = (560.0, 320.0);

struct Notice {
    message: String,
    size: Small,
}

/// The message that `args` ask to show, if they ask for one.
pub fn asked(args: &[String]) -> Option<Result<String, String>> {
    match args {
        [flag, message] if flag == FLAG => Some(Ok(message.clone())),
        [flag, ..] if flag == FLAG => Some(Err(format!("{FLAG} takes one message, in quotes."))),
        _ => None,
    }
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

pub fn show(message: String) {
    // The title bar too.
    window().with_state(Notice { message, size: Small::as_chosen(SIZE) }).color_scheme(ColorScheme::Dark).run();
}

fn on_key(_: &mut Notice, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let closes = matches!(ev.key, Key::Escape | Key::Enter);
    if closes {
        tx.quit();
    }
    closes
}

fn view(s: &Notice, cx: &mut Cx<Notice>) -> El {
    s.size.draw(cx);
    let look = &Look::dark();
    let message = text(s.message.clone()).key("message").font(look::text::BODY).color(look.text).wrap_anywhere();
    let message = message.selectable(true);
    let close = look::button(look, "close", "Close").on_press(|_: &mut Notice, tx: &mut Tx| tx.quit());
    col()
        .key("notice")
        .w_full()
        .h_full()
        .fill(look.chat)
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
                .child(message),
        )
        .child(row().w_full().px(24.0).py(16.0).justify_end().child(close))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    /// The window asks for its room by itself, and once for each size.
    #[test]
    fn it_grows_with_what_is_in_it() {
        let notice = Notice { message: "The lamp is out.".into(), size: Small::new(SIZE, Some(200), 1.0) };
        let mut drawn = window().with_state(notice).headless_runtime(SIZE, rune::Env::new(true, 1.0));
        (0..3).for_each(|_| _ = drawn.frame(0.1));
        assert_eq!((drawn.zoom(), drawn.state.size.room()), (2.0, None), "it was asked for already");
    }

    #[test]
    fn a_message_may_look_like_an_option() {
        assert_eq!(asked(&args(&["--problem", "--new isn't\nknown"])), Some(Ok("--new isn't\nknown".into())));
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
    }
}
