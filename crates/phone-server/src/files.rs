//! The files that this program shares with the others, and its own. All of its own are for the user only.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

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
