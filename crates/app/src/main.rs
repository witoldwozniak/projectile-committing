//! Projectile Committing: a window for working with agents on an OpenCode server. It shows what waits for the person, the
//! projects, and in each project its conversations and the threads they started.

mod app;
mod back;
mod beside;
mod closing;
mod crash;
mod fields;
mod kept;
mod keyboard;
mod keys;
mod larger;
mod launch;
mod memory;
mod missing;
mod no_github;
mod notice;
mod parts;
mod right_click;
mod setting_up;
mod starting;
mod stopping;
mod team;
mod unsaved;
mod updating;
mod view;

use std::process::ExitCode;

use rune::{AppSpec, KeyEvent, Tx};

use app::App;

/// Names the window to the desktop, which finds its icon and launcher by it.
const APP_ID: &str = "dev.witoldwozniak.projectile-committing";

/// Keys the focused control left alone: the topmost thing that's open gets them first. While the window asks whether it may
/// close, they do nothing.
fn on_key(s: &mut App, ev: &KeyEvent, tx: &mut Tx) -> bool {
    closing::layer(s).is_some() || parts::display::presenting(s, ev, tx) || s.key(ev, tx)
}

fn main() -> ExitCode {
    // SAFETY: nothing ran before this, so there is no other thread.
    unsafe { opencode::take_password() };
    // SAFETY: there is still no other thread, and nothing opened a file.
    let line = unsafe { team::take_line() };
    // This program is also the process that reads a PDF, and then it does nothing else.
    if pdf::is_reader() {
        return pdf::read_for_the_window();
    }
    memory::goes_back();
    let args = rune::extra_args();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        println!("{}", launch::USAGE);
        return ExitCode::SUCCESS;
    }
    rune::set_app_id(APP_ID);
    if let Some(problem) = notice::asked(args) {
        return match problem {
            Ok(problem) => {
                notice::show(problem);
                ExitCode::SUCCESS
            }
            Err(problem) => {
                eprintln!("{problem}");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(works) = stopping::asked(args) {
        stopping::ask(works);
        return ExitCode::SUCCESS;
    }
    if starting::asked(args) {
        starting::open();
        return ExitCode::SUCCESS;
    }
    if setting_up::asked(args) {
        setting_up::open();
        return ExitCode::SUCCESS;
    }
    // SAFETY: only the threads of a window use the variables, and it isn't there yet.
    if let Err(problem) = unsafe { display::count_window() } {
        eprintln!("If another window is open, the built-in browser works in one of them only: {problem}");
    }
    let launch = match launch::parse(args).and_then(|options| launch::launch(&options)) {
        Ok(launch) => launch,
        Err(problem) => {
            eprintln!("{problem}");
            return ExitCode::FAILURE;
        }
    };
    let mut app = App::new(launch);
    app.larger = larger::by_plasma();
    app.opened_by(team::Team::new(line), team::says());
    no_github::begin(&mut app, no_github::says());
    let size = updating::begin(&mut app).unwrap_or((1400.0, 900.0));
    let spec = AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        setup: Some(App::connect),
        poll: Some(App::poll),
        on_key: Some(on_key),
        ..AppSpec::new(app.title(), size, || unreachable!("the state is made below"), view::view)
    };
    spec.with_state(app)
        // The app is always dark, so its title bar and the system's menus are too.
        .color_scheme(rune::ColorScheme::Dark)
        .on_key_up_capture(parts::voice::key_up)
        .on_focus(|s, focused, _| s.looks(focused))
        .on_ime(|s, ime, _| parts::display::ime(s, ime))
        .on_close_request(closing::asked)
        .on_popup_menu(right_click::asked)
        .on_quit(|s, _| {
            s.quit();
            // Rune ends the process by itself after this, and always as if nothing was wanted.
            if s.restarting {
                std::process::exit(updating::RESTARTS);
            }
        })
        .run();
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::process::{Command, Stdio};

    const SAYS: &str = "echo \"it has: [$OPENCODE_SERVER_PASSWORD]\"";

    /// It runs in a process of its own, because variables belong to the whole process.
    #[test]
    fn a_program_that_the_window_starts_does_not_get_the_password() {
        let mut window = Command::new(std::env::current_exe().unwrap());
        window.args(["--exact", "tests::starts_a_program_for_the_test_of_the_password", "--nocapture"]);
        let window = window.env("STARTS_A_PROGRAM", "yes");
        let said = window.env(opencode::PASSWORD, "secret").output().unwrap();
        let said = String::from_utf8_lossy(&said.stdout).into_owned();
        assert!(said.contains("it has: []\nby name: [secret]"), "{said}");
    }

    /// Whoever looks at the variables that the window was started with finds no password there.
    #[test]
    fn the_password_comes_by_the_input_when_the_team_says_so() {
        let mut window = Command::new(std::env::current_exe().unwrap());
        window.args(["--exact", "tests::starts_a_program_for_the_test_of_the_password", "--nocapture"]);
        window.env("STARTS_A_PROGRAM", "yes").env(opencode::COMES_BY_INPUT, "1").env_remove(opencode::PASSWORD);
        let mut window = window.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
        window.stdin.take().unwrap().write_all(b"secret\n").unwrap();
        let said = window.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&said.stdout).into_owned();
        assert!(said.contains("it has: []\nby name: [secret]"), "{said}");
    }

    #[test]
    fn starts_a_program_for_the_test_of_the_password() {
        if std::env::var_os("STARTS_A_PROGRAM").is_none() {
            return;
        }
        // SAFETY: this process runs nothing but this test, and the thread that started it only waits.
        unsafe { opencode::take_password() };
        assert!(Command::new("sh").args(["-c", SAYS]).status().unwrap().success());
        println!("by name: [{}]", opencode::password().unwrap());
    }
}
