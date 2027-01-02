use super::*;
use host::Stage;
use look::Look;
use rune::Cx;
use serde_json::json;
use types::agents::{Entry, Since, Terminal};
use types::recordings::{self, LIGHTHOUSE_COORDINATOR as ROOT};
use types::{Attachment, Change, ChangeKind};

type Window = Stage<State>;

/// What runs in the terminal of the scenes.
#[cfg(not(target_arch = "wasm32"))]
const TERMINAL: &str = "\x1b[34m~/lighthouse\x1b[0m $ cargo test\r\n\x1b[1;32m   Compiling\x1b[0m lamp v0.1.0\r\n\
    \x1b[1;32m    Finished\x1b[0m test profile in 4.12s\r\n\r\nrunning 3 tests\r\n\
    test the_lamp_turns ... \x1b[32mok\x1b[0m\r\ntest the_door_opens ... \x1b[32mok\x1b[0m\r\n\
    test the_harbor_is_seen ... \x1b[31mFAILED\x1b[0m\r\n\r\n\x1b[31merror\x1b[0m: 1 test failed: żółta łódź 漁船\r\n\
    \x1b[34m~/lighthouse\x1b[0m $ ";

impl DisplayHost for Window {
    fn display(&self) -> &State {
        &self.part
    }
    fn display_mut(&mut self) -> &mut State {
        &mut self.part
    }
    fn waker(&self) -> Waker {
        std::sync::Arc::new(|| {})
    }
    fn writes(&self) -> bool {
        !self.kept.contains_key(READS_ONLY)
    }
    fn open_outside(&mut self, address: &str, _: &mut Tx) {
        self.done.push(host::Done::Followed(address.to_owned(), true));
    }
    /// What waits in the text box of the main chat: pictures, of which one is none, and another file.
    fn drafted(&self, session: &str) -> Vec<&Attachment> {
        static FILES: std::sync::LazyLock<[Attachment; 4]> = std::sync::LazyLock::new(|| {
            let icon = kind::base64(include_bytes!("../../phone/page/icon-192.png"));
            let file = |name: &str, mime: &str, data| Attachment { name: name.into(), mime: mime.into(), data };
            [
                file("lamp.png", "image/png", Some(icon)),
                file("notes.txt", "text/plain", Some(kind::base64(b"The lamp"))),
                file("Plan of the harbor.svg", "image/svg+xml", Some(map())),
                file("pier.png", "image/png", Some(kind::base64(b"no picture"))),
            ]
        });
        if session == ROOT { FILES.iter().collect() } else { Vec::new() }
    }
    fn window(&self) -> Option<[f32; 2]> {
        Some([1000.0, 800.0])
    }
    fn covered(&self) -> bool {
        self.kept.contains_key("covered")
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn terminal(&self, _: &str, config: terminal::TerminalConfig) -> Result<terminal::TerminalSession, String> {
        let restore = terminal::RestoreState {
            buffer: TERMINAL.into(),
            cols: Some(config.cols),
            rows: Some(config.rows),
            scroll_y: None,
            cursor: None,
        };
        terminal::TerminalSession::spawn_stream(config, Some(restore), self.waker()).map(|(session, _)| session)
    }
    /// A view of another part, as an editor and PDFs have one.
    #[cfg(test)]
    fn draws(&self, path: &str) -> bool {
        path.ends_with(".tide")
    }
    /// An editor that does everything with its file.
    #[cfg(test)]
    fn edits(&self, (_, path): &Id) -> bool {
        path.ends_with(".reef")
    }
    #[cfg(test)]
    fn go_to(&mut self, file: &Id, (first, last): (u32, u32)) -> bool {
        // The first time it isn't read yet.
        let tried = host::Done::Said(format!("{} is asked for lines", file.1));
        if !self.done.contains(&tried) {
            self.done.push(tried);
            return false;
        }
        self.done.push(host::Done::Said(format!("{} goes to {first} to {last}", file.1)));
        true
    }
    #[cfg(test)]
    fn edit(&mut self, file: &Id, _: &mut Tx) {
        let said = host::Done::Said(format!("{} is on screen", file.1));
        if !self.done.contains(&said) {
            self.done.push(said);
        }
    }
    #[cfg(test)]
    fn editor(&self, _: &str, file: &Id, over: bool) -> El {
        rune::text(format!("The reef of {}, {}", file.1, if over { "in the dialog" } else { "on a tab" }))
    }
    #[cfg(test)]
    fn own_pages(&self) -> Vec<OwnPage> {
        self.part.own.clone()
    }
    #[cfg(test)]
    fn draw(&self, file: Drawn) -> El {
        if let Some(own) = self.part.own.iter().find(|own| own.file == *file.file) {
            return own_page(self, &own.address, "The tide");
        }
        let (id, says) = match file.content {
            Raw::Text(text) => (file.file.clone(), format!("The tide says {text}")),
            Raw::Bytes(bytes) => (file.file.clone(), format!("The tide has {} bytes", bytes.len())),
        };
        let higher = look::button(self.look(), "higher", &says);
        rune::col().key(file.key).child(higher.on_press(move |s: &mut Window, _: &mut Tx| typing(s, &id)))
    }
    /// As the editors and the duel add them.
    fn more(&self, _: &str, roomy: bool) -> More {
        let look = self.look();
        let tile = |kind: look::Kind| look::tile(look, &format!("new-{}", kind.name()), kind.name(), kind, roomy);
        let duel = look::entry(look, "open-duel", "Duel", &look::DUEL, "Duel", roomy);
        let kept = look::seldom_entry(look, "trash", "Temporary files", &look::TEMPORARY, "Temporary files");
        More {
            opens: vec![duel.child(look::detail("one task for several models", look.muted))],
            makes: look::Kind::ALL.into_iter().map(tile).collect(),
            ends: vec![kept.child(look::detail("3", look.muted))],
        }
    }
}

const GUIDE: &str = "# The first room\n\nYou find the door where the path meets the sea. Bring **the small lamp**.\n\n\
    ## What you need\n\n- A lamp, see [the rooms](rooms.csv)\n- Dry boots\n- Two hours before the tide\n\n\
    > Stand close to the window, and the harbor comes into view.\n\nThe [map](map.svg) shows the way. The lamp turns \
    once in `12 s`:\n\n```rust\nlet turn = Duration::from_secs(12);\n```\n";
const LAMP: &str = "//! The lamp at the top of the lighthouse.\n\nuse std::time::Duration;\n\n/// How long one turn takes.\n\
    const TURN: Duration = Duration::from_secs(12);\n\npub struct Lamp {\n    lit: bool,\n    turned: Duration,\n}\n\n\
    impl Lamp {\n    /// Turns it on by `passed`, and says where it points, from 0 to 1.\n    \
    pub fn turn(&mut self, passed: Duration) -> f32 {\n        if !self.lit {\n            return self.at();\n        }\n        \
    self.turned = (self.turned + passed) % TURN;\n        self.at()\n    }\n\n    fn at(&self) -> f32 {\n        \
    self.turned.as_secs_f32() / TURN.as_secs_f32()\n    }\n}\n";
const ROOMS: &str = "Room,Lamp,Window,Door\nThe first room,small,to the harbor,\"oak, with a bell\"\nThe stairs,none,none,open\n\
    The watch room,big,all around,iron\nThe store,lantern,to the land,\"pine\"\n";
const MAP: &str = include_str!("scenes/map.svg");
#[cfg(not(target_arch = "wasm32"))]
const PAGE: &str = include_str!("scenes/page.svg");
const HUNKS: &str = "@@ -4,7 +4,8 @@\n \n /// How long one turn takes.\n-const TURN: Duration = Duration::from_secs(10);\n\
    +const TURN: Duration = Duration::from_secs(12);\n \n pub struct Lamp {\n     lit: bool,\n+    turned: Duration,\n }\n";

/// The files of the project, as the harness hands them out.
fn file(path: &str) -> Option<&'static str> {
    Some(match path {
        "docs/guide.md" => GUIDE,
        "docs/rooms.csv" => ROOMS,
        "docs/map.svg" => MAP,
        "src/lamp.rs" => LAMP,
        "docs/page.html" => "<h1>Rooms</h1>",
        "docs/lamps.html" => "<link rel=stylesheet href=lamps.css><h1>Lamps</h1><script src=lamps.js></script>",
        _ => return None,
    })
}

