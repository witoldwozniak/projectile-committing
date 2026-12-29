//! The examples in `format/` are what the window reads and writes. The tracker's own tests read the same files.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use types::tracker::{
    Access, Asks, Change, Changed, Content, KINDS, List, Problem, Record, Records, SESSION_META, Save, Update,
};
use types::{Item, Settings, Setups, State, recordings};

fn folder(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../format").join(name)
}

fn example(name: &str) -> Value {
    let text = std::fs::read_to_string(folder(name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// Reads `value` as a `T`, and makes sure that a `T` holds all of it and is written the same way.
fn same<T: DeserializeOwned + Serialize>(name: &str, value: &Value) -> T {
    let read: T = serde_json::from_value(value.clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
    assert_eq!(serde_json::to_value(&read).unwrap(), *value, "{name}");
    read
}

/// The text of a tool's answer.
fn told(name: &str) -> Value {
    let answer = example(name);
    let text = answer["response"]["body"]["result"]["content"][0]["text"].as_str().expect("a text").to_owned();
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn there_is_an_example_of_every_kind_of_record() {
    let list: List = same("list", &example("tracker/list.json")["response"]["body"]);
    let kinds: Vec<&str> = list.records.iter().map(|record| record.content.kind()).collect();
    assert_eq!(kinds, KINDS);
    for record in &list.records {
        assert!(record.id.starts_with(record.content.kind()), "{}", record.id);
    }
}

#[test]
fn what_narrows_a_list_down_is_what_the_format_says() {
    let read = |name: &str| -> List { same(name, &example(&format!("tracker/{name}.json"))["response"]["body"]) };
    let ids = |records: &mut dyn Iterator<Item = &Record>| -> Vec<String> { records.map(|r| r.id.clone()).collect() };
    let all = read("list");
    let mut known = Records::default();
    known.apply(Update::All(all.records.clone()));
    // The window keeps the same order as the tracker's list of all kinds.
    assert_eq!(ids(&mut known.iter()), ids(&mut all.records.iter()));
    assert_eq!(ids(&mut known.of_project("project_1")), ids(&mut read("list-project").records.iter()));
    let on = known.iter().filter(|r| r.content.on().is_some_and(|on| on.session == "ses_lighthouse"));
    assert_eq!(ids(&mut on.into_iter()), ids(&mut read("list-session").records.iter()));
}

#[test]
fn changes_and_their_answers_are_read() {
    let some: List = same("list-some", &example("tracker/list-some.json")["response"]["body"]);
    assert!(some.records.iter().all(|record| record.content.project() == Some("project_1")));
    for name in ["get", "create", "create-again", "create-against", "change"] {
        same::<Record>(name, &example(&format!("tracker/{name}.json"))["response"]["body"]);
    }
    for name in ["create", "create-again", "create-against", "change", "conflict", "conflict-removed", "conflict-used"]
    {
        same::<Save>(name, &example(&format!("tracker/{name}.json"))["request"]["body"]);
    }
    let invalid = example("tracker/invalid.json")["request"]["body"].clone();
    assert!(serde_json::from_value::<Save>(invalid).is_err(), "half an issue is none");
}

#[test]
fn a_kind_of_question_that_nobody_knows_counts_as_absent() {
    let mut record = told("tracker/tool-asks.json");
    let asks = |record: Record| match record.content {
        Content::Event(event) => event.asks,
        _ => panic!("it is an event"),
    };
    assert_eq!(asks(same("tool-asks", &record)), Some(Asks::GoOn));
    record["fields"]["asks"] = "answer".into();
    assert_eq!(asks(same("tool-asks", &record)), Some(Asks::Answer));
    for word in ["later", "GO_ON"] {
        record["fields"]["asks"] = word.into();
        assert_eq!(asks(serde_json::from_value(record.clone()).unwrap()), None, "{word}");
    }
}

#[test]
fn a_record_from_an_older_tracker_is_read_too() {
    let mut record = example("tracker/get.json")["response"]["body"].clone();
    assert_eq!(same::<Record>("get", &record).changed_from, Some(0));
    record.as_object_mut().unwrap().remove("changed_from");
    assert_eq!(same::<Record>("older", &record).changed_from, None);
}

#[test]
fn every_problem_has_its_status() {
    for name in [
        "conflict",
        "conflict-removed",
        "conflict-used",
        "conflict-remove",
        "signed-out",
        "not-allowed",
        "unknown",
        "invalid",
    ] {
        let example = example(&format!("tracker/{name}.json"));
        let mut body = example["response"]["body"].clone();
        // A record that is `null` and one that isn't there mean the same.
        if body["record"].is_null() {
            body.as_object_mut().unwrap().remove("record");
        }
        let problem: Problem = same(name, &body);
        assert_eq!(example["response"]["status"], problem.error.status(), "{name}");
    }
}

#[test]
fn changes_go_on_where_a_list_ends() {
    let example = example("tracker/changes.json");
    let text = example["response"]["text"].as_str().unwrap();
    let mut seen = Vec::new();
    for change in text.split_terminator("\n\n").filter(|change| !change.starts_with(':')) {
        let line = |name: &str| change.lines().find_map(|line| line.strip_prefix(name)).unwrap();
        let data: Changed = same("changes", &serde_json::from_str(line("data: ")).unwrap());
        assert_eq!((line("id: "), line("event: ")), (&*data.revision.to_string(), "change"));
        seen.push(data);
    }
    assert!(seen[0].record.is_some() && seen[1].record.is_none());

    let list: List = same("list", &self::example("tracker/list.json")["response"]["body"]);
    assert!(seen.iter().all(|change| change.revision > list.revision));
    let mut records = Records::default();
    records.apply(Update::All(list.records));
    records.apply(Update::Record(Box::new(seen[0].record.clone().unwrap())));
    let reactions = |records: &Records| {
        records.on("ses_lighthouse", "msg_guide").filter(|r| matches!(r.content, Content::Reaction(_))).count()
    };
    assert_eq!(reactions(&records), 2);
    let (id, revision) = (seen[1].id.clone(), seen[1].revision);
    records.apply(Update::Removed { id: id.clone(), revision });
    assert_eq!(reactions(&records), 1);
    let again = &self::example("tracker/create-again.json")["request"]["body"]["revision"];
    assert_eq!(again, records.removed(&id).unwrap(), "it can be made again");
    let used = &self::example("tracker/conflict-used.json")["response"]["body"];
    let used: Problem = serde_json::from_value(used.clone()).unwrap();
    assert_eq!((used.record, used.removed), (None, Some(revision)), "a late change hears of it too");
    assert_eq!(records.project_at("/work/lighthouse").unwrap().id, "project_1");
    assert_eq!(records.of_project("project_1").count(), 6);
}

#[test]
fn a_tool_call_names_its_agent() {
    for name in ["tool-list", "tool-save", "tool-asks", "tool-remove", "tool-nobody"] {
        let call = example(&format!("tracker/{name}.json"));
        let agent = call["request"]["body"]["params"]["_meta"][SESSION_META].as_str();
        let refused = call["response"]["body"]["result"]["isError"] == true;
        assert_eq!(agent.is_none(), refused, "{name}");
    }
    let rule = example("tracker/tool-rule.json");
    let fields = &rule["request"]["body"]["params"]["arguments"]["fields"];
    same::<types::tracker::Rule>("tool-rule", fields);
    assert!(rule["response"]["body"]["result"]["isError"] == true, "only the user switches a rule on");
    same::<List>("tool-list", &told("tracker/tool-list.json"));
    let saved: Record = same("tool-save", &told("tracker/tool-save.json"));
    assert_eq!(saved.made.by, types::tracker::Author::Agent("ses_first_room".into()));
}

#[test]
fn the_sign_in_and_the_items_are_read() {
    same::<Access>("access", &example("tracker/access.json")["file"]);
    let items: Vec<Item> = same("items", &example("display/items.json")["items"]);
    let kinds: BTreeSet<String> =
        items.iter().map(|item| serde_json::to_value(item).unwrap()["kind"].as_str().unwrap().to_owned()).collect();
    assert_eq!(
        kinds.into_iter().collect::<Vec<_>>(),
        ["asked", "attached", "changes", "chat", "duel", "file", "folder", "terminal", "web"]
    );
    let before = serde_json::json!({"kind": "picture", "session": "ses_a", "message": "msg_a", "at": 0});
    let item = Item::Attached { session: "ses_a".into(), message: "msg_a".into(), step: None, at: 0 };
    assert_eq!(serde_json::from_value::<Item>(before).unwrap(), item, "a canvas from before still opens");
}

#[test]
fn setups_are_read() {
    let setups: Setups = same("setups", &example("setups.json"));
    assert_eq!(setups.agents_token.as_ref().unwrap().reference(), "pass://agents/lighthouse/token");
    let setup = setups.of("/work/lighthouse");
    assert_eq!((setup.tools.len(), setup.variables.len(), setup.secrets.len()), (3, 2, 1));
    assert_eq!(setup.commands.keys().collect::<Vec<_>>(), ["light"]);
    assert_eq!(setup.worktree_made, Some(vec!["bun install".into()]));
    assert!(setup.servers["browser"] && !setups.of("/elsewhere").servers["browser"]);
}

#[test]
fn settings_are_read_and_a_missing_one_has_its_start_value() {
    let written: Settings = same("settings", &example("settings.json"));
    let start = Settings::default();
    // The example changes each of them, so that every name is in it.
    for (name, value) in serde_json::to_value(&start).unwrap().as_object().unwrap() {
        assert_ne!(serde_json::to_value(&written).unwrap()[name], *value, "{name}");
    }
    assert_eq!(serde_json::from_str::<Settings>("{}").unwrap(), start);
    assert!(serde_json::from_str::<Settings>(r#"{"enter": "maybe"}"#).is_err(), "a broken file isn't taken for none");
}

#[test]
fn the_format_describes_every_example() {
    let words = std::fs::read_to_string(folder("README.md")).unwrap();
    for group in ["tracker", "display"] {
        for entry in std::fs::read_dir(folder(group)).unwrap() {
            let name = format!("{group}/{}", entry.unwrap().file_name().into_string().unwrap());
            assert!(words.contains(&name), "format/README.md doesn't mention {name}");
        }
    }
}

#[test]
fn a_recording_is_written_as_it_is_read() {
    let told = recordings::lighthouse();
    assert_eq!(recordings::read(&recordings::write(&told)), told);
    let store = recordings::store(&told);
    assert!(store.talk(recordings::LIGHTHOUSE_COORDINATOR).unwrap().loaded);
    assert_eq!(store.threads(recordings::LIGHTHOUSE_COORDINATOR).len(), 1);
}

#[test]
fn the_example_of_usage_has_a_limit_that_stopped_three_threads() {
    let told = recordings::usage();
    assert_eq!(recordings::read(&recordings::write(&told)), told);
    let store = recordings::store(&told);
    let used_up = store.used_up();
    assert_eq!(used_up.iter().map(|by| by.sessions.len()).collect::<Vec<_>>(), [3]);
    let plans = store.plans.as_ref().unwrap();
    let plan = plans.iter().find(|plan| plan.provider == used_up[0].used_up.provider).unwrap();
    assert!(plan.closest().unwrap().used_up);
    assert!(plans.iter().any(|plan| plan.closest().is_none()), "one doesn't tell");
    let talk = store.talk("ses_harbor").unwrap();
    assert!(talk.context.is_some() && talk.waiting.len() == 2 && talk.terminals.len() == 1);
    assert!(store.state("ses_restarted", None) == State::Waits);
}

#[test]
fn ids_are_made_after_their_kind() {
    let List { records, .. } =
        serde_json::from_value(example("tracker/list.json")["response"]["body"].clone()).unwrap();
    for record in records {
        let id = types::tracker::new_id(&record.content);
        let change = Change::Save { id: id.clone(), content: record.content.clone(), revision: 0 };
        assert!(id.starts_with(&format!("{}_", record.content.kind())), "{change:?}");
    }
}

/// The tasks' plugin reads the same example, so that a Worker belongs to the conversation that the window has on top.
#[test]
fn the_coordinator_is_the_conversation_with_that_role_that_was_started_last() {
    let example = example("coordinator.json");
    let home = example["home"].as_str().unwrap();
    let mut store = types::Store::default();
    let project = types::Project { id: "p".into(), directory: home.into(), ..Default::default() };
    store.apply(types::Update::Projects(vec![project]));
    for row in example["sessions"].as_array().unwrap() {
        let text = |key: &str| row[key].as_str().map(str::to_owned);
        store.apply(types::Update::Session(Box::new(types::Session {
            id: text("id").unwrap(),
            agent: text("agent"),
            parent: text("parent"),
            project: Some("p".into()),
            directory: text("directory").unwrap(),
            created: row["created"].as_i64().unwrap(),
            idle: row["updated"].as_i64(),
            archived: row["archived"].as_i64(),
            ..types::Session::default()
        })));
    }
    for wanted in example["coordinators"].as_array().unwrap() {
        let found = store.coordinator(home).map(|session| session.id.clone());
        assert_eq!(found.as_deref(), wanted.as_str());
        store.apply(types::Update::Gone(found.unwrap()));
    }
    assert_eq!(store.coordinator(home), None);
}
