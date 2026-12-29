//! Only one program listens for each user, whether for voice or to dictate. With two of them, what is said for one would go
//! to the other's agent too.
//!
//! Whoever listens holds a lock, which the system lets go of when the program dies. The file says who that is, for the
//! others. They can ask voice for the microphone at a socket beside it. A dictation is short, and gives it to nobody.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Seek, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

/// How long the other one may take to let go.
pub const PATIENCE: Duration = Duration::from_secs(3);

/// Whoever listens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// For the thread with this name.
    Voice(String),
    Dictation,
}

impl Who {
    fn written(&self) -> String {
        match self {
            Who::Voice(name) => format!("{VOICE}{name}"),
            Who::Dictation => DICTATION.into(),
        }
    }

    /// Whoever has just begun may not have written it down yet.
    fn read(text: &str) -> Who {
        if text == DICTATION { Who::Dictation } else { Who::Voice(text.strip_prefix(VOICE).unwrap_or_default().into()) }
    }
}

const VOICE: &str = "voice ";
const DICTATION: &str = "dictation";

/// This program is the one that listens, until this is dropped.
pub struct Only {
    /// Where voice can be asked to stop, and what ends that. A dictation can't be asked.
    asked: Option<(Arc<AtomicBool>, PathBuf)>,
    lock: File,
}

pub enum Taken {
    Here(Only),
    /// Another one listens.
    Elsewhere(Who),
}

fn socket(lock: &Path) -> PathBuf {
    lock.with_extension("socket")
}

/// Where the lock is, beside what the user chose for voice.
pub fn beside(choices: &Path) -> PathBuf {
    choices.with_extension("lock")
}

/// Begins to listen as `who`, unless another program does. Voice is asked to stop when there is some `patience`, and nothing
/// listens until it did: whoever doesn't answer keeps the microphone. `moved` is called when another one asks for it, with
/// who that is.
pub fn take(path: &Path, who: &Who, patience: Duration, moved: impl Fn(Who) + Send + 'static) -> Result<Taken, String> {
    let failed =
        |why: std::io::Error| format!("Whether another window listens can't be found out ({}): {why}", path.display());
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).map_err(failed)?;
    }
    // Not emptied, because what is in it is whoever listens.
    let mut options = OpenOptions::new();
    let mut lock =
        options.read(true).write(true).create(true).truncate(false).mode(0o600).open(path).map_err(failed)?;
    let since = Instant::now();
    let mut asked = false;
    loop {
        match lock.try_lock() {
            Ok(()) => break,
            Err(TryLockError::Error(why)) => return Err(failed(why)),
            Err(TryLockError::WouldBlock) => {
                let mut text = String::new();
                lock.rewind().and_then(|()| lock.read_to_string(&mut text)).map_err(failed)?;
                let other = Who::read(&text);
                let both_dictate = (who, &other) == (&Who::Dictation, &Who::Dictation);
                if both_dictate || since.elapsed() >= patience {
                    return Ok(Taken::Elsewhere(other));
                }
                // It may have just begun, and have no socket yet.
                let ask =
                    || UnixStream::connect(socket(path)).and_then(|mut to| to.write_all(who.written().as_bytes()));
                asked = asked || ask().is_ok();
                thread::sleep(Duration::from_millis(10));
            }
        }
    }
    lock.set_len(0)
        .and_then(|()| lock.rewind())
        .and_then(|()| lock.write_all(who.written().as_bytes()))
        .map_err(failed)?;
    if *who == Who::Dictation {
        return Ok(Taken::Here(Only { asked: None, lock }));
    }
    let socket = socket(path);
    // A program that was killed leaves it behind. Nobody else has the lock.
    match fs::remove_file(&socket) {
        // A path that is too long for a socket can still be one for a file.
        Err(why) if why.kind() != ErrorKind::NotFound => return Err(failed(why)),
        _ => {}
    }
    let listener = match UnixListener::bind(&socket) {
        Ok(listener) => listener,
        // The system takes only short paths for a socket. Then nobody can ask, and whoever would hears that this one doesn't
        // stop.
        Err(why) if why.kind() == ErrorKind::InvalidInput => return Ok(Taken::Here(Only { asked: None, lock })),
        Err(why) => return Err(failed(why)),
    };
    let ended = Arc::new(AtomicBool::new(false));
    let only = Only { asked: Some((ended.clone(), socket.clone())), lock };
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o600)).map_err(failed)?;
    thread::spawn(move || {
        for stream in listener.incoming() {
            if ended.load(Ordering::SeqCst) {
                return;
            }
            let asks = stream.and_then(|stream| {
                stream.set_read_timeout(Some(Duration::from_secs(1)))?;
                let mut said = String::new();
                // A name can be long, and nobody has to say more than who they are.
                stream.take(4096).read_to_string(&mut said)?;
                Ok(said)
            });
            // Somebody who hung up or said something else wants nothing.
            if let Ok(said) = asks
                && (said == DICTATION || said.starts_with(VOICE))
            {
                moved(Who::read(&said));
            }
        }
    });
    Ok(Taken::Here(only))
}

