//! Looks after the folders of projects on this computer: whether each is there and has Git. It happens beside the window, because a disk can be slow or gone.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};

use host::Host as _;
use projects::OnDisk;
use rune::Waker;

use crate::app::App;

/// How long an answer counts, in seconds. Nothing wakes the window for the next one.
const COUNTS: f64 = 5.0;

/// A folder and how it is.
type Seen = (String, OnDisk);

pub struct Folders {
    waker: Option<Waker>,
    known: HashMap<String, OnDisk>,
    /// When each was asked about last, on the window's clock, and those without an answer yet.
    asked: HashMap<String, f64>,
    flying: HashSet<String>,
    heard: (Sender<Seen>, Receiver<Seen>),
}

impl Default for Folders {
    fn default() -> Folders {
        Folders { waker: None, known: HashMap::new(), asked: HashMap::new(), flying: HashSet::new(), heard: channel() }
    }
}

impl Folders {
    pub fn attach(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    pub fn known(&self, folder: &str) -> OnDisk {
        self.known.get(folder).copied().unwrap_or_default()
    }

    fn look_beside(&self, folder: String) {
        let Some(waker) = self.waker.clone() else { return };
        let heard = self.heard.0.clone();
        std::thread::spawn(move || {
            let is = look(&folder);
            // The window may be gone by now.
            if heard.send((folder, is)).is_ok() {
                waker();
            }
        });
    }
}

fn look(folder: &str) -> OnDisk {
    let path = Path::new(folder);
    match path.metadata() {
        Ok(about) if about.is_dir() => OnDisk::There { git: path.ancestors().any(|above| above.join(".git").exists()) },
        Ok(_) => OnDisk::Gone,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => OnDisk::Gone,
        // It may be there, and only this program can't look.
        Err(_) => OnDisk::Unknown,
    }
}

/// Runs before each frame. Returns whether something is drawn differently.
pub fn poll(s: &mut App) -> bool {
    if !s.agents.is_here() || s.projects.folders.waker.is_none() {
        return false;
    }
    let mut changed = false;
    while let Ok((folder, is)) = s.projects.folders.heard.1.try_recv() {
        s.projects.folders.flying.remove(&folder);
        // Most answers are the same as before, and need no new picture.
        changed |= s.projects.folders.known.insert(folder, is).unwrap_or_default() != is;
    }
    if s.focused {
        let clock = s.clock();
        let open = s.directory_of(s.here()).map(str::to_owned);
        let more = projects::looks_at(s, open.as_deref());
        let all: Vec<String> = s.store.projects.order().iter().cloned().chain(open).chain(more).collect();
        let folders = &mut s.projects.folders;
        for folder in all {
            let due = folders.asked.get(&folder).is_none_or(|at| clock - at >= COUNTS);
            if due && folders.flying.insert(folder.clone()) {
                folders.asked.insert(folder.clone(), clock);
                folders.look_beside(folder);
            }
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_there_or_gone_and_has_git_from_above_too() {
        let folder = crate::kept::tests::nowhere();
        let at = |name: &str| folder.join(name).to_str().unwrap().to_owned();
        std::fs::create_dir_all(folder.join("repo/.git")).unwrap();
        std::fs::create_dir_all(folder.join("repo/src")).unwrap();
        std::fs::create_dir_all(folder.join("notes")).unwrap();
        std::fs::write(folder.join("file"), "").unwrap();
        assert_eq!(look(&at("repo")), OnDisk::There { git: true });
        assert_eq!(look(&at("repo/src")), OnDisk::There { git: true });
        assert_eq!(look(&at("notes")), OnDisk::There { git: false });
        for gone in ["nowhere", "file", "file/in/it"] {
            assert_eq!(look(&at(gone)), OnDisk::Gone, "{gone}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
