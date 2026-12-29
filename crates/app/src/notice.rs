//! A small window with a message, for problems that come up without a terminal to say them in: `team/start.ts` opens it
//! when it was started from the app menu.

use look::Look;
use opencode_ui::style::readable;
use opencode_ui::widgets::BODY;
use rune::{AppSpec, ColorScheme, Cx, El, Key, KeyEvent, ScrollSpec, Tx, col, row, text};
use session_view::dock::{Variant, button};

use crate::app::NAME;
use crate::larger;
use crate::view::colors;

/// The argument that asks for this window. The message follows it.
pub const FLAG: &str = "--problem";

struct Notice {
    message: String,
    larger: f32,
}

/// The message that `args` ask to show, if they ask for one.
pub fn asked(args: &[String]) -> Option<Result<String, String>> {
    match args {
        [flag, message] if flag == FLAG => Some(Ok(message.clone())),
        [flag, ..] if flag == FLAG => Some(Err(format!("{FLAG} takes one message, in quotes."))),
        _ => None,
    }
}

pub fn show(message: String) {
    let spec = AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        on_key: Some(on_key),
        ..AppSpec::new(NAME, (560.0, 320.0), || unreachable!("the state is made below"), view)
    };
    // The title bar too.
    spec.with_state(Notice { message, larger: larger::by_plasma() }).color_scheme(ColorScheme::Dark).run();
}

fn on_key(_: &mut Notice, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let closes = matches!(ev.key, Key::Escape | Key::Enter);
    if closes {
        tx.quit();
    }
    closes
}

fn view(s: &Notice, cx: &mut Cx<Notice>) -> El {
    larger::draw(cx, None, s.larger);
    let p = &colors(&Look::dark());
    let message = readable(p, text(s.message.clone()).font(BODY).color(p.text).wrap_anywhere()).key("message");
    let close =
        button(p, "close", "Close", Variant::Contrast, None, true).on_press(|_: &mut Notice, tx: &mut Tx| tx.quit());
    col()
        .key("notice")
        .w_full()
        .h_full()
        .fill(p.bg_base)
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
