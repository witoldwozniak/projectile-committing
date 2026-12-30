//! Projectile Committing for the phone: the program on the computer that serves the app to the phone's browser, pairs
//! phones, passes their requests on to OpenCode and the tracker, and sends them notifications. How to set it up, and what
//! keeps others out, is in `crates/phone-server/README.md`.

mod address;
mod calls;
mod control;
mod delivery;
mod files;
mod harness;
mod notes;
mod page;
mod phones;
mod push;
mod questions;
mod server;

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use address::{Address, Addresses};
use control::{Ask, Said};
use harness::{Chosen, Harness};
use serde::{Deserialize, Serialize};

/// OpenCode sets the first for every command that an agent runs, and our guard puts a folder with the second in its name in
/// front of the `PATH`.
const BY_AGENT: (&str, &str) = ("OPENCODE", "projectile-committing-shells-");
const NOT_FOR_AGENTS: &str = "Agents may not use this program: whoever pairs a phone can write as the user and answer \
approvals. Run it in a terminal of your own.";

const USAGE: &str = "\
Usage: projectile-committing-phone COMMAND

  setup OPTIONS     keeps these options. The app then starts this program with them by itself
  serve [OPTIONS]   serves the app to phones, until it is stopped. Without options, with those that `setup` kept
  pair              makes a code that pairs one phone
  phones            lists the paired phones
  remove NAME       removes a phone, which is locked out at once

Options of both:
  --address URL     an address that the phone opens, such as https://computer.example.ts.net/
                    Name it again for another one. Without any, only this computer can open it.
  --listen IP:PORT  where to listen, 127.0.0.1:4180 by default
  --page FOLDER     the page that `bun crates/phone/build.ts` made. By default the one that was installed with this
                    program, and otherwise target/phone
  --push-service URL  one more service that takes notifications, for tests

The server is the OpenCode service running on this computer, or the one these name:
  OPENCODE_SERVER_URL, OPENCODE_SERVER_PASSWORD";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Setup(Options),
    /// `None`: with what `setup` kept.
    Serve(Option<Options>),
    Ask(String, Option<String>),
    Help,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    /// As they were given.
    addresses: Vec<String>,
    listen: SocketAddr,
    page: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    push_service: Option<String>,
}

/// What `setup` keeps, in the data folder. The team starts this program when it is there (`team/start.ts`).
const KEPT: &str = "phone-serve.json";

/// The page that `team/install.ts` puts beside the programs, for the program at `exe`.
fn page_beside(exe: Option<&Path>) -> PathBuf {
    let app = exe.and_then(Path::parent).filter(|bin| bin.ends_with("bin")).and_then(Path::parent);
    app.map(|app| app.join("phone")).filter(|page| page.is_dir()).unwrap_or_else(|| "target/phone".into())
}

