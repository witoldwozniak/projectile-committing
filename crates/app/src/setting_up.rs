//! The page "Set up" and the program behind it (`team/setup/run.ts`), which looks at this computer and gets what is missing.
//! `team/start.ts` opens the page as a window of its own when the team can't start yet, and says to every window how to start
//! that program. Only a window has it: it listens nowhere, and agents have no tool for it.

use std::io::{BufRead, BufReader, Write};
use std::process::{ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use host::{Host as _, Place};
use look::{Look, space, text};
use rune::{AppSpec, ColorScheme, Cx, El, Tx, Waker, col, row};
use setup::{Ask, SetupHost, State, Tell, Typed};

use crate::app::{App, NAME, Page};
use crate::larger::Small;
use crate::starting;

/// The argument that asks for the window without a team.
const FLAG: &str = "--setup";
/// How the program ends when the user starts the team there. Success means that they closed the window.
const STARTS: i32 = 11;
/// Holds the command of the program, as a list of words in JSON.
const PROGRAM: &str = "PROJECTILE_COMMITTING_SETUP";

const SIZE: (f32, f32) = (720.0, 720.0);

/// The program, running beside the window. When this is dropped its input ends, and it ends after the step that it is at:
/// an installation that was cut off could leave the system half changed.
struct Program {
    input: ChildStdin,
    tells: Receiver<Result<Tell, String>>,
}

impl Program {
    fn start(command: &str, waker: Waker) -> Result<Program, String> {
        let words: Vec<String> =
            serde_json::from_str(command).map_err(|why| format!("{PROGRAM} can't be read: {why}"))?;
        let (program, args) = words.split_first().ok_or_else(|| format!("{PROGRAM} is empty."))?;
        let mut child = Command::new(program)
            .args(args)
            // Bun would run what the settings in this folder name, and that can be anybody's project.
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|why| format!("What looks at this computer couldn't start ({program}): {why}"))?;
        let input = child.stdin.take().expect("its input is a pipe");
        let output = child.stdout.take().expect("its output is a pipe");
        let (send, tells) = channel();
        thread::spawn(move || {
            for line in BufReader::new(output).lines() {
                // The line itself is never repeated.
                let tell = line.map_err(|why| why.to_string());
                let tell =
                    tell.and_then(|line| serde_json::from_str(&line).map_err(|_| "a line that isn't known".into()));
                // Once the window is closed nobody hears it. It is still read to the end: a program that can't write any more
                // ends, and this one can be in the middle of an installation.
                if send.send(tell.map_err(|why| format!("What looks at this computer said {why}."))).is_ok() {
                    waker();
                }
            }
            let ended = child.wait().map_or_else(|why| why.to_string(), |status| status.to_string());
            send.send(Err(format!("What looks at this computer has ended ({ended}). \"Check again\" starts it anew.")))
                .ok();
            waker();
        });
        Ok(Program { input, tells })
    }

    fn ask(&mut self, ask: &Ask) -> Result<(), String> {
        let mut line = serde_json::to_string(ask).expect("what is asked can be written");
        line.push('\n');
        let sent = self.input.write_all(line.as_bytes());
        sent.map_err(|why| format!("What looks at this computer has ended: {why}."))
    }
}

#[derive(Default)]
pub struct Part {
    state: State,
    program: Option<Program>,
    /// The command of another program than the one that the team names.
    #[cfg(test)]
    pub instead: Option<String>,
}

impl Part {
    pub fn is_there(&self, row: &str) -> bool {
        self.state.is_there(row)
    }

    fn command(&self) -> Result<String, String> {
        #[cfg(test)]
        if let Some(instead) = &self.instead {
            return Ok(instead.clone());
        }
        let command = std::env::var(PROGRAM).ok().filter(|command| !command.is_empty());
        command.ok_or_else(|| {
            "This window was opened without the team, so it can't look at this computer. Open the app from its icon.".into()
        })
    }
}

/// The team's server, for the rows about the team. The program gets its password over its input, because everybody on the
/// computer can see how a program was called, and whatever it starts would get its variables.
fn server() -> Option<Ask> {
    let url = std::env::var("OPENCODE_SERVER_URL").ok().filter(|url| !url.is_empty())?;
    Some(Ask::Server { url, password: Typed(opencode::password()?.to_owned()) })
}

/// Starts the program if it doesn't run, and hands it `ask`. One that starts hears of the `server` first.
fn ask<H: SetupHost>(s: &mut H, part: fn(&mut H) -> &mut Part, waker: Option<Waker>, server: Option<Ask>, ask: &Ask) {
    let own = part(s);
    let sent = match &mut own.program {
        Some(program) => program.ask(ask),
        None => own.command().and_then(|command| {
            let mut program = Program::start(&command, waker.ok_or("The window isn't ready yet.")?)?;
            if let Some(server) = &server {
                program.ask(server)?;
            }
            program.ask(ask)?;
            own.program = Some(program);
            Ok(())
        }),
    };
    if let Err(why) = sent {
        part(s).program = None;
        setup::breaks(s, why);
    }
}