/// Lets the window ask, and answers as the harness would, until it asks for nothing more.
fn serve(s: &mut Window) {
    let mut from = 0;
    loop {
        poll(s, &mut Tx::default());
        if from == s.done.len() {
            return;
        }
        let asked: Vec<(usize, host::Done)> = s.done.iter().cloned().enumerate().skip(from).collect();
        from = s.done.len();
        for (at, asked) in asked {
            let host::Done::Sent(command) = asked else { continue };
            let ticket = Ticket(at as u64 + 1);
            let update = match command {
                Command::Read { path, .. } => match file(&path) {
                    Some(text) => {
                        let data = Some(kind::base64(text.as_bytes()));
                        let file = Attachment { name: path, mime: String::new(), data };
                        Update::File { ticket, file, version: "1".into() }
                    }
                    None => {
                        let why = format!("There is no file {path}.");
                        Update::Refused { ticket, why: Refusal::NoFile { why, path: path.clone() } }
                    }
                },
                Command::List { path, .. } => {
                    let entry =
                        |path: &str| Entry { path: path.trim_end_matches('/').into(), folder: path.ends_with('/') };
                    let entries: &[&str] = match &*path {
                        "" => &["docs/", "src/", "tests/", "Cargo.toml", "README.md"],
                        "docs" => &["docs/guide.md", "docs/map.svg", "docs/page.html", "docs/rooms.csv"],
                        _ => &["src/door.rs", "src/lamp.rs"],
                    };
                    Update::Listed { ticket, entries: entries.iter().map(|path| entry(path)).collect() }
                }
                Command::Find { words, .. } => {
                    let all = ["docs/guide.md", "docs/lamps.csv", "src/door.rs", "src/lamp.rs", "tests/lamp/turn.rs"];
                    let found = all.iter().filter(|path| path.contains(&*words));
                    Update::Found { ticket, paths: found.map(|path| (*path).to_owned()).collect() }
                }
                Command::Changes { .. } => {
                    let change = |path: &str, change, added, removed, patch: &str| Change {
                        path: path.into(),
                        change,
                        added,
                        removed,
                        patch: Some(patch.into()),
                    };
                    let harbor = "@@ -0,0 +1,3 @@\n+# The harbor\n+\n+Two boats have room there.\n";
                    let changes = vec![
                        change("src/lamp.rs", ChangeKind::Modified, 2, 1, HUNKS),
                        change("docs/harbor.md", ChangeKind::Added, 3, 0, harbor),
                    ];
                    Update::Changes { ticket, changes }
                }
                // Without the scenes of "Recent", nothing was made.
                Command::Display { session, method, .. } if method == "recent" => {
                    let made = s.kept.get(MADE).cloned().unwrap_or_else(|| json!([]));
                    let answer = match made {
                        serde_json::Value::String(why) => Err(types::agents::DisplayRefusal::Failed(why)),
                        files => Ok(json!({"files": files, "looking": false, "more": false})),
                    };
                    Update::Display { ticket: Some(ticket), session, answer }
                }
                Command::Terminals { session } => {
                    let terminals = vec![Terminal {
                        id: "pty_1".into(),
                        name: "Terminal 1".into(),
                        runs: true,
                        ..Default::default()
                    }];
                    Update::Terminals { session, terminals }
                }
                _ => continue,
            };
            s.hear(update.clone());
            hear(s, &update, &mut Tx::default());
        }
    }
}

