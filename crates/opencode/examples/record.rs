//! Records a conversation for `crates/types/recordings/`: `cargo run -p opencode --example record --features testing`.
//! README.md says when to do that.

use std::path::Path;

use opencode::testing::live::Live;
use serde_json::{Value, json};
use types::agents::When;
use types::recordings::{self, Told};
use types::{Agents, Answer, Ask, Command, Prompt, Update};

/// The project stands in the recording under this name, wherever it was made.
const FOLDER: &str = "/work/lighthouse";

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the repository");
    let script = std::fs::read_to_string(root.join("dev/scripts/lighthouse.json")).expect("the script");
    let script: Value = serde_json::from_str(&script).expect("JSON");
    let rooms = "# Rooms\n\n- The first room, where the path meets the sea\n- The harbor\n";
    let files = [("docs/rooms.md", rooms), ("README.md", "# Lighthouse\n")];
    let mut live = Live::start(&script, "lighthouse", &files);
    let folder = live.folder();
    live.send(Command::Catalog { directory: folder.clone() });
    live.until(
        "the models",
        |live| matches!(live.store.catalog(&live.folder()), Some(Ok(all)) if !all.models.is_empty()),
    );

    let session = live.say_first("Write a guide for the first room.");
    loop {
        let id = session.clone();
        live.until("a request or the end", move |live| {
            let ended = live.store.session(&id).is_some_and(|session| session.idle.is_some());
            !live.store.requests().is_empty() || (ended && !live.store.works(&id))
        });
        let Some(request) = live.store.requests().first().cloned() else { break };
        let answer = match &request.ask {
            Ask::Approval(_) => Answer::Once,
            Ask::Questions(asked) => {
                let first = asked.questions.iter().map(|question| {
                    let choice = question.options.first().expect("the script gives some").value.clone();
                    let many = question.kind == types::QuestionKind::Many;
                    (question.key.clone(), if many { json!([choice]) } else { json!(choice) })
                });
                Answer::Answers(first.collect())
            }
        };
        live.send(Command::Answer { request: request.id.clone(), answer });
        live.until("the answer", move |live| live.store.request(&request.id).is_none());
    }
    let thread = live.store.threads(&session).first().expect("the script starts one").id.clone();
    live.send(Command::Open { session: thread.clone(), directory: folder.clone() });
    live.until("the thread's messages", |live| live.store.talk(&thread).is_some_and(|talk| talk.loaded));
    for text in ["Draw the harbor too.", "Thank you!"] {
        let runs = |live: &Live| live.store.session(&session).and_then(|session| session.idle);
        let before = runs(&live);
        let prompt = Prompt { id: live.opencode.message_id(), text: text.into(), ..Prompt::default() };
        live.send(Command::Send { session: session.clone(), prompt, when: When::Now });
        live.until("the reply", |live| runs(live) > before && !live.store.works(&session));
    }

    // What only this machine has: the folder, and ids that change from one recording to the next.
    let text = recordings::write(&live.told);
    let text = text
        .replace(&folder, FOLDER)
        .replace(&session, recordings::LIGHTHOUSE_COORDINATOR)
        .replace(&thread, "ses_first_room");
    let told: Vec<Told> = recordings::read(&text);
    // The server starts at first, which is nothing to look at.
    let started = told.iter().position(|told| told.update == Update::Connected).expect("it was reached");
    let kept = told.into_iter().skip(started).filter(|told| !matches!(told.update, Update::PluginsChanged));
    let text = recordings::write(&kept.collect::<Vec<_>>());
    let file = root.join("crates/types/recordings/lighthouse.jsonl");
    std::fs::write(&file, &text).expect("the recording");
    println!("{} updates recorded", text.lines().count());
}