/// Takes in what the program says. Returns whether there was anything.
fn hear<H: SetupHost>(s: &mut H, part: fn(&mut H) -> &mut Part) -> bool {
    let mut any = false;
    while let Some(program) = &part(s).program {
        let tell = match program.tells.try_recv() {
            Ok(tell) => tell,
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => Err("What looks at this computer has ended.".into()),
        };
        any = true;
        match tell {
            Ok(tell) => setup::hear(s, tell),
            Err(why) => {
                part(s).program = None;
                setup::breaks(s, why);
            }
        }
    }
    any
}

// In the main window

impl SetupHost for App {
    fn look(&self) -> &Look {
        host::Host::look(self)
    }
    fn pages(&self) -> &look::Pages {
        host::Host::pages(self)
    }
    fn setup(&self) -> &State {
        &self.setting_up.state
    }
    fn setup_mut(&mut self) -> &mut State {
        &mut self.setting_up.state
    }
    fn ask_setup(&mut self, what: Ask) {
        let waker = self.waker.clone();
        ask(self, |s| &mut s.setting_up, waker, server(), &what);
    }
    fn has_team(&self) -> bool {
        true
    }
    fn run(&mut self, command: &str, tx: &mut Tx) {
        let by_hand = format!("run `{command}` in a terminal of your own");
        tools::ToolsHost::terminal(self, tools::Run { name: "Set up".into(), command: command.into(), by_hand }, tx);
    }
    fn open_page(&mut self, page: setup::Page, tx: &mut Tx) {
        let place = match page {
            setup::Page::Accounts => Place::Accounts(None),
            setup::Page::Tools => Place::Setup(None),
        };
        host::Host::go(self, place, tx);
    }
    fn say(&mut self, why: String) {
        host::Host::say(self, why);
    }
}

pub fn poll(s: &mut App) -> bool {
    // Nobody sees any more that a secret stands there, or where the keyboard was.
    let forgot = s.page != Page::SetUp && s.setting_up.state.leave();
    let changed = hear(s, |s| &mut s.setting_up) | crate::no_github::poll(s) | forgot;
    // Nobody needs it once the page is closed.
    if s.page != Page::SetUp && !s.setting_up.state.is_busy() {
        s.setting_up.program = None;
    }
    changed
}

/// The line in the settings that opens the page.
pub fn setting(s: &App) -> El {
    let look = host::Host::look(s);
    let open = look::button(look, "open-set-up", "Open").fill(look.raised);
    let open = open.on_press(|s: &mut App, tx: &mut Tx| s.go(Place::SetUp, tx));
    let words = col().grow(1.0).min_w(0.0).child(rune::text("Set up").font(text::BODY).color(look.text)).child(
        rune::text("What the app needs from this computer, and what is missing.")
            .font(text::SMALL)
            .color(look.muted)
            .wrap(),
    );
    row().w_full().min_h(40.0).items_center().gap(space::L).child(words).child(open)
}

// Before there is a team

struct Window {
    look: Look,
    pages: look::Pages,
    size: Small,
    part: Part,
    waker: Option<Waker>,
    /// Ends the program, and the team starts.
    start: fn(),
    /// The start says there when the person clicked on the app's icon again.
    lines: Option<Receiver<starting::Line>>,
}

impl SetupHost for Window {
    fn look(&self) -> &Look {
        &self.look
    }
    fn pages(&self) -> &look::Pages {
        &self.pages
    }
    fn setup(&self) -> &State {
        &self.part.state
    }
    fn setup_mut(&mut self) -> &mut State {
        &mut self.part.state
    }
    fn ask_setup(&mut self, what: Ask) {
        let waker = self.waker.clone();
        ask(self, |s| &mut s.part, waker, None, &what);
    }
    fn say(&mut self, why: String) {
        setup::breaks(self, why);
    }
    fn starts(&self) -> bool {
        true
    }
    fn start(&mut self, _: &mut Tx) {
        (self.start)();
    }
}

/// Whether `args` ask for this window.
pub fn asked(args: &[String]) -> bool {
    matches!(args, [flag] if flag == FLAG)
}

fn window() -> AppSpec<Window> {
    AppSpec {
        fonts: look::FONTS,
        families: look::FAMILIES,
        setup: Some(|s: &mut Window, waker| {
            s.lines = Some(starting::read(waker.clone()));
            s.waker = Some(waker);
            setup::check(s);
        }),
        poll: Some(|s: &mut Window, _, tx| {
            if s.lines.iter().flat_map(Receiver::try_iter).any(|line| line == starting::Line::Front) {
                tx.focus_window("main");
            }
            hear(s, |s| &mut s.part) | s.size.fit(tx)
        }),
        ..AppSpec::new(
            NAME,
            SIZE,
            || unreachable!("the state is made by whoever opens it"),
            |s: &Window, cx: &mut Cx<Window>| {
                cx.press_on_return();
                s.size.draw(cx);
                setup::view(s)
            },
        )
    }
}

pub fn open() {
    let start = || std::process::exit(STARTS);
    let state = Window {
        look: Look::dark(),
        pages: look::Pages::default(),
        size: Small::as_chosen(SIZE),
        part: Part::default(),
        waker: None,
        start,
        lines: None,
    };
    window()
        .with_state(state)
        .color_scheme(ColorScheme::Dark)
        // They may have run a command in a terminal.
        .on_focus(|s, focused, _| {
            if focused {
                setup::check(s);
            }
        })
        .run();
}

#[cfg(test)]
mod tests;
