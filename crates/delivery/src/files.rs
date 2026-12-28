//! Files that are whole at any moment: the new one is written beside the old one, then takes its place.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// `None` when there is no such file.
pub fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(None),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    let what = serde_json::from_str(&text);
    what.map(Some).map_err(|problem| format!("{} has a mistake in it: {problem}", file.display()))
}

/// Writes `what` as JSON, for this user only. It is on the disk when this returns.
pub fn write(file: &Path, what: &impl Serialize) -> Result<(), String> {
    let folder = file.parent().expect("a file is in a folder");
    let new = file.with_extension("new");
    let text = serde_json::to_string_pretty(what).expect("all keys are text") + "\n";
    let written = fs::create_dir_all(folder)
        .and_then(|()| OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&new))
        .and_then(|mut to| to.write_all(text.as_bytes()).and_then(|()| to.sync_all()))
        .and_then(|()| fs::rename(&new, file))
        .and_then(|()| File::open(folder)?.sync_all());
    written.map_err(|problem| format!("{} can't be written: {problem}", file.display()))
}

fn set(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|value| !value.is_empty()).map(PathBuf::from)
}

fn home() -> Result<PathBuf, String> {
    set("HOME").ok_or_else(|| "HOME isn't set, so there is no place for the data.".into())
}

/// Where the team, the tracker and this program keep their data. `team/home.ts` names it too.
pub fn data() -> Result<PathBuf, String> {
    Ok(home()?.join(".local/share/projectile-committing"))
}

/// The settings that the window writes.
pub fn settings() -> Result<PathBuf, String> {
    let config = set("XDG_CONFIG_HOME").filter(|folder| folder.is_absolute());
    let config = match config {
        Some(config) => config,
        None => home()?.join(".config"),
    };
    Ok(config.join("projectile-committing/settings.json"))
}

#[cfg(test)]
pub mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::*;

    /// An empty folder that no other test has.
    pub fn nowhere() -> PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let name = format!("delivery-{}-{}", std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        fs::remove_dir_all(&folder).ok();
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_file_comes_back_as_it_was_written_and_only_for_this_user() {
        use std::os::unix::fs::PermissionsExt as _;
        let folder = nowhere();
        let file = folder.join("inner/a.json");
        assert_eq!(read::<Vec<u32>>(&file), Ok(None));
        write(&file, &[1, 2]).unwrap();
        write(&file, &[3]).unwrap();
        assert_eq!(read(&file), Ok(Some(vec![3])));
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(folder.join("inner")).unwrap().count(), 1, "nothing half written stays");
        fs::write(&file, "[3").unwrap();
        assert!(read::<Vec<u32>>(&file).unwrap_err().contains("a.json has a mistake in it"));
        fs::remove_dir_all(folder).unwrap();
    }
}
