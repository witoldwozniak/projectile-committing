//! A small window for a start that takes long: it says what is waited for, and lets the person go on without that where it is
//! possible. `team/start.ts` opens it from the app menu, where nobody sees anything else, and says each step on its standard
//! input, one line of JSON each. The window goes when that ends. Whoever closes it doesn't want the app to open.

use std::io::BufRead as _;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use look::{Look, space, text};
use rune::{AppSpec, ColorScheme, Cx, El, Tx, Waker, col, row};
use serde::Deserialize;

use crate::app::NAME;
use crate::larger::Small;

/// The argument that asks for this window.
const FLAG: &str = "--starting";
/// How the program ends when the start is over, so that nobody takes that for a window that was closed. Closing it is 0.
const OVER: i32 = 14;
/// What it writes when the person wants to go on without what is waited for.
const WITHOUT: &str = "without";

const SIZE: (f32, f32) = (480.0, 220.0);

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    /// What the start waits for now, and what the button is called that goes on without it.
    Step { says: String, without: Option<String> },
    /// The person clicked on the app's icon again.
    Front,
}

struct Starting {
    says: String,
    without: Option<String>,
    look: Look,
    size: Small,
    lines: Option<Receiver<Line>>,
    /// Says to the start that it goes on without.
    goes_on: fn(),
    over: fn(),
}

pub fn asked(args: &[String]) -> bool {
    matches!(args, [flag] if flag == FLAG)
}

/// Hears on the standard input what the start says. That ends at once when nobody says anything there.
pub fn read(waker: Waker) -> Receiver<Line> {
    let (tell, lines) = channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            // It is our own program that writes them.
            let line = serde_json::from_str(&line).expect("the start writes lines that this window knows");
            if tell.send(line).is_err() {
                return;
            }
            waker();
        }
        drop(tell);
        waker();
    });
    lines
}

fn window() -> AppSpec<Starting> {
    AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        setup: Some(|s: &mut Starting, waker| s.lines = Some(read(waker))),
        poll: Some(|s: &mut Starting, _, tx| s.size.fit(tx) | hear(s, tx)),
        ..AppSpec::new(NAME, SIZE, || unreachable!("the state is made by whoever opens it"), view)
    }
}

pub fn open() {
    let starting = Starting {
        says: "Projectile Committing starts.".into(),
        without: None,
        look: Look::dark(),
        size: Small::as_chosen(SIZE),
        lines: None,
        goes_on: || println!("{WITHOUT}"),
        over: || std::process::exit(OVER),
    };
    // The title bar too.
    window().with_state(starting).color_scheme(ColorScheme::Dark).run();
}

/// Takes in what the start says. Returns whether there was anything.
fn hear(s: &mut Starting, tx: &mut Tx) -> bool {
    let mut any = false;
    while let Some(lines) = &s.lines {
        match lines.try_recv() {
            Ok(Line::Step { says, without }) => (s.says, s.without) = (says, without),
            Ok(Line::Front) => tx.focus_window("main"),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                s.lines = None;
                (s.over)();
            }
        }
        any = true;
    }
    any
}

fn view(s: &Starting, cx: &mut Cx<Starting>) -> El {
    // As in the main window.
    cx.press_on_return();
    s.size.draw(cx);
    let look = &s.look;
    look::rings(look, cx);
    let title = rune::text("The app starts").font(text::HEADING).color(look.text);
    let says = rune::text(s.says.clone()).font(text::BODY).color(look.muted).wrap().w_full();
    let without = s.without.as_ref().map(|label| {
        look::button(look, "without", label).fill(look.selected).on_press(|s: &mut Starting, _: &mut Tx| {
            // It is said once. The next step comes in a moment.
            s.without = None;
            (s.goes_on)();
        })
    });
    col()
        .key("starting")
        .role("status")
        .w_full()
        .h_full()
        .padding(space::XL)
        .gap(space::M)
        .fill(look.raised)
        .child(title)
        .child(says.key("says").grow(1.0).min_h(0.0))
        .child(row().w_full().child(rune::spacer()).children(without))
}

#[cfg(test)]
mod tests {
    use super::*;

    thread_local! {
        static SAID: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
    }

    #[test]
    fn it_says_each_step_and_goes_on_without_one_when_the_person_wants_that() {
        let (tell, lines) = channel();
        let starting = Starting {
            says: "It starts.".into(),
            without: None,
            look: Look::dark(),
            size: Small::new(SIZE, None, 1.0),
            lines: Some(lines),
            goes_on: || SAID.with_borrow_mut(|said| said.push("without")),
            over: || SAID.with_borrow_mut(|said| said.push("over")),
        };
        let mut drawn = host::draw(starting, SIZE, view);
        // The words of `team/start.ts`.
        for line in [
            r#"{"step": {"says": "The lamp is looked for."}}"#,
            r#""front""#,
            r#"{"step": {"says": "The lamp is locked.", "without": "Go on in the dark"}}"#,
        ] {
            tell.send(serde_json::from_str(line).unwrap()).unwrap();
        }
        let hears = |s: &mut Starting, tx: &mut Tx| _ = hear(s, tx);
        drawn.update(hears);
        drawn.frame(0.1);
        assert!(host::words(&mut drawn).contains("The lamp is locked."));
        host::click(&mut drawn, "without");
        assert!(!host::words(&mut drawn).contains("Go on in the dark"), "once is enough");
        drop(tell);
        drawn.update(hears);
        assert_eq!(SAID.take(), ["without", "over"]);
    }
}
