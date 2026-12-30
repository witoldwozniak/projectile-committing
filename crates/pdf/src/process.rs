//! The window's side of the process that reads a document ([`crate::engine`]): it starts it, hears it, and ends it when a
//! job takes too long, when it says nonsense, and when nobody needs it any more.
//!
//! Nothing here waits on the thread that draws. Three threads do: one writes, one listens, and one watches the time.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use rune::Waker;

use crate::limits;
use crate::wire::{self, Ask, Job, Say};

/// So many bytes may wait to be heard. A view needs far fewer, so a process that says more floods the window.
const WAITING: usize = 192 << 20;
/// More jobs than this at once aren't possible.
const JOBS: usize = 16;

/// Why a process ended that nobody ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// A job took longer than it may.
    Slow,
    /// It needed more memory than it gets.
    Memory,
    /// An error in the engine, or something from outside.
    Failed,
    /// There is no process at all.
    NotStarted,
}

#[derive(Debug)]
pub enum Heard {
    Say(Say, Vec<u8>),
    /// It ended while it did these jobs. When one took too long, it is the only one here.
    Ended(End, Vec<Job>),
}

/// What the window can wait for. A newer wish takes the place of the one before, but for those about the text.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Matter {
    Tiles,
    Pages,
    Search,
    Text,
    Copy,
}

enum Event {
    /// The window asked for something that is always answered.
    Asked(Matter),
    /// It doesn't want that any more. What nobody began isn't answered then.
    Withdrawn(Matter),
    /// It said something.
    Spoke,
    Began(Job),
    Ended(Job),
    /// Its pipe closed, or it said something that can't be.
    Over,
    /// Nobody needs it any more.
    Stop,
}

/// A process that has one document. Dropping it ends the process, without waiting for that.
pub struct Process {
    asks: Sender<(Ask, Arc<[u8]>)>,
    events: Sender<Event>,
    heard: Receiver<(Heard, usize)>,
    /// How many bytes were said that nobody has heard yet.
    waiting: Arc<AtomicUsize>,
    over: bool,
    /// The process, for tests.
    #[cfg(test)]
    pub id: Arc<std::sync::atomic::AtomicU32>,
    #[cfg(test)]
    pub asked: std::cell::Cell<usize>,
}

impl Drop for Process {
    fn drop(&mut self) {
        // It may have ended by itself.
        self.events.send(Event::Stop).ok();
    }
}

impl Process {
    /// Starts one for the document in `bytes`. The pages in `without` aren't touched, and `careful` has it do one job at
    /// a time.
    pub fn start(bytes: Arc<[u8]>, without: BTreeSet<usize>, careful: bool, waker: Waker) -> Process {
        #[cfg(not(test))]
        let page = limits::PAGE;
        #[cfg(test)]
        let page = tests::PAGE.get();
        Process::with(limits::OPEN, page, bytes, without, careful, waker)
    }

    /// The same with other limits, for tests.
    pub fn with(
        open: Duration,
        page: Duration,
        bytes: Arc<[u8]>,
        without: BTreeSet<usize>,
        careful: bool,
        waker: Waker,
    ) -> Process {
        let ((asks, asked), (events, happened), (tell, heard)) = (channel(), channel(), channel());
        asks.send((Ask::Open { without, careful }, bytes)).expect("the other end is here");
        #[cfg(test)]
        let id = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let waiting = Arc::new(AtomicUsize::new(0));
        let watch = Watch {
            waiting: waiting.clone(),
            limits: (open, page),
            events: events.clone(),
            tell,
            waker,
            #[cfg(test)]
            id: id.clone(),
            #[cfg(test)]
            becomes: tests::OTHER.with(|other| other.borrow().clone()),
        };
        // Starting a program takes a moment too.
        thread("pdf-watch", move || watch.run(asked, &happened));
        Process {
            asks,
            events,
            heard,
            waiting,
            over: false,
            #[cfg(test)]
            id,
            #[cfg(test)]
            asked: std::cell::Cell::new(0),
        }
    }

