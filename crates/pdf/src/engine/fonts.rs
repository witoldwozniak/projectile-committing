//! Which files the process may read to find the fonts of the system.
//!
//! What it may read is decided by names, and between a look at a name and the rule for it another file can take its place.
//! So each file is opened first and then looked at, and the rule is for what was opened.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

/// The ends of the names of fonts.
const FONTS: [&str; 9] = ["ttf", "otf", "ttc", "otc", "pfa", "pfb", "pcf", "bdf", "woff2"];
/// Those of them that are packed at times, as in "9x15.pcf.gz".
const PACKED: [&str; 2] = ["pcf", "bdf"];
/// So many files and folders are looked at, for links that lead in a circle or to very much.
const MOST: usize = 50_000;

/// What the links in the folders of fonts lead to. A manager of dotfiles makes such links, and the sandbox looks at the
/// place that a file really has. They may have changed since, so [`font`] and [`folder`] open and check them.
#[derive(Default)]
pub struct Linked {
    pub fonts: Vec<PathBuf>,
    pub folders: Vec<PathBuf>,
}

/// The folders of the user with fonts and what is about them.
pub fn folders(variable: impl Fn(&str) -> Option<PathBuf>) -> Vec<PathBuf> {
    let Some(home) = variable("HOME") else { return Vec::new() };
    let place = |name: &str, usual: &str| {
        // One that isn't absolute doesn't count.
        variable(name).filter(|place| place.is_absolute()).unwrap_or_else(|| home.join(usual))
    };
    vec![
        home.join(".fonts"),
        place("XDG_DATA_HOME", ".local/share").join("fonts"),
        place("XDG_CONFIG_HOME", ".config").join("fontconfig"),
        place("XDG_CACHE_HOME", ".cache").join("fontconfig"),
    ]
}

/// Opens something only to make a rule for it, and says where it really is. A link is opened itself, and is no file.
fn opened(path: &Path) -> Option<(File, PathBuf)> {
    let file = OpenOptions::new().read(true).custom_flags(libc::O_PATH | libc::O_NOFOLLOW).open(path).ok()?;
    let place = fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()?;
    Some((file, place))
}

/// Whether `home` is in this folder. A link that leads there would open all files of the user.
fn holds(folder: &Path, home: &Path) -> bool {
    home.starts_with(folder)
}

/// One of [`folders`], of which everything may be read. One that is a link itself can lead to anything, so only the fonts
/// in it count, as [`linked`] finds them.
pub fn whole(folder: &Path, home: &Path) -> Option<File> {
    self::folder(folder, home)
}

/// A font that a link leads to.
pub fn font(path: &Path) -> Option<File> {
    let (file, place) = opened(path)?;
    (is_font(&place) && file.metadata().ok()?.is_file()).then_some(file)
}

/// A folder that a link leads to. Only the names in it are needed.
pub fn folder(path: &Path, home: &Path) -> Option<File> {
    let (file, place) = opened(path)?;
    (!holds(&place, home) && file.metadata().ok()?.is_dir()).then_some(file)
}

/// Follows the links in `folders`. What can't be read there is no font for the process either.
pub fn linked(folders: &[PathBuf], home: &Path) -> Linked {
    let mut linked = Linked::default();
    let mut seen = HashSet::new();
    let mut left = MOST;
    // With whether it was reached through a link.
    let mut todo: Vec<(PathBuf, bool)> = Vec::new();
    for folder in folders {
        let is_link = folder.is_symlink();
        let Ok(place) = fs::canonicalize(folder) else { continue };
        linked.folders.extend(is_link.then(|| place.clone()));
        seen.insert(place.clone());
        todo.push((place, is_link));
    }
    while let Some((folder, through_link)) = todo.pop() {
        if holds(&folder, home) {
            eprintln!("A folder of fonts leads to {}, so none are taken from there.", folder.display());
            continue;
        }
        for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
            if left == 0 {
                eprintln!("There are too many files among the fonts, so some that links lead to may be missing.");
                return linked;
            }
            left -= 1;
            let Ok(kind) = entry.file_type() else { continue };
            let is_link = kind.is_symlink();
            let place = if is_link { fs::canonicalize(entry.path()).ok() } else { Some(entry.path()) };
            // A link that leads nowhere.
            let Some(place) = place else { continue };
            let outside = through_link || is_link;
            if place.is_dir() {
                if seen.insert(place.clone()) {
                    linked.folders.extend(outside.then(|| place.clone()));
                    todo.push((place, outside));
                }
            } else if outside && is_font(&place) {
                linked.fonts.push(place);
            }
        }
    }
    linked
}