/// Under which name a window says that nothing can be changed in it, as on the phone.
const READS_ONLY: &str = "reads only";

/// Under which name a scene keeps what was made in its project, as the plugin lists it, or why that isn't known.
const MADE: &str = "made";

/// What was made, each with how many minutes ago it was changed.
const FILES: [(&str, &str, &str, i64); 8] = [
    (".projectile/new/Whiteboard 2.excalidraw", "Whiteboard 2", "whiteboard", 4),
    ("docs/The first room.slides.html", "The first room", "presentation", 130),
    (
        ".projectile/new/What the keeper wrote down in the long winter.md",
        "What the keeper wrote down in the long winter",
        "document",
        1_500,
    ),
    ("docs/lamps.sheet.json", "lamps", "sheet", 4_500),
    ("docs/stairs.blend", "stairs", "3D build", 13_000),
    ("docs/door.design.html", "door", "design", 29_000),
    ("docs/rooms.csv", "rooms", "table of data", 43_000),
    ("docs/harbor.excalidraw", "harbor", "whiteboard", 200_000),
];

/// The window `s` in a project where the first `count` of them were made.
fn with_made(s: &mut Window, count: usize) {
    let file = |(path, name, kind, past): &(&str, &str, &str, i64)| json!({"path": path, "name": name, "kind": kind, "changed": s.now - past * 60_000});
    let files: Vec<_> = FILES.iter().take(count).map(file).collect();
    s.kept.insert(MADE.into(), json!(files));
    s.part.recent.gap();
    serve(s);
}

/// Something was made, a thread works and another one needs the user.
fn recent(look: Look) -> Window {
    let mut stage = shows(look, &[]);
    with_made(&mut stage, FILES.len());
    at_work(&mut stage);
    stage
}

fn at_work(stage: &mut Window) {
    let thread = |id: &str, title: &str| {
        let (id, title, parent) = (id.into(), title.into(), Some(ROOT.to_owned()));
        Update::Session(Box::new(types::Session {
            id,
            title,
            parent,
            directory: "/work/lighthouse".into(),
            ..Default::default()
        }))
    };
    let ask = types::Ask::Approval(types::Approval::default());
    let asked = types::Request { id: "per_stairs".into(), session: Some("ses_stairs".into()), directory: None, ask };
    let works = Update::Works { session: "ses_lamp".into(), works: true };
    for update in
        [thread("ses_stairs", "count-the-stairs"), thread("ses_lamp", "mend-the-lamp"), works, Update::Asked(asked)]
    {
        stage.hear(update);
    }
}

/// The same above a document.
fn recent_plus(look: Look) -> Window {
    let mut stage = plus(look);
    with_made(&mut stage, FILES.len());
    at_work(&mut stage);
    stage
}

/// All of many, and somebody looks for one.
fn recent_all(look: Look, words: &str) -> Window {
    let mut stage = shows(look, &[]);
    let file = |at: i64| {
        let (_, _, kind, _) = FILES[at as usize % FILES.len()];
        json!({"path": format!("docs/Room {at}"), "name": format!("Room {at}"), "kind": kind, "changed": stage.now - at * 5_000_000})
    };
    let files: Vec<_> = (1..=300).map(file).collect();
    stage.kept.insert(MADE.into(), json!(files));
    stage.part.recent.gap();
    serve(&mut stage);
    stage.part.recent.shows_all(ROOT, words);
    stage
}

/// A window whose display has these items, on one side or on two. A `true` is in front.
fn shows(look: Look, sides: &[&[(Item, bool)]]) -> Window {
    let mut stage = Stage::new(State::default(), look, &recordings::lighthouse(), Place::Session(ROOT.into()));
    let mut next = 0;
    let sides = sides.iter().map(|side| {
        let from = next;
        next += side.len();
        let tab = |(at, (item, _)): (usize, &(Item, bool))| {
            json!({"id": (from + at).to_string(), "item": item, "by": "agent", "shown": 1})
        };
        let open = side.iter().position(|(_, open)| *open).unwrap_or(0);
        json!({"open": (from + open).to_string(), "tabs": side.iter().enumerate().map(tab).collect::<Vec<_>>()})
    });
    let sides: Vec<_> = sides.collect();
    let canvas =
        json!({"revision": 1, "next": next, "front": sides.len().saturating_sub(1), "sides": sides, "ratio": 0.5});
    let shown = Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) };
    hear(&mut stage, &shown, &mut Tx::default());
    stage.part.rooms =
        HashMap::from([(format!("display-{ROOT}"), [2000.0, 800.0]), ("terminal-pty_1".into(), [720.0, 700.0])]);
    serve(&mut stage);
    stage
}

/// The plugin says that the terminal is shared, or that it no longer is. `wanted`: how often the agent asked for it.
fn hears_shared(s: &mut Window, revision: u64, wanted: Option<u64>) {
    let item = Item::Terminal { name: "Terminal 1".into(), id: Some("pty_1".into()) };
    let tab = json!({"id": "0", "item": item, "by": "user", "shown": 1});
    let shared: Vec<_> = wanted.iter().map(|wanted| json!({"terminal": "pty_1", "wanted": wanted})).collect();
    let canvas = json!({"revision": revision, "next": 1, "front": 0, "sides": [{"open": "0", "tabs": [tab]}], "ratio": 0.5, "shared": shared});
    hear(s, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, &mut Tx::default());
}

