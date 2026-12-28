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
        let folder = home.join(format!("{:016x}", u64::from_ne_bytes(name)));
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

/// Takes away what a program that ended without closing its builds has left. One that can't be looked at stays.
fn forget_left(home: &Path) {
    let Ok(all) = fs::read_dir(home) else { return };
    for folder in all.flatten().filter(|one| one.file_type().is_ok_and(|kind| kind.is_dir())) {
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
        for name in ["crashed", "sooner", "starts"] {
            fs::create_dir(home.join(name)).unwrap();
            fs::write(home.join(name).join("a.blend"), "large").unwrap();
        }
        fs::write(home.join("crashed/lock"), "").unwrap();
        aged(&home.join("crashed"));
        aged(&home.join("sooner"));
        let next = Versions::new(&home).unwrap();
        let there = |name: &str| home.join(name).exists();
        assert_eq!((there("crashed"), there("sooner"), there("starts")), (false, false, true));
        assert!(kept.path.exists() && kept.size > 0, "it is open");
        #[cfg(unix)]
        assert_eq!((next.has_room(1), next.has_room(u64::MAX / 2)), (Ok(true), Ok(false)));
        let folder = open.folder.clone();
        drop((kept, open));
        assert!(!folder.exists());
        drop(next);
        fs::remove_dir_all(home).unwrap();
    }
}