fn is_font(file: &Path) -> bool {
    let is = |file: &Path, ends: &[&str]| {
        let end = file.extension().and_then(OsStr::to_str);
        end.is_some_and(|end| ends.iter().any(|one| end.eq_ignore_ascii_case(one)))
    };
    is(file, &FONTS) || (is(file, &["gz"]) && file.file_stem().is_some_and(|name| is(Path::new(name), &PACKED)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folders_are_where_the_user_put_them() {
        let is = |given: &'static [(&str, &str)]| {
            folders(move |name| given.iter().find(|(known, _)| *known == name).map(|(_, place)| place.into()))
        };
        assert!(is(&[]).is_empty());
        let usual = ["/h/.fonts", "/h/.local/share/fonts", "/h/.config/fontconfig", "/h/.cache/fontconfig"];
        assert_eq!(is(&[("HOME", "/h")]), usual.map(PathBuf::from));
        let moved = is(&[("HOME", "/h"), ("XDG_DATA_HOME", "/data"), ("XDG_CONFIG_HOME", "here")]);
        assert_eq!(moved[1..3], ["/data/fonts", "/h/.config/fontconfig"].map(PathBuf::from));
    }

    #[test]
    fn a_font_is_known_by_its_name() {
        for name in ["a.ttf", "A.OTF", "9x15.pcf.gz", "x.bdf.gz"] {
            assert!(is_font(Path::new(name)), "{name}");
        }
        for name in ["fonts.conf", "backup.gz", "backup.tar.gz", "id_rsa", "ttf", ".gz"] {
            assert!(!is_font(Path::new(name)), "{name}");
        }
    }

    /// Whatever takes the place of a font after it was found, the rule is for a font or there is none.
    #[test]
    fn what_was_swapped_in_gets_no_rule() {
        let home = std::env::temp_dir().join(format!("pdf-fonts-{}", std::process::id()));
        fs::create_dir_all(home.join("in/fonts")).unwrap();
        let home = fs::canonicalize(&home).unwrap();
        let (file, key, place) = (home.join("in/a.ttf"), home.join("key"), home.join("in/fonts"));
        fs::write(&file, "font").unwrap();
        fs::write(&key, "key").unwrap();
        assert!(font(&file).is_some() && folder(&place, &home).is_some() && whole(&place, &home).is_some());

        fs::remove_file(&file).unwrap();
        std::os::unix::fs::symlink(&key, &file).unwrap();
        assert!(font(&file).is_none(), "a link to a key");
        // A folder on the way to it.
        fs::remove_dir(&place).unwrap();
        for leads in [home.clone(), home.parent().unwrap().to_owned()] {
            std::os::unix::fs::symlink(&leads, &place).unwrap();
            assert!(folder(&place, &home).is_none() && whole(&place, &home).is_none(), "{}", leads.display());
            let linked = linked(std::slice::from_ref(&place), &home);
            assert!(linked.fonts.is_empty());
            fs::remove_file(&place).unwrap();
        }
        fs::remove_dir_all(&home).unwrap();
    }

    /// The link of a manager of dotfiles for the whole folder, and one that leads to something else.
    #[test]
    fn of_a_folder_that_is_a_link_only_the_fonts_count() {
        let home = std::env::temp_dir().join(format!("pdf-top-{}", std::process::id()));
        fs::create_dir_all(home.join("keys/deep")).unwrap();
        let home = fs::canonicalize(&home).unwrap();
        for file in ["keys/id", "keys/fonts.conf", "keys/deep/a.ttf"] {
            fs::write(home.join(file), "").unwrap();
        }
        let top = home.join(".fonts");
        std::os::unix::fs::symlink(home.join("keys"), &top).unwrap();
        assert!(whole(&top, &home).is_none(), "not everything in it");
        assert!(whole(&home.join("keys"), &home).is_some(), "without the link it would be");
        let Linked { fonts, mut folders } = linked(&[top], &home);
        folders.sort();
        assert_eq!(fonts, [home.join("keys/deep/a.ttf")]);
        assert_eq!(folders, [home.join("keys"), home.join("keys/deep")]);
        fs::remove_dir_all(&home).unwrap();
    }
}