/// The user shared the terminal, and the plugin hasn't answered yet.
fn sharing_terminal(look: Look) -> Window {
    let mut stage = one(look, Item::Terminal { name: "Terminal 1".into(), id: Some("pty_1".into()) });
    #[cfg(not(target_arch = "wasm32"))]
    crate::share::start(&mut stage, &(ROOT.into(), "pty_1".into()));
    serve(&mut stage);
    stage
}

/// The agent of the conversation can read the terminal.
fn shared_terminal(look: Look) -> Window {
    let mut stage = one(look, Item::Terminal { name: "Terminal 1".into(), id: Some("pty_1".into()) });
    hears_shared(&mut stage, 2, Some(0));
    serve(&mut stage);
    stage
}

fn no_plugin(look: Look) -> Window {
    let mut stage = shows(look, &[]);
    let answer = Err(types::agents::DisplayRefusal::NoPlugin);
    stage.part.canvases.gap();
    crate::read(&mut stage);
    let ticket = Some(Ticket(stage.done.len() as u64));
    hear(&mut stage, &Update::Display { ticket, session: ROOT.into(), answer }, &mut Tx::default());
    stage
}

fn a(path: &str) -> Item {
    Item::File { path: path.into(), lines: None }
}

fn changes() -> Item {
    Item::Changes { since: Since::LastCommit }
}

fn thread(s: &Window) -> Item {
    Item::Chat { session: s.store.threads(ROOT)[0].id.clone() }
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    rune::col().w_full().h_full().child(view(s, ROOT)).children(layer(s))
}

fn one(look: Look, item: Item) -> Window {
    shows(look, &[&[(item, true), (changes(), false), (a("docs/guide.md"), false)]])
}

fn guide(look: Look) -> Window {
    let recorded = Stage::new(State::default(), look, &recordings::lighthouse(), Place::Home);
    shows(look, &[&[(a("docs/guide.md"), true), (thread(&recorded), false), (changes(), false)]])
}

fn split(look: Look) -> Window {
    shows(
        look,
        &[&[(a("docs/guide.md"), true), (a("docs/rooms.csv"), false)], &[(a("src/lamp.rs"), true), (changes(), false)]],
    )
}

/// Git doesn't read a repository of somebody else.
fn unread(look: Look) -> Window {
    let mut stage = one(look, changes());
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    let why = "/work/lighthouse belongs to another user of this computer, so Git doesn't read it. It says:\nfatal: detected \
               dubious ownership in repository at '/work/lighthouse'\nTo add an exception for this directory, call:\n\n\t\
               git config --global --add safe.directory /work/lighthouse";
    stage.display_mut().changes.failed(&id, &Refusal::Failed(why.into()));
    stage
}

fn no_git(look: Look) -> Window {
    let mut stage = one(look, changes());
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    let why = "The folder /work/lighthouse has no Git, so changes can't be shown.";
    stage.display_mut().changes.failed(&id, &Refusal::NoRepository(why.into()));
    stage
}

/// The click was refused.
fn no_git_yet(look: Look) -> Window {
    let mut stage = no_git(look);
    let why = "An agent in this folder waits for an answer, and its question would be lost. Answer it first.";
    stage.display_mut().changes.started("/work/lighthouse", Some(&Refusal::Failed(why.into())));
    stage
}

/// One file is asked about, and another one was taken back.
fn discards(look: Look) -> Window {
    let mut stage = one(look, changes());
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    let done = serde_json::json!({ "id": "2099-12-31-0a1b2c3d4e5f" });
    let about = discard::Ask::Discard { was: ChangeKind::Modified };
    discard::answered(&mut stage, &id, "docs/night.md", &about, Ok(&done));
    discard::asks(&mut stage, &id, "src/lamp.rs");
    stage
}

/// Three repositories inside: one that is open, one that Git knows at another commit, and one that nobody can look into.
fn inside(look: Look) -> Window {
    let mut stage = one(look, changes());
    let id = changes::Id::Since("/work/lighthouse".into(), Since::LastCommit);
    let change = |path: &str, change, patch: Option<&str>| Change {
        path: path.into(),
        change,
        added: 0,
        removed: 0,
        patch: patch.map(str::to_owned),
    };
    let moved = "diff --git a/lens b/lens\nindex 1a2b3c4..5d6e7f8 160000\n--- a/lens\n+++ b/lens\n@@ -1 +1 @@\n\
                 -Subproject commit 1a2b3c4\n+Subproject commit 5d6e7f8\n";
    let repository = |changed| ChangeKind::Repository { changed };
    let list = [
        change("bell/", repository(Some(2)), None),
        change("lens", repository(Some(0)), Some(moved)),
        change("tower/", repository(None), None),
        Change { added: 2, removed: 1, ..change("src/lamp.rs", ChangeKind::Modified, Some(HUNKS)) },
    ];
    let within = [
        change("bell/ring.rs", ChangeKind::Modified, Some("@@ -1 +1 @@\n-Ding\n+Dong\n")),
        change("bell/rope.md", ChangeKind::Added, Some("@@ -0,0 +1 @@\n+Pull here.\n")),
    ];
    changes::came(&mut stage, &id, &list);
    for path in ["bell/", "tower/"] {
        changes::toggle(&mut stage, &id, path);
    }
    changes::came_inside(&mut stage, &id, "bell/", Ok(&within));
    let why = Refusal::Failed("Git can't read the repository in tower/. It says: bad config line 1".into());
    changes::came_inside(&mut stage, &id, "tower/", Err(&why));
    stage
}

fn code(look: Look) -> Window {
    let lines = Some((14, 20));
    let mut stage = one(look, Item::File { path: "src/lamp.rs".into(), lines });
    comment::begin(&mut stage, ROOT, "src/lamp.rs", (16, 18), &mut Tx::default());
    stage
}

