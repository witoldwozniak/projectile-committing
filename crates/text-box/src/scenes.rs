use std::sync::Arc;

use serde_json::{Map, Value};

use host::Stage;
use rune::{Cx, TextEdit, spacer};
use types::agents::PermissionMode;
use types::recordings::{self, LIGHTHOUSE_COORDINATOR as SESSION};
use types::{
    Agent, Attachment, Catalog, Model, ModelChoice, Provider, Session, Settings, Shortcut, ShortcutFrom, ShortcutKind,
};

use super::*;
use crate::dictation::{Ears, First, Heard};
use crate::draft::Stands;

pub(crate) type Window = Stage<State>;

impl TextBoxHost for Window {
    fn text_box(&self) -> &State {
        &self.part
    }
    fn text_box_mut(&mut self) -> &mut State {
        &mut self.part
    }
    fn waker(&self) -> Waker {
        Arc::new(|| {})
    }
    fn take<T>(&mut self, part: &str, change: impl FnOnce(&mut Map<String, Value>) -> T) -> Result<T, String> {
        let mut entries = self.kept.get(part).cloned().unwrap_or_else(|| Value::Object(Map::new()));
        let taken = change(entries.as_object_mut().ok_or("It has no names.")?);
        #[cfg(test)]
        {
            self.part.keeping.written.push(entries.clone());
            if std::mem::take(&mut self.part.keeping.loses_files) {
                self.part.keeping.files.iter_mut().for_each(std::collections::BTreeMap::clear);
            }
        }
        if !entries.as_object().is_some_and(Map::is_empty) {
            self.kept.insert(part.to_owned(), entries);
        }
        Ok(taken)
    }
    #[cfg(test)]
    fn keep_file(&mut self, known: Option<&str>, content: &str) -> Option<Result<String, String>> {
        let files = self.part.keeping.files.as_mut()?;
        let name = known.map_or_else(|| format!("draft-{}", content.len()), str::to_owned);
        files.insert(name.clone(), content.to_owned());
        Some(Ok(name))
    }
    #[cfg(test)]
    fn kept_file(&self, name: &str) -> Result<Option<String>, String> {
        Ok(self.part.keeping.files.as_ref().and_then(|files| files.get(name).cloned()))
    }
    fn only_answers(&self, session: &str) -> bool {
        self.place == Place::Session(session.to_owned()) && self.store.family.parent(session).is_some()
    }
    fn show_large(&mut self, session: &str, at: usize, tx: &mut Tx) {
        // The display does it in the window, and names it like this.
        let item = types::Item::Attached { session: session.into(), message: String::new(), step: None, at };
        self.show(item, host::Beside::Over, tx);
    }
    #[cfg(test)]
    fn sent(&mut self, _: &str, message: &str, from_field: bool, _: &mut Tx) {
        self.part.went.push((message.to_owned(), from_field));
    }
}

/// The conversation in [`recordings::usage`], with messages that wait.
pub(crate) const HARBOR: &str = "ses_harbor";
const FOLDER: &str = "/work/lighthouse";
const WIDE: (f32, f32) = (760.0, 460.0);

pub fn scenes() -> Vec<Scene> {
    let left = "What wasn't sent in a thread without a text box";
    let left = Scene::new("text-box/left", left, (760.0, 200.0), left_behind, draw_left);
    all().into_iter().map(|(name, about, size, make)| Scene::new(name, about, size, make, draw)).chain([left]).collect()
}

/// The name of a scene, what it is about, how large it is, and what makes its window.
type Made = (&'static str, &'static str, (f32, f32), fn(Look) -> Window);

