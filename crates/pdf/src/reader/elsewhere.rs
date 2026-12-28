//! Opens a document in the user's own program, when none can be read here.

use std::fs::{self, File, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant, SystemTime};

use rune::Waker;

/// The name of the folder of a copy begins with this.
const PREFIX: &str = "projectile-pdf-";
/// As long as a window holds it locked, the folder is in use.
const LOCK: &str = "lock";
/// A folder without a lock is one that a window is just making, or that one left when it was ended there.
const MAKING: Duration = Duration::from_secs(60);
/// A program that ends with an error later than this did open the file.
const OPENS: Duration = Duration::from_secs(10);

/// A copy of a document for another program. Dropping it removes it.
pub struct Copy {
    folder: PathBuf,
    // Unlocks the folder when it is closed.
    _lock: File,
}

impl Drop for Copy {
    fn drop(&mut self) {
        if let Err(problem) = fs::remove_dir_all(&self.folder) {
            eprintln!("The copy of a PDF in {} wasn't removed: {problem}", self.folder.display());
        }
    }
}

impl Copy {
    /// Writes a copy in `temporary` that only the user can read.
    fn new(temporary: &Path, name: &str, bytes: &[u8]) -> io::Result<(Copy, PathBuf)> {
        let mut make = fs::DirBuilder::new();
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut make, 0o700);
        for nth in 0..1000 {
            let folder = temporary.join(format!("{PREFIX}{}-{nth}", std::process::id()));
            // An error when it is there already, so nobody can have put something in its place.
            match make.create(&folder) {
                Err(problem) if problem.kind() == ErrorKind::AlreadyExists => continue,
                made => made?,
            }
            let lock = File::create_new(folder.join(LOCK))?;
            lock.lock()?;
            let file = folder.join(name);
            let copy = Copy { folder, _lock: lock };
            fs::write(&file, bytes)?;
            return Ok((copy, file));
        }
        Err(io::Error::new(ErrorKind::AlreadyExists, "there are too many copies already"))
    }
}

/// The copies that other programs read. They stay for as long as the window does, whatever becomes of the document here.
pub struct Copies {
    keeper: Sender<Copy>,
    // Nobody takes them out: they are kept in here.
    kept: Receiver<Copy>,
}

impl Default for Copies {
    fn default() -> Copies {
        let (keeper, kept) = channel();
        Copies { keeper, kept }
    }
}

impl Copies {
    /// Where the copies go that a document makes.
    pub fn keeper(&self) -> Keeper {
        self.keeper.clone()
    }

    pub fn clear(&mut self) {
        self.kept.try_iter().for_each(drop);
    }
}

pub type Keeper = Sender<Copy>;

/// Removes the copies in `temporary` of windows that ended without doing it.
pub fn clean(temporary: &Path) -> io::Result<()> {
    for entry in fs::read_dir(temporary)? {
        let entry = entry?;
        // A link isn't one of them.
        let ours = entry.file_name().to_string_lossy().starts_with(PREFIX) && entry.file_type()?.is_dir();
        if ours && let Err(problem) = clean_one(&entry.path()) {
            // It can be another user's.
            eprintln!("An old copy of a PDF in {} wasn't removed: {problem}", entry.path().display());
        }
    }
    Ok(())
}

fn clean_one(folder: &Path) -> io::Result<()> {
    match File::open(folder.join(LOCK)) {
        Ok(lock) => match lock.try_lock() {
            Ok(()) => fs::remove_dir_all(folder),
            Err(TryLockError::WouldBlock) => Ok(()),
            Err(TryLockError::Error(problem)) => Err(problem),
        },
        Err(problem) if problem.kind() == ErrorKind::NotFound => {
            let age = SystemTime::now().duration_since(fs::metadata(folder)?.modified()?);
            if age.is_ok_and(|age| age > MAKING) { fs::remove_dir_all(folder) } else { Ok(()) }
        }
        Err(problem) => Err(problem),
    }
}

/// Opens `bytes` in the user's program for PDFs, in a thread: `original` itself when it has the same content, or else a
/// copy called `name`, which goes to `keeper`. Returns where it says why that failed, and which closes when it is done.
pub fn open(original: Option<PathBuf>, name: &str, bytes: Arc<[u8]>, keeper: Keeper, waker: Waker) -> Receiver<String> {
    let (tell, told) = channel();
    let name = name.to_owned();
    let program = program();
    let work = move || {
        // The server can be on another computer, where the same path is another file.
        let original = original.filter(|file| is_same(file, &bytes));
        let file = original.map_or_else(
            || {
                let (copy, file) = Copy::new(&std::env::temp_dir(), &name, &bytes)?;
                keeper.send(copy).map_err(|_| io::Error::other("the window has closed"))?;
                Ok(file)
            },
            Ok,
        );
        let opened = file.map_err(|problem: io::Error| format!("It couldn't be copied: {problem}."));
        if let Err(problem) = opened.and_then(|file| start(&program, &file)) {
            tell.send(problem).ok();
        }
        drop(tell);
        waker();
    };
    std::thread::Builder::new().name("pdf-elsewhere".into()).spawn(work).expect("the system starts a thread");
    told
}