/// A comment on a line that went away.
fn noted(look: Look) -> Window {
    let mut stage = one(look, changes());
    comment::begin_on(&mut stage, ROOT, "src/lamp.rs", (6, 6), true, &mut Tx::default());
    stage
}

/// The user typed while an agent changed the same line.
fn clash(look: Look) -> Window {
    let mut stage = shows(look, &[&[(Item::File { path: "src/lamp.rs".into(), lines: Some((1, 1)) }, true)]]);
    let id = ("/work/lighthouse".to_owned(), "src/lamp.rs".to_owned());
    files::typed(&mut stage, &id, &LAMP.replace("from_secs(12)", "from_secs(15)"));
    let theirs = kind::base64(LAMP.replace("from_secs(12)", "from_secs(20)").as_bytes());
    let file = Attachment { data: Some(theirs), ..Attachment::default() };
    stage.part.files.arrived(&id, &file, "2", false, std::sync::Arc::new(|| {}));
    stage
}

/// Its agent closed the tab while the user was in it, and somebody deleted the file. Nothing was typed.
fn closed(look: Look) -> Window {
    let mut stage = one(look, a("src/lamp.rs"));
    let mut tab = serde_json::json!({"id": "1", "item": a("src/lamp.rs"), "by": "agent", "shown": 1});
    tab["closed"] = true.into();
    let sides = serde_json::json!([{"open": "1", "tabs": [tab]}]);
    let canvas = serde_json::json!({"revision": 9, "next": 2, "front": 0, "ratio": 0.5, "sides": sides});
    stage.part.canvases.changed(ROOT, &canvas).expect("it is a canvas");
    let id = ("/work/lighthouse".to_owned(), "src/lamp.rs".to_owned());
    let why = Refusal::NoFile { why: "There is no file src/lamp.rs.".into(), path: id.1.clone() };
    stage.part.files.unread(&id, &why);
    stage
}

/// The user typed in a file that somebody deleted, and closed its tab.
fn deleted(look: Look) -> Window {
    let mut stage = one(look, a("src/lamp.rs"));
    leave(&mut stage);
    stage.part.plus.insert(ROOT.to_owned(), 0);
    stage
}

/// What was typed in a file that is gone.
fn leave(stage: &mut Window) {
    let id = ("/work/lighthouse".to_owned(), "docs/night.md".to_owned());
    let file = Attachment { data: Some(kind::base64(b"# The night\n")), ..Attachment::default() };
    stage.part.files.arrived(&id, &file, "1", false, std::sync::Arc::new(|| {}));
    files::typed(stage, &id, "# The night\n\nThe lamp is lit at eight.\n");
    let why = Refusal::NoFile { why: "There is no file docs/night.md.".into(), path: id.1.clone() };
    stage.part.files.unread(&id, &why);
}

fn plus(look: Look) -> Window {
    let mut stage = guide(look);
    stage.part.plus.insert(ROOT.to_owned(), 0);
    serve(&mut stage);
    stage
}

/// Two terminals run, and a sign-in has ended.
fn busy(look: Look) -> Window {
    let mut stage = shows(look, &[]);
    let names = [("Terminal 1", None, true), ("Terminal 2", Some("vim"), true), ("Sign-in", None, false)];
    let terminal = |(at, (name, program, runs)): (usize, &(&str, Option<&str>, bool))| Terminal {
        id: format!("pty_{at}"),
        named: true,
        name: (*name).into(),
        folder: "/work/lighthouse".into(),
        program: program.map(str::to_owned),
        runs: *runs,
    };
    let terminals = names.iter().enumerate().map(terminal).collect();
    stage.hear(Update::Terminals { session: ROOT.into(), terminals });
    leave(&mut stage);
    stage
}

/// The same, once the user opened it.
fn deleted_over(look: Look) -> Window {
    let mut stage = deleted(look);
    show(&mut stage, ROOT, a("docs/night.md"), Beside::Over, &mut Tx::default());
    stage
}

/// A change in two parts, with characters that turn the direction of writing.
fn asked_in_parts(look: Look) -> Window {
    let mut stage = asked_change(look);
    let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
    let second = "@@ -5,2 +5,2 @@\n /// How long one turn takes.\n-const TURN: Duration = Duration::from_secs(12);\n\
        +const TURN: Duration = Duration::from_secs(\u{202e}51\u{202c});\n";
    let patch = format!("{HUNKS}--- src/lamp.rs\n+++ src/lamp.rs\n{second}");
    hear(&mut stage, &Update::AskedChange { request, path, patch }, &mut Tx::default());
    stage
}

/// A file that moves to where another one is. The harness said so with the request.
fn asked_move(look: Look) -> Window {
    let mut stage = asked_change(look);
    let (request, path) = ("per_first_lamp".to_owned(), "src/lamp.rs".to_owned());
    let approval = types::Approval {
        moves: vec![types::Moved { from: "src/old.rs".into(), to: path.clone() }],
        replaces: vec![path.clone()],
        ..types::Approval::default()
    };
    stage.store.apply(Update::Asked(types::Request {
        id: request.clone(),
        session: Some(ROOT.into()),
        directory: None,
        ask: types::Ask::Approval(approval),
    }));
    let patch = format!("--- /work/lighthouse/src/old.rs\n+++ /work/lighthouse/src/old.rs\n{HUNKS}");
    hear(&mut stage, &Update::AskedChange { request, path, patch }, &mut Tx::default());
    stage
}

fn asked_change(look: Look) -> Window {
    let item = Item::Asked { request: "per_first_lamp".into(), path: "src/lamp.rs".into() };
    let mut stage = one(look, item);
    let (request, path) = ("per_first_lamp".into(), "src/lamp.rs".into());
    hear(&mut stage, &Update::AskedChange { request, path, patch: HUNKS.into() }, &mut Tx::default());
    stage
}

