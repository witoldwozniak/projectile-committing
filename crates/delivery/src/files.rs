//! Files that are whole at any moment: the new one is written beside the old one, then takes its place.

use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read as _, Seek as _, SeekFrom, Write as _};
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// What is in a file.
pub enum Found<T> {
    /// There is no such file.
    Nothing,
    This(T),
    /// It isn't what it has to be, and why.
    Damaged(String),
}

/// Fails when the file can't be read at all.
pub fn look<T: DeserializeOwned>(file: &Path) -> Result<Found<T>, String> {
    let bytes = match fs::read(file) {
        Ok(bytes) => bytes,
        Err(problem) if problem.kind() == ErrorKind::NotFound => return Ok(Found::Nothing),
        Err(problem) => return Err(format!("{} can't be read: {problem}", file.display())),
    };
    let what = serde_json::from_slice(&bytes);
    Ok(what.map_or_else(
        |problem| Found::Damaged(format!("{} has a mistake in it: {problem}", file.display())),
        Found::This,
    ))
}

/// `None` when there is no such file.
pub fn read<T: DeserializeOwned>(file: &Path) -> Result<Option<T>, String> {
    match look(file)? {
        Found::Nothing => Ok(None),
        Found::This(what) => Ok(Some(what)),
        Found::Damaged(why) => Err(why),
    }
}

/// How much of the end of a log is looked at, in bytes, and how much of its last line is said, in characters.
const END: u64 = 4096;
const LINE: usize = 500;

/// The last line of a log with words in it, which mostly says why the program ended. `None` when there is none.
pub fn last_line(log: &Path) -> Option<String> {
    let mut file = File::open(log).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(END))).ok()?;
    let mut end = Vec::new();
    file.take(END).read_to_end(&mut end).ok()?;
    let end = String::from_utf8_lossy(&end);
    // Rust says this after the reason.
    let says = |line: &&str| !line.is_empty() && !line.starts_with("note: ");
    let mut last = end.lines().map(str::trim).rfind(says)?.to_owned();
    // Shorter, and as people write it.
    if let Ok(home) = home() {
        last = last.replace(&format!("{}/", home.display()), "~/");
    }
    let last = crate::letters::shorten(&last, LINE);
    Some(if last.ends_with(['.', '!', '?', '…']) { last } else { last + "." })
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
    #[test]
    fn the_last_line_of_a_log_says_why_a_program_ended() {
        let folder = nowhere();
        let log = folder.join("log");
        assert_eq!(super::last_line(&log), None);
        for (written, last) in [
            ("", None),
            (" \n\n", None),
            ("It starts.\nThe disk is full\n\n", Some("The disk is full.")),
            (
                "It broke.\nnote: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n",
                Some("It broke."),
            ),
        ] {
            super::fs::write(&log, written).unwrap();
            assert_eq!(super::last_line(&log).as_deref(), last);
        }
        // Cut in the middle of a letter, and longer than anybody reads.
        super::fs::write(&log, "ż".repeat(5000)).unwrap();
        assert_eq!(super::last_line(&log).unwrap().chars().count(), super::LINE + 1);
        super::fs::remove_dir_all(folder).unwrap();
    }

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