pub(crate) fn all() -> Vec<Made> {
    let scene = |name, about, size, make| -> Made { (name, about, size, make) };
    vec![
        scene("text-box/empty", "Before anything is written", (760.0, 80.0), empty),
        scene(
            "text-box/answers",
            "Where the user only answers: who works there stays as it is",
            (760.0, 80.0),
            answers,
        ),
        scene("text-box/written", "A draft in it", (760.0, 80.0), written),
        scene(
            "text-box/model-default",
            "Nobody chose a model: the button names the one that answers",
            (760.0, 80.0),
            model_default,
        ),
        scene("text-box/model-default-touch", "The same for fingers", (390.0, 110.0), |look| {
            model_default(look.for_touch())
        }),
        scene(
            "text-box/model-unknown",
            "Nobody chose a model, and which one answers isn't known yet",
            (760.0, 80.0),
            model_unknown,
        ),
        scene(
            "text-box/markdown",
            "Markdown as it is written, with the caret in the bold word",
            (760.0, 330.0),
            marked,
        ),
        scene("text-box/chips", "Chips for a command, a file, a thread and a model, and files", (760.0, 140.0), chips),
        scene("text-box/pictures", "A picture that goes along, and a file that only says it is one", WIDE, pictures),
        scene("text-box/narrow", "The same in a narrow column", (340.0, 260.0), chips),
        scene("text-box/commands", "What a / offers, with two of the same name", (760.0, 300.0), commands_shown),
        scene("text-box/mentions", "What an @ offers: threads, files and models", WIDE, mentions),
        scene(
            "text-box/models",
            "One model through two providers, a favorite, and one that is too small",
            WIDE,
            models,
        ),
        scene("text-box/permissions", "What the agent may do without asking", WIDE, permissions),
        scene("text-box/queue", "Messages that wait while the agent works, and what Enter does", WIDE, queue),
        scene("text-box/queue-narrow", "The same in a narrow column", (340.0, 260.0), queue),
        scene("text-box/touch", "For fingers, in the width of a phone", (390.0, 420.0), |look| queue(look.for_touch())),
        scene("text-box/touch-models", "The models for fingers", (390.0, 640.0), |look| models(look.for_touch())),
        scene("text-box/queue-stopped", "The queue after the agent was stopped", WIDE, queue_stopped),
        scene("text-box/queue-change", "A message that waits is being changed", WIDE, queue_change),
        scene("text-box/unsent", "Messages that didn't arrive while another was being written", WIDE, unsent),
        scene("text-box/unsent-touch", "The same for fingers", (390.0, 460.0), |look| unsent(look.for_touch())),
        scene(
            "text-box/unsent-asks",
            "One asks before it goes out twice, one was thrown away",
            (340.0, 420.0),
            unsent_asks,
        ),
        scene("text-box/copy", "A copy of a conversation is ready", (760.0, 110.0), copied),
        scene("text-box/was-in", "Words of a conversation that was deleted", (760.0, 110.0), was_in),
        scene("text-box/aside", "Drafts that were put aside", WIDE, put_aside),
        scene("text-box/later", "Messages with another model wait here until the turn is over", WIDE, later),
        scene("text-box/later-touch", "The same for fingers", (390.0, 560.0), |look| later(look.for_touch())),
        scene("text-box/no-provider", "Nobody can answer, because no provider is connected", (760.0, 200.0), alone),
        scene("text-box/no-provider-on-a-phone", "The same for a finger, in a narrow window", (360.0, 340.0), |look| {
            alone(look.for_touch())
        }),
        scene("text-box/steer", "Another model was picked, and the message was to go out now", WIDE, steer),
        scene("text-box/taken-over", "A draft of a window that closed, with picks of its own", WIDE, taken_over),
        scene("text-box/broken", "A draft that another version of the app wrote", WIDE, broken),
        scene("text-box/overwrites", "Going back would overwrite files of the person", WIDE, overwrites),
        scene("text-box/rewind", "The messages to go back to", WIDE, rewind),
        scene("text-box/dictation", "Words appear while the user speaks", (760.0, 110.0), speaks),
        scene("text-box/no-hex", "The microphone without Hex", (760.0, 110.0), deaf),
        scene("text-box/no-microphone", "Hex without a microphone, and a draft that stays", (760.0, 190.0), no_sound),
        scene("text-box/no-microphone-touch", "The same for fingers", (390.0, 260.0), |look| {
            no_sound(look.for_touch())
        }),
    ]
}

