//! Starts everything and hands what is heard to [`delivery::service::Service`], one after the other.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::mpsc::{RecvTimeoutError, Sender, channel};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use delivery::awake::{Awake as _, Inhibit};
use delivery::desktop::{self, Desktop as _};
use delivery::harness::Harness;
use delivery::service::{self, Heard, Now, Outside, Service};
use delivery::sounds::{self, Player};
use delivery::windows::{self, Starter};
use delivery::{files, keeper, memory, phones, tracker};
use types::{Agents as _, Settings, Time};

const USAGE: &str = "\
Usage: projectile-committing-delivery [--try]

Runs beside the window of Projectile Committing. It starts the tracker, tells agents what is done with their messages, and
tells you what waits for you while no window is open. `team/start.ts` starts it.

  --try   show one notification, play each sound once, and keep the computer awake for ten seconds

  OPENCODE_SERVER_URL, OPENCODE_SERVER_PASSWORD   the server that runs the agents
  PROJECTILE_COMMITTING_TRACKER                   the tracker's program, if it isn't `projectile-committing-tracker`
  PROJECTILE_COMMITTING_CONTROL                   the socket of the team, which opens windows
  PROJECTILE_COMMITTING_TEAM                      the process that starts it, and with which it ends

The data is in ~/.local/share/projectile-committing.";

const TRACKER: &str = "projectile-committing-tracker";
/// How often the file with the settings is looked at.
const LOOK: Duration = Duration::from_secs(2);
/// The longest wait. A computer that slept doesn't count that time as waited, and a reminder may be due since.
const WAIT: Duration = Duration::from_secs(30);

/// Closes this program's memory to all others of the same user: it holds the server's password. The window isn't closed so, because
/// what opens files for it may have to look at it.
fn close_to_others() {
    // SAFETY: it only changes what the system lets others see of this process.
    assert_eq!(unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0) }, 0, "Linux has this since 2.4");
}

fn main() -> ExitCode {
    // Before the password comes, so that there is no moment in which another program could read it here.
    close_to_others();
    // SAFETY: nothing ran before this, so there is no other thread.
    unsafe { opencode::take_password() };
    close_to_others();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => run(),
        ["--try"] => try_out(),
        ["--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        _ => Err(USAGE.to_owned()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn now() -> Now {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).expect("the clock is before 1970");
    let mut booted = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: it only writes the time into `booted`. Unlike `Instant`, this clock also counts while the computer sleeps.
    assert_eq!(unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &raw mut booted) }, 0, "Linux has this clock");
    Now { steady: booted.tv_sec * 1000 + booted.tv_nsec / 1_000_000, wall: since.as_millis() as Time }
}

fn variable(name: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(name).filter(|value| !value.is_empty())
}

fn run() -> Result<(), String> {
    // `None` is the end.
    let (next, all) = channel::<Option<Heard>>();
    end_with_the_team()?;
    // Before any other thread starts, because each takes over which signals it hears.
    stop_on_signals(next.clone());
    let folder = files::data()?;
    fs::create_dir_all(&folder).map_err(|problem| format!("{} can't be made: {problem}", folder.display()))?;
    let _alone = alone(&folder)?;
    let file = files::settings()?;
    // Whoever watches the file says what is wrong with it, and a mistake there doesn't keep everything else from running.
    let settings: Settings = files::read(&file).ok().flatten().unwrap_or_default();

    let heard = next.clone();
    // At the end nobody listens any more.
    let hear = move |what: Heard| drop(heard.send(Some(what)));
    let problem = |part: &'static str| {
        let hear = hear.clone();
        move |why: Option<String>| hear(Heard::Problem(part, why))
    };
    let starter = variable("PROJECTILE_COMMITTING_CONTROL");
    let starter = starter.map_or(Starter::Program, |control| Starter::Team(PathBuf::from(control)));
    let wake = hear.clone();
    let mut agents = Harness::default();
    agents.connect(Arc::new(move || wake(Heard::Agents)));
    let outside = Outside {
        agents: Box::new(agents),
        tracker: Box::new(tracker::connect(folder.clone(), {
            let hear = hear.clone();
            move |news| hear(Heard::Tracker(news))
        })),
        desktop: Box::new(desktop::connect(None, folder.join("notifications.json"), {
            let hear = hear.clone();
            move |news| hear(Heard::Desktop(news))
        })?),
        windows: Box::new(windows::listen(
            &folder,
            starter,
            {
                let hear = hear.clone();
                move |news| hear(Heard::Windows(news))
            },
            {
                let hear = hear.clone();
                move |what| hear(Heard::Log(what))
            },
        )?),
        speaker: Box::new(Player::new(&folder.join("sounds"), problem("sounds"))),
        awake: Box::new(Inhibit::new(problem("awake"))),
        phones: Box::new(phones::Program::new(&folder, {
            let hear = hear.clone();
            move |what, done| hear(Heard::Phones(what, done))
        })),
    };
    let mut running = Service::new(outside, folder.join(memory::FILE), settings, now())?;
    // The last thing that starts. A start that fails before it leaves the tracker's file as it was.
    let program = variable("PROJECTILE_COMMITTING_TRACKER").unwrap_or_else(|| TRACKER.into());
    let keeper = keeper::keep(program, folder, {
        let hear = hear.clone();
        move |why| hear(Heard::Problem(service::TRACKER, why))
    });
    watch(file, hear);

    loop {
        let at = now();
        let wait = running.next(at).map_or(WAIT, |due| Duration::from_millis((due - at.steady).max(0).cast_unsigned()));
        match all.recv_timeout(wait.min(WAIT)) {
            Ok(Some(heard)) => running.hear(heard, now()),
            Ok(None) => {
                keeper.stop();
                return Ok(());
            }
            Err(RecvTimeoutError::Timeout) => running.tick(now()),
            Err(RecvTimeoutError::Disconnected) => unreachable!("this function holds a sender"),
        }
    }
}

