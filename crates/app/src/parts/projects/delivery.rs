//! The window's connection to the program that delivers to agents (`crates/delivery`). It decides which notes come. The
//! window tells it what the user looks at, shows the notes, and passes on what they choose.

use std::cell::Cell;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use delivery::files::last_line;
use delivery::notices::{Kind, Notice, Opens};
use delivery::windows::{About, Connection, Problem, Said, Told};
use host::{Host as _, Place};
use look::Mark;
use projects::{Choice, Note};
use rune::{Tx, Waker};

use crate::app::App;

/// How long to wait before the next try, when that program isn't there.
const AGAIN: Duration = Duration::from_secs(2);
/// How long that program may say nothing, before the user hears of it. It starts beside the window, and says something as
/// soon as a window is there.
pub const PATIENCE: Duration = Duration::from_secs(10);

/// What the connection's thread hears.
enum Do {
    Say(Said),
    /// The first word came through the connection with this number.
    Heard(u64),
    /// The connection with this number ended.
    Over(u64),
    /// The window closed.
    End,
}

/// What it tells the window.
#[derive(Debug, PartialEq)]
enum News {
    /// It said something, for the first time or again.
    There,
    Told(Told),
    Gone,
    /// Nothing was heard of it for a while, and why. One that doesn't run was started several times by then, and `last` is
    /// the last line of its log.
    Away {
        why: String,
        last: Option<String>,
    },
    /// This answer to a note didn't get through.
    NotSaid(String),
}

#[derive(Default)]
pub struct Link {
    ends: Option<(Sender<Do>, Receiver<News>)>,
    /// What it was told last about this window.
    said: Option<(bool, Vec<String>)>,
    /// It told what it had found before this window came. What it tells of versions after that is new.
    told_versions: bool,
    /// What is wrong with that program, in its own words.
    problems: Vec<Problem>,
    /// Nothing is heard of it, and why.
    away: Option<String>,
    /// The last line of its log, when it doesn't run.
    last: Option<String>,
}

impl Link {
    /// Connects to the program on the data in `folder`, and again whenever it comes back. All of that is on a thread of its
    /// own: a program that hangs must not hold up the window. After `patience` without a word from it, the user hears why.
    pub fn connect(&mut self, folder: PathBuf, patience: Duration, waker: Waker) {
        let (tell, news) = channel();
        let (sender, orders) = channel();
        let over = sender.clone();
        std::thread::spawn(move || keep_connected(&folder, patience, &orders, &over, &tell, &waker));
        self.ends = Some((sender, news));
    }

    #[cfg(test)]
    pub fn has(&mut self, problems: &[(About, &str)]) {
        self.problems = problems.iter().map(|&(about, words)| Problem { about, words: words.into() }).collect();
    }

    #[cfg(test)]
    pub fn is_away(&mut self, why: &str) {
        self.away = Some(why.into());
    }

    #[cfg(test)]
    pub fn does_not_start(&mut self, last: &str) {
        (self.away, self.last) = (Some("isn't running".into()), Some(last.into()));
    }

    pub fn say(&self, said: Said) {
        if let Some((orders, _)) = &self.ends {
            // Its thread ends only with this one.
            orders.send(Do::Say(said)).expect("the thread of the connection runs");
        }
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        if let Some((orders, _)) = &self.ends {
            orders.send(Do::End).ok();
        }
    }
}

/// Why nothing is heard of the program.
fn why_not(problem: &std::io::Error) -> String {
    match problem.kind() {
        // A crash leaves the socket behind.
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => "isn't running".into(),
        _ => format!("can't be reached: {problem}"),
    }
}

