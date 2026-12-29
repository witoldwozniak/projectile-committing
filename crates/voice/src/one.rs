//! Only one program listens for each user. With two windows switched to voice, everything would go to two agents.
//!
//! Whoever listens holds a lock, which the system lets go of when the program dies. The file has the name of the thread
//! that is talked with, for the others. They can ask for the microphone at a socket beside it.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// What somebody says who wants to listen instead.
const MOVE: &[u8] = b"move";
/// How long the other one may take to let go.
const PATIENCE: Duration = Duration::from_secs(3);

/// This program is the one that listens, until this is dropped.
pub struct Only {
    ended: Arc<AtomicBool>,
    socket: PathBuf,
    /// Last, so that nobody else has the socket's place before it is free.
    _lock: File,
}

pub enum Taken {
    Here(Only),
    /// Another one listens, for the thread with this name.
    Elsewhere(String),
}

fn socket(lock: &Path) -> PathBuf {
    lock.with_extension("socket")
}

/// Begins to listen for the thread `name`, unless another program does. `moved` is called when another one asked to listen
/// instead. `take`: ask that of whoever listens now.
pub fn take(path: &Path, name: &str, take: bool, moved: impl Fn() + Send + 'static) -> Result<Taken, String> {
    let failed =
        |why: std::io::Error| format!("Whether another window listens can't be found out ({}): {why}", path.display());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    // Not emptied, because the name in it is whoever listens.
    let mut options = OpenOptions::new();
    let mut lock =
        options.read(true).write(true).create(true).truncate(false).mode(0o600).open(path).map_err(failed)?;
    let since = Instant::now();
    let mut asked = false;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(why)) => return Err(failed(why)),
            Err(TryLockError::WouldBlock) if !take || since.elapsed() >= PATIENCE => {
                let mut name = String::new();
                lock.read_to_string(&mut name).map_err(failed)?;
                return Ok(Taken::Elsewhere(name));
            }
            Err(TryLockError::WouldBlock) => {
                // It may have just begun, and have no socket yet.
                asked = asked || UnixStream::connect(socket(path)).and_then(|mut other| other.write_all(MOVE)).is_ok();
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    lock.set_len(0).and_then(|()| lock.rewind()).and_then(|()| lock.write_all(name.as_bytes())).map_err(failed)?;
    let socket = socket(path);
    // A program that was killed leaves it behind. Nobody else has the lock.
    match fs::remove_file(&socket) {
        Err(why) if why.kind() != ErrorKind::NotFound => return Err(failed(why)),
        _ => {}
    }
    let ended = Arc::new(AtomicBool::new(false));
    let only = Only { ended: ended.clone(), socket: socket.clone(), _lock: lock };
    let listener = UnixListener::bind(&socket).map_err(failed)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).map_err(failed)?;
    thread::spawn(move || {
        for stream in listener.incoming() {
            if ended.load(Ordering::SeqCst) {
                return;
            }
            let asks = stream.and_then(|mut stream| {
                stream.set_read_timeout(Some(Duration::from_secs(1)))?;
                let mut said = [0; MOVE.len()];
                stream.read_exact(&mut said)?;
                Ok(said == MOVE)
            });
            // Somebody who hung up or said something else wants nothing.
            if asks.unwrap_or(false) {
                moved();
            }
        }
    });
    Ok(Taken::Here(only))
}

impl Drop for Only {
    fn drop(&mut self) {
        self.ended.store(true, Ordering::SeqCst);
        // It waits for somebody to come.
        UnixStream::connect(&self.socket).ok();
        fs::remove_file(&self.socket).ok();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    fn place(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("voice-one-{}-{name}", std::process::id())).join("voice.lock")
    }

    fn here(taken: Result<Taken, String>) -> Only {
        match taken.unwrap() {
            Taken::Here(only) => only,
            Taken::Elsewhere(name) => panic!("it is with {name}"),
        }
    }

    #[test]
    fn a_second_one_hears_where_it_is_until_the_first_ends() {
        let path = place("second");
        let first = here(take(&path, "lamps", false, || {}));
        for _ in 0..2 {
            assert!(matches!(take(&path, "rooms", false, || {}).unwrap(), Taken::Elsewhere(name) if name == "lamps"));
        }
        drop(first);
        let second = here(take(&path, "rooms", false, || {}));
        assert!(matches!(take(&path, "lamps", false, || {}).unwrap(), Taken::Elsewhere(name) if name == "rooms"));
        drop(second);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn it_moves_when_somebody_asks_and_never_belongs_to_both() {
        let path = place("moves");
        let (asked, asks) = channel();
        let first = here(take(&path, "lamps", false, move || asked.send(()).unwrap()));
        let holder = thread::spawn(move || {
            asks.recv_timeout(Duration::from_secs(10)).expect("it is asked");
            drop(first);
        });
        let second = here(take(&path, "rooms", true, || {}));
        holder.join().unwrap();
        // One that was killed leaves its socket behind.
        drop(second);
        fs::write(socket(&path), "").unwrap();
        drop(here(take(&path, "rooms", false, || {})));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