/// Two of these would tell the user everything twice. The system lets go of it when this program ends, however it ends.
fn alone(folder: &Path) -> Result<File, String> {
    let path = folder.join("delivery.lock");
    let file = File::create(&path).map_err(|problem| format!("{} can't be made: {problem}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(TryLockError::WouldBlock) => Err("This program runs already.".into()),
        Err(TryLockError::Error(problem)) => Err(format!("{} can't be locked: {problem}", path.display())),
    }
}

/// Reads the settings whenever the window has written them.
fn watch(file: PathBuf, hear: impl Fn(Heard) + Send + 'static) {
    thread::spawn(move || {
        let mark = |file: &Path| fs::metadata(file).ok().and_then(|data| Some((data.modified().ok()?, data.len())));
        let mut seen = None;
        loop {
            let now = mark(&file);
            if now != seen {
                seen = now;
                hear(Heard::Settings(files::read(&file).map(Option::unwrap_or_default)));
            }
            thread::sleep(LOOK);
        }
    });
}

/// Without the team nobody could end this program, and the next team couldn't start its own. So the system ends it like
/// `stop` does when the team is killed.
fn end_with_the_team() -> Result<(), String> {
    let Some(team) = variable("PROJECTILE_COMMITTING_TEAM") else { return Ok(()) };
    let team = team.to_str().and_then(|id| id.parse::<libc::pid_t>().ok());
    let team = team.ok_or("PROJECTILE_COMMITTING_TEAM isn't the number of a process.")?;
    // SAFETY: both take and return numbers only.
    let parent = unsafe {
        assert_eq!(libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM), 0, "Linux knows this signal");
        libc::getppid()
    };
    // It may have gone before the system was asked.
    if parent == team { Ok(()) } else { Err("The team that started this program is gone.".into()) }
}

/// SIGTERM, Ctrl+C and signing out end this program in order: the tracker finishes first.
fn stop_on_signals(next: Sender<Option<Heard>>) {
    // SAFETY: the set is filled in before it is read, and all of these only read or write that set and a number.
    let signals = unsafe {
        let mut signals = std::mem::zeroed::<libc::sigset_t>();
        libc::sigemptyset(&raw mut signals);
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::sigaddset(&raw mut signals, signal);
        }
        assert_eq!(libc::pthread_sigmask(libc::SIG_BLOCK, &raw const signals, std::ptr::null_mut()), 0);
        signals
    };
    thread::spawn(move || {
        let mut signal = 0;
        // SAFETY: as above.
        let waited = unsafe { libc::sigwait(&raw const signals, &raw mut signal) };
        assert_eq!(waited, 0, "these are signals");
        next.send(None).ok();
    });
}

/// For a person to see and hear that it works on this computer.
fn try_out() -> Result<(), String> {
    let (tell, news) = channel();
    let folder = std::env::temp_dir().join(format!("projectile-committing-try-{}", std::process::id()));
    let mut desktop = desktop::connect(None, folder.join("notifications.json"), move |what| drop(tell.send(what)))?;
    desktop.show("try", "Projectile Committing", "This is how a notification looks. Click on it.", &[]);
    println!("One notification is on the screen. A click on it is said here.");
    let (say, said) = channel();
    let mut awake = Inhibit::new(move |why| drop(say.send(why)));
    awake.stay(true);
    println!("The computer stays awake: `systemd-inhibit --list` names Projectile Committing.");
    let player = Player::new(&folder, |_| {});
    let mut wrong = None;
    for sound in sounds::ALL {
        println!("Sound: {sound:?}");
        if let Err(why) = player.play_whole(sound) {
            wrong = Some(why);
            break;
        }
        thread::sleep(Duration::from_millis(700));
    }
    let end = std::time::Instant::now() + Duration::from_secs(10);
    while let Ok(what) = news.recv_timeout(end.saturating_duration_since(std::time::Instant::now())) {
        println!("The desktop says: {what:?}");
    }
    awake.stay(false);
    fs::remove_dir_all(&folder).ok();
    wrong.into_iter().chain(said.try_iter().flatten()).reduce(|all, why| format!("{all}\n{why}")).map_or(Ok(()), Err)
}
