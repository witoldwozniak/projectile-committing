//! The files that this program shares with the others, and its own. All of its own are for the user only.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const NAME: &str = "projectile-committing";

fn set(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn folder(variable: &str, under_home: &str) -> Result<PathBuf, String> {
    let named = set(variable).filter(|folder| folder.is_absolute());
    let folder = named.or_else(|| set("HOME").map(|home| home.join(under_home)));
    Ok(folder.ok_or("HOME isn't set, so there is no place for the paired phones.")?.join(NAME))
}

/// Where the phones are kept, and where the tracker writes how to reach it.
pub fn data() -> Result<PathBuf, String> {
    folder("XDG_DATA_HOME", ".local/share")
}

/// Where the window keeps the settings.
pub fn settings() -> Result<PathBuf, String> {
    Ok(folder("XDG_CONFIG_HOME", ".config")?.join("settings.json"))
}

/// Only this of all that the window keeps may leave the file. The rest is private, such as what the user typed.
#[derive(Default, Deserialize)]
struct Window {
    #[serde(default)]
    projects: Strip,
}

#[derive(Default, Deserialize)]
struct Strip {
    #[serde(default)]
    colors: BTreeMap<String, Value>,
}

/// The color that the window gave each project, by its folder, as `format/window.json` has them. `settings` is the file
/// beside it. A color that isn't a small number is left out.
pub fn colors(settings: &Path) -> Result<BTreeMap<String, u8>, String> {
    let file = settings.with_file_name("window.json");
    let text = match fs::read_to_string(&file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    // The words of the error could quote what the user typed.
    let window: Window = serde_json::from_str(&text).map_err(|problem| {
        let (line, column) = (problem.line(), problem.column());
        format!("{} has a mistake in line {line}, column {column}.", file.display())
    })?;
    let small = |color: Value| color.as_u64().and_then(|color| u8::try_from(color).ok());
    Ok(window.projects.colors.into_iter().filter_map(|(folder, color)| Some((folder, small(color)?))).collect())
}

/// Reads a file of JSON. `None`: there is no such file.
pub fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(None),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    let what = serde_json::from_str(&text);
    what.map(Some).map_err(|problem| format!("{} has a mistake in it: {problem}", file.display()))
}

/// Writes beside the old file first, so that a crash leaves either the old one or the new one.
pub fn write(file: &Path, what: &impl Serialize) -> Result<(), String> {
    let new = file.with_extension("new");
    let text = serde_json::to_string_pretty(what).expect("all keys are text") + "\n";
    let written = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&new)
        .and_then(|mut to| to.write_all(text.as_bytes()).and_then(|()| to.sync_all()))
        .and_then(|()| fs::rename(&new, file));
    written.map_err(|problem| format!("{} can't be written: {problem}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_colors_leave_the_file_of_the_window() {
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../format/settings.json");
        let given = |colors: &[(&str, u8)]| colors.iter().map(|(folder, at)| ((*folder).to_owned(), *at)).collect();
        assert_eq!(colors(&example), Ok(given(&[("/home/ada/harbor", 0), ("/home/ada/lighthouse", 3)])));

        let folder = std::env::temp_dir().join(format!("projectile-colors-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let read = |text: &str| {
            fs::write(folder.join("window.json"), text).unwrap();
            colors(&folder.join("settings.json"))
        };
        let odd = r#"{"projects": {"colors": {"/a": 1, "/b": -1, "/c": 1e9, "/d": "typed", "/e": null}}, "text-box": "typed"}"#;
        assert_eq!(read(odd), Ok(given(&[("/a", 1)])));
        assert_eq!(read(r#"{"text-box": {"text": "typed"}}"#), Ok(BTreeMap::new()), "the window gave none yet");
        for broken in
            [r#"{"projects": "typed"}"#, r#"{"projects": {"colors": "typed"}}"#, r#"{"text-box": "typed" typed"#]
        {
            let why = read(broken).unwrap_err();
            assert!(why.contains("mistake in line 1, column") && !why.contains("typed"), "{why}");
        }
        fs::remove_file(folder.join("window.json")).unwrap();
        assert_eq!(colors(&folder.join("settings.json")), Ok(BTreeMap::new()));
        fs::remove_dir(&folder).unwrap();
    }
}
