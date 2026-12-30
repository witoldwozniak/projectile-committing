//! 3D Builds: Blender files, which an agent makes with Baku and the display shows as pictures. Baku
//! (https://github.com/anomalyco/baku) is GPL and a program of its own. It is only called here, by its command `ba`, and
//! nothing of it is in this app.
//!
//! A file that is shown is open in a session of Baku that belongs to the display, apart from those of agents. Turning the
//! model asks for a new picture from another place. What the user changes, the name, place, turn and size of an object
//! or that it goes, is done in that session and saved, unless somebody else has saved the file meanwhile.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::time::{Duration, Instant};

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::replace::{read_whole, real, replace, stamp};
use crate::{Answers, Asset, Editor};

mod versions;

use versions::{Kept, Versions};

const PAGE: &[Asset] = include!("../web/builds/dist/assets.rs");

pub struct Builds;

impl Editor for Builds {
    fn name(&self) -> &'static str {
        "3D build"
    }
    fn kind(&self) -> look::Kind {
        look::Kind::Build
    }
    fn endings(&self) -> &'static [&'static str] {
        &[".blend"]
    }
    /// It isn't text: Baku makes it ([`Answers::create`]).
    fn blank(&self) -> String {
        String::new()
    }
    fn is_made_by_a_program(&self) -> bool {
        true
    }
    fn about(&self) -> &'static str {
        "A Blender file, which you make and change with Baku, in a session of your own. The user sees what you have saved, and \
         can rename, move, turn, resize and remove objects, so give them names that say what they are. Open the file again \
         before you change it: saving an older one takes the user's changes away."
    }
    fn check(&self, _: &str) -> Result<(), String> {
        Err("a build isn't text.".to_owned())
    }
    fn merge(&self, _: &str, _: &str, _: &str) -> Result<String, String> {
        Err("a build isn't text.".to_owned())
    }
    fn page(&self) -> Option<&'static [Asset]> {
        Some(PAGE)
    }
    fn answers(&self, path: &Path) -> Option<Box<dyn Answers>> {
        // Another one than the installed Baku is for tests.
        let program = std::env::var_os("PROJECTILE_BAKU").map_or_else(|| PathBuf::from("ba"), PathBuf::from);
        Some(Box::new(Build::new(&program, path)))
    }
}

impl Answers for Build {
    fn create(&mut self) -> Result<(), String> {
        Build::create(self)
    }
    fn answer(&mut self, ask: Value) -> Result<Value, String> {
        let ask = serde_json::from_value(ask).map_err(|odd| odd.to_string())?;
        match ask {
            Ask::Open | Ask::Picture { .. } => read_whole(&self.path.clone(), || Build::answer(self, &ask)),
            // What is changed is what the user saw, or nothing.
            Ask::Change { .. } | Ask::Undo { .. } => Build::answer(self, &ask),
        }
    }
}

/// The version of Baku that was shown to run nothing that a build carries: see "Baku" in README.md. Another one may.
const CHECKED: &str = "0.7.5";
/// A picture without a graphics card takes seconds. Beyond this, something hangs.
const LONGEST: Duration = Duration::from_secs(120);
/// The most points on one side of a picture.
const LARGEST: u32 = 2048;
/// How finely a picture without a graphics card is drawn.
const SAMPLES: &str = "8";

/// How many versions are kept to go back to, and how large all of them may be together.
const MOST_VERSIONS: usize = 10;
const LARGEST_VERSIONS: u64 = 1 << 30;
/// The numbers that say how an object stands, as the page has them and as Baku does.
const PLACED: [&str; 3] = ["location", "rotation", "scale"];
const PLACED_THERE: [&str; 3] = ["location", "rotation_euler", "scale"];
/// Why something is tried again, and refused when that doesn't help.
const OTHER: &str = "Baku has another scene open than this build, so nothing was changed.";
/// Why an object can't be changed that something else in the build has a hold on.
const HELD: &str = "Something else in this build, such as an animation or a driver, says where this object is, so it wasn't changed. \
                    Ask the agent to change it.";

