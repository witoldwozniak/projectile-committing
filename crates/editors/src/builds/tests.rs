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
        Build::new(&self.folder.0.join("ba"), &self.path())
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

#[test]
fn a_session_that_was_lost_is_opened_again() {
    let bench = Bench::new();
    let mut build = bench.build();
    build.create().unwrap();
    build.answer(&Ask::Open).unwrap();
    fs::remove_file(bench.folder.0.join(&build.session)).unwrap();
    // Baku started anew has a file without a name.
    build
        .run(
            "session.open",
            &["--path", &{
                let other = bench.folder.0.join("other.blend");
                fs::write(&other, "[]").unwrap();
                other.to_string_lossy().into_owned()
            }],
        )
        .unwrap();
    assert_eq!(build.answer(&Ask::Open).unwrap()["objects"].as_array().unwrap().len(), 2);
}

#[test]
fn what_is_missing_or_broken_is_said() {
    let bench = Bench::new();
    fs::write(bench.path(), "no build").unwrap();
    assert_eq!(bench.build().answer(&Ask::Open).unwrap_err(), "this is no build");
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
