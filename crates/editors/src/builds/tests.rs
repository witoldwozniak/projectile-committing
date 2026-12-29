use super::*;
use std::fs;

/// A folder with a build, and a Baku that isn't one.
struct Bench {
    folder: Folder,
}

impl Bench {
    fn new() -> Bench {
        let folder = Folder::new().unwrap();
        // It keeps things beside the link that it is called by. A copy could still be open for writing when it starts.
        let script = concat!(env!("CARGO_MANIFEST_DIR"), "/src/builds/stand-in.py");
        std::os::unix::fs::symlink(script, folder.0.join("ba")).unwrap();
        Bench { folder }
    }
    fn path(&self) -> PathBuf {
        self.folder.0.join("a.blend")
    }
    fn build(&self) -> Build {
        let mut build = Build::new(&self.folder.0.join("ba"), &self.path());
        build.home = Some(self.folder.0.join("cache"));
        build
    }
    fn written(&self) -> Value {
        serde_json::from_slice(&fs::read(self.path()).unwrap()).unwrap()
    }
    fn calls(&self) -> Vec<(String, Value)> {
        let calls = fs::read_to_string(self.folder.0.join("calls")).unwrap();
        calls.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
    }
}

fn picture(light: Light) -> Ask {
    let view = View { location: [5.0, -5.0, 4.0], target: [0.0; 3], up: [0.0, 0.0, 1.0], fov_v: 35.0 };
    Ask::Picture { view, light, width: 640, height: 9999 }
}

fn change(object: &str, stamp: &Value) -> (Change, String) {
    (Change { object: object.into(), ..Change::default() }, stamp.as_str().unwrap().to_owned())
}

/// Moves `object` along X in the build that was answered as `now`.
fn moved(object: &str, now: &Value, x: f64) -> Ask {
    let (mut change, stamp) = change(object, &now["stamp"]);
    change.location = Some([Some(x), None, None]);
    Ask::Change { change, stamp }
}

/// Things that only an agent does to a build. The stand-in knows these three.
const QUATERNION: &str = "const one = D.objects.get('Plinth'); one.rotation_mode = 'QUATERNION';
one.rotation_quaternion = [Math.SQRT1_2, Math.SQRT1_2, 0, 0]; null;";
const DRIVER: &str = "D.objects.get('Plinth').driver_add('location', 0).driver.expression = '2 * 3'; null;";
const LONG: &str = "'x'.repeat(40000);";

/// Every kind of call that this app makes of Baku, and what was answered.
fn exchange(program: &Path) -> Value {
    let folder = Folder::new().unwrap();
    let here = real(&folder.0).to_string_lossy().into_owned();
    let build = Build::new(program, Path::new(&format!("{here}/a.blend")));
    let (a, no, png) = (format!("{here}/a.blend"), format!("{here}/no.blend"), format!("{here}/a.png"));
    fs::write(&no, "no build").unwrap();
    let change = |object: &str| {
        let location = Some([Some(7.0), None, None]);
        let change = Change { object: object.into(), name: Some("Plinth".into()), location, ..Change::default() };
        let was = match object {
            "Plinth" => {
                json!({"location": [6, 0, 1], "rotation": [std::f64::consts::FRAC_PI_2, 0, 0], "scale": [1, 1, 1]})
            }
            _ => json!({"location": [0, 0, 1], "rotation": [0, 0, 0], "scale": [1, 1, 1]}),
        };
        format!("const [change, was, OTHER, HELD] = {};\n{STANDS}{CHANGE}", json!([change, was, OTHER, HELD]))
    };
    let turns = format!("{STANDS}{TURNS}");
    let (good, bad, held) = (change("Cube"), change("Nothing"), change("Plinth"));
    let view = r#"{"location":[5,-5,4],"target":[0,0,0],"up":[0,0,1],"fov_v":35}"#;
    let all = ["--detail", "true", "--include_bounds", "true"];
    let size = ["--view", view, "--width", "64", "--height", "64", "--path", &png, "--attach", "none"];
    let calls: [(&str, &str, Vec<&str>); 22] = [
        ("a new session", "session.info", vec![]),
        ("what it starts with", "scene.inspect", all.to_vec()),
        ("nothing in it", "session.reset", vec![]),
        ("a new build", "script.run", vec!["--code", FIRST]),
        ("saved", "session.save", vec!["--path", &a, "--copy", "true"]),
        ("opened", "session.open", vec!["--path", &a, "--run_scripts", "false"]),
        ("with a file", "session.info", vec![]),
        ("as it is at this moment", "script.run", vec!["--code", SETTLE]),
        ("turns that aren't said otherwise", "script.run", vec!["--code", &turns]),
        ("its objects", "scene.inspect", all.to_vec()),
        ("a change", "script.run", vec!["--code", &good]),
        ("a change to what isn't there", "script.run", vec!["--code", &bad]),
        ("the objects after that", "scene.inspect", all.to_vec()),
        ("one is turned otherwise", "script.run", vec!["--code", QUATERNION]),
        ("its turn", "script.run", vec!["--code", &turns]),
        ("one is held", "script.run", vec!["--code", DRIVER]),
        ("a change to that", "script.run", vec!["--code", &held]),
        ("an answer that is long", "script.run", vec!["--code", LONG]),
        ("a quick picture without a graphics card", "render.frame", [&size[..], &["--preset", "workbench"]].concat()),
        ("a slow picture", "render.frame", [&size[..], &["--engine", "CYCLES", "--samples", "1"]].concat()),
        ("a file that is no build", "session.open", vec!["--path", &no, "--run_scripts", "false"]),
        ("the end", "session.shutdown", vec![]),
    ];
    let answers = calls.iter().map(|(what, call, arguments)| {
        let mut answer = build.said(call, arguments).unwrap();
        // What says only something about this computer, or is long.
        if *call == "session.info" {
            answer.as_object_mut().unwrap().remove("commands");
            answer["build"].as_object_mut().unwrap().remove("lib");
        }
        // In which line of the script it was changes with every line above it.
        if let Some((_, why)) = answer["error"]["message"].as_str().and_then(|why| why.split_once(": Error: ")) {
            answer["error"]["message"] = json!(format!("<program>: Error: {why}"));
            answer["error"]["details"] = Value::Null;
        }
        if answer["result_file"].is_string() {
            answer["result_file"] = json!("/a/file");
        }
        json!({"what": what, "call": call, "answer": answer})
    });
    let answers = Value::from(answers.collect::<Vec<_>>()).to_string();
    serde_json::from_str(&answers.replace(&here, "/folder").replace(&build.session, "session")).unwrap()
}