/// What a new build holds.
const FIRST: &str = "bpy.ops.mesh.primitive_cube_add({size: 2, location: [0, 0, 1]});
C.object.name = 'Cube';
bpy.ops.object.light_add({type: 'SUN', location: [4, -4, 6], rotation: [0.7, 0.3, 0.6]});
C.object.data.energy = 3;";

/// How an object stands: `at`, with the turn around X, Y and Z, whichever way the object itself says it. Imported models
/// often use quaternions, and then `rotation_euler` is some number that doesn't count.
const STANDS: &str = r"
const times = ([a, b, c, d], [w, x, y, z]) =>
  [a * w - b * x - c * y - d * z, a * x + b * w + c * z - d * y, a * y - b * z + c * w + d * x, a * z + b * y - c * x + d * w];
const turned = (object) => {
  const mode = object.rotation_mode;
  if (mode === 'XYZ') return [...object.rotation_euler];
  let q;
  if (mode === 'QUATERNION') q = [...object.rotation_quaternion];
  else if (mode === 'AXIS_ANGLE') {
    const [angle, ...axis] = object.rotation_axis_angle;
    const long = Math.hypot(...axis);
    q = long ? [Math.cos(angle / 2), ...axis.map((one) => (one / long) * Math.sin(angle / 2))] : [1, 0, 0, 0];
  } else {
    q = [1, 0, 0, 0];
    for (const letter of mode) {
      const axis = 'XYZ'.indexOf(letter);
      const one = [Math.cos(object.rotation_euler[axis] / 2), 0, 0, 0];
      one[axis + 1] = Math.sin(object.rotation_euler[axis] / 2);
      q = times(one, q);
    }
  }
  const long = Math.hypot(...q);
  if (!long) return [0, 0, 0];
  const [w, x, y, z] = q.map((one) => one / long);
  const up = 2 * (w * y - z * x);
  // Looking straight up or down, a turn around X and one around Z are the same.
  if (Math.abs(up) > 0.9999999) return [2 * Math.atan2(x, w), Math.sign(up) * Math.PI / 2, 0];
  return [Math.atan2(2 * (w * x + y * z), 1 - 2 * (x * x + y * y)), Math.asin(up),
    Math.atan2(2 * (w * z + x * y), 1 - 2 * (y * y + z * z))];
};
const at = (object) => ({ location: [...object.location], rotation: turned(object), scale: [...object.scale] });
";

/// What animations and drivers make of the objects at this moment. A file can have something older.
const SETTLE: &str = "C.scene.frame_set(C.scene.frame_current);\n";

/// The turns of the objects for which `rotation_euler` doesn't say it.
const TURNS: &str =
    "C.scene.objects.filter((one) => one.rotation_mode !== 'XYZ').map((one) => [one.name, turned(one)]);";

/// Carries out a [`Change`], which stands before it as `change`. `was` is where the object stood when it was last read.
/// Returns where it stands now, or `null` when it is gone. When it throws, Baku takes everything back.
const CHANGE: &str = r"
const object = D.objects.get(change.object);
if (!object) throw new Error('This object is not there any more.');
const parts = ['location', 'rotation', 'scale'];
const near = (a, b, by) => Math.abs(a - b) <= by * Math.max(1, Math.abs(a));
const before = at(object);
if (!was || !parts.every((part) => before[part].every((one, axis) => near(one, was[part][axis], 2e-5)))) throw new Error(OTHER);
let now = null;
if (change.remove) D.objects.remove(object);
else {
  const put = (part) => before[part].map((one, axis) => change[part][axis] ?? one);
  try {
    if (change.name) object.name = change.name;
    if (change.location) object.location = put('location');
    if (change.scale) object.scale = put('scale');
    if (change.rotation) {
      if (object.rotation_mode !== 'XYZ') {
        // What turns the object now would stop counting without a word. So its own turn is tried first.
        const own = { QUATERNION: 'rotation_quaternion', AXIS_ANGLE: 'rotation_axis_angle' }[object.rotation_mode] ?? 'rotation_euler';
        const other = [...object[own]].map((one) => one + 0.25);
        object[own] = other;
        C.scene.frame_set(C.scene.frame_current);
        if (![...object[own]].every((one, axis) => near(other[axis], one, 1e-4))) throw new Error(HELD);
      }
      object.rotation_mode = 'XYZ';
      object.rotation_euler = put('rotation');
    }
  } catch (odd) {
    throw / is driven on /.test(odd.message) ? new Error(HELD) : odd;
  }
  C.scene.frame_set(C.scene.frame_current);
  now = at(object);
  const stays = (part) => change[part].every((one, axis) => one === null || near(one, now[part][axis], 1e-4));
  if (!parts.every((part) => !change[part] || stays(part))) throw new Error(HELD);
}
now;
";

