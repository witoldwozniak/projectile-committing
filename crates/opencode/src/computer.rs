//! What only the computer that the window runs on can tell: what its programs say, and what was kept there. A browser has
//! none, so a phone leaves out what needs it.

use types::Time;

/// The programs of this computer, and a small memory.
pub trait Computer: Send + Sync {
    /// Runs `program` with `args`, writes `input` to it, and returns the first line of its output that `wanted` takes.
    /// `None`: there is no such program here.
    fn ask(
        &self,
        program: &str,
        args: &[&str],
        input: &str,
        wanted: &dyn Fn(&str) -> bool,
    ) -> Result<Option<String>, String>;

    /// What was kept under `name`.
    fn recall(&self, name: &str) -> Result<Option<String>, String>;

    fn keep(&self, name: &str, text: &str) -> Result<(), String>;

    /// When the program with the number `pid` started. `host` is the computer that it says it runs on. `None`: this computer
    /// can't tell, or it is another one.
    fn started(&self, pid: u32, host: &str) -> Option<Time>;

    /// The checkout that the worktree in `folder` belongs to. `None`: nothing here says it.
    fn checkout_of(&self, folder: &str) -> Option<String>;
}

#[cfg(not(target_arch = "wasm32"))]
pub use here::ThisComputer;

#[cfg(not(target_arch = "wasm32"))]
mod here {
    use std::io::{BufRead, BufReader, ErrorKind, Write};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::mpsc::{RecvTimeoutError, channel};
    use std::time::{Duration, Instant};

    use types::Time;

    use super::Computer;
    use crate::reasons::of_system;

    /// How long a program may take. They look something up on the internet.
    const PATIENCE: Duration = Duration::from_secs(30);

    pub struct ThisComputer;

    /// Ends with whoever holds it.
    struct Running(Child);

    impl Drop for Running {
        fn drop(&mut self) {
            // It may have ended by itself.
            self.0.kill().ok();
            self.0.wait().ok();
        }
    }

    fn file(name: &str) -> Result<PathBuf, String> {
        let set = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
        let home = || std::env::home_dir().map(|home| home.join(".local/state"));
        let folder = set.or_else(home).ok_or("This computer names no home folder.")?;
        Ok(folder.join("projectile-committing").join(name))
    }

    /// How many ticks a second has in what Linux says about programs, on every kind of computer that OpenCode runs on
    /// (`USER_HZ`).
    const TICKS: f64 = 100.0;

    /// How long this computer had run when a program started, out of its `/proc/<pid>/stat`. The name of the program comes
    /// before that, and can have spaces and brackets in it.
    fn started_after(stat: &str) -> Option<f64> {
        let (_, fields) = stat.rsplit_once(')')?;
        Some(fields.split_whitespace().nth(19)?.parse::<f64>().ok()? / TICKS)
    }

    /// `program`, without what only the window has to know.
    fn asked(program: &str) -> Command {
        let mut command = Command::new(program);
        command.env_remove(crate::PASSWORD);
        command
    }

    impl Computer for ThisComputer {
        fn ask(
            &self,
            program: &str,
            args: &[&str],
            input: &str,
            wanted: &dyn Fn(&str) -> bool,
        ) -> Result<Option<String>, String> {
            // Away from any project, whose settings could make it do more than answer. Nobody else puts files there.
            let alone = file("alone")?;
            std::fs::create_dir_all(&alone)
                .map_err(|e| format!("{} can't be made: {}.", alone.display(), of_system(&e)))?;
            let started = asked(program)
                .args(args)
                .current_dir(alone)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn();
            let mut running = match started {
                Ok(child) => Running(child),
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
                Err(e) => return Err(format!("{program} didn't start: {}.", of_system(&e))),
            };
            // Held open until the answer is here: some take its end for a goodbye.
            let mut stdin = running.0.stdin.take().expect("piped");
            match stdin.write_all(input.as_bytes()).and_then(|()| stdin.flush()) {
                // It answered and left without reading.
                Err(e) if e.kind() != ErrorKind::BrokenPipe => {
                    return Err(format!("{program} didn't listen: {}.", of_system(&e)));
                }
                _ => {}
            }
            let output = BufReader::new(running.0.stdout.take().expect("piped"));
            let (sender, lines) = channel();
            std::thread::spawn(move || {
                // Whoever asked may have heard enough.
                output.lines().map_while(Result::ok).try_for_each(|line| sender.send(line)).ok();
            });
            let end = Instant::now() + PATIENCE;
            loop {
                match lines.recv_timeout(end.saturating_duration_since(Instant::now())) {
                    Ok(line) if wanted(&line) => return Ok(Some(line)),
                    Ok(_) => {}
                    Err(RecvTimeoutError::Timeout) => return Err(format!("{program} didn't answer in time.")),
                    Err(RecvTimeoutError::Disconnected) => return Err(format!("{program} ended without an answer.")),
                }
            }
        }

