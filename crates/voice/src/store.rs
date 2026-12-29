//! Which voices there are, and their files. The list is `voices.json`, with where each file comes from, its size, its
//! checksum and its license. They are downloaded when the user chooses a voice and never before.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File, TryLockError};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use voice_wire::{Files, LISTENING, License};

use crate::patience::{Ended, receive};

/// A download that brings nothing for so long is given up.
const STALLS: Duration = Duration::from_secs(60);

/// The file that a program holds while it downloads.
const BUSY: &str = "downloading.lock";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    listening: Pack,
    /// What the models run in, by name.
    programs: BTreeMap<String, Pack>,
    pub voices: Vec<Entry>,
    /// What each language starts with: the first that is there and keeps up, or else the last.
    pub starts_with: BTreeMap<String, Vec<String>>,
    pub samples: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub licenses: Vec<License>,
    #[serde(default)]
    pub needs: Vec<String>,
    pub files: Vec<Source>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    pub to: String,
    from: String,
    bytes: u64,
    sha256: String,
    /// An archive, whose folder is `to`.
    #[serde(default)]
    unpack: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub language: String,
    pub speaks: Speaks,
    /// Whether it is far too slow without a graphics card.
    #[serde(default)]
    pub graphics: bool,
    /// Whether it says English words in a Polish sentence well by itself.
    #[serde(default)]
    pub knows_english: bool,
    pub licenses: Vec<License>,
    #[serde(default)]
    pub needs: Vec<String>,
    pub files: Vec<Source>,
}

/// How a voice is run. Paths are below the folder of the models.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Speaks {
    /// In this program.
    Phonon { model: String, voice: String },
    /// In this program, with ONNX Runtime.
    Supertonic { model: String, style: String, language: String },
    /// In `llama-server`, a program of its own that uses the graphics card through Vulkan.
    Llama {
        model: String,
        sound: String,
        #[serde(default)]
        voice: Option<String>,
        language: String,
        #[serde(default)]
        invented: Option<Invented>,
    },
}

/// A voice that the model makes up from a description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invented {
    pub voice: String,
    /// What it says for the recording that the model then speaks like.
    pub says: String,
}

impl Catalog {
    pub fn read() -> Catalog {
        serde_json::from_str(include_str!("../voices.json")).expect("voices.json is part of the program and tested")
    }

    pub fn voice(&self, id: &str) -> Option<&Entry> {
        self.voices.iter().find(|voice| voice.id == id)
    }

    /// The folder of one of the [`programs`](Self::programs), below the folder of the models.
    pub fn program(&self, name: &str) -> &str {
        &self.programs.get(name).expect("the list has every program that this one uses").files[0].to
    }

    /// Everything that has to be there for a voice, or for [`LISTENING`].
    pub fn pack(&self, what: &str) -> Result<Pack, String> {
        let mut pack = if what == LISTENING {
            self.listening.clone()
        } else {
            let voice = self.voice(what).ok_or_else(|| format!("There is no voice \"{what}\""))?;
            Pack { licenses: voice.licenses.clone(), needs: voice.needs.clone(), files: voice.files.clone() }
        };
        for name in std::mem::take(&mut pack.needs) {
            let program =
                self.programs.get(&name).ok_or_else(|| format!("\"{what}\" needs {name}, which isn't known"))?;
            pack.licenses.extend(program.licenses.iter().cloned());
            pack.files.extend(program.files.iter().cloned());
        }
        Ok(pack)
    }