/// Code of 200 lines.
fn long(look: Look) -> Window {
    let path = "src/steps.rs";
    let mut stage = one(look, a(path));
    let text: String = (1..=200).map(|at| format!("const STEP_{at}: u32 = {};\n", at * 18)).collect();
    let file = Attachment { data: Some(kind::base64(text.as_bytes())), ..Attachment::default() };
    let id = ("/work/lighthouse".to_owned(), path.to_owned());
    stage.part.files.arrived(&id, &file, "1", false, std::sync::Arc::new(|| {}));
    stage
}

/// A picture out of a message, over the window. `None`: only its name came.
pub(crate) fn attached(look: Look, data: Option<String>) -> Window {
    let mut stage = guide(look);
    let files = vec![Attachment { name: "Plan of the harbor.svg".into(), mime: "image/svg+xml".into(), data }];
    let message = types::UserMessage { id: "msg_plan".into(), files, ..Default::default() };
    let message = Box::new(types::Message::User(message));
    stage.store.apply(Update::Message { session: ROOT.into(), message });
    let item = Item::Attached { session: ROOT.into(), message: "msg_plan".into(), step: None, at: 0 };
    crate::show(&mut stage, ROOT, item, host::Beside::Over, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    stage.part.attached.wait();
    stage
}

/// The picture `at` of the message that isn't sent yet, over the window.
pub(crate) fn drafted(look: Look, at: usize) -> Window {
    let mut stage = guide(look);
    crate::show_drafted(&mut stage, ROOT, at, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    stage.part.attached.wait();
    stage
}

/// One of three, beside another file.
pub(crate) fn several(look: Look) -> Window {
    let mut stage = attached(look, Some(map()));
    let file = |name: &str, mime: &str| Attachment { name: name.into(), mime: mime.into(), data: Some(map()) };
    let svg = "image/svg+xml";
    let files = vec![
        file("Plan of the harbor.svg", svg),
        file("Costs.pdf", "application/pdf"),
        file("The pier.svg", svg),
        file("/work/lighthouse/The lamp.svg", svg),
    ];
    let message =
        Box::new(types::Message::User(types::UserMessage { id: "msg_plan".into(), files, ..Default::default() }));
    stage.store.apply(Update::Message { session: ROOT.into(), message });
    stage
}

fn lost(look: Look) -> Window {
    let mut stage = guide(look);
    let away = types::Session { id: "ses_away".into(), directory: "/work/lighthouse".into(), ..Default::default() };
    stage.store.apply(Update::Session(Box::new(away)));
    stage.store.apply(Update::MessagesFailed { session: "ses_away".into(), why: "There was no answer.".into() });
    let item = Item::Attached { session: "ses_away".into(), message: "msg_plan".into(), step: None, at: 0 };
    crate::show(&mut stage, ROOT, item, host::Beside::Over, &mut Tx::default());
    poll(&mut stage, &mut Tx::default());
    stage
}

/// Nobody can write in it.
fn notes(look: Look) -> Window {
    let text = "# How bright each lamp is, in candelas\n[lamps]\nfirst = 1200\npier = 300\n\n[turns]\nseconds = 7.5 # \u{202e}evil\u{202c}\n";
    let mut stage = attached(look, None);
    let file =
        Attachment { name: "lamps.toml".into(), mime: "text/plain".into(), data: Some(kind::base64(text.as_bytes())) };
    let message = types::UserMessage { id: "msg_plan".into(), files: vec![file], ..Default::default() };
    let message = Box::new(types::Message::User(message));
    stage.store.apply(Update::Message { session: ROOT.into(), message });
    poll(&mut stage, &mut Tx::default());
    stage
}

pub(crate) fn map() -> String {
    kind::base64(include_bytes!("scenes/map.svg"))
}

fn picture(look: Look) -> Window {
    let stage = one(look, a("docs/map.svg"));
    stage.part.files.wait();
    stage
}

/// Scenes have no browser, so a picture stands where the page would.
fn page(look: Look) -> Window {
    let address = "https://example.org/lamps".to_owned();
    #[allow(unused_mut, reason = "without a browser there is no picture to put in")]
    let mut stage = one(look, Item::Web { address, profile: Profile::Agents });
    #[cfg(not(target_arch = "wasm32"))]
    stage.part.web.stand_in(PAGE.as_bytes());
    stage
}

fn failed_page(look: Look) -> Window {
    let address = "https://example.org/lamps".to_owned();
    #[allow(unused_mut, reason = "without a browser there is nothing to say")]
    let mut stage = one(look, Item::Web { address, profile: Profile::Agents });
    #[cfg(not(target_arch = "wasm32"))]
    {
        stage.part.web.fails = Some("ERR_CERT_AUTHORITY_INVALID".to_owned());
        stage.part.web.more = true;
    }
    stage
}

fn dialog(look: Look) -> Window {
    let mut stage = split(look);
    show(&mut stage, ROOT, a("docs/rooms.csv"), Beside::Over, &mut Tx::default());
    serve(&mut stage);
    stage
}

fn project_page(look: Look) -> Window {
    #[allow(unused_mut, reason = "without a browser there is no picture to put in")]
    let mut stage = one(look, a("docs/lamps.html"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        stage.part.web.stand_in(PAGE.as_bytes());
        let page = ("/work/lighthouse".to_owned(), "docs/lamps.html".to_owned());
        stage.part.web.choose(page, crate::gate::May::HaveFiles);
    }
    stage
}

/// What moves. Each click on the button is what an agent does next: a new tab, then something beside it.
fn moves(s: &Window, cx: &mut Cx<Window>) -> El {
    let agent = look::button(&s.look, "agent", "An agent shows something").on_press(|s: &mut Window, tx: &mut Tx| {
        let tab = |id: &str, item: Item| json!({"id": id, "item": item, "by": "agent", "shown": 2});
        let mut tabs = vec![tab("0", a("docs/guide.md")), tab("2", changes())];
        let first = s.part.canvases.get(ROOT).expect("it is shown").sides[0].tabs.iter().all(|tab| tab.id != "9");
        tabs.push(tab("9", a("src/lamp.rs")));
        let mut sides = vec![json!({"open": "9", "tabs": tabs})];
        if !first {
            sides.push(json!({"open": "10", "tabs": [tab("10", a("docs/rooms.csv"))]}));
        }
        let canvas =
            json!({"revision": if first { 2 } else { 3 }, "next": 11, "front": 0, "ratio": 0.5, "sides": sides});
        hear(s, &Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) }, tx);
        serve(s);
    });
    let bar = rune::row().w_full().shrink_by(0.0).padding(look::space::S).child(agent);
    rune::col().w_full().h_full().child(bar).child(draw(s, cx).grow(1.0).min_h(0.0))
}

/// An agent showed two more things while the user typed in the chat of a thread.
fn waiting(look: Look) -> Window {
    let mut stage = chat(look);
    let known = stage.part.canvases.get(ROOT).expect("it shows a chat").clone();
    let chat = json!({"id": known.sides[0].open, "item": known.sides[0].front().item, "by": "agent", "shown": 1});
    let tab = |id: &str, item: Item| json!({"id": id, "item": item, "by": "agent", "shown": 2});
    let sides =
        json!([{"open": known.sides[0].open, "tabs": [chat, tab("8", a("docs/map.svg")), tab("9", changes())]}]);
    let canvas = json!({"revision": 2, "next": 10, "front": 0, "ratio": 0.5, "sides": sides});
    let shown = Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) };
    hear(&mut stage, &shown, &mut Tx::default());
    stage
}