fn recorded() -> Value {
    serde_json::from_str(include_str!("recorded.json")).unwrap()
}

/// Everything in `part` is in `whole`, with the same values, or, if not `exact`, values of the same kind.
fn is_part(part: &Value, whole: &Value, exact: bool, at: &str) {
    match (part, whole) {
        (Value::Object(part), Value::Object(whole)) => {
            for (name, value) in part {
                let there = whole.get(name).unwrap_or_else(|| panic!("the real one has no {at}.{name}"));
                is_part(value, there, exact, &format!("{at}.{name}"));
            }
        }
        (Value::Array(part), Value::Array(whole)) => {
            assert_eq!(part.len(), whole.len(), "{at}");
            for (index, (part, whole)) in part.iter().zip(whole).enumerate() {
                is_part(part, whole, exact, &format!("{at}[{index}]"));
            }
        }
        (Value::Number(part), Value::Number(whole)) => {
            let apart = (part.as_f64().unwrap() - whole.as_f64().unwrap()).abs();
            assert!(!exact || apart < 1e-4, "{at}: {part} and {whole}");
        }
        _ if exact => assert_eq!(part, whole, "{at}"),
        _ => assert_eq!(std::mem::discriminant(part), std::mem::discriminant(whole), "{at}: {part} and {whole}"),
    }
}

#[test]
fn the_stand_in_answers_nothing_that_the_real_one_does_not() {
    let bench = Bench::new();
    is_part(&exchange(&bench.folder.0.join("ba")), &recorded(), true, "");
}

/// With the real Baku and no graphics card: `PROJECTILE_BAKU=/path/to/ba cargo test -p editors --lib real_baku -- --ignored`.
/// For another version, `RECORD=1` writes down what it answers. Then look at what is different.
#[test]
#[ignore = "needs Baku, which isn't part of this repository"]
fn the_real_baku_answers_as_recorded() {
    let program = PathBuf::from(std::env::var_os("PROJECTILE_BAKU").expect("PROJECTILE_BAKU names Baku"));
    let now = exchange(&program);
    if std::env::var_os("RECORD").is_some() {
        let file = concat!(env!("CARGO_MANIFEST_DIR"), "/src/builds/recorded.json");
        fs::write(file, serde_json::to_string_pretty(&now).unwrap() + "\n").unwrap();
        return;
    }
    is_part(&recorded(), &now, false, "");
    is_part(&now, &recorded(), false, "");
}

#[test]
fn a_new_build_is_a_file_that_opens_again() {
    let bench = Bench::new();
    bench.build().create().unwrap();
    let before = fs::read(bench.path()).unwrap();
    // Making it again doesn't replace it.
    bench.build().create().unwrap();
    assert_eq!(fs::read(bench.path()).unwrap(), before);
    let open = bench.build().answer(&Ask::Open).unwrap();
    assert_eq!(
        (&open["objects"][0]["name"], &open["objects"][0]["bounds"]["max"]),
        (&json!("Cube"), &json!([1, 1, 2]))
    );
}