    /// One that never says anything, for the tests of another part.
    #[cfg(feature = "testing")]
    pub fn silent() -> Process {
        let (tell, heard) = channel();
        // Without this end it would seem to be over.
        std::mem::forget(tell);
        Process {
            asks: channel().0,
            events: channel().0,
            heard,
            waiting: Arc::default(),
            over: false,
            #[cfg(test)]
            id: Arc::default(),
            #[cfg(test)]
            asked: std::cell::Cell::new(0),
        }
    }

    pub fn ask(&self, ask: Ask) {
        #[cfg(test)]
        self.asked.set(self.asked.get() + 1);
        let wants = |matter, wanted: bool| Some(if wanted { Event::Asked(matter) } else { Event::Withdrawn(matter) });
        let event = match &ask {
            Ask::Tiles(tiles) => wants(Matter::Tiles, !tiles.is_empty()),
            Ask::Pages(pages) => wants(Matter::Pages, !pages.is_empty()),
            Ask::Find { .. } => wants(Matter::Search, true),
            Ask::StopFinding => wants(Matter::Search, false),
            Ask::Select { .. } => wants(Matter::Text, true),
            Ask::Copy { .. } => wants(Matter::Copy, true),
            Ask::StopCopying => wants(Matter::Copy, false),
            // Places of words from before aren't answered, and opening has a limit of its own.
            Ask::Open { .. } | Ask::Places { .. } => None,
        };
        event.into_iter().for_each(|event| drop(self.events.send(event)));
        // When it has ended, that is what is heard next.
        self.asks.send((ask, Arc::default())).ok();
    }

    /// The next that it said, or `None` when there is nothing yet.
    pub fn hear(&mut self) -> Option<Heard> {
        if self.over {
            return None;
        }
        let heard = match self.heard.try_recv() {
            Ok((heard, bytes)) => {
                self.waiting.fetch_sub(bytes, Ordering::Relaxed);
                heard
            }
            Err(TryRecvError::Empty) => return None,
            // The watching thread always says how it ended. If it couldn't, the thread itself failed.
            Err(TryRecvError::Disconnected) => Heard::Ended(End::Failed, Vec::new()),
        };
        self.over = matches!(heard, Heard::Ended(..));
        Some(heard)
    }
}

fn thread(name: &str, work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new().name(name.into()).spawn(work).expect("the system starts a thread");
}

/// What the process gets of the window's variables: what it needs to find fonts and libraries. The rest can hold secrets,
/// such as the password of the server.
const VARIABLES: [&str; 8] = [
    "HOME",
    "LANG",
    "LD_LIBRARY_PATH",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "FONTCONFIG_FILE",
    "FONTCONFIG_PATH",
];

/// The program that becomes the process: this one.
fn program() -> std::io::Result<Command> {
    program_as(
        #[cfg(test)]
        "reader",
    )
}