fn beyond(look: Look) -> Window {
    let mut stage = waiting(look);
    let sides = &stage.part.canvases.get(ROOT).expect("it shows a chat").sides;
    let (open, before) = (&sides[0].open, sides[0].tabs.iter());
    let before = before.map(|tab| json!({"id": tab.id, "item": tab.item, "by": "agent", "shown": tab.shown}));
    let more = ["src/lamp.rs", "docs/guide.md", "docs/rooms.csv"].into_iter().zip(20..);
    let more = more.map(|(path, id)| json!({"id": id.to_string(), "item": a(path), "by": "agent", "shown": 3}));
    let sides = json!([{"open": open, "tabs": before.chain(more).collect::<Vec<_>>()}]);
    let canvas = json!({"revision": 3, "next": 30, "front": 0, "ratio": 0.5, "sides": sides});
    let shown = Update::Display { ticket: None, session: ROOT.into(), answer: Ok(canvas) };
    hear(&mut stage, &shown, &mut Tx::default());
    // It is known only after the row was drawn.
    let gone = ["21", "22"].map(|id| ((ROOT.to_owned(), id.to_owned()), crate::LOOKS));
    stage.part.beyond = HashMap::from(gone);
    stage
}

pub fn scenes() -> Vec<Scene> {
    const ONE: (f32, f32) = (740.0, 860.0);
    const TWO: (f32, f32) = (1240.0, 760.0);
    const WIDE: (f32, f32) = (900.0, 860.0);
    const NARROW: (f32, f32) = (320.0, 860.0);
    vec![
        Scene::new("display/tabs", "Tabs, with a document in front", ONE, guide, draw),
        Scene::new("display/split", "Two things side by side", TWO, split, draw),
        Scene::new("display/narrow", "The same in a window without room for both", (900.0, 760.0), split, draw),
        Scene::new("display/code", "Code at the lines an agent named, and a comment on it", ONE, code, draw),
        Scene::new("display/long", "Code that is longer than its room, to scroll in", ONE, long, draw),
        Scene::new("display/clash", "The user and somebody else changed the same line", ONE, clash, draw),
        Scene::new("display/clash-narrow", "The same with little room", NARROW, clash, draw),
        Scene::new("display/left", "What isn't saved and has no tab, under \"+\"", ONE, deleted, draw),
        Scene::new("display/closed", "A tab that stays for the user, with a file that was deleted", ONE, closed, draw),
        Scene::new("display/deleted", "A file that was deleted while the user typed in it", TWO, deleted_over, draw),
        Scene::new("display/table", "A table", ONE, |look| one(look, a("docs/rooms.csv")), draw),
        Scene::new("display/picture", "A picture", ONE, picture, draw),
        Scene::new("display/attached", "One of the pictures that came with a message", TWO, several, draw),
        Scene::new(
            "display/drafted",
            "A picture that waits in the text box, shown large",
            TWO,
            |look| drafted(look, 0),
            draw,
        ),
        Scene::new("display/attached-lost", "The messages that it is in didn't load", TWO, lost, draw),
        Scene::new("display/attached-text", "Text that came with a message", TWO, notes, draw),
        Scene::new("display/folder", "The files of the project", ONE, folder, draw),
        Scene::new(
            "display/changes",
            "What changed in the code",
            ONE,
            |look| shows(look, &[&[(changes(), true), (a("docs/guide.md"), false)]]),
            draw,
        ),
        Scene::new("display/changes-comment", "A comment on a changed line", ONE, noted, draw),
        Scene::new("display/changes-unread", "Changes that Git can't look at, and why", ONE, unread, draw),
        Scene::new("display/changes-git-refused", "Git didn't start there, and why", ONE, no_git_yet, draw),
        Scene::new("display/changes-discard", "A file is taken back to the last commit", ONE, discards, draw),
        Scene::new("display/changes-inside", "Repositories inside of the project", ONE, inside, draw),
        Scene::new("display/changes-no-git", "A folder without Git, and the way to start it", ONE, no_git, draw),
        Scene::new("display/asked-parts", "The same in two parts, with hidden characters", ONE, asked_in_parts, draw),
        Scene::new("display/asked-move", "A file that would move over another one", ONE, asked_move, draw),
        Scene::new("display/asked", "What a request would change in a file", ONE, asked_change, draw),
        Scene::new(
            "display/terminal",
            "A terminal",
            ONE,
            |look| one(look, Item::Terminal { name: "Terminal 1".into(), id: None }),
            draw,
        ),
        Scene::new(
            "display/terminal-narrow",
            "The same with little room",
            NARROW,
            |look| one(look, Item::Terminal { name: "Terminal 1".into(), id: None }),
            draw,
        ),
        Scene::new(
            "display/terminal-sharing",
            "A terminal right after the click that shares it",
            ONE,
            sharing_terminal,
            draw,
        ),
        Scene::new("display/terminal-shared", "A terminal that the agent can read", ONE, shared_terminal, draw),
        Scene::new("display/terminal-shared-narrow", "The same with little room", NARROW, shared_terminal, draw),
        Scene::new("display/web", "A web page, with a picture in place of the browser", ONE, page, draw),
        Scene::new("display/web-failed", "A web page that can't be shown, with \"More\" open", ONE, failed_page, draw),
        Scene::new(
            "display/project-page",
            "A page of the project with its files, so its scripts don't run",
            ONE,
            project_page,
            draw,
        ),
        Scene::new("display/chat", "The place for a thread's chat", ONE, chat, draw),
        Scene::new("display/beyond", "More of them than the row has room for", (560.0, 860.0), beyond, draw),
        Scene::new(
            "display/waiting",
            "What an agent showed while the user typed waits with a mark",
            ONE,
            waiting,
            draw,
        ),
        Scene::new("display/empty", "Nothing yet, and what can be opened", WIDE, |look| shows(look, &[]), draw),
        Scene::new("display/empty-narrow", "The same in a narrow window", NARROW, |look| shows(look, &[]), draw),
        Scene::new("display/recent", "What was made before, to open it again", (900.0, 1100.0), recent, draw),
        Scene::new("display/recent-narrow", "The same in a narrow window", (320.0, 1100.0), recent, draw),
        Scene::new("display/recent-plus", "The same above a document", WIDE, recent_plus, draw),
        Scene::new("display/recent-plus-narrow", "The same in a narrow window", NARROW, recent_plus, draw),
        Scene::new("display/recent-all", "All of many", WIDE, |look| recent_all(look, ""), draw),
        Scene::new(
            "display/recent-found",
            "One of many is looked for",
            WIDE,
            |look| recent_all(look, "room 16 white"),
            draw,
        ),
        Scene::new("display/plus", "What can be opened, above a document", WIDE, plus, draw),
        Scene::new("display/plus-narrow", "The same in a narrow window", NARROW, plus, draw),
        Scene::new("display/busy", "Terminals run, and something isn't saved", WIDE, busy, draw),
        Scene::new("display/busy-narrow", "The same in a narrow window", NARROW, busy, draw),
        Scene::new("display/no-plugin", "A server without the plugin", ONE, no_plugin, draw),
        Scene::new("display/files-beside", "The files stay beside the one that is open", ONE, beside_files, draw),
        Scene::new("display/files-naming", "A file in the tree gets another name", ONE, naming, draw),
        Scene::new("display/files-found", "A file is looked for by its name", ONE, finds, draw),
        Scene::new("display/moves", "What moves. The button does what an agent would", TWO, guide, moves),
        Scene::new("display/dialog", "A file that a link led to, over the window", TWO, dialog, draw),
    ]
}

