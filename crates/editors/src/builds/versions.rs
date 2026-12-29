//! Earlier versions of a build, kept while it is open. They can be large, so they lie on the disk, in the app's own cache
//! folder, and not in the folder for temporary files, which many systems have in memory.

use std::fs::{self, DirBuilder, File};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The folder of one open build. It goes when the build is closed.
pub struct Versions {
    folder: PathBuf,
    /// Held as long as this is there. The system lets go of it when the program ends in any way, and then whoever comes next
    /// takes the folder away.
    _lock: File,
}

/// A copy of the build.
pub struct Kept {
    pub path: PathBuf,
    pub size: u64,
}

/// What stays free on the disk besides the copy and the new file.
const FREE: u64 = 100 << 20;
/// A folder can be there for a moment before it is locked.
const FRESH: Duration = Duration::from_secs(60);

/// What such a folder is called, by a random number.
fn name(number: u64) -> String {
    format!("{number:016x}")
}

/// Whether [`name`] makes `folder`.
fn is_ours(folder: &str) -> bool {
    u64::from_str_radix(folder, 16).is_ok_and(|number| name(number) == folder)
}

/// Where all of them are.
pub fn home() -> Option<PathBuf> {
    Some(rune::dirs::AppDirs::new("projectile-committing")?.cache().join("builds"))
}

fn made(folder: &Path) -> Result<(), String> {
    let mut make = DirBuilder::new();
    make.recursive(true);
    // They are the user's own.
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
    make.create(folder).map_err(|error| format!("{} can't be made: {error}", folder.display()))
}

impl Versions {
    pub fn new(home: &Path) -> Result<Versions, String> {
        made(home)?;
        forget_left(home);
        let mut name = [0; 8];
        getrandom::fill(&mut name).expect("the system has random numbers");
        let folder = home.join(self::name(u64::from_ne_bytes(name)));
        made(&folder)?;
        let lock = File::create(folder.join("lock")).map_err(|error| error.to_string())?;
        lock.try_lock().map_err(|error| error.to_string())?;
        Ok(Versions { folder, _lock: lock })
    }

    pub fn is_there(&self) -> bool {
        self.folder.join("lock").exists()
    }

    /// Whether a copy of `size` fits, and after it a new file of about that size.
    pub fn has_room(&self, size: u64) -> Result<bool, String> {
        #[cfg(unix)]
        {
            let disk = rustix::fs::statvfs(&self.folder).map_err(|error| error.to_string())?;
            Ok(disk.f_bavail.saturating_mul(disk.f_frsize) >= size.saturating_mul(2).saturating_add(FREE))
        }
        // There, a copy that doesn't fit fails.
        #[cfg(not(unix))]
        {
            let _ = (size, FREE);
            Ok(true)
        }
    }

    /// Copies the file at `from`.
    pub fn keep(&self, from: &Path) -> Result<Kept, String> {
        let mut name = [0; 8];
        getrandom::fill(&mut name).expect("the system has random numbers");
        let mut kept = Kept { path: self.folder.join(format!("{:016x}.blend", u64::from_ne_bytes(name))), size: 0 };
        kept.size = fs::copy(from, &kept.path).map_err(|error| error.to_string())?;
        Ok(kept)
    }
}

impl Drop for Versions {
    fn drop(&mut self) {
        // What stays is taken away the next time.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Takes away what a program that ended without closing its builds has left. One that can't be looked at stays, and so does
/// all that has another name than ours.
fn forget_left(home: &Path) {
    let Ok(all) = fs::read_dir(home) else { return };
    // A link isn't a folder here, wherever it leads.
    let is_folder = |one: &fs::DirEntry| one.file_type().is_ok_and(|kind| kind.is_dir());
    let ours = all.flatten().filter(|one| is_folder(one) && one.file_name().to_str().is_some_and(is_ours));
    for folder in ours {
        let age = folder.metadata().and_then(|about| about.modified()).ok().and_then(|at| at.elapsed().ok());
        let is_held = match File::open(folder.path().join("lock")) {
            Ok(lock) => lock.try_lock().is_err(),
            Err(_) => false,
        };
        if !is_held && age.is_some_and(|age| age > FRESH) {
            let _ = fs::remove_dir_all(folder.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::*;

    #[test]
    fn what_a_crash_left_is_taken_away_and_nothing_else() {
        let home = std::env::temp_dir().join(format!("projectile-versions-{}", std::process::id()));
        let old = SystemTime::now() - 2 * FRESH;
        let aged = |folder: &Path| File::open(folder).unwrap().set_modified(old).unwrap();
        let open = Versions::new(&home).unwrap();
        let kept = open.keep(&std::env::current_exe().unwrap()).unwrap();
        aged(&open.folder);
        // As a program leaves it that is gone: a lock that nobody holds, or none yet.
        let [crashed, sooner, starts] = [1, 2, 3].map(|number| home.join(name(number)));
        // Somebody else's, some with a name that is almost one of ours. A link leads to a folder that looks like ours.
        let elsewhere = home.with_extension("elsewhere");
        let others = ["mine", "00000000000000001", "000000000000000", "00000000000000AB", "+000000000000001"];
        let others = others.map(|name| home.join(name));
        for folder in [&crashed, &sooner, &starts, &elsewhere].into_iter().chain(&others) {
            fs::create_dir(folder).unwrap();
            fs::write(folder.join("a.blend"), "large").unwrap();
        }
        fs::write(crashed.join("lock"), "").unwrap();
        [&crashed, &sooner, &elsewhere].into_iter().chain(&others).for_each(|folder| aged(folder));
        #[cfg(unix)]
        {
            use rustix::fs::{AtFlags, CWD, Timespec, Timestamps, utimensat};
            let link = home.join(name(4));
            std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
            let long_ago = Timespec { tv_sec: 0, tv_nsec: 0 };
            let times = Timestamps { last_access: long_ago, last_modification: long_ago };
            utimensat(CWD, &link, &times, AtFlags::SYMLINK_NOFOLLOW).unwrap();
        }
        let next = Versions::new(&home).unwrap();
        assert_eq!((crashed.exists(), sooner.exists(), starts.exists()), (false, false, true));
        for folder in others.iter().chain([&elsewhere]) {
            assert!(folder.join("a.blend").exists(), "{} isn't ours", folder.display());
        }
        #[cfg(unix)]
        assert!(home.join(name(4)).is_symlink());
        assert!(kept.path.exists() && kept.size > 0, "it is open");
        #[cfg(unix)]
        assert_eq!((next.has_room(1), next.has_room(u64::MAX / 2)), (Ok(true), Ok(false)));
        let folder = open.folder.clone();
        drop((kept, open));
        assert!(!folder.exists());
        drop(next);
        fs::remove_dir_all(home).unwrap();
        fs::remove_dir_all(elsewhere).unwrap();
    }
}
