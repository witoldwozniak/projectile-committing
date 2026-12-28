//! The window's side of the process that reads a document ([`crate::engine`]): it starts it, hears it, and ends it when a
//! job takes too long, when it says nonsense, and when nobody needs it any more.
//!
//! Nothing here waits on the thread that draws. Three threads do: one writes, one listens, and one watches the time.

use std::collections::{BTreeSet, HashMap};
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use rune::Waker;

use crate::limits;
use crate::wire::{self, Ask, Job, Say};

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

enum Event {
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
    heard: Receiver<Heard>,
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
        Process::with(limits::OPEN, limits::PAGE, bytes, without, careful, waker)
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
        let watch = Watch {
            limits: (open, page),
            events: events.clone(),
            tell,
            waker,
            #[cfg(test)]
            id: id.clone(),
        };
        // Starting a program takes a moment too.
        thread("pdf-watch", move || watch.run(asked, &happened));
        Process {
            asks,
            events,
            heard,
            over: false,
            #[cfg(test)]
            id,
            #[cfg(test)]
            asked: std::cell::Cell::new(0),
        }
    }

    pub fn ask(&self, ask: Ask) {
        #[cfg(test)]
        self.asked.set(self.asked.get() + 1);
        // When it has ended, that is what is heard next.
        self.asks.send((ask, Arc::default())).ok();
    }

    /// The next that it said, or `None` when there is nothing yet.
    pub fn hear(&mut self) -> Option<Heard> {
        if self.over {
            return None;
        }
        let heard = match self.heard.try_recv() {
            Ok(heard) => heard,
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
    // An update can have replaced the file of a program that runs. On Linux this name still leads to it.
    let linux = cfg!(target_os = "linux").then(|| "/proc/self/exe".into());
    let mut program = Command::new(linux.map_or_else(std::env::current_exe, Ok)?);
    program.env_clear().envs(VARIABLES.iter().filter_map(|name| Some((name, std::env::var_os(name)?))));
    #[cfg(not(test))]
    program.arg(crate::engine::ARGUMENT);
    // The program of the tests runs one of them, which becomes the process.
    #[cfg(test)]
    program.args(["process::tests::becomes_the_process", "--exact", "--nocapture"]).env(tests::BECOMES, "1");
    Ok(program)
}

struct Watch {
    limits: (Duration, Duration),
    events: Sender<Event>,
    tell: Sender<Heard>,
    waker: Waker,
    #[cfg(test)]
    id: Arc<std::sync::atomic::AtomicU32>,
}

impl Watch {
    fn say(&self, heard: Heard) {
        // The document may be closed by now.
        self.tell.send(heard).ok();
        (self.waker)();
    }

    fn run(self, asked: Receiver<(Ask, Arc<[u8]>)>, happened: &Receiver<Event>) {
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
        let (events, tell, waker) = (self.events.clone(), self.tell.clone(), self.waker.clone());
        thread("pdf-hear", move || {
            let mut from = BufReader::with_capacity(1 << 16, from);
            if let Err(problem) = listen(&mut from, &events, &tell, &waker) {
                eprintln!("The process for a PDF said something that can't be: {problem}");
            }
            events.send(Event::Over).ok();
        });
        let errors = process.stderr.take().expect("it has a pipe");
        let (say_last, last) = channel();
        thread("pdf-errors", move || drop(say_last.send(end_of(errors))));

        let mut doing = HashMap::from([(Job::Open, Instant::now() + self.limits.0)]);
        let (end, jobs) = loop {
            let next = doing.values().min().map(|until| until.saturating_duration_since(Instant::now()));
            let event = match next {
                Some(left) => happened.recv_timeout(left),
                None => happened.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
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
                    let Some(slow) = doing.iter().find(|(_, until)| **until <= now).map(|(job, _)| *job) else {
                        continue;
                    };
                    kill(&mut process);
                    process.wait().ok();
                    break (End::Slow, vec![slow]);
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

/// Passes on what the process says, until its pipe closes.
fn listen(from: &mut impl BufRead, events: &Sender<Event>, tell: &Sender<Heard>, waker: &Waker) -> std::io::Result<()> {
    if !greeted(from)? {
        return Ok(());
    }
    while let Some((say, bytes)) = wire::hear(from)? {
        match say {
            Say::Begins(job) => drop(events.send(Event::Began(job))),
            Say::Ends(job) => drop(events.send(Event::Ended(job))),
            Say::Failed(job) => {
                events.send(Event::Ended(job)).ok();
                tell.send(Heard::Say(say, bytes)).ok();
                waker();
            }
            say => {
                tell.send(Heard::Say(say, bytes)).ok();
                waker();
            }
        }
    }
    Ok(())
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
            Ok("probe") => probe(),
            Ok(_) => assert_eq!(crate::engine::read_for_the_window(), std::process::ExitCode::SUCCESS),
            Err(_) => return,
        }
        std::process::exit(0);
    }

    /// Tries what the process may not do, from a thread as the engine would.
    fn probe() {
        crate::engine::take_limits().unwrap();
        let tried = std::thread::spawn(|| {
            let refused = |what: &str, result: std::io::Result<()>| {
                let problem = result.expect_err(what);
                assert_eq!(problem.kind(), std::io::ErrorKind::PermissionDenied, "{what}: {problem}");
            };
            refused("the network", std::net::TcpStream::connect("127.0.0.1:9").map(drop));
            refused("another name", std::net::UdpSocket::bind("127.0.0.1:0").map(drop));
            #[cfg(target_os = "linux")]
            refused("a socket", {
                // SAFETY: it only takes numbers.
                let socket = unsafe { libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0) };
                if socket < 0 { Err(std::io::Error::last_os_error()) } else { Ok(()) }
            });
            refused("a program", Command::new("/bin/true").status().map(drop));
            if std::env::var_os("LANDLOCK").is_some() {
                refused(
                    "a file of the user",
                    std::fs::read(env!("CARGO_MANIFEST_DIR").to_owned() + "/Cargo.toml").map(drop),
                );
                refused("writing", std::fs::write("/tmp/pdf-probe", "x"));
            }
            // Every test has variables of Cargo.
            assert!(std::env::vars_os().all(|(name, _)| !name.to_string_lossy().starts_with("CARGO")), "no variables");
            std::fs::read_dir("/usr").expect("fonts are there");
            let mut much: Vec<u8> = Vec::new();
            much.try_reserve_exact(2 << 30).expect_err("two GiB are too much");
            much.try_reserve_exact(200 << 20).expect("200 MiB aren't");
        });
        if tried.join().is_err() {
            std::process::exit(1);
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn the_process_reaches_neither_the_network_nor_files_nor_programs() {
        let mut probe = program().unwrap();
        probe.env(BECOMES, "probe");
        // Not every kernel has it, and the process goes on without it.
        // SAFETY: it asks for a number.
        let landlock = unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, 0, 0, 1) } > 0;
        if landlock {
            probe.env("LANDLOCK", "1");
        }
        let probed = probe.output().unwrap();
        assert!(probed.status.success(), "{}", String::from_utf8_lossy(&probed.stderr));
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

    #[test]
    fn nonsense_from_the_process_ends_it() {
        let (events, tell) = (channel(), channel());
        let hear = |bytes: Vec<u8>| listen(&mut &bytes[..], &events.0, &tell.0, &(Arc::new(|| {}) as Waker));
        let after = |more: &[u8]| [wire::HELLO, more].concat();
        assert!(hear(after(&[0xff; 8])).is_err(), "a message longer than any");
        assert!(hear(after(b"\x02\0\0\0\0\0\0\0{}")).is_err(), "no message");
        assert!(hear(vec![b'x'; 1 << 17]).is_err(), "no greeting");
        assert!(hear([b"what a library prints\n", wire::HELLO].concat()).is_ok());
    }
}