impl Drop for Only {
    fn drop(&mut self) {
        if let Some((ended, socket)) = &self.asked {
            ended.store(true, Ordering::SeqCst);
            // It waits for somebody to come.
            UnixStream::connect(socket).ok();
            fs::remove_file(socket).ok();
        }
        // Last, so that nobody else has the socket's place before it is free. Closing the file isn't enough: a program that is
        // just being started has a copy of it for a moment, and the lock with it. When this fails, closing it is what is left.
        self.lock.unlock().ok();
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
            Taken::Elsewhere(who) => panic!("it is with {who:?}"),
        }
    }

    fn voice(name: &str) -> Who {
        Who::Voice(name.into())
    }

    const AT_ONCE: Duration = Duration::ZERO;

    fn elsewhere(path: &Path, who: &Who, patience: Duration) -> Who {
        match take(path, who, patience, |_| {}).unwrap() {
            Taken::Here(_) => panic!("nobody else has it"),
            Taken::Elsewhere(who) => who,
        }
    }

    #[test]
    fn a_second_one_hears_where_it_is_until_the_first_ends() {
        let path = place("second");
        let first = here(take(&path, &voice("lamps"), AT_ONCE, |_| {}));
        assert_eq!([(); 2].map(|()| elsewhere(&path, &voice("rooms"), AT_ONCE)), [voice("lamps"), voice("lamps")]);
        drop(first);
        let second = here(take(&path, &voice("rooms"), AT_ONCE, |_| {}));
        assert_eq!(elsewhere(&path, &voice("lamps"), AT_ONCE), voice("rooms"));
        drop(second);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn it_is_free_at_once_also_while_a_copy_of_the_file_is_open() {
        let path = place("copy");
        let first = here(take(&path, &voice("lamps"), AT_ONCE, |_| {}));
        let _copy = first.lock.try_clone().unwrap();
        drop(first);
        drop(here(take(&path, &voice("rooms"), AT_ONCE, |_| {})));
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    /// The system takes no more than 107 bytes for a socket.
    #[test]
    fn a_very_long_path_only_means_that_nobody_can_ask() {
        let path = place(&"deep".repeat(40));
        for who in [Who::Dictation, voice("lamps")] {
            let only = here(take(&path, &who, AT_ONCE, |_| {}));
            assert_eq!(elsewhere(&path, &voice("rooms"), Duration::from_millis(50)), who);
            drop(only);
        }
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn it_moves_when_somebody_asks_and_never_belongs_to_both() {
        for asks in [voice("rooms"), Who::Dictation] {
            let path = place("moves");
            let (asked, heard) = channel();
            let first = here(take(&path, &voice("lamps"), AT_ONCE, move |who| asked.send(who).unwrap()));
            let holder = thread::spawn(move || {
                let who = heard.recv_timeout(Duration::from_secs(10)).expect("it is asked");
                drop(first);
                who
            });
            let second = here(take(&path, &asks, Duration::from_secs(10), |_| {}));
            assert_eq!(holder.join().unwrap(), asks);
            drop(second);
            // One that was killed leaves its socket behind.
            fs::write(socket(&path), "").unwrap();
            drop(here(take(&path, &voice("rooms"), AT_ONCE, |_| {})));
            fs::remove_dir_all(path.parent().unwrap()).unwrap();
        }
    }

    #[test]
    fn whoever_does_not_answer_keeps_it_and_nobody_else_listens() {
        let path = place("silent");
        let silent = here(take(&path, &voice("lamps"), AT_ONCE, |_| {}));
        assert_eq!(elsewhere(&path, &Who::Dictation, Duration::from_millis(100)), voice("lamps"));
        drop(silent);
        // A dictation isn't asked for it, but may have just ended in the same window.
        let dictation = here(take(&path, &Who::Dictation, AT_ONCE, |_| {}));
        assert_eq!(elsewhere(&path, &voice("lamps"), AT_ONCE), Who::Dictation);
        assert_eq!(elsewhere(&path, &Who::Dictation, Duration::from_secs(60)), Who::Dictation, "it says so at once");
        let ends = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(dictation);
        });
        drop(here(take(&path, &voice("lamps"), Duration::from_secs(10), |_| {})));
        ends.join().unwrap();
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