fn parse(args: &[String]) -> Result<Command, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["pair"] => Ok(Command::Ask("pair".into(), None)),
        ["phones"] => Ok(Command::Ask("phones".into(), None)),
        [what @ "remove", name] => Ok(Command::Ask(what.into(), Some(name.into()))),
        ["--help" | "-h"] => Ok(Command::Help),
        ["serve"] => Ok(Command::Serve(None)),
        [what @ ("serve" | "setup"), ref options @ ..] => {
            let mut found = Options {
                addresses: Vec::new(),
                listen: ([127, 0, 0, 1], 4180).into(),
                page: page_beside(std::env::current_exe().ok().as_deref()),
                push_service: None,
            };
            for option in options.chunks(2) {
                match option {
                    ["--address", url] => {
                        Address::parse(url)?;
                        found.addresses.push((*url).to_owned());
                    }
                    ["--listen", at] => {
                        found.listen = at.parse().map_err(|_| format!("{at} isn't like 127.0.0.1:4180."))?;
                    }
                    ["--page", folder] => found.page = folder.into(),
                    ["--push-service", url] => found.push_service = Some(url.trim_end_matches('/').to_owned()),
                    other => return Err(format!("{} isn't understood.\n\n{USAGE}", other.join(" "))),
                }
            }
            Ok(if what == "setup" { Command::Setup(found) } else { Command::Serve(Some(found)) })
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn setup(mut options: Options) -> Result<(), String> {
    if options.addresses.is_empty() {
        return Err("Name the address that the phone opens: --address https://computer.example.ts.net/".into());
    }
    page::Page::read(&options.page)?;
    let whole = std::path::absolute(&options.page);
    options.page = whole.map_err(|problem| format!("{}: {problem}", options.page.display()))?;
    let folder = files::data()?;
    std::fs::create_dir_all(&folder).map_err(|problem| format!("{}: {problem}", folder.display()))?;
    files::write(&folder.join(KEPT), &options)?;
    println!("Kept. Stop the team and open the app again: it starts the phone's side with it.");
    println!("The phone opens {}", options.addresses[0]);
    Ok(())
}

fn serve(options: Option<Options>) -> Result<(), String> {
    let folder = files::data()?;
    let options = match options {
        Some(options) => options,
        None => {
            files::read(&folder.join(KEPT))?.ok_or("Nothing is set up yet. Run `setup` first, or name the options.")?
        }
    };
    std::fs::create_dir_all(&folder).map_err(|problem| format!("{}: {problem}", folder.display()))?;
    let sending = Arc::new(harness::Sending::default());
    // Before any other thread starts, because each takes over which signals it hears.
    stop_on_signals(sending.clone());
    let settings = files::settings()?;
    let page = page::Page::read(&options.page)?;
    let addresses = {
        let given = options.addresses.iter().map(|url| Address::parse(url)).collect::<Result<_, _>>()?;
        Addresses::new(given, options.listen)?
    };
    let first = addresses.first().url();
    let phones = Arc::new(Mutex::new(phones::Phones::read(&folder)?));
    let sender = Arc::new(push::Sender::new(&folder, options.push_service)?);
    let runtime = tokio::runtime::Runtime::new().map_err(|problem| problem.to_string())?;
    let listener = runtime.block_on(server::listen(options.listen))?;
    // Before anything is told, because two programs would tell it twice.
    let turn = delivery::Turn::default();
    control::listen(&folder, phones.clone(), turn.clone(), first.clone())?;
    let tracker = folder.join("tracker.json");
    let records = ::tracker::Connection::new(tracker.clone());
    let (notes, chosen) = (notes::Notes::read(&folder)?, Chosen::read(&settings)?);
    delivery::start(folder.clone(), phones.clone(), turn);
    let questions = questions::Questions::start(folder.clone());
    let harness = Harness::start(phones.clone(), sender.clone(), notes, chosen, records, sending, questions.clone())?;
    println!("The phone opens {first}");
    let server = server::Server { addresses, page, phones, harness, sender, tracker, settings, questions };
    runtime.block_on(Arc::new(server).run(listener));
    Ok(())
}

/// SIGTERM, Ctrl+C and signing out end this program in order: what it is sending is written down first. That can take as long
/// as the push service takes to answer. Whoever can't wait kills it.
fn stop_on_signals(sending: Arc<harness::Sending>) {
    // SAFETY: the set is filled in before it is read, and all of these only read or write that set and a number.
    let signals = unsafe {
        let mut signals = std::mem::zeroed::<libc::sigset_t>();
        libc::sigemptyset(&raw mut signals);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&raw mut signals, signal);
        }
        assert_eq!(libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, std::ptr::null_mut()), 0);
        signals
    };
    std::thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: as above.
        let waited = unsafe { libc::sigwait(&raw const signals, &raw mut signal) };
        assert_eq!(waited, 0, "these are signals");
        // Nothing is being sent now, and nothing will be: `end` came back only after the last one.
        sending.end();
        std::process::exit(0);
    });
}

/// Whether an agent runs this. One that hides these variables isn't noticed, so it stops an agent that takes the short way
/// and not one that is after it (README.md).
fn by_agent(variable: impl Fn(&str) -> Option<String>) -> bool {
    let (name, folder) = BY_AGENT;
    variable(name).is_some() || variable("PATH").is_some_and(|path| path.contains(folder))
}