#[test]
fn a_change_of_the_user_and_one_of_an_agent_are_both_there() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let open = build.answer(&Ask::Open).unwrap();
    let odd = "x'}); throw new Error(`\n\"";
    let (mut one, stamp) = change("Cube", &open["stamp"]);
    (one.name, one.location) = (Some(odd.into()), Some([Some(1.0), None, Some(3.5)]));
    let after = build.answer(&Ask::Change { change: one, stamp }).unwrap();
    assert_ne!(after["stamp"], open["stamp"]);
    // The agent, with its own Baku.
    let mut objects: Value = serde_json::from_slice(&fs::read(bench.path()).unwrap()).unwrap();
    assert_eq!((&objects[0]["name"], &objects[0]["location"]), (&json!(odd), &json!([1.0, 0, 3.5])));
    objects[1]["name"] = json!("Moonlight");
    fs::write(bench.path(), objects.to_string()).unwrap();
    // A change to what isn't there any more is refused, and changes nothing.
    let (mut late, stamp) = change("Sun", &after["stamp"]);
    late.remove = true;
    assert!(build.answer(&Ask::Change { change: late.clone(), stamp }).unwrap_err().contains("Somebody else"));
    let now = build.answer(&Ask::Open).unwrap();
    assert_eq!((&now["objects"][0]["name"], &now["objects"][1]["name"]), (&json!(odd), &json!("Moonlight")));
    let (_, stamp) = change("", &now["stamp"]);
    assert_eq!(build.answer(&Ask::Change { change: late, stamp }).unwrap_err(), "This object is not there any more.");
    let (mut gone, stamp) = change("Moonlight", &now["stamp"]);
    gone.remove = true;
    build.answer(&Ask::Change { change: gone, stamp }).unwrap();
    let left: Value = serde_json::from_slice(&fs::read(bench.path()).unwrap()).unwrap();
    assert_eq!(left.as_array().unwrap().len(), 1);
    // Nothing is left beside it.
    let names: Vec<_> = fs::read_dir(&bench.folder.0).unwrap().map(|one| one.unwrap().file_name()).collect();
    assert_eq!(names.iter().filter(|name| name.to_string_lossy().contains("blend")).count(), 1, "{names:?}");
}

#[test]
fn a_picture_is_taken_from_where_the_user_looks() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let slow = build.answer(&picture(Light::Plain)).unwrap();
    assert!(slow["picture"].as_str().unwrap().starts_with("data:image/png;base64,iVBOR"));
    assert_eq!(slow["slow"], true);
    fs::write(bench.folder.0.join("gpu"), "").unwrap();
    let mut quick = bench.build();
    assert_eq!(quick.answer(&picture(Light::Own)).unwrap()["slow"], false);
    let calls = bench.calls();
    let (_, last) = calls.iter().rfind(|(command, _)| command == "render.frame").unwrap();
    assert_eq!((&last["preset"], &last["height"]), (&json!("eevee_fast"), &json!("2048")));
    let view: Value = serde_json::from_str(last["view"].as_str().unwrap()).unwrap();
    assert_eq!(view["location"], json!([5.0, -5.0, 4.0]));
}

/// Baku ends sessions by itself, and starts the next one with a scene of its own.
#[test]
fn a_session_that_ends_at_any_time_is_opened_again() {
    for call in ["script.run", "session.save", "scene.inspect", "session.info", "render.frame"] {
        let bench = Bench::new();
        let mut build = bench.build();
        build.create().unwrap();
        let open = build.answer(&Ask::Open).unwrap();
        let ends = || fs::write(bench.folder.0.join("ends"), call).unwrap();
        ends();
        let after = build.answer(&moved("Cube", &open, 7.0)).unwrap();
        ends();
        let now = build.answer(&Ask::Open).unwrap();
        for all in [&after["objects"], &now["objects"], &bench.written()] {
            assert_eq!((&all[0]["name"], &all[0]["location"]), (&json!("Cube"), &json!([7.0, 0, 1])), "{call}");
            assert_eq!((&all[1]["name"], all.as_array().unwrap().len()), (&json!("Sun"), 2), "{call}");
        }
        let before = bench.calls().len();
        ends();
        build.answer(&picture(Light::Plain)).unwrap();
        let calls: Vec<_> = bench.calls().split_off(before).into_iter().map(|(command, _)| command).collect();
        // Never one of another scene.
        let again = calls.contains(&"session.open".to_owned());
        assert_eq!(again, call == "render.frame" || call == "session.info", "{call}: {calls:?}");
        assert_eq!(calls.last().unwrap(), "session.info");
    }
}

