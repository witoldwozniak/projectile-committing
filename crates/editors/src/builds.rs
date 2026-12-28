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

use crate::replace::{real, replace, stamp};
use crate::{Answers, Asset, Editor};

const PAGE: &[Asset] = include!("../web/builds/dist/assets.rs");

pub struct Builds;

impl Editor for Builds {
    fn name(&self) -> &'static str {
        "3D build"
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
        Build::answer(self, &ask)
    }
}

/// A picture without a graphics card takes seconds. Beyond this, something hangs.
const LONGEST: Duration = Duration::from_secs(120);
/// The most points on one side of a picture.
const LARGEST: u32 = 2048;
/// How finely a picture without a graphics card is drawn.
const SAMPLES: &str = "8";

/// What a new build holds.
const FIRST: &str = "bpy.ops.mesh.primitive_cube_add({size: 2, location: [0, 0, 1]});
C.object.name = 'Cube';
bpy.ops.object.light_add({type: 'SUN', location: [4, -4, 6], rotation: [0.7, 0.3, 0.6]});
C.object.data.energy = 3;";

/// Carries out a [`Change`], which stands before it as `change`.
const CHANGE: &str = "const object = D.objects.get(change.object);
if (!object) throw new Error('This object is not there any more.');
if (change.remove) D.objects.remove(object);
else {
  if (change.name) object.name = change.name;
  const put = (now, new_) => now.map((one, axis) => new_[axis] ?? one);
  if (change.location) object.location = put([...object.location], change.location);
  if (change.scale) object.scale = put([...object.scale], change.scale);
  if (change.rotation) {
    object.rotation_mode = 'XYZ';
    object.rotation_euler = put([...object.rotation_euler], change.rotation);
  }
}";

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
    /// The objects as they were last seen.
    known: Vec<Value>,
    touched: Vec<Touched>,
    /// The file as the user last left it.
    mine: Option<Folder>,
}