    /// Adds one that the user wrote. It gets a folder of its own, so it can neither replace nor use the files of others.
    pub fn add(&mut self, mut voice: Entry) -> Result<(), String> {
        let id = voice.id.clone();
        if !is_plain(&id) || id.contains('.') {
            return Err(format!("\"{id}\" can't be the id of a voice: only letters, digits, - and _ are allowed"));
        }
        if self.voice(&id).is_some() || id == LISTENING {
            return Err(format!("There is a voice \"{id}\" already"));
        }
        if voice.licenses.is_empty() {
            return Err(format!("\"{id}\" doesn't name its license"));
        }
        // What each engine reads as data. None of them runs a file of these kinds.
        let (kinds, program): (&[&str], _) = match &voice.speaks {
            Speaks::Phonon { .. } => (&["json", "gguf", "safetensors"], None),
            Speaks::Supertonic { .. } => (&["json", "onnx"], Some("onnxruntime")),
            Speaks::Llama { .. } => (&["gguf"], Some("llama.cpp")),
        };
        for file in &mut voice.files {
            check(file, kinds)?;
            file.to = format!("{ADDED}/{id}/{}", file.to);
        }
        let folder = format!("{ADDED}/{id}");
        let paths = match &mut voice.speaks {
            // These two read several files of one folder.
            Speaks::Phonon { model, voice } => {
                *model = String::new();
                vec![(model, false), (voice, true)]
            }
            Speaks::Supertonic { model, style, .. } => {
                *model = String::new();
                vec![(model, false), (style, true)]
            }
            Speaks::Llama { model, sound, .. } => vec![(model, true), (sound, true)],
        };
        for (path, is_file) in paths {
            if is_file {
                if !is_plain(path) {
                    return Err(format!("\"{path}\" isn't the plain name of one of its files"));
                }
                *path = format!("{folder}/{path}");
                if voice.files.iter().all(|file| file.to != *path) {
                    return Err(format!("\"{path}\" isn't among its files"));
                }
            } else {
                path.clone_from(&folder);
            }
        }
        // It runs in what the app itself brings.
        voice.needs = program.map(str::to_owned).into_iter().collect();
        self.voices.push(voice);
        Ok(())
    }

    /// Every file that has this checksum, wherever it belongs to.
    fn same<'a>(&'a self, file: &'a Source) -> impl Iterator<Item = &'a Source> {
        let all = self.voices.iter().flat_map(|voice| &voice.files);
        all.filter(|other| !other.unpack && other.to != file.to && other.sha256.eq_ignore_ascii_case(&file.sha256))
    }
}

/// The folder of the voices that the user added.
const ADDED: &str = "added";

fn check(file: &Source, kinds: &[&str]) -> Result<(), String> {
    let name = &file.to;
    if !is_plain(name) || !kinds.iter().any(|kind| name.strip_suffix(kind).is_some_and(|name| name.ends_with('.'))) {
        return Err(format!("\"{name}\" has to be a plain name that ends in .{}", kinds.join(" or .")));
    }
    if file.unpack {
        return Err(format!("{name} is an archive, and only the app's own list may have those"));
    }
    if !file.from.starts_with("https://") {
        return Err(format!("{name} has to come over https"));
    }
    if file.sha256.len() != 64 || !file.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{name} has no proper checksum"));
    }
    Ok(())
}

fn is_plain(name: &str) -> bool {
    let fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    !name.is_empty() && !name.starts_with('.') && name.chars().all(fine)
}

/// The folder with the models.
#[derive(Clone, Debug)]
pub struct Store {
    pub root: PathBuf,
}

impl Store {
    pub fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn has(&self, file: &Source) -> bool {
        // A file gets its name only once it is complete and its checksum is right.
        self.path(&file.to).exists()
    }

    pub fn files(&self, pack: &Pack) -> Files {
        let missing = pack.files.iter().filter(|file| !self.has(file)).map(|file| file.bytes).sum();
        let mut licenses: Vec<License> = Vec::new();
        for license in &pack.licenses {
            if !licenses.contains(license) {
                licenses.push(license.clone());
            }
        }
        Files { installed: missing == 0 && pack.files.iter().all(|file| self.has(file)), missing, licenses }
    }