/// Whether `file` is on this computer and holds `bytes`.
fn is_same(file: &Path, bytes: &[u8]) -> bool {
    file.is_absolute()
        && file.metadata().is_ok_and(|about| about.is_file() && about.len() == bytes.len() as u64)
        && fs::read(file).is_ok_and(|content| content == bytes)
}

/// What opens a file in the program that the user chose for its kind.
fn program() -> String {
    #[cfg(test)]
    let program = tests::PROGRAM.with_borrow(Clone::clone);
    #[cfg(not(test))]
    let program = String::from(if cfg!(target_os = "macos") { "open" } else { "xdg-open" });
    program
}

/// Rune can start it too, but tells only the terminal when nothing opens.
fn start(program: &str, file: &Path) -> Result<(), String> {
    let mut command = Command::new(program);
    // The other program needs nothing of the server.
    command.arg(file).env_remove("OPENCODE_SERVER_PASSWORD");
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    let started = Instant::now();
    let ended = command.spawn().and_then(|mut process| process.wait());
    match ended {
        Ok(status) if status.success() || started.elapsed() > OPENS => Ok(()),
        Ok(_) => Err("No program opened it. Is there one for PDFs on this computer?".into()),
        Err(problem) => Err(format!("{program} didn't start, which opens files in other programs: {problem}.")),
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    thread_local!(pub static PROGRAM: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) });

    /// A folder of its own for a test.
    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pdf-elsewhere-{name}-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn a_copy_goes_with_its_window_and_what_others_left_at_the_next_start() {
        let temporary = folder("copies");
        let there = |folder: &Path| fs::read_dir(folder).unwrap().count();
        let (copy, file) = Copy::new(&temporary, "a.pdf", b"one").unwrap();
        let (second, _) = Copy::new(&temporary, "a.pdf", b"two").unwrap();
        assert_eq!((fs::read(&file).unwrap(), there(&temporary)), (b"one".to_vec(), 2));
        drop(copy);
        assert_eq!(there(&temporary), 1);

        // One of a window that was killed: its lock is gone and the rest is there.
        let left = temporary.join(format!("{PREFIX}1-0"));
        fs::create_dir(&left).unwrap();
        fs::write(left.join(LOCK), "").unwrap();
        fs::write(left.join("b.pdf"), "three").unwrap();
        // Two without a lock: an old one, and one that is just being made.
        let [old, new] = [2, 3].map(|nth| temporary.join(format!("{PREFIX}{nth}-0")));
        fs::create_dir(&old).unwrap();
        fs::create_dir(&new).unwrap();
        File::open(&old).unwrap().set_modified(SystemTime::now() - 2 * MAKING).unwrap();
        let other = temporary.join("something-else");
        fs::create_dir(&other).unwrap();
        clean(&temporary).unwrap();
        assert!(!left.exists() && !old.exists());
        assert!(new.exists() && other.exists() && second.folder.join("a.pdf").exists());
        drop(second);
        fs::remove_dir_all(&temporary).unwrap();
    }

    /// The document can be closed before the other program has started.
    #[test]
    fn a_copy_stays_whoever_waits_for_it() {
        PROGRAM.set("true".into());
        let mut copies = Copies::default();
        let bytes: Arc<[u8]> = Arc::from(&b"%PDF"[..]);
        drop(open(None, "a.pdf", bytes, copies.keeper(), Arc::new(|| {})));
        let copy = copies.kept.recv_timeout(Duration::from_secs(10)).expect("it is kept");
        let folder = copy.folder.clone();
        assert_eq!(fs::read(folder.join("a.pdf")).unwrap(), b"%PDF");
        copies.keeper.send(copy).ok().unwrap();
        copies.clear();
        assert!(!folder.exists(), "it goes with the window");
    }

    #[test]
    fn the_file_itself_is_the_one_with_the_same_content() {
        let folder = folder("same");
        let file = folder.join("a.pdf");
        fs::write(&file, "%PDF one").unwrap();
        assert!(is_same(&file, b"%PDF one"));
        assert!(!is_same(&file, b"%PDF two"), "another one of the same length");
        assert!(!is_same(&folder.join("b.pdf"), b"%PDF one"));
        fs::remove_dir_all(&folder).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn it_is_said_when_no_program_opens_it() {
        assert_eq!(start("true", Path::new("a.pdf")), Ok(()));
        assert!(start("false", Path::new("a.pdf")).unwrap_err().contains("No program opened it"));
        assert!(start("no-such-program", Path::new("a.pdf")).unwrap_err().contains("no-such-program didn't start"));
    }
}
