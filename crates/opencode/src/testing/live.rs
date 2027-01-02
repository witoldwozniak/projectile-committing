//! A real OpenCode server with the stand-in model behind it, in a home of its own. It needs `bun`, and `bun install` in
//! `team/`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use opencode_kit::client::Server;
use serde_json::{Value, json};
use types::agents::{PermissionMode, Place, Start, When};
use types::recordings::Told;
use types::{Agents, Command, Prompt, Store, Ticket, Update};

use crate::computer::ThisComputer;
use crate::engine::now;
use crate::testing::own::{free_port, own_folder};
use crate::{Computer, Opencode};

/// How long a test waits for something before it fails.
const PATIENCE: Duration = Duration::from_secs(60);

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the repository")
}

/// Ends with whoever holds it.
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        // It may have ended by itself.
        self.0.kill().ok();
        self.0.wait().ok();
    }
}

/// What Claude Code and Codex answer when they are asked for limits. The shapes are those of their own descriptions
/// (`sdk.d.ts` of the Claude Agent SDK, `codex app-server generate-json-schema`), the numbers are made up.
pub const CLAUDE: &str = include_str!("../usage/claude.jsonl");
pub const CODEX: &str = include_str!("../usage/codex.jsonl");

/// A computer with both programs, which say their recorded lines, and a memory of its own.
#[derive(Default)]
pub struct Recorded(Mutex<std::collections::HashMap<String, String>>);

impl Computer for Recorded {
    fn ask(
        &self,
        program: &str,
        args: &[&str],
        _: &str,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Result<Option<String>, String> {
        let lines = match (program, args) {
            ("claude", ["--version"]) => "2.1.0 (Claude Code)",
            ("claude", _) => CLAUDE,
            ("codex", ["--version"]) => return Ok(None),
            ("codex", _) => CODEX,
            _ => return Ok(None),
        };
        Ok(lines.lines().find(|line| wanted(line)).map(str::to_owned))
    }

    fn recall(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().expect("nobody panics while holding it").get(name).cloned())
    }

    fn keep(&self, name: &str, text: &str) -> Result<(), String> {
        self.0.lock().expect("nobody panics while holding it").insert(name.to_owned(), text.to_owned());
        Ok(())
    }

    fn checkout_of(&self, folder: &str) -> Option<String> {
        crate::computer::ThisComputer.checkout_of(folder)
    }

    fn started(&self, pid: u32, host: &str) -> Option<types::Time> {
        ThisComputer.started(pid, host)
    }
}

/// The server, the model and a window without a window.
pub struct Live {
    /// The adapter, connected.
    pub opencode: Opencode,
    /// What a window would know.
    pub store: Store,
    /// Everything that was told so far.
    pub told: Vec<Told>,
    /// The folder of the project that the agents work in.
    pub project: PathBuf,
    port: u16,
    server: Option<Running>,
    _model: Running,
    home: PathBuf,
}

impl Live {
    /// Starts everything. `script` is what the model does (`Script` in dev/model.ts). The project is a Git repository
    /// called `project` with `files` in it.
    pub fn start(script: &Value, project: &str, files: &[(&str, &str)]) -> Live {
        let home = own_folder();
        let project = home.join(project);
        std::fs::create_dir_all(&project).expect("a temporary folder");
        for (path, text) in files {
            let path = project.join(path);
            std::fs::create_dir_all(path.parent().expect("a file in a folder")).expect("a folder for a file");
            std::fs::write(path, text).expect("a file of the project");
        }
        for args in [&["init", "-q"][..], &["add", "."], &["commit", "-q", "--allow-empty", "-m", "Start"]] {
            let name = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
            let done = Program::new("git").args(name).args(args).current_dir(&project).status();
            assert!(done.expect("git").success(), "git {args:?} failed");
        }

        let file = home.join("script.json");
        std::fs::write(&file, script.to_string()).expect("the script");
        let model = Program::new("bun")
            .arg(repository().join("dev/model.ts"))
            .args(["--port", "0", "--script"])
            .arg(file)
            .stdout(Stdio::piped())
            .spawn();
        let mut model = Running(model.expect("bun runs the stand-in model"));
        let mut line = String::new();
        BufReader::new(model.0.stdout.take().expect("piped")).read_line(&mut line).expect("the model's address");
        let url = line.trim().strip_prefix("stand-in model on ").unwrap_or_else(|| panic!("no address in {line:?}"));

        let models = json!({
            "standin": {"name": "Stand-in", "variants": [{"id": "low"}, {"id": "high"}]},
            "other": {"name": "Other stand-in"},
        });
        let config = json!({
            "update": "disable",
            "share": "disabled",
            "model": "standin/standin",
            "providers": {"standin": {
                "name": "Stand-in",
                "package": "@opencode/ai/providers/openai-compatible",
                "settings": {"baseURL": url, "apiKey": "none"},
                "models": models,
            }},
            "permissions": [{"action": "shell", "resource": "*", "effect": "ask"}],
            "plugins": [{"package": repository().join("team/config/canvas"), "options": {"panes": 6}}],
        });
        let settings = home.join(".config/opencode");
        std::fs::create_dir_all(&settings).expect("a folder for the settings");
        std::fs::write(settings.join("opencode.json"), config.to_string()).expect("the settings");

        // For a server that runs as a service, which doesn't read its password from the environment.
        let service = json!({"password": PASSWORD});
        std::fs::write(settings.join("service.json"), service.to_string()).expect("the settings of the service");

        stand_ins(&home.join(PROGRAMS));
        let port = free_port();
        let server = serve(&home, &project, port, false);
        let opencode = Opencode::new(address(port)).on_computer(Arc::new(Recorded::default()));
        let mut live = Live {
            opencode,
            store: Store::default(),
            told: Vec::new(),
            project,
            port,
            server: Some(server),
            _model: model,
            home,
        };
        live.opencode.connect(std::sync::Arc::new(|| {}));
        live.until("the connection", |live| {
            live.told.iter().any(|told| told.update == Update::Connected) && live.store.offline.is_none()
        });
        live
    }