/// Where the picture is taken from.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub location: [f64; 3],
    pub target: [f64; 3],
    pub up: [f64; 3],
    /// How much is seen from top to bottom, in degrees.
    pub fov_v: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light {
    /// Plain shapes with a light of the picture's own.
    Plain,
    /// The build's own lights and materials.
    Own,
}

/// What the user changes about one object. What isn't there stays, also one of the three numbers of a place: the next can
/// be changed before this one is saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Change {
    pub object: String,
    pub name: Option<String>,
    pub location: Option<[Option<f64>; 3]>,
    /// Around X, Y and Z, in radians.
    pub rotation: Option<[Option<f64>; 3]>,
    pub scale: Option<[Option<f64>; 3]>,
    pub remove: bool,
}

/// What the page can ask for.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(tag = "ask", rename_all = "snake_case")]
pub enum Ask {
    /// Which objects there are, and where.
    Open,
    Picture {
        view: View,
        light: Light,
        width: u32,
        height: u32,
    },
    /// `stamp` is the one that came with the objects.
    Change {
        change: Change,
        stamp: String,
    },
    /// Takes the user's last change back.
    Undo {
        stamp: String,
    },
}

/// A build that is shown.
pub struct Build {
    program: PathBuf,
    session: String,
    path: PathBuf,
    /// The file as the session has it. `None`: it isn't open there.
    stamp: Option<String>,
    /// Baku has no graphics card.
    slow: bool,
    /// Baku's version, and whether the user has heard that it isn't the one that was checked.
    version: String,
    warned: bool,
    /// The objects as they were last seen, and the stamp of the file that has them.
    known: Vec<Value>,
    known_at: String,
    /// How many more there are than Baku listed, and whether the user has heard that.
    missing: u64,
    told: bool,
    touched: Vec<Touched>,
    /// The file as the user last left it.
    mine: Option<Kept>,
    /// The file as it was before each of the user's last changes.
    versions: Vec<Version>,
    /// Where they are, from the first change on, and where that is made.
    store: Option<Versions>,
    home: Option<PathBuf>,
}

struct Version {
    file: Kept,
    touched: Vec<Touched>,
    /// Its stamp, and that of the file that the change made of it.
    from: String,
    led_to: String,
}

/// Whether both are lists of the same numbers. Baku keeps them with fewer digits than it is given.
fn same(a: &Value, b: &Value) -> bool {
    let numbers = |value: &Value| value.as_array().into_iter().flatten().filter_map(Value::as_f64).collect::<Vec<_>>();
    let (a, b) = (numbers(a), numbers(b));
    a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= 1e-5 * a.abs().max(1.0))
}

fn is_same_thing(a: &Value, b: &Value) -> bool {
    a["name"] == b["name"] && a["type"] == b["type"]
}

/// Whether both have the same objects, wherever those stand: an object can follow another one.
fn same_things(a: &[Value], b: &[Value]) -> bool {
    a.len() == b.len() && a.iter().all(|one| b.iter().any(|other| is_same_thing(one, other)))
}

/// An object that the user changed: what it was before the first change, and is since the last. `None`: it was removed.
#[derive(Clone)]
struct Touched {
    before: Value,
    after: Option<Value>,
}

impl Touched {
    /// Whether `now` has what was before in place of what the user made of it. Then somebody saved a build that they had
    /// opened before that. Anything else was done on purpose.
    fn is_lost(&self, now: &[Value]) -> bool {
        let named = |wanted: &Value| now.iter().find(|one| one["name"] == wanted["name"]);
        let Some(after) = &self.after else { return named(&self.before).is_some() };
        let Some(one) = named(after) else {
            return after["name"] != self.before["name"] && named(&self.before).is_some();
        };
        PLACED.iter().any(|part| !same(&self.before[part], &after[part]) && same(&self.before[part], &one[part]))
    }
}