/// The second wall: Baku says that it has the file, and has something else.
#[test]
fn another_scene_is_never_saved_over_the_build() {
    for call in ["script.run", "session.save", "session.info"] {
        let bench = Bench::new();
        let mut build = bench.build();
        build.create().unwrap();
        let open = build.answer(&Ask::Open).unwrap();
        let before = fs::read(bench.path()).unwrap();
        fs::write(bench.folder.0.join("strays"), call).unwrap();
        // The scene that Baku starts with has a cube too.
        let why = build.answer(&moved("Cube", &open, 7.0)).expect_err(call);
        assert!(why.contains("another scene") && why.contains("a (your change).txt"), "{call}: {why}");
        assert_eq!(fs::read(bench.path()).unwrap(), before, "{call}");
        let kept = fs::read_to_string(bench.path().with_file_name("a (your change).txt")).unwrap();
        assert!(kept.contains("\"object\": \"Cube\"") && kept.contains("7.0"), "{kept}");
        // It works again as soon as Baku does.
        fs::remove_file(bench.folder.0.join("strays")).unwrap();
        let now = build.answer(&Ask::Open).unwrap();
        build.answer(&moved("Cube", &now, 7.0)).unwrap();
        assert_eq!(bench.written()[0]["location"], json!([7.0, 0, 1]));
    }
}

/// The names say nothing when the build began as the scene that Baku starts with. Then it is where things stand.
#[test]
fn another_scene_with_the_same_names_is_noticed_too() {
    for call in ["scene.inspect", "session.info", "script.run", "session.save"] {
        let bench = Bench::new();
        let thing = |name: &str, kind: &str| {
            json!({"name": name, "type": kind, "location": [0, 2, 1], "rotation_euler": [0, 0, 0], "scale": [1, 1, 1],
                "hide_render": false})
        };
        let all = json!([thing("Camera", "CAMERA"), thing("Cube", "MESH"), thing("Light", "LIGHT")]);
        fs::write(bench.path(), all.to_string()).unwrap();
        let mut build = bench.build();
        let open = build.answer(&Ask::Open).unwrap();
        fs::write(bench.folder.0.join("strays"), call).unwrap();
        let why = build.answer(&moved("Cube", &open, 7.0)).expect_err(call);
        assert!(why.contains("another scene"), "{call}: {why}");
        assert_eq!(bench.written(), all, "{call}");
    }
}

#[test]
fn changes_are_taken_back_one_by_one_until_somebody_else_saved() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let mut now = build.answer(&Ask::Open).unwrap();
    assert_eq!(now["undo"], false);
    let mut files = Vec::new();
    for x in [1.0, 2.0, 3.0] {
        files.push(fs::read(bench.path()).unwrap());
        now = build.answer(&moved("Cube", &now, x)).unwrap();
        assert_eq!(now["undo"], true);
    }
    let undo = |now: &Value| Ask::Undo { stamp: now["stamp"].as_str().unwrap().to_owned() };
    for before in files.iter().rev() {
        assert_eq!(now["undo"], true);
        now = build.answer(&undo(&now)).unwrap();
        assert_eq!(fs::read(bench.path()).unwrap(), *before);
        // What the user took back themselves isn't lost.
        assert_eq!(now["say"], Value::Null);
    }
    assert_eq!(now["undo"], false);
    assert!(build.answer(&undo(&now)).is_err());

    // An agent saves between two changes. Only the one after that can be taken back.
    now = build.answer(&moved("Cube", &now, 1.0)).unwrap();
    fs::write(bench.path(), bench.written().to_string().replace("Sun", "Moon")).unwrap();
    assert!(build.answer(&undo(&now)).unwrap_err().contains("Somebody else"));
    now = build.answer(&Ask::Open).unwrap();
    assert_eq!(now["undo"], false);
    now = build.answer(&moved("Cube", &now, 2.0)).unwrap();
    now = build.answer(&undo(&now)).unwrap();
    assert_eq!((&now["undo"], &now["objects"][1]["name"]), (&json!(false), &json!("Moon")));
    assert_eq!(bench.written()[0]["location"], json!([1.0, 0, 1]));
}

#[test]
fn an_object_that_says_its_turn_otherwise_is_shown_and_turned_as_it_stands() {
    let bench = Bench::new();
    bench.build().create().unwrap();
    let mut all = bench.written();
    all[0]["turned"] = json!([1.5, 0.25, 0]);
    fs::write(bench.path(), all.to_string()).unwrap();
    for long in [false, true] {
        if long {
            fs::write(bench.folder.0.join("long"), "yes").unwrap();
        }
        let open = bench.build().answer(&Ask::Open).unwrap();
        assert_eq!(open["objects"][0]["rotation"], json!([1.5, 0.25, 0]), "long: {long}");
    }
    let mut build = bench.build();
    let open = build.answer(&Ask::Open).unwrap();
    let (mut mine, stamp) = change("Cube", &open["stamp"]);
    mine.rotation = Some([None, None, Some(2.0)]);
    let after = build.answer(&Ask::Change { change: mine, stamp }).unwrap();
    assert_eq!(after["objects"][0]["rotation"], json!([1.5, 0.25, 2.0]));
}

