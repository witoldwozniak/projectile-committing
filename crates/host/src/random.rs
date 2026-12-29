//! For tests that use the window at random, to find what ends it.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Set by hand: for how many seconds to go on, and with which number to begin (`dev/README.md`).
const SECONDS: &str = "RANDOM_SECONDS";
const FROM: &str = "RANDOM_FROM";
/// Set for the process that [`apart`] starts.
const APART: &str = "RANDOM_APART";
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

/// Whether this process may use the window at random. The first time, the test `name` runs again in a process of its own,
/// with an empty home, no program that it could start and no way into a network, and this returns false once that ended well.
pub fn apart(name: &str) -> bool {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    if std::env::var_os(APART).is_some() {
        return true;
    }
    let count = COUNT.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!("projectile-random-{}-{count}", std::process::id()));
    std::fs::create_dir_all(&home).expect("a folder for the other process");
    let mut other = Command::new(std::env::current_exe().expect("this program has a path"));
    other.args(["--exact", name, "--nocapture"]).env_clear().env(APART, "1");
    other.envs([SECONDS, FROM].into_iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
    other.envs(["HOME", "TMPDIR"].map(|name| (name, &home)));
    other.envs(["HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY"].map(|name| (name, "http://127.0.0.1:9")));
    let ended = other.stdout(Stdio::piped()).stderr(Stdio::piped()).output().expect("this program runs again");
    std::fs::remove_dir_all(&home).expect("nobody uses it any more");
    let [said, wrong] = [&ended.stdout, &ended.stderr].map(|said| String::from_utf8_lossy(said));
    assert!(ended.status.success(), "it ended ({}):\n{said}\n{wrong}", ended.status);
    assert!(said.contains(" 1 passed"), "there is no test {name}:\n{said}");
    println!("{said}");
    false
}