fn keep_connected(
    folder: &Path,
    patience: Duration,
    orders: &Receiver<Do>,
    over: &Sender<Do>,
    tell: &Sender<News>,
    waker: &Waker,
) {
    // The window is gone when nobody listens.
    let news = |what| {
        let heard = tell.send(what).is_ok();
        waker();
        heard
    };
    let (mut window, mut talks): (Option<Said>, Option<Said>) = (None, None);
    // Since when nothing is heard of it, until the user knows.
    let mut silent = Some(Instant::now());
    for number in 0.. {
        let (over, tell, wakes) = (over.clone(), tell.clone(), waker.clone());
        let spoke = Cell::new(false);
        let connection = Connection::open(folder, move |told| {
            match told {
                Some(told) => {
                    if !spoke.replace(true) {
                        tell.send(News::There).ok();
                        over.send(Do::Heard(number)).ok();
                    }
                    tell.send(News::Told(told)).ok();
                }
                None => _ = over.send(Do::Over(number)),
            }
            wakes();
        });
        let there = connection.is_ok();
        let why = connection.as_ref().err().map_or_else(|| "doesn't answer".into(), why_not);
        let mut connection = connection.ok();
        for said in window.iter().chain(&talks) {
            // When this fails, the end of the connection is heard too.
            connection.iter_mut().for_each(|connection| _ = connection.say(said));
        }
        let start = Instant::now();
        loop {
            let tries = (!there).then(|| AGAIN.saturating_sub(start.elapsed()));
            let tells = silent.map(|since| patience.saturating_sub(since.elapsed()));
            let order = match tries.into_iter().chain(tells).min() {
                Some(wait) => orders.recv_timeout(wait),
                None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match order {
                Ok(Do::Say(said)) => {
                    // One that hangs lets itself be told too, and hears nothing. An answer that isn't heard now must not
                    // count later, when the user knows that it didn't get through. Where the user is can come first.
                    let is_answer = matches!(said, Said::Chose { .. });
                    let to = connection.as_mut().filter(|connection| !is_answer || connection.there());
                    let arrived = to.is_some_and(|connection| connection.say(&said).is_ok());
                    match said {
                        Said::Window { .. } => window = Some(said),
                        Said::Talks(_) => talks = Some(said),
                        Said::Chose { key, .. } if !arrived => {
                            if !news(News::NotSaid(key)) {
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Do::Heard(from)) if from == number => silent = None,
                Ok(Do::Over(ended)) if ended == number && there => {
                    if !news(News::Gone) {
                        return;
                    }
                    silent = Some(Instant::now());
                    // Not at once: a program that ends each connection would keep both busy.
                    std::thread::sleep(AGAIN / 4);
                    break;
                }
                Ok(Do::Over(_) | Do::Heard(_)) => {}
                Ok(Do::End) => return,
                Err(RecvTimeoutError::Timeout) => {
                    if silent.is_some_and(|since| since.elapsed() >= patience) {
                        silent = None;
                        let last = (!there).then(|| last_line(&folder.join("delivery.log"))).flatten();
                        if !news(News::Away { why: why.clone(), last }) {
                            return;
                        }
                    }
                    if !there && start.elapsed() >= AGAIN {
                        break;
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}

/// Says what the user looks at when that changed, and takes in what came. Returns whether something changed.
pub fn poll(s: &mut App, tx: &mut Tx) -> bool {
    let looks = (s.focused, on_screen(s));
    let link = &mut s.projects.delivery;
    if link.ends.is_some() && link.said.as_ref() != Some(&looks) {
        link.say(Said::Window { focused: looks.0, shows: looks.1.clone() });
        link.said = Some(looks);
    }
    let news: Vec<News> = link.ends.iter().flat_map(|(_, news)| news.try_iter()).collect();
    let mut changed = !news.is_empty();
    for one in news {
        hear(s, one, tx);
    }
    for chosen in projects::chosen_in_notes(s) {
        changed = true;
        s.projects.delivery.say(Said::Chose { key: chosen.key, choice: chosen.choice });
    }
    changed
}

/// The sessions that the user sees: those whose chats are on screen, and those whose requests stand in them.
fn on_screen(s: &App) -> Vec<String> {
    let chats = s.chats();
    let asked = s.store.requests().iter().filter_map(|request| request.session.as_deref());
    let asked = asked.filter(|session| chats.iter().any(|chat| s.store.family.descends(session, chat)));
    let all: BTreeSet<&str> = asked.chain(chats.iter().map(String::as_str)).collect();
    all.into_iter().map(str::to_owned).collect()
}

/// That program says `told`, or is gone, without there being one.
#[cfg(test)]
pub fn says(s: &mut App, told: Option<Told>, tx: &mut Tx) {
    let Some(told) = told else { return hear(s, News::Gone, tx) };
    hear(s, News::There, tx);
    hear(s, News::Told(told), tx);
}

fn hear(s: &mut App, news: News, tx: &mut Tx) {
    match news {
        News::There => {
            s.projects.delivery.told_versions = false;
            (s.projects.delivery.away, s.projects.delivery.last) = (None, None);
            projects::delivers(s, true);
        }
        News::Gone => {
            projects::delivers(s, false);
            projects::rest(s, false);
            s.projects.delivery.problems.clear();
            // It asks its questions again when it is back. Until then nobody would hear the answer.
            projects::questions_gone(s);
        }
        News::Away { why, last } => {
            (s.projects.delivery.away, s.projects.delivery.last) = (Some(why), last);
        }
        News::NotSaid(key) => {
            projects::not_passed_on(s, &key);
            s.say("Your answer didn't get through, because the program that delivers to agents isn't running.".into());
        }
        // The note would lie over what it is about.
        News::Told(Told::Note(notice)) if is_in_sight(s, &notice) => {}
        News::Told(Told::Note(notice)) => projects::show_note(s, note(notice)),
        News::Told(Told::NoteGone(key)) => projects::take_back_note(s, &key),
        News::Told(Told::Open { opens, .. }) => {
            s.go(place(opens), tx);
            // Rune has no way to hand over the token that lets a window come to the front on Wayland.
            tx.focus_window("main");
        }
        News::Told(Told::Rests(rests)) => projects::rest(s, rests),
        News::Told(Told::Versions(versions)) => {
            let now = std::mem::replace(&mut s.projects.delivery.told_versions, true);
            projects::delivered_versions(s, versions, now);
        }
        // The window reads them itself, more often, and says from when they are.
        News::Told(Told::Limits(_)) => {}
        // Only the program for phones is told the first, and only the plugin for the Coordinator the second.
        News::Told(Told::Paired(_) | Told::Looked(_)) => {}
        // The same without what each is about.
        News::Told(Told::Problems(_)) => {}
        News::Told(Told::Wrong(problems)) => {
            // What it said before the versions was what it had found before.
            s.projects.delivery.told_versions = true;
            s.projects.delivery.problems = problems;
        }
    }
}

/// Why nothing is heard of the program, when that is so.
pub fn away(s: &App) -> Option<&str> {
    s.projects.delivery.away.as_deref()
}

/// Why the program that delivers doesn't start, in its own words.
pub fn fails(s: &App) -> Option<String> {
    let last = s.projects.delivery.last.as_ref()?;
    Some(format!("What passes them on stops right after each start. It says: {last}"))
}

/// Why the tracker doesn't start, once it was tried several times.
pub fn tracker_fails(s: &App) -> Option<&str> {
    let problems = &s.projects.delivery.problems;
    problems.iter().find(|problem| problem.about == About::NoTracker).map(|problem| &*problem.words)
}

/// What is wrong with what is done with messages. What the window says about itself isn't said again.
/// `no_tracker`: it says already that the tracker is away.
pub fn trouble(s: &App, no_tracker: bool) -> Vec<String> {
    let link = &s.projects.delivery;
    let same = |problem: &&Problem| {
        s.store.offline.as_ref() == Some(&problem.words) || no_tracker && matches!(problem.about, About::Tracker | About::NoTracker)
            // Its note says it in the same words, and can be answered.
            || matches!(problem.about, About::Held | About::NoServer) && projects::asks_in_a_note(s, &problem.words)
    };
    let problems = link.problems.iter().filter(|problem| !same(problem));
    let words = |problem: &Problem| {
        // The team says this one, through that program.
        if matches!(problem.about, About::NoServer | About::NewServer) {
            return problem.words.clone();
        }
        // What it couldn't pass on says so itself.
        let about = match problem.about {
            About::Agents | About::Tracker | About::NoTracker => "Reactions and replies may not reach the agents. ",
            _ => "",
        };
        format!("{about}{}", problem.words)
    };
    problems.map(words).collect()
}

/// Whether it says why nothing is heard of the harness.
pub fn knows_why(s: &App) -> bool {
    s.projects.delivery.problems.iter().any(|problem| problem.about == About::NoServer)
}

fn place(opens: Opens) -> Place {
    match opens {
        Opens::Message(message) => Place::Message(message),
        Opens::Session(session) => Place::Session(session),
        Opens::Home => Place::Home,
        Opens::Usage => Place::Usage,
    }
}

/// Whether the duel that `notice` is about is on screen. The program that delivers knows only which conversations are.
fn is_in_sight(s: &App, notice: &Notice) -> bool {
    let duel = notice.key.strip_prefix(delivery::service::EVENT).and_then(|event| ::duel::told_in(s, event));
    let drawn = s.page == crate::app::Page::Talk && s.display.drawn.get();
    s.focused && duel.is_some_and(|duel| display::duels(s, drawn).iter().any(|shown| shown == duel))
}

fn note(notice: Notice) -> Note {
    let mark = match notice.kind {
        Kind::Question | Kind::Reminder => Mark::Waits,
        Kind::Failure => Mark::Failed,
        Kind::Merge | Kind::Finished => Mark::Done,
        Kind::Message | Kind::Usage => Mark::Quiet,
    };
    let choices = notice.choices.into_iter().map(|choice| Choice { id: choice.id, label: choice.label });
    let choices = choices.collect();
    Note { key: notice.key, title: notice.title, words: notice.text, mark, opens: place(notice.opens), choices }
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixListener;

    use delivery::windows::{self, Listener, Starter, Windows as _};

    use super::*;

    const LONG: Duration = Duration::from_secs(10);

    fn program(folder: &Path) -> (Listener, Receiver<windows::News>) {
        let (news, heard) = channel();
        let listener =
            windows::listen(folder, Starter::Program, move |what| _ = news.send(what), |why| panic!("{why}")).unwrap();
        (listener, heard)
    }

    fn next(link: &Link) -> News {
        link.ends.as_ref().unwrap().1.recv_timeout(LONG).unwrap()
    }

    #[test]
    fn a_window_finds_the_program_later_and_again_and_says_where_it_is() {
        let folder = crate::kept::tests::nowhere();
        std::fs::create_dir_all(&folder).unwrap();
        let mut link = Link::default();
        link.connect(folder.clone(), LONG * 6, std::sync::Arc::new(|| {}));
        let chose = || Said::Chose { key: "a".into(), choice: "stop".into() };
        link.say(chose());
        assert_eq!(next(&link), News::NotSaid("a".into()), "nobody is there");
        let looks = |session: &str| Said::Window { focused: true, shows: vec![session.into()] };
        link.say(looks("ses_1"));
        link.say(looks("ses_2"));
        // It comes later, and hears only the last.
        let (mut listener, heard) = program(&folder);
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Came(1)));
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Said(1, looks("ses_2"))));
        link.say(chose());
        assert_eq!(next(&link), News::NotSaid("a".into()), "nothing says yet that it hears");
        listener.tell(1, &Told::Rests(true));
        assert_eq!(next(&link), News::There, "it said something");
        assert_eq!(next(&link), News::Told(Told::Rests(true)));
        link.say(chose());
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Said(1, chose())));
        // The window closes.
        let start = Instant::now();
        drop(link);
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Left(1)));
        assert!(start.elapsed() < LONG);
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// Not running, left behind by a crash, and hanging: each is said once, and is over with the first word.
    #[test]
    fn a_program_that_says_nothing_is_missed() {
        let folder = crate::kept::tests::nowhere();
        std::fs::create_dir_all(&folder).unwrap();
        let socket = folder.join(windows::SOCKET);
        let connected = || {
            let mut link = Link::default();
            link.connect(folder.clone(), Duration::from_millis(50), std::sync::Arc::new(|| {}));
            link
        };
        let away = |why: &str| News::Away { why: why.into(), last: None };
        assert_eq!(next(&connected()), away("isn't running"));
        drop(UnixListener::bind(&socket).unwrap());
        assert_eq!(next(&connected()), away("isn't running"));
        std::fs::write(folder.join("delivery.log"), "The disk is full.\n").unwrap();
        let last = Some("The disk is full.".into());
        assert_eq!(next(&connected()), News::Away { why: "isn't running".into(), last });
        std::fs::remove_file(folder.join("delivery.log")).unwrap();
        std::fs::remove_file(&socket).unwrap();
        let hangs = UnixListener::bind(&socket).unwrap();
        let link = connected();
        assert_eq!(next(&link), away("doesn't answer"));
        drop(hangs);
        assert_eq!(next(&link), News::Gone);
        assert_eq!(next(&link), away("isn't running"));
        let (mut listener, heard) = program(&folder);
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Came(1)));
        listener.tell(1, &Told::Rests(false));
        assert_eq!(next(&link), News::There, "and nothing was said twice");
        assert_eq!(next(&link), News::Told(Told::Rests(false)));
        // Who spoke once may be silent.
        let patience = Duration::from_secs(1);
        let mut other = Link::default();
        other.connect(folder.clone(), patience, std::sync::Arc::new(|| {}));
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Came(2)));
        listener.tell(2, &Told::Rests(false));
        assert_eq!([next(&other), next(&other)], [News::There, News::Told(Told::Rests(false))]);
        let more = other.ends.as_ref().unwrap().1.recv_timeout(patience * 2);
        assert!(more.is_err(), "{more:?}");
        std::fs::remove_dir_all(folder).unwrap();
    }
}