impl Build {
    /// `program` is Baku's command, `ba` when it is installed. Nothing is asked of it yet.
    pub fn new(program: &Path, path: &Path) -> Build {
        let path = real(path);
        let sum = path.as_os_str().as_encoded_bytes().iter();
        let sum =
            sum.fold(0xcbf2_9ce4_8422_2325_u64, |sum, byte| (sum ^ u64::from(*byte)).wrapping_mul(0x0100_0000_01b3));
        let session = format!("projectile-{}-{sum:x}", std::process::id());
        Build {
            program: program.to_owned(),
            session,
            path,
            stamp: None,
            slow: false,
            version: String::new(),
            warned: false,
            known: Vec::new(),
            known_at: String::new(),
            missing: 0,
            told: false,
            touched: Vec::new(),
            mine: None,
            versions: Vec::new(),
            store: None,
            home: versions::home(),
        }
    }

    /// Makes a new file with a cube and a light. One that is there already stays as it is.
    pub fn create(&mut self) -> Result<(), String> {
        if self.path.exists() {
            return Ok(());
        }
        self.run("session.reset", &[])?;
        self.run("script.run", &["--code", FIRST])?;
        replace(&self.path, None, |beside| {
            self.run("session.save", &["--path", &beside.to_string_lossy(), "--copy", "true"]).map(drop)
        })
        .map(drop)
    }

    /// Answers the page. A picture can take seconds, so it is not for the thread that draws.
    pub fn answer(&mut self, ask: &Ask) -> Result<Value, String> {
        // A session ends by itself when Baku stops, so whether it is still there shows only when it is asked.
        let first = self.try_answer(ask);
        if first.as_ref().is_err_and(|(lost, _)| *lost) {
            self.stamp = None;
            return self.try_answer(ask).map_err(|(lost, why)| match ask {
                // It didn't help, so what the user did would be gone with the page.
                Ask::Change { change, .. } if lost => format!("{why} {}", self.keep_words(change)),
                _ => why,
            });
        }
        first.map_err(|(_, why)| why)
    }

    fn try_answer(&mut self, ask: &Ask) -> Result<Value, (bool, String)> {
        let fresh = |why: String| (false, why);
        let now = stamp(&self.path).map_err(fresh)?;
        if let Ask::Change { stamp, .. } | Ask::Undo { stamp } = ask
            && *stamp != now
        {
            return Err(fresh(
                "Somebody else saved this build meanwhile. Look at it as it is now, and try again.".into(),
            ));
        }
        if let Ask::Undo { .. } = ask {
            self.undo(&now).map_err(fresh)?;
            // It is done, whatever comes of looking at it.
            let shown = read_whole(&self.path.clone(), || self.answer(&Ask::Open));
            return shown
                .map_err(|why| fresh(format!("Your last change was taken back, but the build can't be shown: {why}")));
        }
        if self.stamp.as_ref() != Some(&now) {
            // What the file carries never runs: no scripts, and no drivers in Python.
            self.run("session.open", &["--path", &self.path.to_string_lossy(), "--run_scripts", "false"])
                .map_err(fresh)?;
            self.run("script.run", &["--code", SETTLE]).map_err(fresh)?;
            let about = self.still_open().map_err(|why| (true, why))?;
            self.version = about["build"]["version"].as_str().unwrap_or("in an unknown version").to_owned();
            let objects = self.objects()?;
            if self.known_at != now {
                (self.known, self.known_at) = (objects, now.clone());
            } else if !same_things(&objects, &self.known) {
                // The same file has the same objects as the last time.
                return Err((true, OTHER.into()));
            }
            self.stamp = Some(now.clone());
        }
        match ask {
            Ask::Open => {
                let objects = self.objects()?;
                if !same_things(&objects, &self.known) {
                    return Err((true, OTHER.into()));
                }
                self.known = objects;
                let mut answer = self.shown(&now);
                let said: Vec<_> = [self.rescue(), self.warn(), self.tell_missing()].into_iter().flatten().collect();
                if !said.is_empty() {
                    answer["say"] = json!(said.join(" "));
                }
                Ok(answer)
            }
            Ask::Picture { view, light, width, height } => self.picture(view, *light, (*width, *height), &now),
            Ask::Change { change, .. } => match self.change(change, &now) {
                Ok(new) => Ok(self.shown(&new)),
                Err(why) => {
                    // Nothing was written. A session that ended meanwhile can be opened again for another try.
                    let lost = why == OTHER || self.still_open().is_err();
                    // The session may have what the file hasn't, so the file is opened anew.
                    self.stamp = None;
                    Err((lost, why))
                }
            },
            Ask::Undo { .. } => unreachable!("it was done above"),
        }
    }

