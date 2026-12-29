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
mod server;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};

use address::{Address, Addresses};
use control::{Ask, Said};
use harness::{Chosen, Harness};

/// OpenCode sets the first for every command that an agent runs, and our guard puts a folder with the second in its name in
/// front of the `PATH`.
const BY_AGENT: (&str, &str) = ("OPENCODE", "projectile-committing-shells-");
const NOT_FOR_AGENTS: &str = "Agents may not use this program: whoever pairs a phone can write as the user and answer \
approvals. Run it in a terminal of your own.";

const USAGE: &str = "\
Usage: projectile-committing-phone COMMAND

  serve [OPTIONS]   serves the app to phones, until it is stopped
  pair              makes a code that pairs one phone
  phones            lists the paired phones
  keep NAME         says that a new phone is yours, like the button in the window's note. Until then it can do nothing
  remove NAME       removes a phone, which is locked out at once

Options of serve:
  --address URL     an address that the phone opens, such as https://computer.example.ts.net/
                    Name it again for another one. Without any, only this computer can open it.
  --listen IP:PORT  where to listen, 127.0.0.1:4180 by default
  --page FOLDER     the page that `bun crates/phone/build.ts` made, target/phone by default
  --push-service URL  one more service that takes notifications, for tests

The server is the OpenCode service running on this computer, or the one these name:
  OPENCODE_SERVER_URL, OPENCODE_SERVER_PASSWORD";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Serve(Options),
    Ask(String, Option<String>),
    Help,
}

#[derive(Debug, PartialEq, Eq)]
struct Options {
    addresses: Vec<Address>,
    listen: SocketAddr,
    page: PathBuf,
    push_service: Option<String>,
}

fn parse(args: &[String]) -> Result<Command, String> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words[..] {
        ["pair"] => Ok(Command::Ask("pair".into(), None)),
        ["phones"] => Ok(Command::Ask("phones".into(), None)),
        [what @ ("keep" | "remove"), name] => Ok(Command::Ask(what.into(), Some(name.into()))),
        ["--help" | "-h"] => Ok(Command::Help),
        ["serve", ref options @ ..] => {
            let mut found = Options {
                addresses: Vec::new(),
                listen: ([127, 0, 0, 1], 4180).into(),
                page: "target/phone".into(),
                push_service: None,
            };
            for option in options.chunks(2) {
                match option {
                    ["--address", url] => found.addresses.push(Address::parse(url)?),
                    ["--listen", at] => {
                        found.listen = at.parse().map_err(|_| format!("{at} isn't like 127.0.0.1:4180."))?;
                    }
                    ["--page", folder] => found.page = folder.into(),
                    ["--push-service", url] => found.push_service = Some(url.trim_end_matches('/').to_owned()),
                    other => return Err(format!("{} isn't understood.\n\n{USAGE}", other.join(" "))),
                }
            }
            Ok(Command::Serve(found))
        }
        _ => Err(USAGE.to_owned()),
    }
}

fn serve(options: Options) -> Result<(), String> {
    let folder = files::data()?;
    std::fs::create_dir_all(&folder).map_err(|problem| format!("{}: {problem}", folder.display()))?;
    let settings = files::settings()?;
    let page = page::Page::read(&options.page)?;
    let addresses = Addresses::new(options.addresses, options.listen)?;
    let first = addresses.first().url();
    let phones = Arc::new(Mutex::new(phones::Phones::read(&folder)?));
    let sender = Arc::new(push::Sender::new(&folder, options.push_service)?);
    let runtime = tokio::runtime::Runtime::new().map_err(|problem| problem.to_string())?;
    let listener = runtime.block_on(server::listen(options.listen))?;
    // Before anything is told, because two programs would tell it twice.
    control::listen(&folder, phones.clone(), first.clone())?;
    let tracker = folder.join("tracker.json");
    let records = ::tracker::Connection::new(tracker.clone());
    let (notes, chosen) = (notes::Notes::read(&folder)?, Chosen::read(&settings)?);
    delivery::start(folder.clone(), phones.clone());
    let harness = Harness::start(phones.clone(), sender.clone(), notes, chosen, records)?;
    println!("The phone opens {first}");
    let server = server::Server { addresses, page, phones, harness, sender, tracker, settings };
    runtime.block_on(Arc::new(server).run(listener));
    Ok(())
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
        Command::Serve(options) => return serve(options),
        Command::Ask(what, Some(name)) => {
            let Said::Phones(all) = control::ask(&folder, &Ask::Phones)? else {
                return Err("The phones can't be listed.".into());
            };
            let phone = all.into_iter().find(|phone| phone.name == name);
            let id = phone.ok_or("There is no phone with this name. `phones` lists them.")?.id;
            if what == "keep" { Ask::LetIn(id) } else { Ask::Remove(id) }
        }
        Command::Ask(what, None) if what == "pair" => Ask::Pair,
        Command::Ask(..) => Ask::Phones,
    };
    match control::ask(&folder, &ask)? {
        Said::Code { code, address } => {
            println!("Open {address} on the phone and enter this code within {} minutes:", phones::CODE_MINUTES);
            println!("\n  {code}\n");
            println!("On an iPhone, first add the page to the home screen, and enter the code in the app there.");
            println!(
                "Then say in the window that the phone is yours, or with `projectile-committing-phone keep NAME`."
            );
        }
        Said::Phones(all) if all.is_empty() => println!("No phone is paired."),
        Said::Phones(all) => all.iter().for_each(|phone| {
            let days = (harness::now() - phone.paired) / (24 * 60 * 60 * 1000);
            let push = if phone.push { ", gets notifications" } else { "" };
            let waits = if phone.mine { "" } else { ", can do nothing until you say that it's yours" };
            println!("{} (paired {days} days ago{push}{waits})", phone.name);
        }),
        Said::Kept(true) => println!("The phone is let in."),
        Said::Kept(false) => return Err("This pairing has ended. Make a new code.".into()),
        Said::Removed(true) => println!("The phone is removed."),
        Said::Removed(false) => return Err("There is no phone with this name. `phones` lists them.".into()),
        Said::Problem(problem) => return Err(problem),
    }
    Ok(())
}

fn main() -> ExitCode {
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
    fn it_listens_on_this_computer_only_unless_told_otherwise() {
        let Ok(Command::Serve(options)) = parsed("serve --address https://home.example/a") else { panic!("not read") };
        assert_eq!(options.listen, "127.0.0.1:4180".parse().unwrap());
        assert_eq!(options.addresses[0].url(), "https://home.example/a/");
        let Ok(Command::Serve(options)) = parsed("serve --listen 0.0.0.0:80") else { panic!("not read") };
        assert_eq!(options.listen, "0.0.0.0:80".parse().unwrap());
        for wrong in ["", "serve --address", "serve --address http://home.example", "serve --port 1", "remove"] {
            assert!(parsed(wrong).is_err(), "{wrong}");
        }
    }
}