fn program_as(#[cfg(test)] becomes: &str) -> std::io::Result<Command> {
    // An update can have replaced the file of a program that runs. On Linux this name still leads to it.
    let linux = cfg!(target_os = "linux").then(|| "/proc/self/exe".into());
    let mut program = Command::new(linux.map_or_else(std::env::current_exe, Ok)?);
    program.env_clear().envs(VARIABLES.iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
    #[cfg(not(test))]
    program.arg(crate::engine::ARGUMENT);
    // The program of the tests runs one of them, which becomes the process.
    #[cfg(test)]
    program.args(["process::tests::becomes_the_process", "--exact", "--nocapture"]).env(tests::BECOMES, becomes);
    Ok(program)
}

struct Watch {
    limits: (Duration, Duration),
    events: Sender<Event>,
    tell: Sender<(Heard, usize)>,
    waiting: Arc<AtomicUsize>,
    waker: Waker,
    #[cfg(test)]
    id: Arc<std::sync::atomic::AtomicU32>,
    #[cfg(test)]
    becomes: Option<String>,
}

impl Watch {
    fn say(&self, heard: Heard) {
        // The document may be closed by now.
        self.tell.send((heard, 0)).ok();
        (self.waker)();
    }

    fn run(self, asked: Receiver<(Ask, Arc<[u8]>)>, happened: &Receiver<Event>) {
        #[cfg(test)]
        let program = || program_as(self.becomes.as_deref().unwrap_or("reader"));
        let started = program().and_then(|mut program| {
            program.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()
        });
        let mut process = match started {
            Ok(process) => process,
            Err(problem) => {
                eprintln!("The process for a PDF didn't start: {problem}");
                return self.say(Heard::Ended(End::NotStarted, Vec::new()));
            }
        };
        #[cfg(test)]
        self.id.store(process.id(), std::sync::atomic::Ordering::SeqCst);
        let mut to = process.stdin.take().expect("it has a pipe");
        thread("pdf-ask", move || {
            // It ends with the process, or when nobody asks any more.
            while let Ok((ask, bytes)) = asked.recv() {
                if wire::write(&mut to, &ask, &bytes).is_err() {
                    break;
                }
            }
        });
        let from = process.stdout.take().expect("it has a pipe");
        let ear = Ear {
            events: self.events.clone(),
            tell: self.tell.clone(),
            waiting: self.waiting.clone(),
            waker: self.waker.clone(),
        };
        thread("pdf-hear", move || {
            let mut from = BufReader::with_capacity(1 << 16, from);
            if let Err(problem) = ear.listen(&mut from) {
                eprintln!("The process for a PDF said something that can't be: {problem}");
            }
            ear.events.send(Event::Over).ok();
        });
        let errors = process.stderr.take().expect("it has a pipe");
        let (say_last, last) = channel();
        thread("pdf-errors", move || drop(say_last.send(end_of(errors))));

        let mut doing = HashMap::from([(Job::Open, Instant::now() + self.limits.0)]);
        // Until when it has to say something, when it was asked for this and does nothing.
        let mut silent: BTreeMap<Matter, Instant> = BTreeMap::new();
        let (end, jobs) = loop {
            let next = doing.values().min().or_else(|| silent.values().min());
            let next = next.map(|until| until.saturating_duration_since(Instant::now()));
            let event = match next {
                Some(left) => happened.recv_timeout(left),
                None => happened.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::Asked(matter)) => {
                    silent.entry(matter).or_insert(Instant::now() + self.limits.1);
                }
                Ok(Event::Withdrawn(matter)) => drop(silent.remove(&matter)),
                Ok(Event::Spoke) => silent.clear(),
                // More than it has threads for.
                Ok(Event::Began(_)) if doing.len() > JOBS => {
                    kill(&mut process);
                    process.wait().ok();
                    break (End::Failed, Vec::new());
                }
                Ok(Event::Began(job)) => {
                    let limit = if job == Job::Open { self.limits.0 } else { self.limits.1 };
                    doing.insert(job, Instant::now() + limit);
                }
                Ok(Event::Ended(job)) => drop(doing.remove(&job)),
                Ok(Event::Over) => {
                    kill(&mut process);
                    let status = process.wait().ok();
                    let words = last.recv().unwrap_or_default();
                    break (why(status, &words), doing.into_keys().collect());
                }
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => {
                    kill(&mut process);
                    process.wait().ok();
                    return;
                }
                Err(RecvTimeoutError::Timeout) => {
                    let now = Instant::now();
                    let slow = doing.iter().find(|(_, until)| **until <= now).map(|(job, _)| *job);
                    if slow.is_none() && !(doing.is_empty() && silent.values().any(|until| *until <= now)) {
                        continue;
                    }
                    kill(&mut process);
                    process.wait().ok();
                    break (End::Slow, slow.into_iter().collect());
                }
            }
        };
        self.say(Heard::Ended(end, jobs));
    }
}

fn kill(process: &mut Child) {
    // An error means that it has ended already.
    process.kill().ok();
}