#[test]
fn an_object_that_something_else_holds_is_said_and_nothing_is_kept_as_words() {
    let bench = Bench::new();
    bench.build().create().unwrap();
    let mut all = bench.written();
    all[0]["held"] = json!(true);
    fs::write(bench.path(), all.to_string()).unwrap();
    let mut build = bench.build();
    let open = build.answer(&Ask::Open).unwrap();
    assert_eq!(build.answer(&moved("Cube", &open, 7.0)).unwrap_err(), HELD);
    assert!(!bench.path().with_file_name("a (your change).txt").exists());
    assert_eq!(bench.written(), all);
}

#[test]
fn a_build_whose_list_is_cut_is_only_looked_at() {
    let bench = Bench::new();
    bench.build().create().unwrap();
    let before = bench.written();
    fs::write(bench.folder.0.join("cut"), "1").unwrap();
    let mut build = bench.build();
    let open = build.answer(&Ask::Open).unwrap();
    assert!(open["say"].as_str().unwrap().starts_with("1 more objects"), "{open}");
    assert_eq!(build.answer(&Ask::Open).unwrap()["say"], Value::Null);
    let why = build.answer(&moved("Sun", &open, 7.0)).unwrap_err();
    assert!(why.contains("doesn't list all objects"), "{why}");
    assert_eq!(bench.written(), before);
}

/// The session ends right after the file was put back. That is done, and is no reason to refuse it.
#[test]
fn an_undo_that_was_done_is_never_called_refused() {
    for (call, always) in [("session.open", false), ("scene.inspect", false), ("session.info", false), ("", true)] {
        let bench = Bench::new();
        let mut build = bench.build();
        build.create().unwrap();
        let open = build.answer(&Ask::Open).unwrap();
        let before = fs::read(bench.path()).unwrap();
        let after = build.answer(&moved("Cube", &open, 7.0)).unwrap();
        fs::write(bench.folder.0.join("ends"), call).unwrap();
        if always {
            fs::remove_file(bench.folder.0.join("ba")).unwrap();
        }
        let undone = build.answer(&Ask::Undo { stamp: after["stamp"].as_str().unwrap().to_owned() });
        assert_eq!(fs::read(bench.path()).unwrap(), before, "{call}");
        match undone {
            Ok(undone) => assert_eq!((always, &undone["objects"][0]["location"]), (false, &json!([0, 0, 1])), "{call}"),
            Err(why) => assert!(always && why.starts_with("Your last change was taken back"), "{call}: {why}"),
        }
    }
}

#[test]
fn a_folder_can_have_any_name() {
    let bench = Bench::new();
    let folder = bench.folder.0.join("Żółty dom");
    fs::create_dir(&folder).unwrap();
    let mut build = Build::new(&bench.folder.0.join("ba"), &folder.join("krzesło 'a'.blend"));
    build.home = Some(bench.folder.0.join("cache"));
    build.create().unwrap();
    let open = build.answer(&Ask::Open).unwrap();
    build.answer(&moved("Cube", &open, 7.0)).unwrap();
}

#[test]
fn what_cant_be_kept_isnt_changed() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let open = build.answer(&Ask::Open).unwrap();
    let before = fs::read(bench.path()).unwrap();
    fs::write(bench.folder.0.join("cache"), "no folder").unwrap();
    let why = build.answer(&moved("Cube", &open, 7.0)).unwrap_err();
    assert!(why.contains("couldn't be kept, so nothing was changed"), "{why}");
    assert_eq!(fs::read(bench.path()).unwrap(), before);
}

#[test]
fn only_the_last_versions_are_kept() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let mut now = build.answer(&Ask::Open).unwrap();
    for x in 0..MOST_VERSIONS + 2 {
        now = build.answer(&moved("Cube", &now, x as f64 + 1.0)).unwrap();
    }
    assert_eq!(build.versions.len(), MOST_VERSIONS);
    build.versions.iter_mut().for_each(|version| version.file.size = LARGEST_VERSIONS);
    build.forget_versions();
    assert_eq!(build.versions.len(), 1);
    assert_eq!(build.versions[0].led_to, now["stamp"]);
}

#[test]
fn a_build_that_is_being_saved_is_looked_at_again() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let half = || fs::write(bench.folder.0.join("half"), "").unwrap();
    half();
    let open = Answers::answer(&mut build, json!({"ask": "open"})).unwrap();
    let now = build.answer(&moved("Cube", &open, 7.0)).unwrap();
    // Also what is shown after a change was taken back.
    half();
    let now = Answers::answer(&mut build, json!({"ask": "undo", "stamp": now["stamp"]})).unwrap();
    assert!(same(&now["objects"][0]["location"], &json!([0, 0, 1])), "{now}");
    assert!(now["say"].is_null(), "{now}");
}

