//! Replaces one file on this computer, for the editors whose files aren't read whole ([`crate::Answers`]). The new one is
//! written beside it and takes its place in one step, and only if the file is still the one that the user saw.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// Names what a file is now. It differs whenever the file does.
pub fn stamp(path: &Path) -> Result<String, String> {
    let about = fs::metadata(path).and_then(|about| Ok((about.modified()?, about)));
    let (at, about) = about.map_err(|error| format!("{} can't be read: {error}", path.display()))?;
    let at = at.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    #[cfg(unix)]
    let number = std::os::unix::fs::MetadataExt::ino(&about);
    #[cfg(not(unix))]
    let number = 0;
    Ok(format!("{at}-{}-{number}", about.len()))
}

/// A file that nobody wrote to for this long is whole.
const REST: Duration = Duration::from_secs(1);
/// How long a file that is written on and on is waited for. Less than closing it waits for its page.
const LONGEST: Duration = Duration::from_secs(5);

/// How long ago somebody wrote to it. `None` when that can't be said.
fn age(path: &Path) -> Option<Duration> {
    fs::metadata(path).ok()?.modified().ok()?.elapsed().ok()
}

/// Looks into the file at `path` with `read`. Another program can be in the middle of writing it, and then it looks broken.
/// So when that fails right after somebody wrote to it, it is looked at again once it rests, before anybody is told.
pub fn read_whole<T>(path: &Path, mut read: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    let began = Instant::now();
    loop {
        let seen = stamp(path);
        let found = read();
        let fresh = || age(path).is_some_and(|age| age < REST) || stamp(path) != seen;
        if found.is_ok() || began.elapsed() >= LONGEST || !fresh() {
            return found;
        }
        while let Some(left) = age(path).and_then(|age| REST.checked_sub(age)).filter(|left| !left.is_zero())
            && began.elapsed() < LONGEST
        {
            std::thread::sleep(left.min(LONGEST.saturating_sub(began.elapsed())));
        }
    }
}

/// The file itself, also when `path` is a link to it or doesn't exist yet.
pub fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| {
        let folder = path.parent().and_then(|folder| fs::canonicalize(folder).ok());
        folder.zip(path.file_name()).map_or_else(|| path.to_owned(), |(folder, name)| folder.join(name))
    })
}

