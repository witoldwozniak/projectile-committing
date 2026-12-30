//! The folders of this computer that fit what is written in the field for a project's folder. They are read beside the
//! window, because a disk can be slow.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use rune::Waker;

use crate::settings::plainly;

/// So many entries of a folder are looked at, and so many folders are offered.
const READS: usize = 5000;
const OFFERS: usize = 30;

type Answer = (String, Vec<String>);

pub struct Paths {
    waker: Option<Waker>,
    /// What is written, and the folders that fit it.
    pub written: String,
    pub found: Vec<String>,
    heard: (Sender<Answer>, Receiver<Answer>),
}

impl Default for Paths {
    fn default() -> Paths {
        Paths { waker: None, written: String::new(), found: Vec::new(), heard: channel() }
    }
}

impl Paths {
    pub fn attach(&mut self, waker: Waker) {
        self.waker = Some(waker);
    }

    /// Looks for folders that fit `written`. A name without a slash is looked for in `beside`.
    pub fn look(&mut self, written: &str, beside: Vec<PathBuf>) {
        if self.written == written {
            return;
        }
        (self.written, self.found) = (written.to_owned(), Vec::new());
        let Some(waker) = self.waker.clone().filter(|_| !written.is_empty()) else { return };
        let (written, heard) = (written.to_owned(), self.heard.0.clone());
        std::thread::spawn(move || {
            let found = fits(&written, std::env::home_dir().as_deref(), &beside);
            // The window may be gone by now.
            if heard.send((written, found)).is_ok() {
                waker();
            }
        });
    }

    /// Takes in what was found. Returns whether it is for what is written now.
    pub fn poll(&mut self) -> bool {
        let mut fits = false;
        for (written, found) in self.heard.1.try_iter() {
            if written == self.written {
                (self.found, fits) = (found, true);
            }
        }
        fits
    }
}

/// `written` with the home folder in place of the `~`. `None`: it is only a name.
pub fn whole(written: &str, home: Option<&Path>) -> Option<PathBuf> {
    match (written.strip_prefix('~'), home) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            Some(home.join(rest.trim_start_matches('/')))
        }
        _ => Path::new(written).is_absolute().then(|| PathBuf::from(written)),
    }
}

/// The path as a person writes it.
pub fn short(path: &str, home: Option<&Path>) -> String {
    let inside = home.and_then(|home| Path::new(path).strip_prefix(home).ok()).and_then(Path::to_str);
    match inside {
        Some("") => "~".to_owned(),
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

pub fn fits(written: &str, home: Option<&Path>, beside: &[PathBuf]) -> Vec<String> {
    // What comes after the last slash is the beginning of a name.
    let (above, name) = written.rsplit_once('/').map_or(("", written), |(above, name)| (above, name));
    let lower = plainly(name);
    let mut found: Vec<PathBuf> = match written.contains('/') || written == "~" {
        true if written == "~" => home.into_iter().map(Path::to_owned).collect(),
        true => {
            let above = if above.is_empty() { Some(PathBuf::from("/")) } else { whole(above, home) };
            // Without a slash or a `~` at the beginning it is meant from the home folder.
            let above = above.or_else(|| home.map(|home| home.join(written.rsplit_once('/').expect("it has one").0)));
            above.map(|above| inside(&above, |one| one.starts_with(&lower), &lower)).unwrap_or_default()
        }
        false => beside.iter().flat_map(|above| inside(above, |one| one.contains(&lower), &lower)).collect(),
    };
    found.sort_by_key(|path| {
        let one = path.file_name().map(|name| plainly(&name.to_string_lossy())).unwrap_or_default();
        (one != lower, !one.starts_with(&lower), one, path.clone())
    });
    found.dedup();
    found.truncate(OFFERS);
    found.into_iter().filter_map(|path| path.into_os_string().into_string().ok()).collect()
}

/// The folders in `above` whose name `fits`. Hidden ones only when a dot is written.
fn inside(above: &Path, fits: impl Fn(&str) -> bool, written: &str) -> Vec<PathBuf> {
    // A folder that can't be read offers nothing. Whoever opens it hears why.
    let Ok(entries) = std::fs::read_dir(above) else { return Vec::new() };
    let entries = entries.take(READS).filter_map(Result::ok).filter(|entry| {
        let name = plainly(&entry.file_name().to_string_lossy());
        (written.starts_with('.') || !name.starts_with('.')) && fits(&name)
    });
    entries.map(|entry| entry.path()).filter(|path| path.is_dir()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_or_the_beginning_of_a_path_finds_the_folder() {
        let home = std::env::temp_dir().join(format!("projectile-paths-{}", std::process::id()));
        std::fs::remove_dir_all(&home).ok();
        for folder in ["harbor/pier", "Harvest", "code/harbor", "code/the-harbor", ".hidden", "Żagle"] {
            std::fs::create_dir_all(home.join(folder)).unwrap();
        }
        std::fs::write(home.join("harbor.txt"), "").unwrap();
        let beside = [home.clone(), home.join("code")];
        let fits = |written: &str| {
            let found = fits(written, Some(&home), &beside);
            found.iter().map(|path| short(path, Some(&home))).collect::<Vec<_>>()
        };
        assert_eq!(fits("harbor"), ["~/code/harbor", "~/harbor", "~/code/the-harbor"], "a file is none");
        assert_eq!(fits("~/har"), ["~/harbor", "~/Harvest"]);
        assert_eq!(fits("~/harbor/"), ["~/harbor/pier"]);
        assert_eq!(fits("harbor/p"), ["~/harbor/pier"]);
        assert_eq!(fits(&format!("{}/code/h", home.display())), ["~/code/harbor"]);
        assert_eq!(fits("~/."), ["~/.hidden"]);
        assert_eq!((fits("zagle"), fits("~/Ża")), (vec!["~/Żagle".into()], vec!["~/Żagle".into()]));
        assert_eq!(fits("~"), ["~"]);
        assert_eq!(fits("~/nowhere/a"), [""; 0]);
        assert_eq!((whole("harbor", Some(&home)), whole("~me", Some(&home))), (None, None));
        std::fs::remove_dir_all(home).unwrap();
    }
}