    /// What the page gets about the file with the stamp `stamp`, whose objects are known.
    fn shown(&self, stamp: &str) -> Value {
        let undo = self.versions.last().is_some_and(|version| version.led_to == stamp && version.file.path.exists());
        json!({ "objects": self.known, "stamp": stamp, "undo": undo })
    }

    /// Changes the file with the stamp `now`, and returns its new one. When this fails, the file is as it was.
    ///
    /// The session has to have this file and no other scene, which is looked at in two ways: what it says is open, and
    /// whether the objects are those that were read from the file.
    fn change(&mut self, change: &Change, now: &str) -> Result<String, String> {
        let before = self.objects().map_err(|(_, why)| why)?;
        if self.missing > 0 {
            return Err(
                "Baku doesn't list all objects of this build, so a change can't be checked. Ask the agent to make it."
                    .into(),
            );
        }
        if !same_things(&before, &self.known) {
            return Err(OTHER.into());
        }
        // JSON is JavaScript too, so no text of the user can become a part of the program.
        let was = self.known.iter().find(|one| one["name"] == *change.object);
        let words = json!([change, was, OTHER, HELD]);
        let stands = self.script(&format!("const [change, was, OTHER, HELD] = {words};\n{STANDS}{CHANGE}"))?;
        let version = self.version(now)?;
        let others: Vec<_> = before.iter().filter(|one| one["name"] != *change.object).cloned().collect();
        let mut after = Vec::new();
        let path = self.path.clone();
        let new = replace(&path, Some(now), |beside| {
            self.run("session.save", &["--path", &beside.to_string_lossy(), "--copy", "true"])?;
            after = self.objects().map_err(|(_, why)| why)?;
            // Everything else is still there, nothing came, and what was changed stands where the script left it.
            let mut rest = after.clone();
            let all_there = others.iter().all(|other| {
                let at = rest.iter().position(|one| is_same_thing(one, other));
                at.map(|at| rest.remove(at)).is_some()
            });
            let as_asked = match (&rest[..], change.remove) {
                ([], true) => true,
                ([now], false) => PLACED.iter().all(|part| same(&stands[part], &now[part])),
                _ => false,
            };
            if all_there && as_asked { Ok(()) } else { Err(OTHER.into()) }
        })?;
        (self.stamp, self.known_at) = (Some(new.clone()), new.clone());
        self.versions.push(Version { led_to: new.clone(), ..version });
        self.forget_versions();
        self.remember(change, after);
        Ok(new)
    }

    /// The file with the stamp `now`, kept for [`Self::undo`].
    fn version(&mut self, now: &str) -> Result<Version, String> {
        let odd = |why: String| format!("The build as it is now couldn't be kept, so nothing was changed: {why}");
        let size = std::fs::metadata(&self.path).map_err(|error| odd(error.to_string()))?.len();
        // Somebody can empty the cache meanwhile, and then the versions are gone too.
        if self.store.as_ref().is_none_or(|store| !store.is_there()) {
            self.versions.clear();
            let home = self.home.as_ref().ok_or_else(|| odd("there is no home folder.".to_owned()))?;
            self.store = Some(Versions::new(home).map_err(odd)?);
        }
        let store = self.store.as_ref().expect("it was just made");
        while !store.has_room(size).map_err(odd)? {
            if self.versions.is_empty() {
                return Err(odd("there isn't enough room on the disk.".to_owned()));
            }
            self.versions.remove(0);
        }
        let file = store.keep(&self.path).map_err(odd)?;
        if stamp(&self.path)? != now {
            return Err("Somebody else changed this file meanwhile, so your change was left out.".to_owned());
        }
        Ok(Version { file, touched: self.touched.clone(), from: now.to_owned(), led_to: String::new() })
    }