    /// What the server wrote so far.
    pub fn log(&self) -> String {
        std::fs::read_to_string(self.home.join("server.log")).expect("the server's log")
    }

    /// Ends the server as a crash does.
    pub fn stop_server(&mut self) {
        self.server = None;
    }

    pub fn start_server(&mut self) {
        self.server = Some(serve(&self.home, &self.project, self.port, false));
    }

    /// Starts it as OpenCode's own app does. Such a server goes on with what was cut off by itself.
    pub fn start_service(&mut self) {
        self.server = Some(serve(&self.home, &self.project, self.port, true));
    }

    /// Closes the window and opens another.
    pub fn new_window(&mut self) {
        self.opencode = Opencode::new(address(self.port)).on_computer(Arc::new(Recorded::default()));
        self.store = Store::default();
        self.told.clear();
        self.opencode.connect(Arc::new(|| {}));
    }

    /// Opens another window next to the one that is there. Its news are for whoever polls it.
    pub fn another_window(&self) -> Opencode {
        let mut window = Opencode::new(address(self.port)).on_computer(Arc::new(Recorded::default()));
        window.connect(Arc::new(|| {}));
        window
    }

    /// Asks the server itself, as another program would.
    pub fn ask(&self, method: &str, path: &str, body: &Value) -> Value {
        let mut curl = Program::new("curl");
        curl.args(["--silent", "--show-error", "--noproxy", "*", "--user", &format!("opencode:{PASSWORD}")]);
        curl.args(["--request", method, "--header", "content-type: application/json"]);
        if !body.is_null() {
            curl.args(["--data", &body.to_string()]);
        }
        let answer = curl.arg(format!("http://127.0.0.1:{}{path}", self.port)).output().expect("curl");
        assert!(answer.status.success(), "{method} {path}: {}", String::from_utf8_lossy(&answer.stderr));
        serde_json::from_slice(&answer.stdout).unwrap_or_default()
    }

    pub fn folder(&self) -> String {
        self.project.to_str().expect("a readable path").to_owned()
    }

    pub fn send(&mut self, command: Command) -> Ticket {
        self.opencode.send(command)
    }

    /// Starts a conversation in the project with `text`. Returns its id.
    pub fn say_first(&mut self, text: &str) -> String {
        let (place, prompt) = (Place::Folder(self.folder()), self.prompt(text));
        self.begin(place, None, None, prompt)
    }

    /// Starts a session and opens it. Returns its id.
    pub fn begin(
        &mut self,
        place: Place,
        parent: Option<String>,
        permissions: Option<PermissionMode>,
        prompt: Prompt,
    ) -> String {
        let session = self.opencode.session_id();
        self.send(Command::Open { session: session.clone(), directory: self.folder() });
        self.send(Command::Start(Box::new(Start {
            session: session.clone(),
            place,
            parent,
            title: None,
            permissions,
            prompt,
        })));
        session
    }

    pub fn prompt(&self, text: &str) -> Prompt {
        Prompt { id: self.opencode.message_id(), text: text.into(), ..Prompt::default() }
    }

    /// Writes `text` to `session`. Returns the message's id.
    pub fn say(&mut self, session: &str, text: &str, when: When) -> String {
        let prompt = self.prompt(text);
        let id = prompt.id.clone();
        self.send(Command::Send { session: session.into(), prompt, when });
        id
    }

    /// Sends `command` and listens until it is carried out. Panics when it's refused.
    pub fn carry_out(&mut self, command: Command) {
        let ticket = self.send(command);
        let answer = self.answer(ticket);
        assert_eq!(answer, Update::Done(ticket));
    }