/// Puts what `write` makes at the place it is given in place of the file `path`, which comes from [`real`]. `from` is the
/// [`stamp`] of the file as the user saw it, and `None` for a new one. When this fails, the file is as it was.
///
/// Returns the stamp of what was written. Asking for it afterwards could give that of somebody who was as fast.
pub fn replace(
    path: &Path,
    from: Option<&str>,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<String, String> {
    let name = path.file_name().ok_or("This file has no name.")?.to_string_lossy();
    // It ends like the file, because some programs go by that.
    let beside = path.with_file_name(format!(".{}-{:x}-{name}", std::process::id(), rand()));
    let put = |error: std::io::Error| format!("{} couldn't be replaced: {error}", path.display());
    let done = write(&beside).and_then(|()| {
        // On the disk before it has the name, or a power cut could leave an empty file.
        fs::File::open(&beside).and_then(|file| file.sync_all()).map_err(put)?;
        let Some(from) = from else {
            // Unlike a rename, this never replaces a file.
            let new = stamp(&beside)?;
            return fs::hard_link(&beside, path).map(|()| new).map_err(put);
        };
        // The file could have become a link to another one meanwhile, or be another one.
        if real(path) != path || stamp(path).ok().as_deref() != Some(from) {
            return Err("Somebody else changed this file meanwhile, so your change was left out.".to_owned());
        }
        let rights = fs::metadata(path).map_err(put)?.permissions();
        if rights.readonly() {
            return Err(format!("{} can only be read.", path.display()));
        }
        fs::set_permissions(&beside, rights).map_err(put)?;
        // A file keeps its stamp when it gets another name.
        let new = stamp(&beside)?;
        fs::rename(&beside, path).map(|()| new).map_err(put)
    });
    // There is none left after a rename, and maybe none when it couldn't be written.
    let _ = fs::remove_file(&beside);
    done
}

fn rand() -> u64 {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    u64::from_ne_bytes(bytes)
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Folder {
            let path = std::env::temp_dir().join(format!("editors-replace-{:x}", rand()));
            fs::create_dir(&path).unwrap();
            Folder(real(&path))
        }
        fn names(&self) -> Vec<String> {
            let all = fs::read_dir(&self.0).unwrap().map(|one| one.unwrap().file_name().into_string().unwrap());
            let mut all: Vec<_> = all.collect();
            all.sort();
            all
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            fs::set_permissions(&self.0, fs::Permissions::from_mode(0o700)).unwrap();
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    fn words(words: &'static str) -> impl FnOnce(&Path) -> Result<(), String> {
        move |beside| fs::write(beside, words).map_err(|error| error.to_string())
    }

    #[test]
    fn a_link_stays_one_and_its_file_is_replaced() {
        let folder = Folder::new();
        let (file, link) = (folder.0.join("a.csv"), folder.0.join("link.csv"));
        fs::write(&file, "one").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        symlink(&file, &link).unwrap();
        let path = real(&link);
        let new = replace(&path, Some(&stamp(&path).unwrap()), words("two")).unwrap();
        assert_eq!(new, stamp(&path).unwrap(), "it names the file that is there now");
        assert_eq!(fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640);
        assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
        assert_eq!(folder.names(), ["a.csv", "link.csv"]);
    }

    #[test]
    fn a_file_that_became_another_one_is_left_alone() {
        let folder = Folder::new();
        let (file, other) = (folder.0.join("a.csv"), folder.0.join("other.csv"));
        fs::write(&file, "one").unwrap();
        fs::write(&other, "other").unwrap();
        let before = stamp(&file).unwrap();
        fs::write(&file, "theirs").unwrap();
        assert!(replace(&file, Some(&before), words("mine")).unwrap_err().contains("Somebody else"));
        // Not even when the link leads to a file that looks like it.
        fs::remove_file(&file).unwrap();
        symlink(&other, &file).unwrap();
        assert!(replace(&file, Some(&stamp(&file).unwrap()), words("mine")).is_err());
        assert_eq!(fs::read_to_string(&other).unwrap(), "other");
        fs::remove_file(&file).unwrap();
        assert!(replace(&file, Some(&before), words("mine")).is_err(), "it was deleted");
        assert_eq!(folder.names(), ["other.csv"]);
    }

    #[test]
    fn a_new_one_never_replaces_a_file() {
        let folder = Folder::new();
        let file = folder.0.join("a.csv");
        assert_eq!(replace(&file, None, words("one")).unwrap(), stamp(&file).unwrap());
        assert!(replace(&file, None, words("two")).is_err());
        assert_eq!((fs::read_to_string(&file).unwrap().as_str(), folder.names().len()), ("one", 1));
    }

    #[test]
    fn a_file_is_looked_at_again_only_when_somebody_just_wrote_to_it() {
        let folder = Folder::new();
        let file = folder.0.join("a.json");
        let read = |count: &mut u32| {
            *count += 1;
            let text = fs::read_to_string(&file).map_err(|error| error.to_string())?;
            if text == "whole" { Ok(text) } else { Err(format!("broken: {text}")) }
        };
        let mut count = 0;
        fs::write(&file, "who").unwrap();
        let writer = std::thread::spawn({
            let file = file.clone();
            move || {
                std::thread::sleep(REST / 2);
                fs::write(file, "whole").unwrap();
            }
        });
        assert_eq!(read_whole(&file, || read(&mut count)), Ok("whole".to_owned()));
        writer.join().unwrap();
        // One that stays broken is said once it rests.
        fs::write(&file, "who").unwrap();
        assert_eq!(read_whole(&file, || read(&mut count)), Err("broken: who".to_owned()));
        assert!(age(&file).unwrap() >= REST);
        // Nobody waits for one that has rested, or isn't there.
        count = 0;
        let began = Instant::now();
        assert!(read_whole(&file, || read(&mut count)).is_err());
        fs::remove_file(&file).unwrap();
        assert!(read_whole(&file, || read(&mut count)).is_err());
        assert_eq!(count, 2);
        assert!(began.elapsed() < REST / 2);
    }

    #[test]
    fn a_file_that_is_written_on_and_on_is_not_waited_for_forever() {
        let folder = Folder::new();
        let file = folder.0.join("a.json");
        fs::write(&file, "who").unwrap();
        let ends = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let writer = std::thread::spawn({
            let (file, ends) = (file.clone(), ends.clone());
            move || {
                while !ends.load(std::sync::atomic::Ordering::Relaxed) {
                    fs::write(&file, "who").unwrap();
                    std::thread::sleep(REST / 10);
                }
            }
        });
        let began = Instant::now();
        assert!(read_whole::<()>(&file, || Err("broken".to_owned())).is_err());
        ends.store(true, std::sync::atomic::Ordering::Relaxed);
        writer.join().unwrap();
        assert!(began.elapsed() >= LONGEST && began.elapsed() < LONGEST + 2 * REST);
    }

    #[test]
    fn what_can_only_be_read_is_said() {
        let folder = Folder::new();
        let file = folder.0.join("a.csv");
        fs::write(&file, "one").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o440)).unwrap();
        let said = replace(&file, Some(&stamp(&file).unwrap()), words("two")).unwrap_err();
        assert!(said.contains("can only be read"), "{said}");
        assert_eq!((fs::read_to_string(&file).unwrap().as_str(), folder.names().len()), ("one", 1));
    }
}