    /// Lets go of the oldest when there are many or large ones. The last one always stays.
    fn forget_versions(&mut self) {
        let size = |all: &[Version]| all.iter().map(|one| one.file.size).sum::<u64>();
        while self.versions.len() > 1
            && (self.versions.len() > MOST_VERSIONS || size(&self.versions) > LARGEST_VERSIONS)
        {
            self.versions.remove(0);
        }
    }

    /// Puts the file back as it was before the user's last change, unless somebody saved it since.
    fn undo(&mut self, now: &str) -> Result<(), String> {
        let last = self.versions.last().filter(|version| version.led_to == now);
        let last = last.ok_or("There is nothing of yours to undo in this build as it is now.")?;
        let new = replace(&self.path, Some(now), |beside| {
            std::fs::copy(&last.file.path, beside).map(drop).map_err(|error| error.to_string())
        })?;
        let last = self.versions.pop().expect("it was there");
        (self.touched, self.stamp) = (last.touched, None);
        self.mine = self.copied();
        // The one before that may have led to the file which is there again. If somebody saved it between the two, going
        // back further would take that away.
        match self.versions.last_mut().filter(|earlier| earlier.led_to == last.from) {
            Some(earlier) => earlier.led_to = new,
            None => self.versions.clear(),
        }
        Ok(())
    }

    /// The user's `change` was saved, and led to `objects`.
    fn remember(&mut self, change: &Change, objects: Vec<Value>) {
        let before = self.known.iter().find(|one| one["name"] == *change.object).cloned();
        self.known = objects;
        let name = change.name.as_ref().unwrap_or(&change.object);
        let after = self.known.iter().find(|one| one["name"] == **name).cloned();
        let again =
            |touched: &&mut Touched| touched.after.as_ref().is_some_and(|after| after["name"] == *change.object);
        match (self.touched.iter_mut().find(again), before) {
            (Some(touched), _) => touched.after = after,
            (None, Some(before)) => self.touched.push(Touched { before, after }),
            (None, None) => {}
        }
        self.mine = self.copied();
    }

    /// The file as it is now. Without a copy there is nothing to rescue, and the change itself is saved.
    fn copied(&self) -> Option<Kept> {
        self.store.as_ref()?.keep(&self.path).ok()
    }

    /// Keeps the user's build beside the file when somebody saved one without their changes. Returns what to say.
    fn rescue(&mut self) -> Option<String> {
        let lost = self.touched.iter().any(|touched| touched.is_lost(&self.known));
        if !lost {
            return None;
        }
        self.touched.clear();
        let mine = self.mine.take()?;
        let written = self.beside("yours", "blend", |beside| std::fs::copy(&mine.path, beside).map(drop));
        let gone = "Somebody saved this build over your changes, probably from an older version.";
        Some(match written {
            Ok(name) => format!("{gone} Your version is kept as {name}."),
            Err(why) => format!("{gone} Your version couldn't be kept: {why}"),
        })
    }

    /// Keeps a change that couldn't be made as words beside the file. Returns what to say.
    fn keep_words(&self, change: &Change) -> String {
        let words = serde_json::to_string_pretty(change).expect("a change can be written");
        let words =
            format!("This change to {} couldn't be saved. Angles are in radians.\n{words}\n", self.path.display());
        match self.beside("your change", "txt", |beside| std::fs::write(beside, words)) {
            Ok(name) => format!("What you wanted to change is kept in {name}."),
            Err(why) => format!("What you wanted to change couldn't be kept either: {why}"),
        }
    }

