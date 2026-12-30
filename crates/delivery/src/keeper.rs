//! Starts the tracker, and starts it again when it stops.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::net::TcpListener;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::os::unix::process::CommandExt as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use types::tracker::{Access, Tokens};

use crate::{files, harness, tracker};

/// How often it looks whether the tracker still runs.
const LOOK: Duration = Duration::from_millis(500);
/// The wait before a new start. It doubles with each start that didn't last.
const AGAIN: Duration = Duration::from_millis(500);
const AGAIN_AT_MOST: Duration = Duration::from_secs(30);
/// The user is told of so many ends in a row. Fewer are only written to standard error, because it runs again at once.
const TOLD: u32 = 3;
/// A tracker that ran for this long was a good start.
const LASTED: Duration = Duration::from_secs(60);
/// How long the tracker may take to stop.
const STOP: Duration = Duration::from_secs(5);

/// Ends the tracker when it is dropped, and leaves `tracker.json` for the next one: the agents that run were told of it.
pub struct Keeper {
    stop: Option<Sender<Orderly>>,
    thread: Option<JoinHandle<()>>,
}

/// Keeps `program` running on the data in `folder`. `tell` gets what goes wrong, and `None` when it runs again.
pub fn keep(program: OsString, folder: PathBuf, tell: impl Fn(Option<String>) + Send + 'static) -> Keeper {
    let (stop, stopped) = channel();
    let thread = thread::spawn(move || run(&program, &folder, &stopped, &tell));
    Keeper { stop: Some(stop), thread: Some(thread) }
}

/// The end that was asked for. After it nobody needs `tracker.json` any more.
struct Orderly;

/// Why it ends.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Orderly,
    /// This program failed.
    Dropped,
}

impl Keeper {
    /// Ends the tracker in order, and removes `tracker.json`.
    pub fn stop(self) {
        self.stop.as_ref().expect("it is taken only at the end").send(Orderly).ok();
    }
}

impl Drop for Keeper {
    fn drop(&mut self) {
        self.stop = None;
        if let Some(thread) = self.thread.take() {
            thread.join().expect("the tracker's keeper ends well");
        }
    }
}

/// Waits for `time`, or until the end.
fn wait(stopped: &Receiver<Orderly>, time: Duration) -> Option<End> {
    match stopped.recv_timeout(time) {
        Ok(Orderly) => Some(End::Orderly),
        Err(RecvTimeoutError::Disconnected) => Some(End::Dropped),
        Err(RecvTimeoutError::Timeout) => None,
    }
}

fn run(program: &OsString, folder: &Path, stopped: &Receiver<Orderly>, tell: &impl Fn(Option<String>)) {
    let mut again = AGAIN;
    let mut ends = 0;
    loop {
        let started = Instant::now();
        match start(program, folder) {
            // It doesn't get better by itself.
            Err(why) => tell(Some(why)),
            Ok(mut child) => {
                let mut said = false;
                let ended = loop {
                    if let Some(why) = wait(stopped, LOOK) {
                        end(&mut child);
                        // Only a tracker that stopped on purpose may get other tokens the next time.
                        if why == End::Orderly {
                            fs::remove_file(folder.join(tracker::ACCESS)).ok();
                        }
                        return;
                    }
                    if let Some(ended) = child.try_wait().expect("the tracker is our own process") {
                        break ended;
                    }
                    if started.elapsed() >= LASTED {
                        (ends, again) = (0, AGAIN);
                    }
                    if !said && ends < TOLD && started.elapsed() >= 2 * LOOK {
                        said = true;
                        tell(None);
                    }
                };
                ends += 1;
                if ends >= TOLD {
                    tell(Some(stopped_words(ended, folder)));
                } else {
                    eprintln!("The tracker stopped ({ended}) and is started again.");
                }
            }
        }
        if wait(stopped, again).is_some() {
            return;
        }
        again = (again * 2).min(AGAIN_AT_MOST);
    }
}

/// The program says in its last line why it ended, and what to do. After a crash it may say nothing.
fn stopped_words(ended: ExitStatus, folder: &Path) -> String {
    let log = log(folder);
    let last = files::last_line(&log).unwrap_or_else(|| ended.to_string());
    format!("What they need stops right after each start. It says: {last}")
}

fn log(folder: &Path) -> PathBuf {
    folder.join("tracker.log")
}