pub(crate) fn model(provider: &str, id: &str) -> ModelChoice {
    ModelChoice { provider: provider.into(), id: id.into(), effort: None }
}

pub(crate) fn catalog() -> Catalog {
    let provider = |id: &str, name: &str, signed_in, subscription| Provider {
        id: id.into(),
        name: name.into(),
        signed_in,
        subscription,
    };
    let model = |provider: &str, provider_name: &str, id: &str, efforts: &[&str], holds| Model {
        provider: provider.into(),
        provider_name: provider_name.into(),
        id: id.into(),
        name: choice::capital(id),
        efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
        holds: Some(holds),
    };
    let shortcut = |id: &str, name: &str, description: &str, kind, from| Shortcut {
        id: id.into(),
        name: name.into(),
        description: description.into(),
        kind,
        from,
    };
    let agent = |id: &str, description: &str, for_people| Agent {
        id: id.into(),
        name: choice::capital(id),
        description: description.into(),
        for_people,
        model: None,
    };
    let (command, skill) = (ShortcutKind::Command, ShortcutKind::Skill);
    let all = &["low", "medium", "high"];
    Catalog {
        agents: vec![agent("coordinator", "Hands out the work", true), agent("worker", "Does a task", false)],
        providers: vec![
            provider("harbor", "Harbor Max", true, true),
            provider("garden", "Garden API", true, false),
            provider("orchard", "Orchard", false, true),
        ],
        models: vec![
            model("harbor", "Harbor Max", "large", all, 1_000_000),
            model("harbor", "Harbor Max", "small", &[], 100_000),
            model("garden", "Garden API", "large", all, 1_000_000),
            model("garden", "Garden API", "wide", &["low", "high"], 200_000),
        ],
        default_model: Some(self::model("harbor", "large")),
        shortcuts: vec![
            shortcut("command:review", "review", "Reviews the changes on this branch", command, ShortcutFrom::Project),
            shortcut("skill:review", "review", "Reads a text and says what is unclear", skill, ShortcutFrom::User),
            shortcut("command:init", "init", "Writes down how the project works", command, ShortcutFrom::Harness),
        ],
    }
}

/// A window on `session` with an empty text box, whose folder has a [`catalog`].
pub(crate) fn window(look: Look, session: &str) -> Window {
    let told = if session == HARBOR { recordings::usage() } else { recordings::lighthouse() };
    let mut state = State::with_ears(Box::new(Script::default()));
    let mut draft = Draft::new(session.into(), FOLDER.into());
    draft.edit.focused = true;
    state.insert(draft);
    let mut stage = Stage::new(state, look, &told, Place::Session(session.into()));
    stage.hear(Update::Catalog { directory: FOLDER.into(), catalog: Ok(catalog()) });
    let runs = Session {
        model: Some(ModelChoice { effort: Some("high".into()), ..model("harbor", "large") }),
        permissions: Some(PermissionMode::AskFirst),
        ..stage.store.session(session).expect("it is in the recording").clone()
    };
    stage.hear(Update::Session(Box::new(runs)));
    stage
}

/// The same with `text` in it, as if it had been typed.
pub(crate) fn with(look: Look, session: &str, text: &str) -> Window {
    let mut stage = window(look, session);
    let edit = &mut stage.part.draft_mut(session).expect("just made").edit;
    *edit = TextEdit::new(text);
    edit.focused = true;
    stage
}

/// Its conversation was deleted, and the words stand in a new one.
pub(crate) fn was_in(look: Look) -> Window {
    let stage = with(look, SESSION, "Plant the roses beside the gate, and not");
    let moved = stage.part.draft(SESSION).expect("just made");
    let mut moved =
        moved.moved_to("ses_new".into(), FOLDER.into(), Some(types::Deleted { name: Some("rose-bed".into()) }));
    moved.edit.focused = true;
    let mut stage = Window { place: Place::Session("ses_new".into()), ..stage };
    stage.part.insert(moved);
    stage
}

