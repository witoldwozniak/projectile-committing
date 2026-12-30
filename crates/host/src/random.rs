//! For tests that use the window at random, to find what ends it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::hash::{BuildHasher as _, RandomState};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Set by hand: for how many seconds to go on, and with which number to begin (`dev/README.md`).
const SECONDS: &str = "RANDOM_SECONDS";
const FROM: &str = "RANDOM_FROM";
/// A word for the process that [`apart`] starts. The same one stands in this file in the home that was made for it.
const APART: &str = "RANDOM_APART";
const WORD: &str = "made-for-a-random-test";
/// How long that process may go on after the time that was set. A window that hangs must not hold up everybody.
const LIMIT: Duration = Duration::from_secs(600);
/// How many of the last steps a failure tells.
const TOLD: usize = 40;

/// Numbers that only have to differ. The same seed gives the same ones. A window doesn't always do the same with them: it
/// reads files on threads, and waits by the clock.
pub struct Dice(u64);

impl Dice {
    pub fn new(seed: u64) -> Dice {
        Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    pub fn upto(&mut self, count: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % count as u64) as usize
    }

    /// True once in so many times.
    pub fn one_in(&mut self, times: usize) -> bool {
        self.upto(times) == 0
    }

    pub fn of<T: Clone>(&mut self, all: &[T]) -> T {
        all[self.upto(all.len())].clone()
    }
}

/// The last steps. They are told when the test ends in the middle of them.
pub struct Log {
    what: String,
    steps: RefCell<VecDeque<String>>,
}

impl Log {
    pub fn new(what: String) -> Log {
        Log { what, steps: RefCell::default() }
    }

    pub fn say(&self, step: String) {
        let mut steps = self.steps.borrow_mut();
        steps.push_back(step);
        if steps.len() > TOLD {
            steps.pop_front();
        }
    }
}

impl Drop for Log {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let steps: String = self.steps.borrow().iter().map(|step| format!("    {step}\n")).collect();
            println!("{} did this last:\n{steps}", self.what);
        }
    }
}

/// The numbers for a test, one after the other: `count` of them, or as many as fit into the time that was set by hand.
/// `nth` of `of` that share them, side by side.
pub fn numbers(count: u64, nth: u64, of: u64) -> impl Iterator<Item = u64> {
    let by_hand = |name| std::env::var(name).ok().map(|value| value.parse::<u64>().expect("a number"));
    let from = by_hand(FROM).unwrap_or(1);
    let ends = by_hand(SECONDS).map(|seconds| Instant::now() + Duration::from_secs(seconds));
    let more = move |number: &u64| ends.map_or(*number < count, |ends| Instant::now() < ends);
    (nth..).step_by(of as usize).take_while(more).map(move |number| from + number)
}

/// How many can go on side by side here.
pub fn side_by_side() -> u64 {
    std::thread::available_parallelism().map_or(1, usize::from) as u64
}

/// Whether this process may use the window at random. The first time, the test `name` runs again in a process of its own, and
/// this returns false once that ended well. That process has an empty home, finds no programs and no desktop, and whatever
/// asks the environment for a proxy gets into no network. It ends when this one does.
pub fn apart(name: &str) -> bool {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    if let Ok(word) = std::env::var(APART) {
        let home = std::env::home_dir().expect("a home");
        let made = std::fs::read_to_string(home.join(WORD)).is_ok_and(|made| made == word);
        // Whoever sets the word by hand would use their own home for it.
        assert!(made, "{APART} is only for the process that this test starts. Run the test without it.");
        end_in_time();
        return true;
    }
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    // A short name: the browser puts a socket into the home, or into `/tmp` when its path gets too long.
    let home = std::env::temp_dir().join(format!("random-{}-{count}", std::process::id()));
    // It is deleted in the end, so it has to be a new one.
    std::fs::create_dir(&home).expect("a new folder for the other process");
    let word = format!("{:x}", RandomState::new().hash_one(&home));
    std::fs::write(home.join(WORD), &word).expect("the folder was just made");
    let mut other = Command::new(std::env::current_exe().expect("this program has a path"));
    other.args(["--exact", name, "--include-ignored", "--nocapture"]).env_clear().env(APART, word);
    other.envs([SECONDS, FROM].into_iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
    other.envs(["HOME", "TMPDIR", "XDG_RUNTIME_DIR"].map(|name| (name, &home)));
    // Without the first, the system looks in its own folders. Without the second, it finds the desktop's bus.
    other.env("PATH", home.join("programs"));
    other.env("DBUS_SESSION_BUS_ADDRESS", format!("unix:path={}", home.join("bus").display()));
    other.envs(["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"].map(|name| (name, "http://127.0.0.1:9")));
    other.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut other = other.spawn().expect("this program runs again");
    // It reads this to its end, which comes when this process ends, however that happens.
    let held = other.stdin.take();
    let ended = other.wait_with_output().expect("it is a child of this process");
    drop(held);
    std::fs::remove_dir_all(&home).expect("nobody uses it any more");
    let [said, wrong] = [&ended.stdout, &ended.stderr].map(|said| String::from_utf8_lossy(said));
    assert!(ended.status.success(), "it ended ({}):\n{said}\n{wrong}", ended.status);
    assert!(said.contains(" 1 passed"), "there is no test {name}:\n{said}");
    println!("{said}");
    false
}

/// Ends this process when the one that started it is gone, or when it takes far too long. It leaves its home behind then:
/// no process deletes a folder because a variable names it.
fn end_in_time() {
    let set = std::env::var(SECONDS).ok().and_then(|seconds| seconds.parse().ok()).unwrap_or(0);
    let limit = LIMIT + Duration::from_secs(set);
    std::thread::spawn(move || {
        std::thread::sleep(limit);
        eprintln!("It took longer than {} seconds.", limit.as_secs());
        std::process::exit(1);
    });
    std::thread::spawn(|| {
        std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).ok();
        eprintln!("The process that started this one is gone.");
        std::process::exit(1);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The other process of the test below. By itself it does nothing.
    #[test]
    fn goes_on_until_its_input_ends() {
        if std::env::var_os(APART).is_some() && apart("") {
            std::thread::sleep(Duration::from_secs(30));
        }
    }

    /// Somebody can start it by hand, with the home folder that is really theirs.
    #[test]
    fn the_other_process_deletes_nothing_and_only_starts_in_a_home_made_for_it() {
        let home = std::env::temp_dir().join(format!("random-home-{}", std::process::id()));
        std::fs::create_dir(&home).unwrap();
        std::fs::write(home.join("mine"), "words").unwrap();
        let start = |word| {
            let mut other = Command::new(std::env::current_exe().unwrap());
            other.args(["--exact", "random::tests::goes_on_until_its_input_ends", "--nocapture"]);
            other.env(APART, word).envs(["HOME", "TMPDIR"].map(|name| (name, &home)));
            let ended = other.stdin(Stdio::null()).output().unwrap();
            assert!(!ended.status.success());
            assert_eq!(std::fs::read_to_string(home.join("mine")).unwrap(), "words");
            String::from_utf8_lossy(&ended.stderr).into_owned()
        };
        let refuses = "Run the test without it";
        assert!(start("1").contains(refuses), "nobody made this home for it");
        std::fs::write(home.join(WORD), "a word").unwrap();
        assert!(start("1").contains(refuses), "it was made for another one");
        assert!(start("a word").contains("is gone"));
        std::fs::remove_dir_all(home).unwrap();
    }
}