/// SIGTERM lets the tracker finish what it writes.
fn end(child: &mut Child) {
    let id = libc::pid_t::try_from(child.id()).expect("a process id");
    // SAFETY: it takes two numbers. The process wasn't waited for, so the id is still its own.
    unsafe { libc::kill(id, libc::SIGTERM) };
    let start = Instant::now();
    while child.try_wait().expect("the tracker is our own process").is_none() {
        if start.elapsed() > STOP {
            child.kill().ok();
            child.wait().ok();
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

fn start(program: &OsString, folder: &Path) -> Result<Child, String> {
    fs::create_dir_all(folder).map_err(|problem| format!("{} can't be made: {problem}", folder.display()))?;
    let file = folder.join(tracker::ACCESS);
    give_proof(&file)?;
    match tracker::access(folder)? {
        // OpenCode was told of it at its start, so a new tracker has to be where the last one was. The file isn't written
        // again: that would fail on a full disk.
        Some(access) if gets_free(&access) => only_ours(&file)?,
        Some(access) => {
            return Err(format!(
                "The tracker can't start, because another program is at its address, {}. The agents that run were told of that \
                 address, so it can't take another one. End that program, or stop the team, delete {} and start it again.",
                access.url,
                file.display()
            ));
        }
        None => files::write(&file, &new_access()?)?,
    }
    let log_file = log(folder);
    let log = OpenOptions::new().append(true).create(true).mode(0o600).open(&log_file);
    let log = log.map_err(|problem| format!("{} can't be written: {problem}", log_file.display()))?;
    let same = log.try_clone().map_err(|problem| format!("{}: {problem}", log_file.display()))?;
    let mut command = Command::new(program);
    command.arg(folder).stdin(Stdio::null()).stdout(same).stderr(log);
    // The tracker has nothing to do with OpenCode.
    command.env_remove(harness::PASSWORD);
    let us = std::process::id();
    // SAFETY: it only makes two system calls, which are allowed between fork and exec.
    unsafe {
        command.pre_exec(move || {
            // Killed, this program can't end the tracker, and a second one must not write to the same database.
            if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM) != 0 {
                return Err(io::Error::last_os_error());
            }
            if libc::getppid() == us.cast_signed() { Ok(()) } else { Err(io::ErrorKind::Interrupted.into()) }
        });
    }
    let program = program.display();
    command.spawn().map_err(|problem| format!("The tracker `{program}` doesn't start: {problem}"))
}

/// A file from before trackers proved who they are gets a secret for that. Its address and tokens stay, because OpenCode may
/// have been told of them.
fn give_proof(file: &Path) -> Result<(), String> {
    let Some(mut access) = files::read::<serde_json::Value>(file)? else { return Ok(()) };
    match access.as_object_mut() {
        Some(fields) if !fields.contains_key("proof") => fields.insert("proof".into(), token()?.into()),
        _ => return Ok(()),
    };
    files::write(file, &access)
}

/// The tracker doesn't start with a file that others may read.
fn only_ours(file: &Path) -> Result<(), String> {
    fs::set_permissions(file, fs::Permissions::from_mode(0o600))
        .map_err(|problem| format!("The rights of {} can't be set: {problem}", file.display()))
}

/// Whether nobody listens at the tracker's address, or soon nobody does: a tracker whose keeper was killed is just ending.
fn gets_free(access: &Access) -> bool {
    let Some(address) = access.url.strip_prefix("http://") else { return false };
    let start = Instant::now();
    loop {
        if TcpListener::bind(address).is_ok() {
            return true;
        }
        if start.elapsed() > STOP {
            return false;
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn new_access() -> Result<Access, String> {
    let port = TcpListener::bind("127.0.0.1:0").and_then(|listener| listener.local_addr());
    let address = port.map_err(|problem| format!("There is no free port for the tracker: {problem}"))?;
    let tokens = Tokens { window: token()?, agents: token()?, delivery: token()? };
    Ok(Access { url: format!("http://{address}"), tokens, proof: token()? })
}

fn token() -> Result<String, String> {
    let mut random = [0; 32];
    getrandom::fill(&mut random).map_err(|problem| format!("The system has no random numbers: {problem}"))?;
    Ok(random.iter().map(|byte| format!("{byte:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::files::tests::nowhere;

    fn until(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(20), "waited too long for {what}");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// A tracker that writes its process id into the folder and waits.
    fn stand_in(folder: &Path) -> OsString {
        let file = folder.join("stand-in");
        fs::write(&file, "#!/bin/sh\necho $$ >> \"$1/pids\"\necho 'The lamp is out.'\nexec sleep 600\n").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        file.into()
    }

    fn pids(folder: &Path) -> Vec<i32> {
        let text = fs::read_to_string(folder.join("pids")).unwrap_or_default();
        text.lines().filter_map(|line| line.parse().ok()).collect()
    }

    fn runs(pid: i32) -> bool {
        // SAFETY: signal 0 only asks.
        unsafe { libc::kill(pid, 0) == 0 }
    }

    #[test]
    fn a_tracker_that_stops_is_started_again_with_the_same_sign_in() {
        let folder = nowhere();
        let said = Arc::new(Mutex::new(Vec::new()));
        let told = said.clone();
        let keeper = keep(stand_in(&folder), folder.clone(), move |what| told.lock().unwrap().push(what));
        until("the first start", || pids(&folder).len() == 1);
        let access = tracker::access(&folder).unwrap().unwrap();
        assert!([&access.tokens.window, &access.tokens.agents].iter().all(|token| token.len() == 64));
        assert_ne!(access.tokens.window, access.tokens.agents);
        assert_eq!(access.proof.len(), 64);
        assert!(![&access.tokens.window, &access.tokens.agents, &access.tokens.delivery].contains(&&access.proof));
        for ends in 1..=3 {
            assert!(!said.lock().unwrap().iter().any(Option::is_some), "it ended {} times", ends - 1);
            // SAFETY: it is the stand-in that this test started.
            unsafe { libc::kill(*pids(&folder).last().unwrap(), libc::SIGKILL) };
            until("the next start", || pids(&folder).len() == ends + 1);
            assert_eq!(tracker::access(&folder).unwrap().unwrap(), access);
        }
        assert!(said.lock().unwrap().iter().flatten().any(|why| why.ends_with("It says: The lamp is out.")));
        keeper.stop();
        assert!(!runs(*pids(&folder).last().unwrap()), "it ends with its keeper");
        assert_eq!(tracker::access(&folder), Ok(None));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_sign_in_stays_when_this_program_fails() {
        let folder = nowhere();
        let keeper = keep(stand_in(&folder), folder.clone(), |_| {});
        until("the start", || pids(&folder).len() == 1);
        let access = tracker::access(&folder).unwrap();
        assert!(access.is_some());
        drop(keeper);
        assert!(!runs(pids(&folder)[0]), "it ends with its keeper");
        assert_eq!(tracker::access(&folder).unwrap(), access);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_new_start_does_not_need_to_write_the_file() {
        let folder = nowhere();
        let file = folder.join(tracker::ACCESS);
        files::write(&file, &new_access().unwrap()).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();
        // In the way of every write, as a full disk is.
        fs::create_dir(file.with_extension("new")).unwrap();
        let mut child = start(&stand_in(&folder), &folder).unwrap();
        end(&mut child);
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_file_from_before_the_proof_gets_one_and_keeps_the_rest() {
        let folder = nowhere();
        let file = folder.join(tracker::ACCESS);
        let new = new_access().unwrap();
        files::write(&file, &serde_json::json!({ "url": new.url, "tokens": new.tokens })).unwrap();
        let mut child = start(&stand_in(&folder), &folder).unwrap();
        end(&mut child);
        let access = tracker::access(&folder).unwrap().unwrap();
        assert_eq!((access.url, access.tokens, access.proof.len()), (new.url, new.tokens, 64));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_address_that_somebody_else_took_is_said_and_not_changed() {
        let folder = nowhere();
        let taken = TcpListener::bind("127.0.0.1:0").unwrap();
        let access = Access { url: format!("http://{}", taken.local_addr().unwrap()), ..new_access().unwrap() };
        files::write(&folder.join(tracker::ACCESS), &access).unwrap();
        let why = start(&stand_in(&folder), &folder).unwrap_err();
        assert!(why.contains(&access.url), "{why}");
        assert_eq!((tracker::access(&folder), pids(&folder).len()), (Ok(Some(access)), 0));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_tracker_that_is_not_installed_is_said() {
        let folder = nowhere();
        let (tell, told) = channel();
        let keeper = keep("/nowhere/tracker".into(), folder.clone(), move |what| {
            tell.send(what).ok();
        });
        let said = told.recv_timeout(Duration::from_secs(5)).unwrap().unwrap();
        assert!(said.contains("/nowhere/tracker"), "{said}");
        drop(keeper);
        fs::remove_dir_all(folder).unwrap();
    }
}
