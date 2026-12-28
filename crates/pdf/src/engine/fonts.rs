//! Which files the process may read to find the fonts of the system.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

/// The ends of the names of fonts, and of what sets them up.
const FONTS: [&str; 11] = ["ttf", "otf", "ttc", "otc", "pfa", "pfb", "pcf", "bdf", "gz", "woff2", "conf"];
/// So many files and folders are looked at, for links that lead in a circle or to very much.
const MOST: usize = 50_000;

/// What the links in the folders of fonts lead to. A manager of dotfiles makes such links, and the sandbox looks at the
/// place that a file really has.
#[derive(Default)]
pub struct Linked {
    pub fonts: Vec<PathBuf>,
    /// Only the names in them are needed.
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

/// Follows the links in `folders`. What can't be read there is no font for the process either.
pub fn linked(folders: &[PathBuf]) -> Linked {
    let mut linked = Linked::default();
    let mut seen = HashSet::new();
    let mut left = MOST;
    // With whether it was reached through a link. The folders themselves may be read whole, also when they are links.
    let mut todo: Vec<(PathBuf, bool)> = folders.iter().map(|folder| (folder.clone(), false)).collect();
    while let Some((folder, through_link)) = todo.pop() {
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
    let end = file.extension().and_then(OsStr::to_str);
    end.is_some_and(|end| FONTS.iter().any(|font| end.eq_ignore_ascii_case(font)))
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
}
