//! A capture on its way to an agent, with a real OpenCode server and the stand-in model. It needs `bun` and `bun install`
//! in `team/`: `cargo test -p pointing --features live --test live`.

use opencode::testing::live::Live;
use serde_json::{Value, json};
use types::Message;
use types::agents::Place;

#[test]
fn the_agent_reads_the_words_the_places_and_the_marked_picture() {
    let (words, files) = pointing::testing::added();
    // The model answers only when the place of the first mark is in what it gets.
    let place = "`src/lamp.rs`, line 6: `const TURN: Duration = Duration::from_secs(12);`";
    let script = json!({"title": "Lamps", "rules": [{"said": place, "turns": [{"text": "Ten seconds it is."}]}]});
    let mut live = Live::start(&script, "project", &[("notes.md", "# Notes\n")]);
    let mut prompt = live.prompt(&words);
    prompt.files = files.clone();
    let folder = Place::Folder(live.folder());
    let session = live.begin(folder, None, None, prompt);
    live.until_quiet(&session);
    let messages = &live.store.talk(&session).unwrap().messages;
    let Some(Message::Reply(reply)) = messages.iter().find(|message| matches!(message, Message::Reply(_))) else {
        panic!("{messages:?}")
    };
    assert_eq!(reply.text(), "Ten seconds it is.");
    let sent = live.ask("GET", &format!("/api/session/{session}/message?type=user"), &Value::Null);
    let sent = &sent["data"][0];
    assert_eq!(sent["text"], words);
    assert_eq!(
        (&sent["files"][0]["mime"], sent["files"][0]["data"].as_str()),
        (&json!("image/png"), files[0].data.as_deref())
    );
}