    /// Makes a file beside the build, such as "chair (yours).blend", and returns its name.
    fn beside(
        &self,
        what: &str,
        ending: &str,
        write: impl FnOnce(&Path) -> std::io::Result<()>,
    ) -> Result<String, String> {
        let name = self.path.file_stem().ok_or("This file has no name.")?.to_string_lossy();
        let mut names = (1..).map(|number| match number {
            1 => format!("{name} ({what}).{ending}"),
            _ => format!("{name} ({what} {number}).{ending}"),
        });
        let free = names.find(|name| !self.path.with_file_name(name).exists()).expect("there is always another number");
        replace(&self.path.with_file_name(&free), None, |beside| write(beside).map_err(|error| error.to_string()))?;
        Ok(free)
    }

    /// What to say when the list of objects is shorter than it should be. Said once while the build is open.
    fn tell_missing(&mut self) -> Option<String> {
        if self.missing == 0 || std::mem::replace(&mut self.told, true) {
            return None;
        }
        Some(format!("{} more objects of this build aren't listed here, so it can only be looked at.", self.missing))
    }

    /// What to say about another Baku than the one that was checked. Said once while the build is open.
    fn warn(&mut self) -> Option<String> {
        if self.version == CHECKED || std::mem::replace(&mut self.warned, true) {
            return None;
        }
        Some(format!(
            "This is Baku {}. That it runs nothing hidden in a build was checked only with {CHECKED}, so open only builds \
             that you trust.",
            self.version
        ))
    }

    /// The objects that the session has, as the page gets them.
    fn objects(&mut self) -> Result<Vec<Value>, (bool, String)> {
        let turns = self.script(&format!("{STANDS}{TURNS}")).map_err(|why| (true, why))?;
        let all =
            self.run("scene.inspect", &["--detail", "true", "--include_bounds", "true"]).map_err(|why| (true, why))?;
        self.still_open().map_err(|why| (true, why))?;
        let objects =
            all["objects"].as_array().ok_or((false, "Baku didn't say which objects there are.".to_owned()))?;
        // It has never cut the list, also not with thousands. If it does one day, that has to be known.
        self.missing = all["objects_total"].as_u64().unwrap_or(0).saturating_sub(objects.len() as u64);
        let turned =
            |name: &Value| turns.as_array().into_iter().flatten().find(|turn| turn[0] == *name).map(|turn| &turn[1]);
        let objects = objects.iter().map(|one| {
            // Whoever compares them has to be able to rely on it.
            if !one["name"].is_string()
                || !one["type"].is_string()
                || PLACED_THERE.iter().any(|part| !one[part].is_array())
            {
                return Err((false, "Baku said something odd about the objects.".to_owned()));
            }
            Ok(json!({
                "name": one["name"], "type": one["type"], "location": one["location"],
                "rotation": turned(&one["name"]).unwrap_or(&one["rotation_euler"]), "scale": one["scale"],
                "bounds": one["world_bbox"], "hidden": one["hide_render"],
            }))
        });
        objects.collect()
    }

    /// Runs `code` and returns what it ends with. When that is long, Baku puts it into a file.
    fn script(&self, code: &str) -> Result<Value, String> {
        let mut said = self.run("script.run", &["--code", code])?;
        let Some(file) = said["result_file"].as_str() else { return Ok(said["result"].take()) };
        let words = std::fs::read(file).map_err(|error| format!("Baku's answer can't be read: {error}"))?;
        serde_json::from_slice(&words).map_err(|odd| format!("Baku said something odd: {odd}"))
    }

    fn picture(&mut self, view: &View, light: Light, size: (u32, u32), stamp: &str) -> Result<Value, (bool, String)> {
        let folder = Folder::new().map_err(|why| (false, why))?;
        let picture = folder.0.join("view.png");
        let view = serde_json::to_string(view).expect("a view can be written");
        let (width, height) = (size.0.clamp(16, LARGEST).to_string(), size.1.clamp(16, LARGEST).to_string());
        let path = picture.to_string_lossy().into_owned();
        let same = ["--view", &view, "--width", &width, "--height", &height, "--path", &path, "--attach", "none"];
        let quick = ["--preset", if light == Light::Plain { "workbench" } else { "eevee_fast" }];
        let slow = ["--engine", "CYCLES", "--samples", SAMPLES];
        if !self.slow {
            match self.run("render.frame", &[&same[..], &quick].concat()) {
                Ok(_) => {}
                Err(why) if why.contains("need the GPU") => self.slow = true,
                Err(why) => return Err((true, why)),
            }
        }
        if self.slow {
            self.run("render.frame", &[&same[..], &slow].concat()).map_err(|why| (true, why))?;
        }
        self.still_open().map_err(|why| (true, why))?;
        let bytes = std::fs::read(&picture).map_err(|error| (false, format!("Baku made no picture: {error}")))?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(json!({ "picture": format!("data:image/png;base64,{data}"), "slow": self.slow, "stamp": stamp }))
    }

