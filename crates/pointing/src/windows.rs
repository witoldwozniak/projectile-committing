//! Whether another window of this app is open. A capture says which program was recorded, but not which of its windows,
//! so marks have a place only while there is just one.
//!
//! Each window holds a lock on the same empty file, together with the others. One that can have it for itself is alone.
//! The system lets go of a lock when a program ends, however it ends.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use types::Time;

use crate::folder::now;

pub struct Windows {
    /// `None`: the file can't be had, so nobody knows.
    lock: Option<File>,
    /// Since when this window is known to be alone. `None`: it isn't, or that isn't known.
    alone: Option<Time>,
}

impl Windows {
    /// A window that holds the lock `file` with the others.
    pub fn at(file: &Path) -> Windows {
        let lock = OpenOptions::new().create(true).truncate(false).write(true).open(file).ok();
        let lock = lock.filter(|lock| lock.try_lock_shared().is_ok());
        Windows { lock, alone: None }
    }

    /// The only one there ever was, for scenes.
    pub fn only() -> Windows {
        Windows { lock: None, alone: Some(0) }
    }

    /// Looks again. Between two looks nobody can say what was.
    pub fn look(&mut self) {
        let Some(lock) = &self.lock else { return };
        let alone = lock.try_lock().is_ok();
        // Together with the others again. This waits only while another window looks.
        let shared = lock.unlock().and_then(|()| lock.lock_shared()).is_ok();
        self.alone = (alone && shared).then(|| self.alone.unwrap_or_else(now));
    }

    #[cfg(test)]
    pub fn alone_from(&mut self, start: Time) {
        self.alone = self.alone.map(|_| start);
    }

    /// Whether there was no other window since `start`, as far as was looked.
    pub fn alone_since(&self, start: Time) -> bool {
        self.alone.is_some_and(|alone| alone <= start)
    }
}

/// The lock of all windows. It is in a folder that belongs to the user, where the system has one.
pub fn file() -> PathBuf {
    let own = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).filter(|path| path.is_absolute());
    own.unwrap_or_else(std::env::temp_dir).join("projectile-committing.windows")
}
