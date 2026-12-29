//! Keeps the computer awake.

use std::io::Read as _;
use std::process::{ChildStdin, Command, Stdio};
use std::sync::Arc;
use std::thread;

use crate::harness;

pub trait Awake {
    /// Whether the computer has to stay awake from now on. It is told only when that changes.
    fn stay(&mut self, awake: bool);
}

/// Through `systemd-inhibit`, which holds the lock for as long as the program under it runs. That one is `cat`, which
/// ends when nobody holds the other end of its input any more. So the lock goes with this program, however it ends.
pub struct Inhibit {
    held: Option<ChildStdin>,
    tell: Arc<dyn Fn(Option<String>) + Send + Sync>,
}

/// `--what=sleep` lets the screen turn off, and closing the lid still puts the computer to sleep.
const INHIBIT: [&str; 6] = [
    "systemd-inhibit",
    "--what=sleep",
    "--mode=block",
    "--who=Projectile Committing",
    "--why=An agent is working",
    "cat",
];

impl Inhibit {
    pub fn new(tell: impl Fn(Option<String>) + Send + Sync + 'static) -> Inhibit {
        Inhibit { held: None, tell: Arc::new(tell) }
    }
}

impl Awake for Inhibit {
    fn stay(&mut self, awake: bool) {
        self.held = if awake { hold(&INHIBIT, self.tell.clone()) } else { None };
    }
}

fn hold(command: &[&str], tell: Arc<dyn Fn(Option<String>) + Send + Sync>) -> Option<ChildStdin> {
    let (program, args) = command.split_first().expect("a program");
    let mut held = Command::new(program);
    held.args(args).env_remove(harness::PASSWORD).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut held = match held.spawn() {
        Ok(held) => held,
        Err(problem) => {
            let why =
                format!("The computer may fall asleep while an agent works: `{program}` doesn't start: {problem}");
            tell(Some(why));
            return None;
        }
    };
    let input = held.stdin.take();
    thread::spawn(move || {
        let mut why = String::new();
        held.stderr.take().expect("piped").read_to_string(&mut why).ok();
        let ended = held.wait();
        let well = ended.is_ok_and(|ended| ended.success());
        tell((!well).then(|| format!("The computer may fall asleep while an agent works: {}", why.trim())));
    });
    input
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;
    use std::time::Duration;

    use super::*;

    #[test]
    fn the_program_that_holds_it_ends_when_it_is_let_go() {
        // `sh` stands in for `systemd-inhibit`, which runs the program behind it in the same way.
        let (tell, told) = channel();
        let tell = move |what: Option<String>| tell.send(what).unwrap();
        let held = hold(&["sh", "-c", "cat; echo let go >&2; exit 1"], Arc::new(tell));
        assert!(told.recv_timeout(Duration::from_millis(300)).is_err(), "it holds on");
        drop(held);
        assert!(told.recv_timeout(Duration::from_secs(10)).unwrap().unwrap().ends_with("let go"));
        let (tell, told) = channel();
        drop(hold(&["cat"], Arc::new(move |what| tell.send(what).unwrap())));
        assert_eq!(told.recv_timeout(Duration::from_secs(10)), Ok(None), "then nothing is wrong any more");
    }

    #[test]
    fn a_system_without_it_is_said() {
        let (tell, told) = channel();
        assert!(hold(&["/nowhere/inhibit"], Arc::new(move |what| tell.send(what).unwrap())).is_none());
        assert!(told.recv().unwrap().unwrap().contains("/nowhere/inhibit"));
    }
}
