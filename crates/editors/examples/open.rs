//! Opens files of a folder in their editors without the window, for tests and for trying an editor in any browser:
//!
//! ```sh
//! cargo run -p editors --example open -- /some/folder board.excalidraw
//! ```
//!
//! It reads and writes the files on disk as the adapter does on the server, and says one JSON object a line: where the
//! page of each file is, how each file stands, what is said to the user, what goes into the text box, and what is typed
//! and in no change yet. `keep mine PATH`, `keep theirs PATH` `save PATH` and
//! `close PATH` are taken from its input, and `focus PATH` gives its editor the keyboard and says so once it has it. With `CLIPBOARD` in the environment, the pages use a clipboard of this program that
//! holds that text, as they use the user's in the window.

use std::io::BufRead;
use std::path::Path;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine;
use editors::{Keep, Stands, State};
use host::{Done, Insert, Place, Stage};
use rune::Tx;
use serde_json::json;
use types::{Attachment, Command, Refusal, Ticket, Update};

fn read(directory: &str, path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(Path::new(directory).join(path)).map_err(|odd| odd.to_string())
}

/// Here the content names itself.
fn version(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn carry_out(command: Command, ticket: Ticket) -> Option<Update> {
    let failed = |why| Update::Refused { ticket, why: Refusal::Failed(why) };
    Some(match command {
        Command::Read { directory, path } => match read(&directory, &path) {
            Ok(bytes) => {
                let data = Some(base64::engine::general_purpose::STANDARD.encode(&bytes));
                Update::File { ticket, file: Attachment { data, ..Attachment::default() }, version: version(&bytes) }
            }
            Err(why) => failed(why),
        },
        Command::Write { directory, path, text, from } => {
            if read(&directory, &path).ok().map(|bytes| version(&bytes)) != from {
                return Some(Update::Refused { ticket, why: Refusal::Changed("somebody else changed it".into()) });
            }
            // In one step, so that nobody reads half of it.
            let (whole, half) = (Path::new(&directory).join(&path), Path::new(&directory).join(format!("{path}.half")));
            match std::fs::write(&half, &text).and_then(|()| std::fs::rename(&half, &whole)) {
                Ok(()) => Update::Written { ticket, version: text },
                Err(odd) => failed(odd.to_string()),
            }
        }
        Command::Watch { .. } => return None,
        other => unreachable!("an editor doesn't ask for {other:?}"),
    })
}

fn main() {
    let mut args = std::env::args().skip(1);
    let directory = args.next().expect("a folder, and the files in it to open");
    let paths: Vec<String> = args.collect();
    let (input, lines) = mpsc::channel();
    std::thread::spawn(move || {
        std::io::stdin().lock().lines().map_while(Result::ok).for_each(|line| drop(input.send(line)));
        // Whoever started this is gone.
        std::process::exit(0);
    });
    let mut s = Stage::new(State::default(), look::Look::dark(), &[], Place::Session("ses_try".into()));
    if let Ok(text) = std::env::var("CLIPBOARD") {
        s.kept.insert("clipboard".into(), json!({"text": text}));
    }
    let (start, mut tx) = (Instant::now(), Tx::default());
    for path in &paths {
        if Path::new(&directory).join(path).exists() {
            editors::open(&mut s, &directory, path, &mut tx);
        } else {
            editors::create(&mut s, &directory, path, &mut tx);
        }
    }
    let mut on_disk: Vec<_> = paths.iter().map(|path| read(&directory, path).ok()).collect();
    let mut told = vec![String::new(); paths.len()];
    let mut carried_out = 0;
    let mut open = json!([]);
    let mut focus: Option<String> = None;
    loop {
        s.clock = start.elapsed().as_secs_f64();
        for (path, known) in paths.iter().zip(&mut on_disk) {
            let now = read(&directory, path).ok();
            if *known != now {
                *known = now;
                let changed = Update::FileChanged { directory: directory.clone(), path: path.clone() };
                editors::hear(&mut s, &changed, &mut tx);
            }
        }
        editors::poll(&mut s, &mut tx);
        if let Some(path) = focus.take() {
            match editors::focus(&mut s, &directory, &path, &mut tx) {
                editors::Focus::Later => focus = Some(path),
                other => println!("{}", json!({"focus": format!("{other:?}")})),
            }
        }
        for path in paths.iter().filter(|path| s.part.address(&directory, path).is_some()) {
            // Nobody looks at it, but this says whose display the file is on.
            drop(editors::view(&s, "ses_try", &directory, path));
        }
        while let Some(done) = s.done.get(carried_out).cloned() {
            carried_out += 1;
            match done {
                Done::Sent(command) => {
                    let answer = carry_out(command, Ticket(carried_out as u64));
                    answer.into_iter().for_each(|answer| editors::hear(&mut s, &answer, &mut tx));
                }
                Done::Said(words) => println!("{}", json!({"said": words})),
                Done::Inserted(_, Insert::Comment { path, lines, text }) => {
                    println!("{}", json!({"comment": {"path": path, "lines": lines, "text": text}}));
                }
                Done::Inserted(_, Insert::Text(text)) => println!("{}", json!({"comment": {"text": text}})),
                Done::Followed(link, _) => println!("{}", json!({"followed": link})),
                _ => {}
            }
        }
        let now = editors::words::to_keep(&s.part);
        if open != now {
            println!("{}", json!({"open": now}));
            open = now;
        }
        for (path, told) in paths.iter().zip(&mut told) {
            let file = s.part.file(&directory, path);
            let stands = match file.map(|file| (file.stands(), file.is_saved())) {
                None => json!({"stands": "closed"}),
                Some((Stands::Reads, _)) => json!({"stands": "reads"}),
                Some((Stands::Shut(why), _)) => json!({"stands": "shut", "why": why}),
                Some((Stands::Open, true)) => json!({"stands": "saved"}),
                Some((Stands::Open, false)) => json!({"stands": "open"}),
                Some((Stands::Unsaved(why), _)) => json!({"stands": "unsaved", "why": why}),
                Some((Stands::Torn { why, .. }, _)) => json!({"stands": "torn", "why": why}),
            };
            let address = s.part.address(&directory, path);
            let line = json!({"path": path, "address": address, "file": stands}).to_string();
            if *told != line {
                println!("{line}");
                *told = line;
            }
        }
        let Ok(line) = lines.recv_timeout(Duration::from_millis(50)) else { continue };
        match line.split_once(' ').expect("a command and a path") {
            ("close", path) => {
                if let Err(why) = editors::close(&mut s, &directory, path, &mut tx) {
                    println!("{}", json!({"said": why}));
                }
            }
            ("focus", path) => focus = Some(path.to_owned()),
            ("save", path) => s.part.file_mut(&directory, path).expect("it is open").save(),
            ("keep", rest) => {
                let (keep, path) = rest.split_once(' ').expect("mine or theirs, and a path");
                let keep = if keep == "mine" { Keep::Mine } else { Keep::Theirs };
                s.part.file_mut(&directory, path).expect("it is open").keep(keep);
            }
            (other, _) => panic!("no command {other}"),
        }
    }
}