#[test]
fn what_is_missing_or_broken_is_said() {
    let bench = Bench::new();
    fs::write(bench.path(), "no build").unwrap();
    assert!(bench.build().answer(&Ask::Open).unwrap_err().starts_with("File format is not supported"));
    let none = Build::new(Path::new("/nowhere/ba"), &bench.path()).answer(&Ask::Open);
    assert!(none.unwrap_err().contains("isn't installed"));
}

/// The page is tested against the same exchanges, in `web/builds/builds.test.js`.
#[test]
fn a_build_answers_as_the_page_expects() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let example: Value = serde_json::from_str(include_str!("../../web/builds/example.json")).unwrap();
    for state in example["states"].as_array().unwrap() {
        let wanted = &state["answers"][0];
        let mut answer = build.answer(&serde_json::from_value(wanted["ask"].clone()).unwrap()).unwrap();
        // The example counts what the file is, and the build looks at its time.
        let stamp = std::mem::replace(&mut answer["stamp"], wanted["answer"]["stamp"].clone());
        assert_eq!(answer, wanted["answer"]);
        if !state["change"].is_null() {
            let mut change = state["change"].clone();
            change["stamp"] = stamp;
            build.answer(&serde_json::from_value(change).unwrap()).unwrap();
        }
    }
}

/// An agent that saves right after the user, before anything else happens, isn't taken for the user.
#[test]
fn an_agent_that_is_as_fast_is_not_overlooked() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let theirs = r#"[{"name": "Theirs", "type": "LIGHT", "location": [0, 0, 0], "rotation_euler": [0, 0, 0],
        "scale": [1, 1, 1], "hide_render": false}]"#;
    // Writes as soon as the file is another one than before, as a program that watches it could.
    let path = bench.path();
    for round in 0..8 {
        let open = build.answer(&Ask::Open).unwrap();
        let first = open["objects"][0]["name"].as_str().unwrap().to_owned();
        let (mut mine, stamp) = change(&first, &open["stamp"]);
        mine.name = Some(format!("Mine {round}"));
        let before = super::stamp(&path).unwrap();
        let ready = bench.folder.0.join("ready");
        fs::write(&ready, theirs).unwrap();
        std::thread::scope(|scope| {
            scope.spawn(|| {
                while super::stamp(&path).unwrap() == before {
                    std::hint::spin_loop();
                }
                fs::rename(&ready, &path).unwrap();
            });
            // It may see the other one's file already, so whether it is refused is a matter of luck.
            let _ = build.answer(&Ask::Change { change: mine, stamp });
        });
        assert_eq!(build.answer(&Ask::Open).unwrap()["objects"][0]["name"], "Theirs");
    }
}

#[test]
fn a_change_that_breaks_in_the_middle_leaves_nothing_behind() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let open = build.answer(&Ask::Open).unwrap();
    fs::write(bench.folder.0.join("breaks"), "").unwrap();
    let (mut mine, stamp) = change("Cube", &open["stamp"]);
    mine.location = Some([Some(5.0), None, None]);
    assert!(build.answer(&Ask::Change { change: mine, stamp }).unwrap_err().contains("in the middle"));
    // Neither on the screen nor in the file, also not with the next change.
    assert_eq!(build.answer(&Ask::Open).unwrap()["objects"][0]["name"], "Cube");
}

#[test]
fn a_program_that_is_left_behind_is_not_waited_for() {
    let bench = Bench::new();
    fs::write(bench.folder.0.join("lingers"), "").unwrap();
    let start = Instant::now();
    bench.build().run("session.reset", &[]).unwrap();
    assert!(start.elapsed() < Duration::from_secs(5), "{:?}", start.elapsed());
}