    /// Gets what is missing: from another voice that has the same file, or from the network. `progress` gets the bytes so
    /// far and all of them. It ends soon after `cancelled` was set.
    pub fn install(
        &self,
        catalog: &Catalog,
        pack: &Pack,
        cancelled: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), String> {
        let missing: Vec<&Source> = pack.files.iter().filter(|file| !self.has(file)).collect();
        if missing.iter().any(|file| file.unpack) && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Err("This runs on Linux with an x86-64 processor only so far".into());
        }
        let _busy = self.busy()?;
        let total = missing.iter().map(|file| file.bytes).sum();
        let mut done = 0;
        for file in missing {
            let part = self.part(file)?;
            let known = catalog.same(file).find(|other| self.has(other));
            let got = match known {
                Some(known) => fs::copy(self.path(&known.to), &part)
                    .map(|bytes| {
                        done += bytes;
                        progress(done, total);
                    })
                    .map_err(|why| why.to_string()),
                None => download(file, &part, cancelled, &mut |more| {
                    done += more;
                    progress(done, total);
                }),
            };
            let result = got.and_then(|()| self.finish(file, &part));
            // Nothing of a failed one stays.
            fs::remove_file(&part).ok();
            result.map_err(|why| format!("Downloading {} failed: {why}", file.to))?;
        }
        Ok(())
    }

    /// Says to the other programs that a download runs, until this is dropped or the program ends in any way.
    fn busy(&self) -> Result<Busy, String> {
        fs::create_dir_all(&self.root).map_err(|why| why.to_string())?;
        let file = File::create(self.root.join(BUSY)).map_err(|why| why.to_string())?;
        file.lock_shared().map_err(|why| why.to_string())?;
        Ok(Busy(file))
    }

    /// Deletes what downloads left that were cut off, such as by switching the computer off. While one runs, here or in
    /// another window, nothing happens.
    pub fn tidy(&self) -> Result<(), String> {
        let Ok(busy) = File::open(self.root.join(BUSY)) else {
            // Nothing was ever downloaded.
            return Ok(());
        };
        match busy.try_lock() {
            Ok(()) => tidy(&self.root).map_err(|why| format!("What is left of a download can't be deleted: {why}")),
            Err(TryLockError::WouldBlock) => Ok(()),
            Err(TryLockError::Error(why)) => Err(why.to_string()),
        }
    }

    /// Where a file is written until it is complete. Two windows never write the same one.
    fn part(&self, file: &Source) -> Result<PathBuf, String> {
        let to = self.path(&file.to);
        fs::create_dir_all(to.parent().unwrap_or(&self.root)).map_err(|why| why.to_string())?;
        Ok(PathBuf::from(format!("{}.{:016x}.part", to.display(), rand::random::<u64>())))
    }

    /// Gives a file its name, once what is on the disk is what it should be.
    fn finish(&self, file: &Source, part: &Path) -> Result<(), String> {
        let to = self.path(&file.to);
        let mut written = File::open(part).map_err(|why| why.to_string())?;
        let mut sum = Sha256::new();
        std::io::copy(&mut written, &mut sum).map_err(|why| why.to_string())?;
        let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if !sum.eq_ignore_ascii_case(&file.sha256) {
            return Err("its checksum is wrong".into());
        }
        if !file.unpack {
            return fs::rename(part, &to).map_err(|why| why.to_string());
        }
        let folder = part.with_extension("unpacking");
        let unpack = || -> std::io::Result<()> {
            tar::Archive::new(flate2::read::GzDecoder::new(File::open(part)?)).unpack(&folder)?;
            // The archive has one folder, which gets the name.
            fs::rename(folder.join(to.file_name().expect("the list is tested")), &to)
        };
        let result = unpack();
        fs::remove_dir_all(&folder).ok();
        // Another window can have been quicker. Then it is there, and it is the same.
        if to.exists() { Ok(()) } else { result.map_err(|why| why.to_string()) }
    }

    /// Deletes a voice's files, except for those that others use.
    pub fn remove(&self, catalog: &Catalog, id: &str) -> Result<(), String> {
        let voice = catalog.voice(id).ok_or_else(|| format!("There is no voice \"{id}\""))?;
        let mut used = BTreeSet::new();
        for other in catalog.voices.iter().filter(|other| other.id != id) {
            if self.files(&catalog.pack(&other.id)?).installed {
                used.extend(other.files.iter().map(|file| file.to.as_str()));
            }
        }
        for file in voice.files.iter().filter(|file| !used.contains(file.to.as_str())) {
            let path = self.path(&file.to);
            if path.exists() {
                fs::remove_file(&path).map_err(|why| format!("{} can't be deleted: {why}", path.display()))?;
            }
        }
        Ok(())
    }
}

