//! A real OpenCode server with the stand-in model behind it, in a home of its own. It needs `bun`, and `bun install` in
//! `team/`.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command as Program, Stdio};
use std::time::{Duration, Instant};

use opencode_kit::client::Server;
use serde_json::{Value, json};
use types::agents::{Place, Start};
use types::recordings::Told;
use types::{Agents, Command, Prompt, Store, Ticket, Update};

use crate::Opencode;
use crate::engine::now;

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
        let home = std::env::temp_dir().join(format!("projectile-live-{}-{}", std::process::id(), free_port()));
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

        let port = free_port();
        let server = serve(&home, &project, port);
        let opencode = Opencode::new(address(port));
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

    /// Ends the server as a crash does.
    pub fn stop_server(&mut self) {
        self.server = None;
    }

    pub fn start_server(&mut self) {
        self.server = Some(serve(&self.home, &self.project, self.port));
    }

    pub fn folder(&self) -> String {
        self.project.to_str().expect("a readable path").to_owned()
    }

    pub fn send(&mut self, command: Command) -> Ticket {
        self.opencode.send(command)
    }

    /// Starts a conversation in the project with `text`. Returns its id.
    pub fn say_first(&mut self, text: &str) -> String {
        let session = self.opencode.session_id();
        self.send(Command::Open { session: session.clone(), directory: self.folder() });
        let prompt = Prompt { id: self.opencode.message_id(), text: text.into(), ..Prompt::default() };
        let (place, parent, permissions) = (Place::Folder(self.folder()), None, None);
        self.send(Command::Start(Box::new(Start { session: session.clone(), place, parent, permissions, prompt })));
        session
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

fn serve(home: &Path, project: &Path, port: u16) -> Running {
    let program = repository().join("team/node_modules/@opencode/cli-linux-x64/bin/opencode");
    assert!(program.exists(), "run `bun install` in team/ first: there is no {}", program.display());
    let log = std::fs::File::create(home.join("server.log")).expect("a log file");
    let server = Program::new(program)
        .args(["serve", "--print-logs", "--hostname", "127.0.0.1", "--port", &port.to_string()])
        .current_dir(project)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").expect("a PATH"))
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

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a free port");
    listener.local_addr().expect("its address").port()
}
