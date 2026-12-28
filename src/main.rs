//! Command center: a window for working with agents on an OpenCode server. It shows what waits for the person, the
//! projects, and in each project its conversations and the threads they started.

mod app;
mod canvas;
mod catalog;
mod chat;
mod family;
mod files;
mod flights;
mod hosts;
mod launch;
mod notice;
mod panes;
mod projects;
mod requests;
mod runs;
mod sessions;
mod start;
mod threads;
mod view;

use std::process::ExitCode;

use opencode_pickers::PickerHost;
use opencode_ui::popup;
use rune::{AppSpec, KeyEvent, Tx};
use session_view::composer::is_stop_shortcut_tx;

use app::{App, Page};

/// Names the window to the desktop, which finds its icon and launcher by it.
const APP_ID: &str = "dev.witoldwozniak.command-center";

fn poll(s: &mut App, now: f64, tx: &mut Tx) -> bool {
    s.poll(now, tx) | popup::poll(s, tx) | opencode_pickers::hover::poll(s, now, tx) | session_view::poll(s, now, tx)
}

/// Keys the focused control left alone: the topmost thing that's open gets them first.
fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if popup::key(s, ev, tx) {
        return true;
    }
    if s.page == Page::Start {
        return false;
    }
    if (s.pickers.open().is_some() && s.picker_key(ev, tx)) || session_view::dock::question_key(s, ev, tx) {
        return true;
    }
    if s.busy(&s.chat().id) && is_stop_shortcut_tx(ev, tx) {
        s.stop(tx);
        return true;
    }
    s.writes() && session_view::dock::shown(s).is_none() && s.picker_key(ev, tx)
}

fn main() -> ExitCode {
    let args = rune::extra_args();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{}", launch::USAGE);
        return ExitCode::SUCCESS;
    }
    rune::set_app_id(APP_ID);
    if let Some(problem) = notice::asked(args) {
        return match problem {
            Ok(message) => {
                notice::show(message);
                ExitCode::SUCCESS
            }
            Err(problem) => {
                eprintln!("{problem}");
                ExitCode::FAILURE
            }
        };
    }
    let launch = match launch::parse(args).and_then(|options| launch::launch(&options)) {
        Ok(launch) => launch,
        Err(problem) => {
            eprintln!("{problem}");
            return ExitCode::FAILURE;
        }
    };
    let app = App::new(launch);
    let spec = AppSpec {
        fonts: rune_theme_opencode::FONTS,
        families: rune_theme_opencode::FAMILIES,
        setup: Some(App::connect),
        poll: Some(poll),
        on_key: Some(on_key),
        ..AppSpec::new(app.title(), (1400.0, 900.0), || unreachable!("the state is made below"), view::view)
    };
    spec.with_state(app).on_focus(|s, focused, _| s.focused = focused).run();
    ExitCode::SUCCESS
}