/// Holds the lock of a download.
struct Busy(File);

impl Drop for Busy {
    fn drop(&mut self) {
        // Closing it isn't enough: a program that is being started at this moment has a copy, and would hold the lock on.
        self.0.unlock().ok();
    }
}

fn tidy(folder: &Path) -> std::io::Result<()> {
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let (name, is_folder) = (entry.file_name(), entry.file_type()?.is_dir());
        // `part` gives them these names.
        let mut ends = name.to_str().unwrap_or_default().rsplitn(3, '.');
        let (kind, number) = (ends.next().unwrap_or_default(), ends.next().unwrap_or_default());
        let left = number.len() == 16 && number.bytes().all(|c| c.is_ascii_hexdigit()) && ends.next().is_some();
        match kind {
            "part" if left && !is_folder => fs::remove_file(entry.path())?,
            "unpacking" if left && is_folder => fs::remove_dir_all(entry.path())?,
            _ if is_folder => tidy(&entry.path())?,
            _ => {}
        }
    }
    Ok(())
}

fn download(file: &Source, part: &Path, cancelled: &AtomicBool, more: &mut dyn FnMut(u64)) -> Result<(), String> {
    let mut out = File::create_new(part).map_err(|why| why.to_string())?;
    let from = file.from.clone();
    let source = move |send: &dyn Fn(Vec<u8>) -> bool| {
        let mut answer = agent()?.get(&from).call().map_err(|why| why.to_string())?;
        let mut from = answer.body_mut().as_reader();
        let mut buffer = vec![0; 1 << 18];
        loop {
            let count = from.read(&mut buffer).map_err(|why| why.to_string())?;
            if count == 0 || !send(buffer[..count].to_vec()) {
                return Ok(());
            }
        }
    };
    let mut bytes = 0;
    let ended = receive(STALLS, source, &mut |piece| {
        if let Some(piece) = piece {
            bytes += piece.len() as u64;
            if bytes > file.bytes {
                return Err("it is bigger than it should be".into());
            }
            out.write_all(&piece).map_err(|why| why.to_string())?;
            more(piece.len() as u64);
        }
        Ok(!cancelled.load(Ordering::SeqCst))
    })?;
    match ended {
        Ended::Complete => out.sync_all().map_err(|why| why.to_string()),
        Ended::Unwanted => Err("it was cancelled".into()),
        Ended::Silent => Err(format!("nothing came for {} seconds. Try again", STALLS.as_secs())),
    }
}