/// Listens to the process.
struct Ear {
    events: Sender<Event>,
    tell: Sender<(Heard, usize)>,
    waiting: Arc<AtomicUsize>,
    waker: Waker,
}

impl Ear {
    /// Passes on what it says, until its pipe closes.
    fn listen(&self, from: &mut impl BufRead) -> std::io::Result<()> {
        if !greeted(from)? {
            return Ok(());
        }
        while let Some((say, bytes, length)) = wire::hear(from)? {
            self.events.send(Event::Spoke).ok();
            match say {
                Say::Begins(job) => drop(self.events.send(Event::Began(job))),
                Say::Ends(job) => drop(self.events.send(Event::Ended(job))),
                say => {
                    if let Say::Failed(job) = say {
                        self.events.send(Event::Ended(job)).ok();
                    }
                    if self.waiting.fetch_add(length, Ordering::Relaxed) + length > WAITING {
                        return Err(std::io::Error::other("more than anybody can hear"));
                    }
                    self.tell.send((Heard::Say(say, bytes), length)).ok();
                    (self.waker)();
                }
            }
        }
        Ok(())
    }
}

/// Reads up to the greeting. Returns whether it came.
fn greeted(from: &mut impl BufRead) -> std::io::Result<bool> {
    let mut last = Vec::new();
    for byte in from.bytes() {
        last.push(byte?);
        if last.ends_with(wire::HELLO) {
            return Ok(true);
        }
        if last.len() > 1 << 16 {
            return Err(std::io::Error::other("it didn't greet"));
        }
    }
    Ok(false)
}

/// The last words on `errors`, which it reads to the end.
fn end_of(mut errors: impl Read) -> String {
    let (mut kept, mut piece) = (Vec::new(), [0; 4096]);
    while let Ok(count @ 1..) = errors.read(&mut piece) {
        kept.extend_from_slice(&piece[..count]);
        kept.drain(..kept.len().saturating_sub(4096));
    }
    String::from_utf8_lossy(&kept).into_owned()
}