fn folder(look: Look) -> Window {
    let mut stage = one(look, Item::Folder { path: String::new() });
    let id = ("/work/lighthouse".to_owned(), String::new());
    stage.part.folders.open(&id, "docs");
    serve(&mut stage);
    stage
}

/// The tree stays beside the file that was opened from it.
fn beside_files(look: Look) -> Window {
    let mut stage = one(look, a("src/lamp.rs"));
    stage.part.browse.looks(ROOT, "");
    let id = ("/work/lighthouse".to_owned(), String::new());
    serve(&mut stage);
    stage.part.folders.open(&id, "src");
    serve(&mut stage);
    stage
}

/// A file gets another name, after another one went to the trash.
fn naming(look: Look) -> Window {
    let mut stage = beside_files(look);
    let of = |path: &str| filing::Of {
        session: ROOT.into(),
        directory: "/work/lighthouse".into(),
        path: path.into(),
        is_folder: false,
    };
    let gone = json!({ "id": "2099-12-31-0a1b2c3d4e5f" });
    filing::answered(&mut stage, &of("src/old.rs"), &filing::Ask::Delete, Ok(&gone), &mut Tx::default());
    let (of, names) = (of("src/door.rs"), filing::Names::Rename);
    filing::asks_for(&mut stage, of, names, [110.0, 170.0], &mut Tx::default());
    serve(&mut stage);
    stage
}

/// Somebody looks for a file by its name.
fn finds(look: Look) -> Window {
    let mut stage = beside_files(look);
    stage.part.browse.words = rune::TextEdit::new("lamp");
    serve(&mut stage);
    stage
}

fn chat(look: Look) -> Window {
    let recorded = Stage::new(State::default(), look, &recordings::lighthouse(), Place::Home);
    let thread = thread(&recorded);
    shows(look, &[&[(a("docs/guide.md"), false), (thread, true), (changes(), false)]])
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