fn agent() -> Result<ureq::Agent, String> {
    let mut config = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_recv_body(None);
    // Behind a proxy that reads along, such as a company's, its certificates are named here like for other programs.
    if let Some(path) = std::env::var_os("SSL_CERT_FILE") {
        let path = PathBuf::from(path);
        let pem = fs::read(&path).map_err(|why| format!("{} can't be read: {why}", path.display()))?;
        let certificates: Vec<_> = ureq::tls::parse_pem(&pem)
            .filter_map(|item| match item {
                Ok(ureq::tls::PemItem::Certificate(certificate)) => Some(certificate),
                _ => None,
            })
            .collect();
        let roots = ureq::tls::RootCerts::new_with_certs(&certificates);
        config = config.tls_config(ureq::tls::TlsConfig::builder().root_certs(roots).build());
    }
    Ok(config.build().into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_voice_in_the_list_is_complete() {
        let catalog = Catalog::read();
        assert_eq!(catalog.voices.len(), 7, "six models, and Supertonic has two voices");
        for voice in &catalog.voices {
            let pack = catalog.pack(&voice.id).unwrap();
            assert!(!pack.licenses.is_empty() && !pack.files.is_empty(), "{}", voice.id);
            for file in voice.files.iter() {
                assert!(file.from.starts_with("https://") && file.sha256.len() == 64 && !file.to.starts_with(ADDED));
                assert!(!file.from.contains("/main/"), "{} isn't pinned", file.to);
            }
            assert!(catalog.samples.contains_key(&voice.language));
        }
        assert!(catalog.starts_with.values().flatten().all(|id| catalog.voice(id).is_some()));
        assert!(catalog.pack(LISTENING).is_ok());
        assert!(
            catalog.program("onnxruntime").starts_with("onnx") && catalog.program("llama.cpp").starts_with("llama")
        );
    }

    fn example() -> Entry {
        let readme = include_str!("../README.md");
        serde_json::from_str(readme.split("```json\n").nth(1).unwrap().split("```").next().unwrap()).unwrap()
    }

    #[test]
    fn the_example_in_the_readme_can_be_added() {
        let mut catalog = Catalog::read();
        catalog.add(example()).unwrap();
        let new = catalog.voice("kokoro-m").unwrap();
        assert!(new.files.iter().all(|file| file.to.starts_with("added/kokoro-m/")));
        assert!(new.files.iter().all(|file| catalog.same(file).count() == 1), "Kokoro has the same files");
        assert_eq!(new.needs, ["llama.cpp"]);
    }

    #[test]
    fn an_added_voice_brings_only_data_and_only_into_its_own_folder() {
        let library = "onnxruntime-linux-x64-1.32.0/lib/libonnxruntime.so";
        let names = [
            "../x.gguf",
            "/etc/x.gguf",
            "",
            "a/x.gguf",
            library,
            "libggml-cpu-haswell.so",
            "x.gguf.so",
            ".gguf",
            "gguf",
        ];
        for name in names {
            let mut voice = example();
            // One more, that nothing else is wrong with.
            let mut more = voice.files[0].clone();
            more.to = name.into();
            voice.files.push(more);
            assert!(Catalog::read().add(voice).is_err(), "{name}");
            let mut voice = example();
            let Speaks::Llama { model, .. } = &mut voice.speaks else { panic!() };
            *model = name.into();
            assert!(Catalog::read().add(voice).is_err(), "it would be read: {name}");
        }
        for change in [
            (|voice: &mut Entry| voice.files[0].unpack = true) as fn(&mut Entry),
            |voice| voice.files[0].from = "http://example.com/x".into(),
            |voice| voice.files[0].sha256 = "1".into(),
            |voice| voice.licenses.clear(),
            |voice| voice.id = "../llama-b13759".into(),
            |voice| voice.id = "kokoro".into(),
            |voice| voice.id = "listening".into(),
        ] {
            let mut voice = example();
            change(&mut voice);
            assert!(Catalog::read().add(voice).is_err());
        }
        // Whatever it asks for, it gets only the engine of its kind.
        let mut voice = example();
        voice.needs = vec!["something".into()];
        let mut catalog = Catalog::read();
        catalog.add(voice).unwrap();
        assert_eq!(catalog.voice("kokoro-m").unwrap().needs, ["llama.cpp"]);
    }

    fn empty(name: &str) -> Store {
        let root = std::env::temp_dir().join(format!("voice-{name}-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        Store { root }
    }

    #[test]
    fn only_a_file_with_the_right_checksum_gets_its_name() {
        let store = empty("sums");
        // The checksum of "abc", from the standard.
        let sum = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let file = Source { to: "a/x.gguf".into(), from: String::new(), bytes: 3, sha256: sum.into(), unpack: false };
        for (content, fine) in [("abd", false), ("ab", false), ("abc", true)] {
            let (one, two) = (store.part(&file).unwrap(), store.part(&file).unwrap());
            assert_ne!(one, two, "two windows write two files");
            fs::write(&one, content).unwrap();
            assert_eq!(store.finish(&file, &one).is_ok(), fine, "{content}");
            assert_eq!(store.has(&file), fine);
        }
        fs::remove_dir_all(store.root).unwrap();
    }

    #[test]
    fn what_a_broken_download_left_is_deleted_when_none_runs() {
        let store = empty("tidy");
        store.tidy().unwrap();
        let file =
            Source { to: "a/b.gguf".into(), from: String::new(), bytes: 3, sha256: String::new(), unpack: false };
        let running = store.busy().unwrap();
        let part = store.part(&file).unwrap();
        fs::write(&part, "ab").unwrap();
        let unpacking = part.with_extension("unpacking");
        fs::create_dir(&unpacking).unwrap();
        fs::write(unpacking.join("x"), "x").unwrap();
        let stays = [store.path(&file.to), store.path("a/my.part"), store.path("a/0123456789abcdef.part")];
        stays.iter().for_each(|path| fs::write(path, "abc").unwrap());
        store.tidy().unwrap();
        assert!(part.exists() && unpacking.exists(), "another program works on them");
        // As a program has it that is just being started.
        let _copy = running.0.try_clone().unwrap();
        drop(running);
        store.tidy().unwrap();
        assert!(!part.exists() && !unpacking.exists());
        assert!(stays.iter().all(|path| path.exists()), "nothing else is touched");
        fs::remove_dir_all(store.root).unwrap();
    }

    #[test]
    fn a_file_that_another_voice_has_is_copied_and_each_is_removed_alone() {
        let store = empty("copies");
        let mut catalog = Catalog::read();
        let kokoro = catalog.voices.iter_mut().find(|voice| voice.id == "kokoro").unwrap();
        let mut added = example();
        for (index, content) in ["one", "two"].into_iter().enumerate() {
            let sum: String = Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect();
            kokoro.files[index].sha256.clone_from(&sum);
            added.files[index].sha256 = sum;
            let path = store.path(&kokoro.files[index].to);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        catalog.add(added).unwrap();
        let files = catalog.voice("kokoro-m").unwrap().files.clone();
        let pack = Pack { files: files.clone(), ..Pack::default() };
        store.install(&catalog, &pack, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(fs::read(store.path(&files[1].to)).unwrap(), b"two");
        store.remove(&catalog, "kokoro-m").unwrap();
        assert!(files.iter().all(|file| !store.has(file)));
        assert!(catalog.voice("kokoro").unwrap().files.iter().all(|file| store.has(file)), "the shared model stays");
        fs::remove_dir_all(store.root).unwrap();
    }

    #[test]
    fn removing_a_voice_keeps_what_another_one_uses() {
        let root = std::env::temp_dir().join(format!("voice-store-{}", std::process::id()));
        let store = Store { root: root.clone() };
        let catalog = Catalog::read();
        for id in ["supertonic-f", "supertonic-m"] {
            for file in catalog.pack(id).unwrap().files {
                fs::create_dir_all(store.path(&file.to).parent().unwrap()).unwrap();
                fs::write(store.path(&file.to), "x").unwrap();
            }
        }
        let installed = |id: &str| store.files(&catalog.pack(id).unwrap()).installed;
        assert!(installed("supertonic-f") && installed("supertonic-m") && !installed("phonon"));
        store.remove(&catalog, "supertonic-f").unwrap();
        assert!(!installed("supertonic-f") && installed("supertonic-m"));
        store.remove(&catalog, "supertonic-m").unwrap();
        assert!(!store.path("supertonic-3/onnx/vocoder.onnx").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