/// What the agent does to the file, and whether the user's changes are lost by it.
#[test]
fn a_build_that_is_saved_over_the_users_changes_is_noticed() {
    type Does = fn(&mut Value);
    let cases: [(&str, Does, bool); 5] = [
        (
            "saves the older one with a change of its own",
            |all| {
                all[0] = json!({"name": "Cube", "type": "MESH", "location": [0, 0, 1], "rotation_euler": [0, 0, 0],
                "scale": [1, 1, 1], "hide_render": false});
                all[1]["name"] = json!("Moon");
            },
            true,
        ),
        ("puts only the place back", |all| all[0]["location"] = json!([0, 0, 1]), true),
        ("changes something else", |all| all[1]["name"] = json!("Moon"), false),
        ("moves it on", |all| all[0]["location"] = json!([9, 9, 9]), false),
        ("takes it away", |all| drop(all.as_array_mut().unwrap().remove(0)), false),
    ];
    for (what, does, lost) in cases {
        let bench = Bench::new();
        let mut build = bench.build();
        build.create().unwrap();
        let open = build.answer(&Ask::Open).unwrap();
        let (mut mine, stamp) = change("Cube", &open["stamp"]);
        (mine.name, mine.location) = (Some("Plinth".into()), Some([None, None, Some(3.5)]));
        build.answer(&Ask::Change { change: mine, stamp }).unwrap();
        assert_eq!(build.answer(&Ask::Open).unwrap()["say"], Value::Null, "{what}");
        let mine = fs::read(bench.path()).unwrap();
        let mut all: Value = serde_json::from_slice(&mine).unwrap();
        does(&mut all);
        fs::write(bench.path(), all.to_string()).unwrap();
        let said = build.answer(&Ask::Open).unwrap()["say"].clone();
        let kept = fs::read(bench.path().with_file_name("a (yours).blend")).ok();
        if lost {
            assert!(said.as_str().unwrap().contains("a (yours).blend"), "{what}: {said}");
            assert_eq!(kept, Some(mine), "{what}");
        } else {
            assert_eq!((said, kept), (Value::Null, None), "{what}");
        }
        // It is said once.
        assert_eq!(build.answer(&Ask::Open).unwrap()["say"], Value::Null);
    }
}

#[cfg(unix)]
#[test]
fn a_copy_of_the_users_build_is_for_them_alone() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new().unwrap();
    assert_eq!(std::fs::metadata(&folder.0).unwrap().permissions().mode() & 0o777, 0o700);
}

/// With this switch, nothing that a build carries runs. Without it, that is up to Baku.
#[test]
fn every_time_a_build_is_opened_its_scripts_are_turned_off() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let open = build.answer(&Ask::Open).unwrap();
    build.answer(&picture(Light::Own)).unwrap();
    let (mut mine, stamp) = change("Cube", &open["stamp"]);
    mine.name = Some("Plinth".into());
    build.answer(&Ask::Change { change: mine, stamp }).unwrap();
    // An agent saves it, and then Baku ends.
    let theirs = fs::read_to_string(bench.path()).unwrap().replace("Sun", "Moon");
    fs::write(bench.path(), theirs).unwrap();
    build.answer(&picture(Light::Plain)).unwrap();
    fs::remove_file(bench.folder.0.join(&build.session)).unwrap();
    build.answer(&Ask::Open).unwrap();
    drop(build);
    let calls = bench.calls();
    let opened: Vec<_> = calls.iter().filter(|(command, _)| command == "session.open").collect();
    assert_eq!(opened.len(), 3);
    assert!(opened.iter().all(|(_, given)| given["run_scripts"] == "false"), "{opened:?}");
    // Nothing else that could bring in a file is asked for. A new command has to be looked at before it is added here.
    let known = [
        "render.frame",
        "scene.inspect",
        "script.run",
        "session.info",
        "session.open",
        "session.reset",
        "session.save",
        "session.shutdown",
    ];
    for (command, given) in &calls {
        assert!(known.contains(&&**command), "{command}");
        assert!(command == "session.open" || given["run_scripts"].is_null(), "{command} {given}");
    }
}

#[test]
fn a_baku_that_was_not_checked_is_said_once() {
    let bench = Bench::new();
    fs::write(bench.folder.0.join("version"), "0.8.0").unwrap();
    let mut build = bench.build();
    build.create().unwrap();
    let said = build.answer(&Ask::Open).unwrap()["say"].clone();
    assert!(["Baku 0.8.0", "only with 0.7.5"].iter().all(|part| said.as_str().unwrap().contains(part)), "{said}");
    assert_eq!(build.answer(&Ask::Open).unwrap()["say"], Value::Null);
}