    /// Listens for the update that answers the command `ticket`.
    pub fn answer(&mut self, ticket: Ticket) -> Update {
        let about = |update: &Update| match update {
            Update::Done(about) => *about == ticket,
            Update::Refused { ticket: about, .. }
            | Update::Forked { ticket: about, .. }
            | Update::Composed { ticket: about, .. }
            | Update::RanWith { ticket: about, .. }
            | Update::Usage { ticket: about, .. }
            | Update::Found { ticket: about, .. }
            | Update::Listed { ticket: about, .. }
            | Update::File { ticket: about, .. }
            | Update::Written { ticket: about, .. }
            | Update::Changes { ticket: about, .. }
            | Update::Accounts { ticket: about, .. }
            | Update::BackgroundOutput { ticket: about, .. }
            | Update::Running { ticket: about, .. } => *about == ticket,
            _ => false,
        };
        self.until("an answer", |live| live.told.iter().any(|told| about(&told.update)));
        self.told.iter().find(|told| about(&told.update)).expect("just found").update.clone()
    }

    /// Takes in what is new.
    pub fn listen(&mut self) {
        for update in self.opencode.poll() {
            self.store.apply(update.clone());
            self.told.push(Told { at: now(), update });
        }
    }

    /// Listens until `done`. Panics with the last updates when it takes too long.
    pub fn until(&mut self, what: &str, mut done: impl FnMut(&Live) -> bool) {
        let start = Instant::now();
        loop {
            self.listen();
            if done(self) {
                return;
            }
            let last = &self.told[self.told.len().saturating_sub(12)..];
            assert!(start.elapsed() < PATIENCE, "waited too long for {what}. The last updates: {last:#?}");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Listens until the agent has worked on `session` and stopped.
    pub fn until_quiet(&mut self, session: &str) {
        let id = session.to_owned();
        self.until("the end of the run", move |live| {
            let info = live.store.session(&id);
            !live.store.works(&id) && info.is_some_and(|session| session.idle.is_some())
        });
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.server = None;
        // It can't be left for a later run to trip over, and a failure to remove it must not hide why a test failed.
        if let Err(problem) = std::fs::remove_dir_all(&self.home) {
            eprintln!("{} stays: {problem}", self.home.display());
        }
    }
}

/// The folder in the home with what stands in for programs.
const PROGRAMS: &str = "stand-ins";
/// The version that each of them says.
pub const STAND_IN_VERSION: &str = "9.9.9";

/// Every tool of which the app knows a sign-in.
pub fn with_sign_ins() -> Vec<String> {
    let known = std::fs::read(repository().join("team/config/setups/known.json")).expect("the known tools");
    let known: Vec<Value> = serde_json::from_slice(&known).expect("a list");
    let with = known.iter().filter(|tool| tool.get("sign_in").is_some());
    with.map(|tool| tool["name"].as_str().expect("a name").to_owned()).collect()
}

/// The plugin for setups asks each tool whether it is signed in. The real ones hold the user's sign-ins, and `pass-cli` leaves
/// a key in the kernel's keyring for each new home (`team/sign-ins.ts`).
fn stand_ins(folder: &Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir(folder).expect("a folder for stand-ins");
    for name in with_sign_ins() {
        let program = folder.join(&name);
        let does = format!("case \"$*\" in --version|version) echo '{name} {STAND_IN_VERSION}';; *) exit 1;; esac");
        std::fs::write(&program, format!("#!/bin/sh\n{does}\n")).expect("a stand-in");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).expect("one that can be started");
    }
}

fn serve(home: &Path, project: &Path, port: u16, service: bool) -> Running {
    let path = std::env::var("PATH").expect("a PATH");
    let program = repository().join("team/node_modules/@opencode/cli-linux-x64/bin/opencode");
    assert!(program.exists(), "run `bun install` in team/ first: there is no {}", program.display());
    let log = std::fs::File::create(home.join("server.log")).expect("a log file");
    let server = Program::new(program)
        .args(["serve", "--print-logs", "--hostname", "127.0.0.1", "--port", &port.to_string()])
        .args(service.then_some("--service"))
        .current_dir(project)
        .env_clear()
        .env("PATH", format!("{}:{path}", home.join(PROGRAMS).display()))
        .env("HOME", home)
        .env("OPENCODE_SERVER_PASSWORD", PASSWORD)
        .env("OPENCODE_DISABLE_MODELS_FETCH", "1")
        // Only the stand-in may answer.
        .env("OPENCODE_DISABLE_FREE_MODELS", "1")
        .stdin(Stdio::null())
        .stdout(log.try_clone().expect("the same file"))
        .stderr(log)
        .spawn();
    Running(server.expect("the OpenCode server"))
}

const PASSWORD: &str = "test";

fn address(port: u16) -> Server {
    Server::new(&format!("http://127.0.0.1:{port}")).with_password(PASSWORD)
}