    /// Fails when the session doesn't have the file. Sessions end by themselves, and the next call starts one with a scene of
    /// Baku's own, which must never be taken for the user's build. So this is asked after something was done, and before
    /// that is shown or saved.
    fn still_open(&self) -> Result<Value, String> {
        let about = self.run("session.info", &[])?;
        match about["filepath"].as_str() {
            Some(open) if open == self.path.to_string_lossy() => Ok(about),
            _ => Err("Baku was started again.".into()),
        }
    }

    fn run(&self, command: &str, arguments: &[&str]) -> Result<Value, String> {
        let said = self.said(command, arguments)?;
        match said["error"]["message"].as_str() {
            Some(why) => Err(why.rsplit("Error: ").next().unwrap_or(why).trim().to_owned()),
            None => Ok(said),
        }
    }

    /// What Baku answers, whether it did it or not.
    fn said(&self, command: &str, arguments: &[&str]) -> Result<Value, String> {
        let mut child = Command::new(&self.program)
            .args(["--session", &self.session, command])
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| match error.kind() {
                std::io::ErrorKind::NotFound => {
                    "3D Builds need Baku, which isn't installed. It is at https://github.com/anomalyco/baku.".to_owned()
                }
                _ => format!("Baku didn't start: {error}"),
            })?;
        // An answer comes on one of them, and an error on the other. Both are read, so that neither gets full.
        let out = Reads::start(child.stdout.take().expect("it is piped"));
        let errors = Reads::start(child.stderr.take().expect("it is piped"));
        let start = Instant::now();
        while child.try_wait().map_err(|error| error.to_string())?.is_none() {
            if start.elapsed() > LONGEST {
                child.kill().and_then(|()| child.wait()).map_err(|error| error.to_string())?;
                return Err("Baku took too long and was stopped.".into());
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        let (out, errors) = (out.end(), errors.end());
        let said = if out.trim().is_empty() { errors } else { out };
        serde_json::from_str(&said).map_err(|_| format!("Baku said something odd: {}", said.trim()))
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        if self.stamp.is_some() {
            // Nothing is lost when this fails: the session ends by itself after a while.
            let _ = self.run("session.shutdown", &[]);
        }
    }
}

/// What a program says, as it comes in.
struct Reads {
    said: Arc<Mutex<Vec<u8>>>,
    ended: mpsc::Receiver<()>,
}

impl Reads {
    fn start(mut from: impl Read + Send + 'static) -> Reads {
        let said = Arc::new(Mutex::new(Vec::new()));
        let (ends, ended) = mpsc::channel();
        let into = said.clone();
        std::thread::spawn(move || {
            let mut chunk = [0; 8192];
            while let Ok(read @ 1..) = from.read(&mut chunk) {
                into.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(&chunk[..read]);
            }
            drop(ends);
        });
        Reads { said, ended }
    }

    /// All of it, once the program has ended. One that it left behind may keep the pipe open, and isn't waited for.
    fn end(self) -> String {
        let _ = self.ended.recv_timeout(Duration::from_secs(1));
        String::from_utf8_lossy(&self.said.lock().unwrap_or_else(PoisonError::into_inner)).into_owned()
    }
}

/// A folder of the picture's own, which goes with it.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Result<Folder, String> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = format!("projectile-build-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed));
        let path = std::env::temp_dir().join(name);
        // Fails when somebody else has made it, so nobody can put a link there.
        // What is in it is the user's own, and the folder for all programs is open to everybody here.
        let mut make = std::fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        make.create(&path).map_err(|error| format!("There is no place for a picture: {error}"))?;
        Ok(Folder(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests;