/// With the real Baku: `PROJECTILE_BAKU=/path/to/ba cargo test -p editors --lib real_baku -- --ignored`.
#[test]
#[ignore = "needs Baku, which isn't part of this repository"]
fn a_session_that_the_real_baku_ended_is_opened_again() {
    let folder = Folder::new().unwrap();
    let program = PathBuf::from(std::env::var_os("PROJECTILE_BAKU").expect("PROJECTILE_BAKU names Baku"));
    let home = folder.0.join("Żółty dom");
    fs::create_dir(&home).unwrap();
    let mut build = Build::new(&program, &home.join("krzesło.blend"));
    build.home = Some(folder.0.join("cache"));
    build.create().unwrap();
    let names = |answer: &Value| -> Vec<String> {
        let all = answer["objects"].as_array().unwrap().iter();
        all.map(|one| one["name"].as_str().unwrap().to_owned()).collect()
    };
    let open = build.answer(&Ask::Open).unwrap();
    let (mut mine, stamp) = change("Cube", &open["stamp"]);
    mine.location = Some([Some(7.0), None, None]);
    let after = build.answer(&Ask::Change { change: mine, stamp }).unwrap();
    let before = names(&after);
    assert_eq!(after["say"], Value::Null, "it is the version that was checked");

    build.run("session.shutdown", &[]).unwrap();
    let (mut mine, stamp) = change("Cube", &after["stamp"]);
    mine.location = Some([None, Some(5.0), None]);
    build.answer(&Ask::Change { change: mine, stamp }).unwrap();
    let now = build.answer(&Ask::Open).unwrap();
    assert_eq!(names(&now), before);
    let cube = now["objects"].as_array().unwrap().iter().find(|one| one["name"] == "Cube").unwrap();
    assert_eq!(cube["location"], json!([7.0, 5.0, 1.0]));

    build.run("session.shutdown", &[]).unwrap();
    assert!(build.answer(&picture(Light::Plain)).unwrap()["picture"].is_string());
    let undone = build.answer(&Ask::Undo { stamp: now["stamp"].as_str().unwrap().to_owned() }).unwrap();
    assert_eq!(names(&undone), before);
    let cube = undone["objects"].as_array().unwrap().iter().find(|one| one["name"] == "Cube").unwrap();
    assert_eq!(cube["location"], json!([7.0, 0.0, 1.0]));

    // What Baku rounds or turns isn't taken for another scene.
    let mut now = undone;
    for number in [0.123_456_789, -7.654_321, 123_456.789, 1e-7] {
        for object in ["Cube", "Sun"] {
            let (mut mine, stamp) = change(object, &now["stamp"]);
            mine.location = Some([Some(number), Some(-number), None]);
            mine.rotation = Some([None, Some(number), Some(number / 3.0)]);
            mine.scale = Some([Some(number), None, None]);
            now = build.answer(&Ask::Change { change: mine, stamp }).unwrap_or_else(|why| panic!("{number}: {why}"));
        }
    }
    let (mut gone, stamp) = change("Sun", &now["stamp"]);
    gone.remove = true;
    assert_eq!(names(&build.answer(&Ask::Change { change: gone, stamp }).unwrap()), ["Cube"]);
}

/// With the real Baku, as above. Another way of turning would switch off what holds the first one, without a word.
#[test]
#[ignore = "needs Baku, which isn't part of this repository"]
fn a_turn_that_the_real_baku_animates_is_held() {
    let folder = Folder::new().unwrap();
    let program = PathBuf::from(std::env::var_os("PROJECTILE_BAKU").expect("PROJECTILE_BAKU names Baku"));
    let mut build = Build::new(&program, &folder.0.join("a.blend"));
    build.home = Some(folder.0.join("cache"));
    let make = "const cube = (name, mode) => { bpy.ops.mesh.primitive_cube_add(); C.object.name = name;
C.object.rotation_mode = mode; return C.object; };
cube('Keys', 'QUATERNION').keyframe_insert('rotation_quaternion');
cube('Driver', 'QUATERNION').driver_add('rotation_quaternion', 1).driver.expression = '0.5';
cube('Axis', 'AXIS_ANGLE').keyframe_insert('rotation_axis_angle');
cube('Order', 'ZYX').keyframe_insert('rotation_euler');
for (const mode of ['QUATERNION', 'AXIS_ANGLE', 'ZYX', 'XYZ']) cube('Free ' + mode, mode); null;";
    build.run("session.reset", &[]).unwrap();
    build.run("script.run", &["--code", make]).unwrap();
    build.run("session.save", &["--path", &build.path.to_string_lossy(), "--copy", "true"]).unwrap();
    let mut now = build.answer(&Ask::Open).unwrap();
    for one in now["objects"].as_array().unwrap().clone() {
        let name = one["name"].as_str().unwrap();
        let (mut mine, stamp) = change(name, &now["stamp"]);
        mine.rotation = Some([None, None, Some(0.5)]);
        match build.answer(&Ask::Change { change: mine, stamp }) {
            Ok(after) => {
                assert!(name.starts_with("Free"), "{name}");
                now = after;
            }
            Err(why) => assert!(why == HELD && !name.starts_with("Free"), "{name}: {why}"),
        }
    }
}

#[test]
fn a_cache_that_is_emptied_meanwhile_is_made_anew() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    let open = build.answer(&Ask::Open).unwrap();
    build.answer(&moved("Cube", &open, 1.0)).unwrap();
    fs::remove_dir_all(bench.folder.0.join("cache")).unwrap();
    let now = build.answer(&Ask::Open).unwrap();
    assert_eq!(now["undo"], false, "it went with the cache");
    let after = build.answer(&moved("Cube", &now, 2.0)).unwrap();
    let undone = build.answer(&Ask::Undo { stamp: after["stamp"].as_str().unwrap().to_owned() }).unwrap();
    assert_eq!((&undone["undo"], &undone["objects"][0]["location"][0]), (&json!(false), &json!(1.0)));
}
