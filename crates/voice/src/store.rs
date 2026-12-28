//! Which voices there are, and their files. The list is `voices.json`, with where each file comes from, its size, its
//! checksum and its license. They are downloaded when the user chooses a voice and never before.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use voice_wire::{Files, LISTENING, License};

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

    /// Adds one that the user wrote.
    pub fn add(&mut self, voice: Entry) -> Result<(), String> {
        if self.voice(&voice.id).is_some() || voice.id == LISTENING {
            return Err(format!("There is a voice \"{}\" already", voice.id));
        }
        if voice.licenses.is_empty() {
            return Err(format!("\"{}\" doesn't name its license", voice.id));
        }
        for file in &voice.files {
            check(file)?;
        }
        let paths = match &voice.speaks {
            Speaks::Phonon { model, voice } => [model, voice],
            Speaks::Supertonic { model, style, .. } => [model, style],
            Speaks::Llama { model, sound, .. } => [model, sound],
        };
        for path in paths {
            inside(path)?;
        }
        let before = self.voices.len();
        self.voices.push(voice);
        let known = self.pack(&self.voices[before].id).map(|_| ());
        if known.is_err() {
            self.voices.pop();
        }
        known
    }
}

fn check(file: &Source) -> Result<(), String> {
    inside(&file.to)?;
    if !file.from.starts_with("https://") {
        return Err(format!("{} has to come over https", file.to));
    }
    if file.sha256.len() != 64 || !file.sha256.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("{} has no proper checksum", file.to));
    }
    if file.unpack {
        // Programs come only from the list that is built in.
        return Err(format!("{} is an archive, and only the app's own list may have those", file.to));
    }
    Ok(())
}

fn inside(path: &str) -> Result<(), String> {
    let parts = Path::new(path);
    let fine = !path.is_empty() && parts.components().all(|part| matches!(part, Component::Normal(_)));
    if fine { Ok(()) } else { Err(format!("\"{path}\" isn't a path below the folder of the models")) }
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

    /// Downloads what is missing. `progress` gets the bytes so far and all of them.
    pub fn install(&self, pack: &Pack, progress: &mut dyn FnMut(u64, u64)) -> Result<(), String> {
        let missing: Vec<&Source> = pack.files.iter().filter(|file| !self.has(file)).collect();
        if missing.iter().any(|file| file.unpack) && !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
            return Err("This runs on Linux with an x86-64 processor only so far".into());
        }
        let total = missing.iter().map(|file| file.bytes).sum();
        let mut done = 0;
        for file in missing {
            self.download(file, &mut |more| {
                done += more;
                progress(done, total);
            })
            .map_err(|why| format!("Downloading {} failed: {why}", file.to))?;
        }
        Ok(())
    }

    fn download(&self, file: &Source, more: &mut dyn FnMut(u64)) -> Result<(), String> {
        let to = self.path(&file.to);
        fs::create_dir_all(to.parent().unwrap_or(&self.root)).map_err(|why| why.to_string())?;
        let part = PathBuf::from(format!("{}.part", to.display()));
        let mut answer = agent()?.get(&file.from).call().map_err(|why| why.to_string())?;
        let mut from = answer.body_mut().as_reader();
        let mut out = File::create(&part).map_err(|why| why.to_string())?;
        let (mut sum, mut bytes, mut buffer) = (Sha256::new(), 0, vec![0; 1 << 18]);
        loop {
            let count = from.read(&mut buffer).map_err(|why| why.to_string())?;
            if count == 0 {
                break;
            }
            bytes += count as u64;
            if bytes > file.bytes {
                fs::remove_file(&part).ok();
                return Err("it is bigger than it should be".into());
            }
            sum.update(&buffer[..count]);
            out.write_all(&buffer[..count]).map_err(|why| why.to_string())?;
            more(count as u64);
        }
        out.sync_all().map_err(|why| why.to_string())?;
        let sum: String = sum.finalize().iter().map(|byte| format!("{byte:02x}")).collect();
        if !sum.eq_ignore_ascii_case(&file.sha256) {
            fs::remove_file(&part).ok();
            return Err("its checksum is wrong".into());
        }
        if !file.unpack {
            return fs::rename(&part, &to).map_err(|why| why.to_string());
        }
        let folder = PathBuf::from(format!("{}.unpacking", to.display()));
        if folder.exists() {
            fs::remove_dir_all(&folder).map_err(|why| why.to_string())?;
        }
        let archive = File::open(&part).map_err(|why| why.to_string())?;
        tar::Archive::new(flate2::read::GzDecoder::new(archive)).unpack(&folder).map_err(|why| why.to_string())?;
        // The archive has one folder, which gets the name.
        let name = Path::new(&file.to).file_name().expect("the path was checked");
        fs::rename(folder.join(name), &to).map_err(|why| why.to_string())?;
        fs::remove_dir_all(&folder).ok();
        fs::remove_file(&part).map_err(|why| why.to_string())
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

fn agent() -> Result<ureq::Agent, String> {
    let mut config = ureq::Agent::config_builder()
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
                check(file).unwrap();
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

    #[test]
    fn a_voice_that_the_user_adds_cannot_reach_out_of_the_folder_or_bring_programs() {
        let mut catalog = Catalog::read();
        let mut voice = catalog.voice("kokoro").unwrap().clone();
        assert!(catalog.add(voice.clone()).is_err(), "it is there already");
        voice.id = "kokoro-m".into();
        for path in ["../x", "/etc/x", "", "a/../../x"] {
            let mut bad = voice.clone();
            bad.files[0].to = path.into();
            assert!(catalog.add(bad).is_err(), "{path}");
        }
        for change in [
            (|voice: &mut Entry| voice.files[0].unpack = true) as fn(&mut Entry),
            |voice| voice.files[0].from = "http://example.com/x".into(),
            |voice| voice.files[0].sha256 = "1".into(),
            |voice| voice.licenses.clear(),
            |voice| voice.needs = vec!["something".into()],
        ] {
            let mut bad = voice.clone();
            change(&mut bad);
            assert!(catalog.add(bad).is_err());
        }
        catalog.add(voice).unwrap();
        assert!(catalog.voice("kokoro-m").is_some());
    }

    #[test]
    fn the_example_in_the_readme_can_be_added() {
        let readme = include_str!("../README.md");
        let example = readme.split("```json\n").nth(1).unwrap().split("```").next().unwrap();
        let mut catalog = Catalog::read();
        catalog.add(serde_json::from_str(example).unwrap()).unwrap();
        let (new, known) = (catalog.pack("kokoro-m").unwrap(), catalog.pack("kokoro").unwrap());
        let sums = |pack: &Pack| pack.files.iter().map(|file| file.sha256.clone()).collect::<Vec<_>>();
        assert_eq!(sums(&new), sums(&known), "it is Kokoro with another voice");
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