fn alone(look: Look) -> Window {
    let mut stage = with(look, SESSION, "Light the harbor.");
    let catalog = Catalog { models: Vec::new(), ..catalog() };
    stage.hear(Update::Catalog { directory: FOLDER.into(), catalog: Ok(catalog) });
    crate::provider::say(&mut stage, SESSION);
    stage
}

fn empty(look: Look) -> Window {
    window(look, SESSION)
}

/// A conversation that has no model of its own.
pub(crate) fn model_default(look: Look) -> Window {
    let mut stage = window(look, SESSION);
    let runs = stage.store.session(SESSION).expect("it is in the recording").clone();
    stage.hear(Update::Session(Box::new(Session { model: None, ..runs })));
    stage
}

/// The same just after the start, before the lists are there.
pub(crate) fn model_unknown(look: Look) -> Window {
    let mut stage = model_default(look);
    let catalog = Catalog { models: Vec::new(), default_model: None, ..catalog() };
    stage.hear(Update::Catalog { directory: FOLDER.into(), catalog: Ok(catalog) });
    stage
}

fn written(look: Look) -> Window {
    with(look, SESSION, "Is the lamp lit at dusk?")
}

/// A thread that asked something.
pub(crate) const THREAD: &str = "ses_first_room";

fn answers(look: Look) -> Window {
    with(look, THREAD, "The long way round.")
}

pub(crate) fn draw_left(s: &Window, _: &mut Cx<Window>) -> El {
    let look = &s.look;
    col().w_full().h_full().justify_end().padding(space::S).fill(look.chat).children(crate::left(s, THREAD))
}

pub(crate) fn left_behind(look: Look) -> Window {
    let mut stage =
        with(look, THREAD, "The long way round, past the harbor.\n\nOnly at night it may be the short one.");
    let draft = stage.part.draft_mut(THREAD).expect("just made");
    draft.files = vec![picture().into()];
    draft.throw_away();
    draft.stand(0, Stands::Waits);
    draft.edit = TextEdit::new("The stairs.");
    stage
}

const MARKED: &str = "# The lamp\n\
    It has to be **bright** and *steady*, see `lamp.rs` and [the guide](https://example.org).\n\
    \n\
    - [ ] Light it at dusk\n\
    1. Not before\n\
    > Said the ~~captain~~ keeper\n\
    \n\
    ```rust\n\
    let lamp = Lamp::lit();\n\
    ```";

fn marked(look: Look) -> Window {
    let mut stage = with(look, SESSION, MARKED);
    let at = MARKED.find("bright").expect("it is above") + 3;
    stage.part.draft_mut(SESSION).expect("just made").edit.set_caret(at);
    stage
}

pub(crate) fn picture() -> Attachment {
    Attachment { name: "harbor.png".into(), mime: "image/png".into(), data: Some("A".repeat(64_000)) }
}

