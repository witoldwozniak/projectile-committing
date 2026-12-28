//! The window's connection to the program that delivers to agents (`crates/delivery`). It decides which notes come. The
//! window tells it what the user looks at, shows the notes, and passes on what they choose.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

use delivery::notices::{Kind, Notice, Opens};
use delivery::windows::{Connection, Said, Told};
use host::{Host as _, Place};
use look::Mark;
use projects::{Choice, Note};
use rune::{Tx, Waker};

use crate::app::{App, Page};

/// How long to wait before the next try, when that program isn't there.
const AGAIN: Duration = Duration::from_secs(2);

/// What the connection's thread hears.
enum Do {
    Say(Said),
    /// The connection with this number ended.
    Over(u64),
    /// The window closed.
    End,
}

/// What it tells the window.
#[derive(Debug, PartialEq)]
enum News {
    /// It is there, for the first time or again.
    There,
    Told(Told),
    Gone,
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
    pub problems: Vec<String>,
}

impl Link {
    /// Connects to the program on the data in `folder`, and again whenever it comes back. All of that is on a thread of its
    /// own: a program that hangs must not hold up the window.
    pub fn connect(&mut self, folder: PathBuf, waker: Waker) {
        let (tell, news) = channel();
        let (sender, orders) = channel();
        let over = sender.clone();
        std::thread::spawn(move || keep_connected(&folder, &orders, &over, &tell, &waker));
        self.ends = Some((sender, news));
    }

    fn say(&self, said: Said) {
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

fn keep_connected(folder: &Path, orders: &Receiver<Do>, over: &Sender<Do>, tell: &Sender<News>, waker: &Waker) {
    // The window is gone when nobody listens.
    let news = |what| {
        let heard = tell.send(what).is_ok();
        waker();
        heard
    };
    let mut window: Option<Said> = None;
    for number in 0.. {
        let (over, tell, wakes) = (over.clone(), tell.clone(), waker.clone());
        let connection = Connection::open(folder, move |told| {
            match told {
                Some(told) => _ = tell.send(News::Told(told)),
                None => _ = over.send(Do::Over(number)),
            }
            wakes();
        });
        let there = connection.is_ok();
        let mut connection = connection.ok();
        if there && !news(News::There) {
            return;
        }
        if let (Some(connection), Some(window)) = (&mut connection, &window) {
            // When this fails, the end of the connection is heard too.
            connection.say(window).ok();
        }
        let start = std::time::Instant::now();
        loop {
            let order = if there {
                orders.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                orders.recv_timeout(AGAIN.saturating_sub(start.elapsed()))
            };
            match order {
                Ok(Do::Say(said)) => {
                    let arrived = connection.as_mut().is_some_and(|connection| connection.say(&said).is_ok());
                    match said {
                        Said::Window { .. } => window = Some(said),
                        Said::Chose { key, .. } if !arrived => {
                            if !news(News::NotSaid(key)) {
                                return;
                            }
                        }
                        _ => {}
                    }
                }
                Ok(Do::Over(ended)) if ended == number && there => {
                    if !news(News::Gone) {
                        return;
                    }
                    // Not at once: a program that ends each connection would keep both busy.
                    std::thread::sleep(AGAIN / 4);
                    break;
                }
                Ok(Do::Over(_)) => {}
                Ok(Do::End) => return,
                Err(RecvTimeoutError::Timeout) => break,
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

/// The sessions that the user sees: the open one, and those whose requests stand in it.
fn on_screen(s: &App) -> Vec<String> {
    if s.page != Page::Talk {
        return Vec::new();
    }
    let here = s.here();
    let asked = s.store.requests().iter().filter_map(|request| request.session.as_deref());
    let asked = asked.filter(|session| s.store.family.descends(session, here));
    let all: BTreeSet<&str> = asked.chain([here]).collect();
    all.into_iter().map(str::to_owned).collect()
}

fn hear(s: &mut App, news: News, tx: &mut Tx) {
    match news {
        News::There => {
            s.projects.delivery.told_versions = false;
            projects::delivers(s, true);
        }
        News::Gone => {
            projects::delivers(s, false);
            projects::rest(s, false);
            s.projects.delivery.problems.clear();
            // It asks its questions again when it is back. Until then nobody would hear the answer.
            projects::questions_gone(s);
        }
        News::NotSaid(key) => {
            projects::not_passed_on(s, &key);
            s.say("Your answer didn't get through, because the program that delivers to agents isn't running.".into());
        }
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
        News::Told(Told::Problems(problems)) => {
            // What it said before the versions was what it had found before.
            s.projects.delivery.told_versions = true;
            s.projects.delivery.problems = problems;
        }
    }
}

fn place(opens: Opens) -> Place {
    match opens {
        Opens::Message(message) => Place::Message(message),
        Opens::Session(session) => Place::Session(session),
        Opens::Home => Place::Home,
        Opens::Usage => Place::Usage,
    }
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
    use std::time::Instant;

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
        link.connect(folder.clone(), std::sync::Arc::new(|| {}));
        let chose = || Said::Chose { key: "a".into(), choice: "stop".into() };
        link.say(chose());
        assert_eq!(next(&link), News::NotSaid("a".into()), "nobody is there");
        let looks = |session: &str| Said::Window { focused: true, shows: vec![session.into()] };
        link.say(looks("ses_1"));
        link.say(looks("ses_2"));
        // It comes later, and hears only the last.
        let (mut listener, heard) = program(&folder);
        assert_eq!(next(&link), News::There);
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Came(1)));
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Said(1, looks("ses_2"))));
        link.say(chose());
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Said(1, chose())));
        listener.tell(1, &Told::Rests(true));
        assert_eq!(next(&link), News::Told(Told::Rests(true)));
        // The window closes.
        let start = Instant::now();
        drop(link);
        assert_eq!(heard.recv_timeout(LONG), Ok(windows::News::Left(1)));
        assert!(start.elapsed() < LONG);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