fn run(command: Command) -> Result<(), String> {
    if command != Command::Help && by_agent(|name| std::env::var(name).ok()) {
        return Err(NOT_FOR_AGENTS.into());
    }
    let folder = files::data()?;
    let ask = match command {
        Command::Help => {
            println!("{USAGE}");
            return Ok(());
        }
        Command::Setup(options) => return setup(options),
        Command::Serve(options) => return serve(options),
        Command::Ask(_, Some(name)) => {
            let Said::Phones(all) = control::ask(&folder, &Ask::Phones)? else {
                return Err("The phones can't be listed.".into());
            };
            let phone = all.into_iter().find(|phone| phone.name == name);
            let id = phone.ok_or("There is no phone with this name. `phones` lists them.")?.id;
            Ask::Remove(id)
        }
        Command::Ask(what, None) if what == "pair" => Ask::Pair,
        Command::Ask(..) => Ask::Phones,
    };
    match control::ask(&folder, &ask)? {
        Said::Code { code, address } => {
            println!("Open {address} on the phone and enter this code within {} minutes:", phones::CODE_MINUTES);
            println!("\n  {code}\n");
            println!("On an iPhone, first add the page to the home screen, and enter the code in the app there.");
            println!("Then the app here asks whether the phone is yours. Until you say so, it can do nothing.");
        }
        Said::Phones(all) if all.is_empty() => println!("No phone is paired."),
        Said::Phones(all) => all.iter().for_each(|phone| {
            let days = (harness::now() - phone.paired) / (24 * 60 * 60 * 1000);
            let push = if phone.push { ", gets notifications" } else { "" };
            let waits = if phone.mine { "" } else { ", can do nothing until you say that it's yours" };
            println!("{} (paired {days} days ago{push}{waits})", phone.name);
        }),
        Said::Kept(_) => unreachable!("no command asks for it"),
        Said::Removed(true) => println!("The phone is removed."),
        Said::Removed(false) => return Err("There is no phone with this name. `phones` lists them.".into()),
        Said::Problem(problem) => return Err(problem),
    }
    Ok(())
}

/// Closes this program's memory to all others of the same user: it holds the server's password. The window isn't closed so, because
/// what opens files for it may have to look at it.
fn close_to_others() {
    // SAFETY: it only changes what the system lets others see of this process.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) }, 0, "Linux has this since 2.4");
}

fn main() -> ExitCode {
    // Before the password comes, so that there is no moment in which another program could read it here.
    close_to_others();
    // SAFETY: nothing ran before this, so there is no other thread.
    unsafe { opencode::take_password() };
    close_to_others();
    // What this program writes is for the user only, also the socket from its first moment.
    rustix::process::umask(rustix::fs::Mode::from_raw_mode(0o077));
    let args: Vec<String> = std::env::args().skip(1).collect();
    match parse(&args).and_then(run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            eprintln!("{problem}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(line: &str) -> Result<Command, String> {
        parse(&line.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    #[test]
    fn a_command_of_an_agent_is_recognized() {
        let with = |set: &'static str, value: &'static str| by_agent(|name| (name == set).then(|| value.to_owned()));
        assert!(with("OPENCODE", "1"));
        assert!(with("PATH", "/tmp/projectile-committing-shells-12-ab/never-x:/usr/bin"));
        assert!(!with("PATH", "/usr/bin") && !with("OPENCODE_SERVER_URL", "http://127.0.0.1:1"));
    }

    #[test]
    fn the_page_that_was_installed_with_it_is_found() {
        let app = crate::phones::tests::Folder::new();
        let exe = app.0.join("bin/projectile-committing-phone");
        assert_eq!(page_beside(Some(&exe)), Path::new("target/phone"));
        std::fs::create_dir(app.0.join("phone")).unwrap();
        assert_eq!(page_beside(Some(&exe)), app.0.join("phone"));
        assert_eq!(page_beside(Some(&app.0.join("debug/projectile-committing-phone"))), Path::new("target/phone"));
    }

    #[test]
    fn it_listens_on_this_computer_only_unless_told_otherwise() {
        let Ok(Command::Serve(Some(options))) = parsed("serve --address https://home.example/a") else {
            panic!("not read")
        };
        assert_eq!(options.listen, "127.0.0.1:4180".parse().unwrap());
        assert_eq!(options.addresses, ["https://home.example/a"]);
        let Ok(Command::Serve(Some(options))) = parsed("serve --listen 0.0.0.0:80") else { panic!("not read") };
        assert_eq!(options.listen, "0.0.0.0:80".parse().unwrap());
        assert_eq!(parsed("serve"), Ok(Command::Serve(None)));
        for wrong in [
            "",
            "serve --address",
            "serve --address http://home.example",
            "serve --port 1",
            "setup --address x",
            "remove",
        ] {
            assert!(parsed(wrong).is_err(), "{wrong}");
        }
    }
}