/// A real picture, and one that says it is one and isn't.
pub(crate) fn pictures(look: Look) -> Window {
    let mut stage = with(look, SESSION, "Is this the lamp that you mean?");
    let icon = include_bytes!("../../phone/page/icon-192.png");
    let lamp = Attachment { name: "lamp.png".into(), mime: "image/png".into(), data: Some(crate::files::base64(icon)) };
    let draft = stage.part.draft_mut(SESSION).expect("just made");
    draft.files = vec![lamp.into(), picture().into()];
    // They are read beside the window, which would draw them a moment later.
    while !crate::files::need_pictures(&mut stage) {
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    stage
}

fn chips(look: Look) -> Window {
    let mut stage = window(look, SESSION);
    let draft = stage.part.draft_mut(SESSION).expect("just made");
    let mut chip = |chip: Chip, label: &str, then: &str| {
        draft.edit.insert_pill(chip.id(), label);
        draft.edit.insert(then);
    };
    chip(Chip::Shortcut("command:review".into()), "/review", " that ");
    chip(Chip::File("docs/guide.md".into()), "@guide.md", " fits what ");
    chip(Chip::Thread(THREAD.into()), "#first-room", " made. Let ");
    chip(Chip::Model(model("harbor", "small")), "@Small", " do the pictures.");
    let notes = Attachment { name: "notes.txt".into(), mime: "text/plain".into(), data: Some("A".repeat(400)) };
    draft.files = vec![picture().into(), notes.into()];
    stage
}

fn commands_shown(look: Look) -> Window {
    with(look, SESSION, "/re")
}

fn mentions(look: Look) -> Window {
    let mut stage = with(look, SESSION, "Ask @r");
    let paths = vec!["docs/first-room.md".to_owned(), "src/harbor.rs".to_owned()];
    stage.part.found = Found { directory: FOLDER.into(), words: "r".into(), paths, ..Found::default() };
    stage
}

fn opened(mut stage: Window, session: &str, kind: Kind) -> Window {
    let tx = &mut Tx::default();
    open(&mut stage, session, kind, tx);
    stage
}

fn models(look: Look) -> Window {
    let mut stage = window(look, HARBOR);
    let favorites = vec![model("garden", "wide")];
    stage.settings = Settings { favorites, ..Settings::default() };
    opened(stage, HARBOR, Kind::Model)
}

fn permissions(look: Look) -> Window {
    opened(window(look, SESSION), SESSION, Kind::Permissions)
}

fn queue(look: Look) -> Window {
    with(look, HARBOR, "And paint it red.")
}

pub(crate) fn queue_stopped(look: Look) -> Window {
    let mut stage = window(look, HARBOR);
    stage.hear(Update::Works { session: HARBOR.into(), works: false });
    stage
}

fn queue_change(look: Look) -> Window {
    let mut stage = with(look, HARBOR, "Half a thought");
    submit::start_change(&mut stage, HARBOR, "msg_3", &mut Tx::default());
    stage
}

fn unsent(look: Look) -> Window {
    let mut stage = with(look, SESSION, "And how many boats?");
    let draft = stage.part.draft_mut(SESSION).expect("just made");
    draft.keep(Written::plain("Is the lamp lit at dusk?"), "Your message wasn't sent: no connection".into());
    let files = vec![picture().into()];
    let with_picture = Written { files, ..Written::plain("Look at the harbor") };
    draft.keep(with_picture, "Your message wasn't sent: no connection".into());
    let long = "Then look at the harbor wall, the crane and the two boats that came in with the last tide";
    let sent = Written::plain(long);
    draft.send("msg_maybe".into(), sent, Default::default(), None);
    draft.give_back("msg_maybe", long, &[], &types::Refusal::Unsure("no answer".into()));
    stage
}

fn unsent_asks(look: Look) -> Window {
    let mut stage = unsent(look);
    let draft = stage.part.draft_mut(SESSION).expect("just made");
    let [_, picture, maybe] = [0, 1, 2].map(|at| draft.listed()[at].id);
    draft.stand(picture, Stands::Thrown(None));
    draft.stand(maybe, Stands::Asks);
    stage
}

fn copied(look: Look) -> Window {
    let mut stage = written(look);
    stage.part.copy = Some("ses_copy".into());
    stage
}

fn put_aside(look: Look) -> Window {
    let mut stage = chips(look);
    aside::put(&mut stage, SESSION);
    for text in ["Ask the keeper about the **fog horn**", "Which boats come in winter?"] {
        stage.part.draft_mut(SESSION).expect("it has one").edit.insert(text);
        aside::put(&mut stage, SESSION);
    }
    opened(stage, SESSION, Kind::Aside)
}

fn broken(look: Look) -> Window {
    let mut stage = empty(look);
    let draft = r#"{"window":"old","mood":1,"written":{"text":"Ask the keeper whether the lamp has to be lit before dusk in winter, and who does it when nobody is there."}}"#;
    stage.kept.insert(
        "text-box".into(),
        serde_json::json!({ "drafts": { "ses_a old": draft.replace("}}", "},\"pick\":7}") } }),
    );
    let (broken, _) = crate::keep::unreadable(&stage).pop().expect("just made");
    opened(stage, SESSION, Kind::Broken(broken))
}

fn overwrites(look: Look) -> Window {
    let files = vec!["src/lamp.rs".into(), "docs/a guide for everybody who keeps the lamp.md".into()];
    let kind = Kind::Overwrites {
        to: "msg_1".into(),
        files,
        unclear: vec!["notes.md".into()],
        stays: vec!["local.env".into()],
        nothing: false,
    };
    let mut stage = with(look, SESSION, "I am writing on");
    menu::ask(&mut stage, SESSION, kind);
    stage
}

fn other_model(look: Look, text: &str) -> Window {
    let mut stage = with(look, HARBOR, text);
    let draft = stage.part.draft_mut(HARBOR).expect("just made");
    draft.pick.model = Some(ModelChoice { effort: Some("low".into()), ..model("garden", "wide") });
    stage
}

fn later(look: Look) -> Window {
    let mut stage = other_model(look, "Then draw the boats");
    let waiting = stage.store.talk(HARBOR).expect("it is in the recording").waiting[..1].to_vec();
    stage.hear(Update::Queue { session: HARBOR.into(), waiting });
    submit::submit(&mut stage, HARBOR, true, &mut Tx::default());
    stage
}

fn steer(look: Look) -> Window {
    let mut stage = other_model(look, "Then draw the boats");
    submit::submit(&mut stage, HARBOR, false, &mut Tx::default());
    stage
}

/// A draft of a window that closed, with other picks.
fn taken_over(look: Look) -> Window {
    let mut stage = with(look, SESSION, "And how many boats?");
    let draft = serde_json::json!({
        "session": SESSION, "window": "old", "written": { "text": "Is the lamp lit at dusk?" },
        "pick": { "agent": "plan", "model": { "provider": "garden", "id": "wide", "effort": "low" }, "permissions": "ask_first" },
    });
    stage.kept.insert("text-box".into(), serde_json::json!({ "drafts": { "a": draft.to_string() } }));
    crate::restore(&mut stage);
    stage
}

fn rewind(look: Look) -> Window {
    opened(window(look, SESSION), SESSION, Kind::Rewind)
}

fn speaks(look: Look) -> Window {
    let mut stage = with(look, SESSION, "About the lamp:");
    let said = [Heard::Ready, Heard::SoFar("light it when the sun is down".into())];
    stage.part.ears = Box::new(Script(said.into()));
    dictation::toggle(&mut stage, SESSION);
    poll(&mut stage, &mut Tx::default());
    stage
}

fn deaf(look: Look) -> Window {
    fails(written(look), "Hex isn't running. Start it to dictate.")
}

pub(crate) fn no_sound(look: Look) -> Window {
    let mut stage = written(look);
    stage.part.draft_mut(SESSION).expect("just made").files = vec![picture().into()];
    let why = "Hex got no sound from a microphone. Check that one is plugged in and that no other program is using it, \
               then try again.";
    fails(stage, why)
}

/// The user dictated, and it failed.
fn fails(mut stage: Window, why: &str) -> Window {
    let said = Heard::Failed(why.into());
    stage.part.ears = Box::new(Script(vec![said]));
    dictation::toggle(&mut stage, SESSION);
    poll(&mut stage, &mut Tx::default());
    stage
}

/// Stands in for Hex: it hears what it is told to.
#[derive(Default)]
pub(crate) struct Script(pub Vec<Heard>);

impl Ears for Script {
    fn listen(&mut self, _: Option<First>, _: Waker) {}
    fn finish(&mut self) {
        self.0.push(Heard::All("Light it when the sun is down.".into()));
    }
    fn discard(&mut self) {
        self.0.clear();
    }
    fn heard(&mut self) -> Vec<Heard> {
        std::mem::take(&mut self.0)
    }
}

pub(crate) fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let window = col().w_full().h_full().fill(s.look.chat).child(spacer());
    // A command can lead elsewhere.
    match &s.place {
        Place::Session(session) => window.child(view(s, session)),
        _ => window,
    }
}
