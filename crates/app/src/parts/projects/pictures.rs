//! The pictures that the user chose for projects. The window keeps a copy of each in its folder, because what was chosen
//! may be moved or deleted.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::records::id_of;
use crate::app::App;
use crate::kept::write_bytes;

/// In bytes. A photo has less.
const LARGEST: u64 = 20 * 1024 * 1024;

/// What was read, with its mark. One that couldn't be read is among it too, so that it is told once.
#[derive(Default)]
pub struct Pictures(BTreeMap<String, String>);

fn folder(s: &App) -> PathBuf {
    s.kept.folder().join("pictures")
}

/// Gives the project in `home` the picture in `file`, or its own again.
pub fn take(s: &mut App, home: &str, file: Option<&Path>) {
    let folder = folder(s);
    let Some(file) = file else {
        s.projects.pictures.0.remove(home);
        projects::chose_picture(s, home, String::new(), None);
        // The next one takes its place, so one that stays does no harm.
        fs::remove_file(folder.join(id_of(home))).ok();
        return;
    };
    let taken = read(file).and_then(|bytes| write_bytes(&folder, &id_of(home), &bytes).map(|()| bytes));
    match taken {
        Ok(bytes) => {
            let mark = mark(&bytes);
            s.projects.pictures.0.insert(home.to_owned(), mark.clone());
            projects::chose_picture(s, home, mark, Some(bytes.into()));
        }
        Err(why) => host::Host::say(s, why),
    }
}

/// Reads those that another window took, or an earlier one.
pub fn poll(s: &mut App) {
    if *projects::chosen_pictures(s) == s.projects.pictures.0 {
        return;
    }
    let now = projects::chosen_pictures(s).clone();
    let before = std::mem::replace(&mut s.projects.pictures.0, now.clone());
    let new = now.into_iter().filter(|(home, mark)| before.get(home) != Some(mark));
    for (home, _) in new.collect::<Vec<_>>() {
        match read(&folder(s).join(id_of(&home))) {
            Ok(bytes) => projects::show_picture(s, &home, bytes.into()),
            Err(why) => {
                let says = format!("The picture of {} is gone. {why}", s.store.projects.name(&home));
                host::Host::say(s, says);
            }
        }
    }
}

/// The project in `old` is in `new` now, and keeps its picture.
pub fn moved(s: &mut App, old: &str, new: &str) {
    let chosen = projects::chosen_pictures(s);
    if chosen.contains_key(old) && !chosen.contains_key(new) {
        let file = folder(s).join(id_of(old));
        take(s, new, Some(&file));
        take(s, old, None);
    }
}

fn read(file: &Path) -> Result<Vec<u8>, String> {
    let fails = |why: &str| format!("{} can't be a picture: {why}.", file.display());
    let about = fs::metadata(file).map_err(|e| fails(&e.to_string()))?;
    if !about.is_file() || about.len() > LARGEST {
        return Err(fails(if about.is_file() { "it is larger than 20 MB" } else { "it isn't a file" }));
    }
    let bytes = fs::read(file).map_err(|e| fails(&e.to_string()))?;
    let known = [&b"\x89PNG"[..], b"\xff\xd8\xff", b"GIF8"].iter().any(|start| bytes.starts_with(start))
        || bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP")
        || super::icons::svg(&bytes);
    if known { Ok(bytes) } else { Err(fails("only PNG, JPEG, GIF, WebP and SVG can be read")) }
}

fn mark(bytes: &[u8]) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, bytes);
    digest.as_ref()[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}