/// An object that the user changed: what it was before the first change, and is since the last. `None`: it was removed.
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
        // Baku keeps numbers with fewer digits than it is given.
        let same = |a: &Value, b: &Value| {
            let numbers =
                |value: &Value| value.as_array().into_iter().flatten().filter_map(Value::as_f64).collect::<Vec<_>>();
            let (a, b) = (numbers(a), numbers(b));
            a.len() == b.len() && a.iter().zip(&b).all(|(a, b)| (a - b).abs() <= 1e-5 * a.abs().max(1.0))
        };
        let mut parts = ["location", "rotation", "scale"].into_iter();
        parts.any(|part| !same(&self.before[part], &after[part]) && same(&self.before[part], &one[part]))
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
            known: Vec::new(),
            touched: Vec::new(),
            mine: None,
        }
    }

    /// Makes a new file with a cube and a light. One that is there already stays as it is.
    pub fn create(&mut self) -> Result<(), String> {
        if self.path.exists() {
            return Ok(());
        }
        self.run("session.reset", &[])?;
        self.run("script.run", &["--code", FIRST])?;
        self.save(None)
    }

    /// Answers the page. A picture can take seconds, so it is not for the thread that draws.
    pub fn answer(&mut self, ask: &Ask) -> Result<Value, String> {
        // A session ends by itself when Baku stops, so whether it is still there shows only when it is asked.
        let first = self.try_answer(ask);
        if first.as_ref().is_err_and(|(lost, _)| *lost) {
            self.stamp = None;
            return self.try_answer(ask).map_err(|(_, why)| why);
        }
        first.map_err(|(_, why)| why)
    }

    fn try_answer(&mut self, ask: &Ask) -> Result<Value, (bool, String)> {
        let fresh = |why: String| (false, why);
        let now = stamp(&self.path).map_err(fresh)?;
        if let Ask::Change { stamp, .. } = ask
            && *stamp != now
        {
            return Err(fresh(
                "Somebody else saved this build meanwhile. Look at it as it is now, and try again.".into(),
            ));
        }
        if self.stamp.as_ref() != Some(&now) {
            // What the file carries never runs: no scripts, and no drivers in Python.
            self.run("session.open", &["--path", &self.path.to_string_lossy(), "--run_scripts", "false"])
                .map_err(fresh)?;
            self.stamp = Some(now.clone());
        }
        match ask {
            Ask::Open => {
                let mut answer = self.objects(&now)?;
                self.known = answer["objects"].as_array().cloned().unwrap_or_default();
                if let Some(words) = self.rescue() {
                    answer["lost"] = json!(words);
                }
                Ok(answer)
            }
            Ask::Picture { view, light, width, height } => self.picture(view, *light, (*width, *height), &now),
            Ask::Change { change: asked, .. } => {
                let change = serde_json::to_string(asked).expect("a change can be written");
                // JSON is JavaScript too, so no text of the user can become a part of the program.
                let ran = self.run("script.run", &["--code", &format!("const change = {change};\n{CHANGE}")]);
                if let Err(why) = ran.and_then(|_| self.save(Some(&now))) {
                    // The session may have what the file hasn't, so the file is opened anew.
                    self.stamp = None;
                    return Err(fresh(why));
                }
                let now = self.stamp.clone().expect("it was just saved");
                match self.objects(&now) {
                    Ok(answer) => {
                        self.remember(asked, &answer);
                        Ok(answer)
                    }
                    // It is saved. Doing it again would be refused.
                    Err((true, _)) => {
                        self.stamp = None;
                        self.try_answer(&Ask::Open)
                    }
                    Err(why) => Err(why),
                }
            }
        }
    }

    /// The user's `change` was saved, and led to `answer`.
    fn remember(&mut self, change: &Change, answer: &Value) {
        let before = self.known.iter().find(|one| one["name"] == *change.object).cloned();
        self.known = answer["objects"].as_array().cloned().unwrap_or_default();
        let name = change.name.as_ref().unwrap_or(&change.object);
        let after = self.known.iter().find(|one| one["name"] == **name).cloned();
        let again =
            |touched: &&mut Touched| touched.after.as_ref().is_some_and(|after| after["name"] == *change.object);
        match (self.touched.iter_mut().find(again), before) {
            (Some(touched), _) => touched.after = after,
            (None, Some(before)) => self.touched.push(Touched { before, after }),
            (None, None) => {}
        }
        // Without a copy there is nothing to rescue, and the change itself is saved.
        self.mine = Folder::new().ok().filter(|folder| std::fs::copy(&self.path, folder.0.join("mine")).is_ok());
    }

    /// Keeps the user's build beside the file when somebody saved one without their changes. Returns what to say.
    fn rescue(&mut self) -> Option<String> {
        let lost = self.touched.iter().any(|touched| touched.is_lost(&self.known));
        if !lost {
            return None;
        }
        self.touched.clear();
        let mine = self.mine.take()?;
        let name = self.path.file_stem()?.to_string_lossy().into_owned();
        for number in 1.. {
            let number = if number == 1 { String::new() } else { format!(" {number}") };
            let kept = self.path.with_file_name(format!("{name} (yours{number}).blend"));
            if kept.exists() {
                continue;
            }
            let written = replace(&kept, None, |beside| {
                std::fs::copy(mine.0.join("mine"), beside).map(drop).map_err(|error| error.to_string())
            });
            let gone = "Somebody saved this build over your changes, probably from an older version.";
            return Some(match written {
                Ok(_) => format!("{gone} Your version is kept as {}.", kept.file_name()?.to_string_lossy()),
                Err(why) => format!("{gone} Your version couldn't be kept: {why}"),
            });
        }
        unreachable!("there is always another number")
    }

    fn objects(&self, stamp: &str) -> Result<Value, (bool, String)> {
        // A session that was lost starts again without anything in it, and so with another file.
        let about = self.run("session.info", &[]).map_err(|why| (true, why))?;
        if about["path"].as_str().is_some_and(|open| Path::new(open) != self.path) {
            return Err((true, "Baku was started again.".into()));
        }
        let all =
            self.run("scene.inspect", &["--detail", "true", "--include_bounds", "true"]).map_err(|why| (true, why))?;
        let objects =
            all["objects"].as_array().ok_or((false, "Baku didn't say which objects there are.".to_owned()))?;
        let objects: Vec<_> = objects
            .iter()
            .map(|one| {
                json!({
                    "name": one["name"], "type": one["type"], "location": one["location"],
                    "rotation": one["rotation_euler"], "scale": one["scale"],
                    "bounds": one["world_bbox"], "hidden": one["hide_render"],
                })
            })
            .collect();
        Ok(json!({ "objects": objects, "stamp": stamp }))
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
        let bytes = std::fs::read(&picture).map_err(|error| (false, format!("Baku made no picture: {error}")))?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        Ok(json!({ "picture": format!("data:image/png;base64,{data}"), "slow": self.slow, "stamp": stamp }))
    }

    /// Writes what the session has in place of the file, which still has to be the one with the stamp `from`.
    fn save(&mut self, from: Option<&str>) -> Result<(), String> {
        let new = replace(&self.path, from, |beside| {
            self.run("session.save", &["--path", &beside.to_string_lossy(), "--copy", "true"]).map(drop)
        })?;
        self.stamp = from.map(|_| new);
        Ok(())
    }

    fn run(&self, command: &str, arguments: &[&str]) -> Result<Value, String> {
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
        let said: Value =
            serde_json::from_str(&said).map_err(|_| format!("Baku said something odd: {}", said.trim()))?;
        match said["error"]["message"].as_str() {
            Some(why) => Err(why.rsplit("Error: ").next().unwrap_or(why).to_owned()),
            None => Ok(said),
        }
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