        fn checkout_of(&self, folder: &str) -> Option<String> {
            // Git leaves a file there with "gitdir: /checkout/.git/worktrees/name".
            let text = std::fs::read_to_string(std::path::Path::new(folder).join(".git")).ok()?;
            let (checkout, _) = text.strip_prefix("gitdir: ")?.rsplit_once("/.git/worktrees/")?;
            std::path::Path::new(checkout).is_absolute().then(|| checkout.to_owned())
        }

        fn recall(&self, name: &str) -> Result<Option<String>, String> {
            let file = file(name)?;
            match std::fs::read_to_string(&file) {
                Ok(text) => Ok(Some(text)),
                Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
                Err(e) => Err(format!("{} can't be read: {}.", file.display(), of_system(&e))),
            }
        }

        fn keep(&self, name: &str, text: &str) -> Result<(), String> {
            let file = file(name)?;
            let folder = file.parent().expect("a file in a folder");
            let written = std::fs::create_dir_all(folder).and_then(|()| std::fs::write(&file, text));
            written.map_err(|e| format!("{} can't be written: {}.", file.display(), of_system(&e)))
        }

        fn started(&self, pid: u32, host: &str) -> Option<Time> {
            let read = |path: &str| std::fs::read_to_string(path).ok();
            // In a container, its numbers are those of other programs here.
            if read("/proc/sys/kernel/hostname")?.trim() != host {
                return None;
            }
            let after = started_after(&read(&format!("/proc/{pid}/stat"))?)?;
            let runs: f64 = read("/proc/uptime")?.split_whitespace().next()?.parse().ok()?;
            Some(crate::engine::now() - ((runs - after) * 1000.0) as Time)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_program_does_not_get_the_password_of_the_server() {
            let command = asked("cat");
            let removed: Vec<_> = command.get_envs().filter(|(_, value)| value.is_none()).collect();
            assert_eq!(removed, [("OPENCODE_SERVER_PASSWORD".as_ref(), None)]);
        }

        #[test]
        fn a_computer_knows_when_a_program_started() {
            let host = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap();
            let before = crate::engine::now();
            let child = Running(Command::new("sleep").arg("20").spawn().unwrap());
            let after = crate::engine::now();
            std::thread::sleep(Duration::from_millis(300));
            let started = ThisComputer.started(child.0.id(), host.trim()).unwrap();
            assert!((before - 50..=after + 50).contains(&started), "{before} {started} {after}");
            assert_eq!(ThisComputer.started(child.0.id(), "another"), None);
            assert_eq!(ThisComputer.started(u32::MAX, host.trim()), None);
            let stat = "7 (a) S 1 (b) S 1 1 1 0 -1 4 1 0 0 0 0 0 0 0 20 0 1 0 1250 0 0";
            assert_eq!(started_after(stat), Some(12.5));
        }

        /// Git may write its notes differently some day.
        #[test]
        fn a_worktree_says_which_checkout_it_is_from() {
            let all = std::env::temp_dir().join(format!("checkouts-{}", std::process::id()));
            let at = |name: &str| all.join(name).to_str().unwrap().to_owned();
            let git = |args: &[&str]| {
                let mut git = Command::new("git");
                git.args(["-c", "user.name=a", "-c", "user.email=a@example.org", "-c", "commit.gpgsign=false"]);
                let ran = git.args(args).output().unwrap();
                assert!(ran.status.success(), "{args:?} {}", String::from_utf8_lossy(&ran.stderr));
            };
            std::fs::create_dir_all(&all).unwrap();
            for checkout in ["plain", "clone"].map(at) {
                git(&["init", "--quiet", &checkout]);
                git(&["-C", &checkout, "commit", "--quiet", "--allow-empty", "-m", "One"]);
                git(&["-C", &checkout, "worktree", "add", "--quiet", "--detach", &at("tree")]);
                let real = std::fs::canonicalize(&checkout).unwrap();
                assert_eq!(ThisComputer.checkout_of(&at("tree")).as_deref(), real.to_str());
                assert_eq!(ThisComputer.checkout_of(&checkout), None);
                std::fs::remove_dir_all(at("tree")).unwrap();
            }
            std::fs::remove_dir_all(all).unwrap();
        }

        #[test]
        fn a_program_is_asked_and_one_that_is_missing_is_no_error() {
            let ask =
                |program: &str, wanted: &str| ThisComputer.ask(program, &[], "one\ntwo\n", &|line| line == wanted);
            assert_eq!(ask("cat", "two"), Ok(Some("two".into())));
            assert_eq!(ask("no-such-program-here", "two"), Ok(None));
            assert!(ask("true", "two").is_err(), "it ended without an answer");
        }
    }
}