fn why(status: Option<ExitStatus>, words: &str) -> End {
    // What Rust says before it gives up. An allocation that fails can't be caught.
    if words.contains("memory allocation of") {
        return End::Memory;
    }
    eprint!("The process for a PDF ended ({status:?}): {words}");
    std::io::stderr().flush().ok();
    End::Failed
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub const BECOMES: &str = "PROJECTILE_PDF_PROCESS";

    /// Not a test: [`super::program`] starts the program of the tests with this one, to have a process.
    #[test]
    fn becomes_the_process() {
        match std::env::var(BECOMES).as_deref() {
            #[cfg(target_os = "linux")]
            Ok("probe") => probe::run(),
            #[cfg(target_os = "linux")]
            Ok("old kernel") => {
                probe::without_landlock();
                crate::engine::read_for_the_window();
            }
            // It says nothing at all.
            Ok("mute") => std::thread::sleep(Duration::from_secs(60)),
            Ok("silent") => {
                use std::io::Write;
                std::io::stdout().write_all(wire::HELLO).unwrap();
                let (job, sizes) = (Job::Open, vec![[595.0, 842.0]]);
                for say in [Say::Begins(job), Say::Ends(job), Say::Opened { sizes, cut: false }] {
                    wire::write(&mut std::io::stdout(), &say, &[]).unwrap();
                }
                std::thread::sleep(Duration::from_secs(60));
            }
            Ok(_) => assert_eq!(crate::engine::read_for_the_window(), std::process::ExitCode::SUCCESS),
            Err(_) => return,
        }
        std::process::exit(0);
    }

    /// Tries what the process may not do, from a thread as the engine would.
    #[cfg(target_os = "linux")]
    mod probe {
        use std::collections::BTreeMap;
        use std::io::{Error, ErrorKind};
        use std::process::Command;

        use seccompiler::SeccompAction;

        use crate::engine::linux;

        fn refused(what: &str, result: std::io::Result<()>) {
            let problem = result.expect_err(what);
            assert_eq!(problem.kind(), ErrorKind::PermissionDenied, "{what}: {problem}");
        }

        /// The error of a call to the system that failed.
        fn call(result: libc::c_long) -> std::io::Result<()> {
            if result < 0 { Err(Error::last_os_error()) } else { Ok(()) }
        }

        pub fn run() {
            let window: i32 = std::env::var("WINDOW").unwrap().parse().unwrap();
            let secret = std::env::var("SECRET").unwrap();
            linux::alone().unwrap();
            // SAFETY: it only takes a number.
            assert_eq!(unsafe { libc::prctl(libc::PR_GET_DUMPABLE) }, 0, "other programs can look in");
            // As a window could leave something open.
            // SAFETY: it only takes numbers.
            let left = unsafe { libc::dup2(1, 40) };
            assert_eq!(left, 40);
            assert!(crate::engine::take_limits().is_ok());
            let tried = std::thread::spawn(move || {
                refused("the network", std::net::TcpStream::connect("127.0.0.1:9").map(drop));
                refused("another name", std::net::UdpSocket::bind("127.0.0.1:0").map(drop));
                refused("a program", Command::new("/bin/true").status().map(drop));
                refused("a file of the user", std::fs::read(&secret).map(drop));
                refused("writing a file", std::fs::write(&secret, "x"));
                refused(
                    "emptying a file",
                    std::fs::OpenOptions::new().write(true).truncate(true).open(&secret).map(drop),
                );
                refused("deleting a file", std::fs::remove_file(&secret));
                refused("a new file", std::fs::write(format!("{secret}.new"), "x"));
                // The probe has a home of its own.
                let font = format!("{}/.fonts/a.ttf", std::env::var("HOME").unwrap());
                assert_eq!(std::fs::read(&font).expect("fonts can be read"), b"font");
                let home = std::env::var("HOME").unwrap();
                for font in ["linked.ttf", "folder/deep/b.otf"] {
                    let font = std::fs::read(format!("{home}/.fonts/{font}"));
                    assert_eq!(font.expect("a font can be a link"), b"font");
                }
                std::fs::read_dir(format!("{home}/.fonts/folder/deep")).expect("a folder can be one");
                for file in ["linked.conf", "backup.gz"] {
                    refused(file, std::fs::read(format!("{home}/.fonts/{file}")).map(drop));
                }
                // As XDG_DATA_HOME says, this is one of the folders for fonts. It leads to all of the home folder.
                let config = format!("{home}/config/fontconfig");
                refused("a key where fonts are set up", std::fs::read(format!("{config}/key")).map(drop));
                assert_eq!(std::fs::read(format!("{config}/deep/b.otf")).expect("but a font"), b"font");
                refused("a file of the home folder", std::fs::read(format!("{home}/data/fonts/secret")).map(drop));
                refused("no font behind a link", std::fs::read(format!("{home}/.fonts/folder/key")).map(drop));
                refused("no font beside one", std::fs::read(format!("{home}/dotfiles/key")).map(drop));
                let file = std::fs::File::open(&font).unwrap();
                refused("changing a font", std::fs::OpenOptions::new().write(true).open(&font).map(drop));
                refused("another font", std::fs::write(format!("{font}.new"), "x"));
                refused("the window's variables", std::fs::read(format!("/proc/{window}/environ")).map(drop));
                refused("the window's memory", std::fs::File::open(format!("/proc/{window}/mem")).map(drop));
                let apart = libc::CLONE_NEWUSER | libc::SIGCHLD;
                let shared = libc::MAP_SHARED | libc::MAP_ANONYMOUS;
                // SAFETY: none of them is let through, and those that would make a process end it at once.
                unsafe {
                    refused("a socket", call(libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0).into()));
                    refused("a signal to the window", call(libc::kill(window, 0).into()));
                    refused("a signal to a thread of it", call(libc::syscall(libc::SYS_tgkill, window, window, 0)));
                    // Nobody has this number, so without the filter the error would be another one.
                    refused("any signal", call(libc::kill(i32::MAX, 0).into()));
                    refused("any to a thread", call(libc::syscall(libc::SYS_tgkill, i32::MAX, i32::MAX, 0)));
                    for flags in [libc::SIGCHLD, apart] {
                        let made = libc::syscall(libc::SYS_clone, flags, 0, 0, 0, 0);
                        if made == 0 {
                            libc::_exit(0);
                        }
                        refused("another process", call(made));
                    }
                    // Its arguments can't be looked at, so it isn't there for anybody.
                    let made = libc::syscall(libc::SYS_clone3, std::ptr::null::<u8>(), 0);
                    assert_eq!((made, Error::last_os_error().raw_os_error()), (-1, Some(libc::ENOSYS)));
                    let font = std::os::fd::AsRawFd::as_raw_fd(&file);
                    let mapped = libc::mmap(std::ptr::null_mut(), 4, libc::PROT_READ, libc::MAP_SHARED, font, 0);
                    assert_ne!(mapped, libc::MAP_FAILED, "fonts are mapped: {}", Error::last_os_error());
                    refused("changing one there", call(libc::mprotect(mapped, 4, libc::PROT_WRITE).into()));
                    let memory = libc::mmap(std::ptr::null_mut(), 1 << 20, libc::PROT_WRITE, shared, -1, 0);
                    refused(
                        "shared memory",
                        if memory == libc::MAP_FAILED { Err(Error::last_os_error()) } else { Ok(()) },
                    );
                    refused("a file in memory", call(libc::syscall(libc::SYS_memfd_create, c"x".as_ptr(), 0)));
                    refused("a queue", call(libc::syscall(libc::SYS_io_uring_setup, 1, 0)));
                    // A call that nobody thought of costs an error and not the document.
                    refused("a call of tomorrow", call(libc::syscall(9999)));
                    let closed = call(libc::write(40, b"x".as_ptr().cast(), 1).try_into().unwrap());
                    assert_eq!(closed.unwrap_err().raw_os_error(), Some(libc::EBADF), "what the window left open");
                }
                // Every test has variables of Cargo.
                assert!(std::env::vars_os().all(|(name, _)| !name.to_string_lossy().starts_with("CARGO")), "variables");
                std::fs::read_dir("/usr").expect("fonts are there");
                let mut much: Vec<u8> = Vec::new();
                much.try_reserve_exact(2 << 30).expect_err("two GiB are too much");
                much.try_reserve_exact(200 << 20).expect("200 MiB aren't");
            });
            if tried.join().is_err() {
                std::process::exit(1);
            }
        }

        /// Makes the kernel one that knows nothing of Landlock.
        pub fn without_landlock() {
            let calls =
                [libc::SYS_landlock_create_ruleset, libc::SYS_landlock_add_rule, libc::SYS_landlock_restrict_self];
            let rules = BTreeMap::from(calls.map(|call| (call, Vec::new())));
            linux::filter(rules, SeccompAction::Allow, SeccompAction::Errno(libc::ENOSYS as u32)).unwrap();
        }
    }

    fn other(what: &str, limit: Duration) -> Process {
        let waker: Waker = Arc::new(|| {});
        with_other(what, || Process::with(limit, limit, Arc::from(&b"%PDF"[..]), BTreeSet::new(), false, waker))
    }

    /// Every process that `act` starts is something else than the reader.
    pub fn with_other<T>(what: &str, act: impl FnOnce() -> T) -> T {
        OTHER.with(|other| *other.borrow_mut() = Some(what.to_owned()));
        let done = act();
        OTHER.with(|other| *other.borrow_mut() = None);
        done
    }

    // For a test that isn't about time, on a computer that may be slow.
    thread_local!(pub static PAGE: std::cell::Cell<Duration> = const { std::cell::Cell::new(limits::PAGE) });
    thread_local!(pub static OTHER: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) });

    fn next(process: &mut Process) -> Heard {
        let started = Instant::now();
        loop {
            if let Some(heard) = process.hear() {
                return heard;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "it says something");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_process_is_shut_in() {
        let home = std::env::temp_dir().join(format!("pdf-probe-{}", std::process::id()));
        std::fs::create_dir_all(home.join(".fonts")).unwrap();
        std::fs::write(home.join(".fonts/a.ttf"), "font").unwrap();
        // As a manager of dotfiles makes them.
        std::fs::create_dir_all(home.join("dotfiles/fonts/deep")).unwrap();
        for (file, content) in [
            ("a.ttf", "font"),
            ("key", "key"),
            ("key.conf", "key"),
            ("key.gz", "key"),
            ("fonts/key", "key"),
            ("fonts/deep/b.otf", "font"),
        ] {
            std::fs::write(home.join("dotfiles").join(file), content).unwrap();
        }
        std::os::unix::fs::symlink("../dotfiles/a.ttf", home.join(".fonts/linked.ttf")).unwrap();
        std::os::unix::fs::symlink("../dotfiles/key.conf", home.join(".fonts/linked.conf")).unwrap();
        std::os::unix::fs::symlink("../dotfiles/key.gz", home.join(".fonts/backup.gz")).unwrap();
        std::fs::create_dir(home.join("data")).unwrap();
        std::os::unix::fs::symlink(&home, home.join("data/fonts")).unwrap();
        std::fs::create_dir(home.join("config")).unwrap();
        std::os::unix::fs::symlink("../dotfiles/fonts", home.join("config/fontconfig")).unwrap();
        std::os::unix::fs::symlink(home.join("dotfiles/fonts"), home.join(".fonts/folder")).unwrap();
        std::os::unix::fs::symlink(".", home.join("dotfiles/fonts/deep/around")).unwrap();
        let secret = home.join("secret");
        std::fs::write(&secret, "secret").unwrap();
        let mut probe = program().unwrap();
        probe
            .env(BECOMES, "probe")
            .env("HOME", &home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("SECRET", &secret)
            .env("WINDOW", std::process::id().to_string());
        let probed = probe.output().unwrap();
        let kept = std::fs::read(&secret);
        std::fs::remove_dir_all(&home).unwrap();
        assert!(probed.status.success(), "{}", String::from_utf8_lossy(&probed.stderr));
        assert_eq!(kept.unwrap(), b"secret");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn nothing_is_read_where_the_process_can_not_be_shut_in() {
        let mut process = other("old kernel", Duration::from_secs(5));
        assert!(matches!(next(&mut process), Heard::Say(Say::Refused(wire::Why::Unprotected), _)));
        assert!(matches!(next(&mut process), Heard::Ended(..)));
    }

    #[test]
    fn a_process_that_is_asked_and_never_begins_is_ended() {
        let mut process = other("silent", Duration::from_millis(400));
        assert!(matches!(next(&mut process), Heard::Say(Say::Opened { .. }, _)));
        process.ask(Ask::Pages(vec![0]));
        assert!(matches!(next(&mut process), Heard::Ended(End::Slow, jobs) if jobs.is_empty()));
    }

    #[test]
    fn a_process_that_nothing_is_asked_of_any_more_may_be_silent() {
        let mut process = other("silent", Duration::from_millis(300));
        assert!(matches!(next(&mut process), Heard::Say(Say::Opened { .. }, _)));
        let tile = wire::Tile { page: 0, scale: 256, part: None };
        let find = Ask::Find { id: 1, words: "a".into(), from: 0 };
        for ask in [Ask::Tiles(vec![tile]), Ask::Pages(vec![0]), find, Ask::Copy { id: 1 }] {
            process.ask(ask);
        }
        for ask in [Ask::Tiles(Vec::new()), Ask::Pages(Vec::new()), Ask::StopFinding, Ask::StopCopying] {
            process.ask(ask);
        }
        std::thread::sleep(Duration::from_millis(900));
        assert!(process.hear().is_none(), "nobody waits for it");
        // And then it counts again.
        process.ask(Ask::Pages(vec![0]));
        assert!(matches!(next(&mut process), Heard::Ended(End::Slow, _)));
    }

    /// The window hears nothing of a copy that it stopped either way, so only here it shows whether the work ends.
    #[test]
    fn a_copy_that_is_stopped_ends_its_work() {
        let bytes = crate::reader::samples::long(400).into();
        let mut process = Process::start(bytes, BTreeSet::new(), false, Arc::new(|| {}));
        assert!(matches!(next(&mut process), Heard::Say(Say::Opened { .. }, _)));
        process.ask(Ask::Select { pick: wire::Pick::All, seen: (0, 0) });
        process.ask(Ask::Copy { id: 1 });
        assert!(matches!(next(&mut process), Heard::Say(Say::Selected { any: true, .. }, _)));
        assert!(matches!(next(&mut process), Heard::Say(Say::Copying { id: 1, of: 400, .. }, _)));
        process.ask(Ask::StopCopying);
        std::thread::sleep(Duration::from_millis(1500));
        while let Some(heard) = process.hear() {
            assert!(matches!(heard, Heard::Say(Say::Copying { .. }, _)), "it goes on: {heard:?}");
        }
    }

    /// A window that is killed can't end anything, but its pipes close.
    #[test]
    fn the_process_ends_with_the_window() {
        let mut process = program().unwrap();
        let mut process = process.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let mut to = process.stdin.take().unwrap();
        let open = Ask::Open { without: BTreeSet::new(), careful: false };
        wire::write(&mut to, &open, b"%PDF-1.7").unwrap();
        assert!(process.try_wait().unwrap().is_none(), "it waits for more");
        drop(to);
        let started = Instant::now();
        while process.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(5), "it ends");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn ear() -> (Ear, Receiver<(Heard, usize)>) {
        let ((events, _), (tell, heard)) = (channel(), channel());
        let waiting = Arc::new(AtomicUsize::new(0));
        (Ear { events, tell, waiting, waker: Arc::new(|| {}) }, heard)
    }

    #[test]
    fn nonsense_from_the_process_ends_it() {
        let hear = |bytes: Vec<u8>| ear().0.listen(&mut &bytes[..]);
        let after = |more: &[u8]| [wire::HELLO, more].concat();
        assert!(hear(after(&[0xff; 8])).is_err(), "a message longer than any");
        assert!(hear(after(b"\x02\0\0\0\0\0\0\0{}")).is_err(), "no message");
        assert!(hear(vec![b'x'; 1 << 17]).is_err(), "no greeting");
        assert!(hear([b"what a library prints\n", wire::HELLO].concat()).is_ok());
    }

    #[test]
    fn a_flood_from_the_process_ends_it() {
        let mut one = Vec::new();
        let tile = wire::Tile { page: 0, scale: 256, part: Some((0, 0)) };
        let say = Say::Tile { tile, size: (512, 512), color: None, cut: false };
        wire::write(&mut one, &say, &vec![0; 1 << 20]).unwrap();
        let flood = |count: usize| {
            let (ear, heard) = ear();
            let mut from = std::io::BufReader::new(wire::HELLO.chain(Again { what: &one, count, at: 0 }));
            (ear.listen(&mut from), heard.try_iter().count())
        };
        assert!(flood(100).0.is_ok(), "a view can need so much");
        let (ended, heard) = flood(1_000);
        assert!(ended.is_err() && heard < 200, "{heard} MiB came through");
    }

    /// The same bytes `count` times.
    struct Again<'a> {
        what: &'a [u8],
        count: usize,
        at: usize,
    }

    impl Read for Again<'_> {
        fn read(&mut self, into: &mut [u8]) -> std::io::Result<usize> {
            if self.at == self.what.len() {
                (self.at, self.count) = (0, self.count - 1);
            }
            let left = if self.count == 0 { &[] } else { &self.what[self.at..] };
            let count = left.len().min(into.len());
            into[..count].copy_from_slice(&left[..count]);
            self.at += count;
            Ok(count)
        }
    }
}
