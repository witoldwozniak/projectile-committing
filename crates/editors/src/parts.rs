//! The files that aren't read whole: each has a page, and [`Answers`] that the page asks. What pages tell the window goes
//! through here too, also from those of a [`crate::File`].

use std::path::Path;

use host::Insert;
use rune::{El, Tx, col};
use serde_json::{Value, json};
use types::{Command, Ticket, Update};

use crate::server::Page;
use crate::{Answers, Asset, Editor, EditorsHost, Focus, State, Told};

/// Under which name the window keeps something for the pages, and for how many files.
const KEPT: &str = "editors";
const MOST_KEPT: usize = 200;

/// How long closing waits for the page to finish what the user is in the middle of, in seconds. It is saved through
/// [`Answers`], and Baku may be busy with a picture before that.
const LAST_WORDS: f64 = 10.0;

type At = (String, String);

pub struct Part {
    assets: &'static [Asset],
    /// Until the page is there.
    answers: Option<Box<dyn Answers>>,
    new: bool,
    /// `None`: it couldn't be shown, and `problem` says why.
    pub page: Option<Page>,
    problem: Option<String>,
    /// Grows when the file changed. The page asks again then.
    turn: u64,
    watched: bool,
    watch: Option<Ticket>,
    /// Why others' changes aren't noticed. Said once.
    blind: Option<String>,
    /// It is being closed, and until when its page has time.
    closes: Option<f64>,
    /// It was closed before, and came back because its page didn't finish. Closing it once more lets go of what is open.
    came_back: bool,
    /// The user is in the middle of something, and whether [`crate::typed`] has said so.
    typing: (bool, bool),
}

impl Part {
    /// Whether something of the user's isn't saved yet.
    pub fn is_saving(&self) -> bool {
        self.page.as_ref().is_some_and(|page| page.is_busy().0 || page.is_asking())
    }

    pub fn focus(&self) -> Focus {
        match &self.page {
            _ if self.problem.is_some() => Focus::None,
            Some(page) if page.begin(false) => Focus::Has,
            _ => Focus::Later,
        }
    }

    /// Whether the user began to change something since this was last asked.
    pub fn typed(&mut self) -> bool {
        !std::mem::replace(&mut self.typing.1, true)
    }

    pub fn asked_for(&self, ticket: Ticket) -> bool {
        self.watch == Some(ticket)
    }

    pub fn hear(&mut self, (directory, path): &At, update: &Update) {
        match update {
            Update::FileChanged { directory: there, path: changed } if there == directory && changed == path => {
                self.turn += 1;
            }
            // Changes may have been missed.
            Update::Connected => (self.watched, self.turn) = (false, self.turn + 1),
            Update::Refused { ticket, why } if self.watch == Some(*ticket) => {
                self.watch = None;
                self.blind = Some(why.words().to_owned());
            }
            _ => {}
        }
    }
}

/// Opens the file when `editor` doesn't read its files whole. Returns whether it does this.
pub fn open<H: EditorsHost>(s: &mut H, editor: &'static dyn Editor, place: &At, new: bool) -> bool {
    if let Some(part) = s.editors_mut().parts.get_mut(place) {
        if part.closes.take().is_some() {
            part.page.iter().for_each(|page| page.ask_to_finish(false));
        }
        return true;
    }
    let Some(answers) = editor.answers(&Path::new(&place.0).join(&place.1)) else { return false };
    let assets = editor.page().expect("whoever answers has a page that asks");
    let (answers, turn) = (Some(answers), 1);
    let part = Part {
        assets,
        answers,
        new,
        page: None,
        problem: None,
        turn,
        watched: false,
        watch: None,
        blind: None,
        closes: None,
        came_back: false,
        typing: (false, true),
    };
    s.editors_mut().parts.insert(place.clone(), part);
    true
}

/// Closes the file, if it is one of these, once its page has finished.
pub fn close<H: EditorsHost>(s: &mut H, place: &At) {
    let now = s.clock();
    let parts = &mut s.editors_mut().parts;
    let Some(part) = parts.get_mut(place).filter(|part| part.closes.is_none()) else { return };
    match part.page.as_ref().filter(|page| page.is_seen()) {
        Some(page) => {
            page.ask_to_finish(true);
            part.closes = Some(now + LAST_WORDS);
        }
        None => drop(parts.remove(place)),
    }
}

pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let (now, waker, clipboard) = (s.clock(), s.waker(), s.has_clipboard());
    let kept = s.kept(KEPT).cloned().unwrap_or_default();
    let State { parts, pages, servers, .. } = s.editors_mut();
    let (mut watch, mut blind, mut told) = (Vec::new(), Vec::new(), Vec::new());
    let (mut changed, mut closed) = (false, Vec::new());
    let (mut lost, mut back, mut left) = (Vec::new(), Vec::new(), Vec::new());
    for (place, part) in parts.iter_mut() {
        if !std::mem::replace(&mut part.watched, true) {
            watch.push(place.clone());
        }
        blind.extend(part.blind.take().map(|why| (place.1.clone(), why)));
        if let Some(answers) = part.answers.take() {
            changed = true;
            let page = match servers.page(part.assets, part.turn, "", waker.clone(), clipboard) {
                Ok(page) => page.answered_by(answers, part.new),
                Err(why) => {
                    part.problem = Some(why);
                    continue;
                }
            };
            page.keep(kept[name(place)].clone());
            part.page = Some(page);
        }
        let Some(page) = &part.page else { continue };
        // Before what was told is taken: nothing comes after that then.
        let (busy, finished) = page.is_busy();
        // A page that is slow and has nothing open isn't worth a word.
        let open = busy || page.is_asking();
        if part.typing.0 != busy {
            part.typing = (busy, !busy);
        }
        part.came_back &= open;
        if let Some(until) = part.closes {
            if finished || now >= until && !open {
                closed.push(place.clone());
            } else if now >= until && (part.came_back || page.is_gone()) {
                let words = page.left(true);
                lost.push(crate::gone(&place.1, !words.is_empty()));
                left.push((place.clone(), words));
                closed.push(place.clone());
            } else if now >= until {
                page.ask_to_finish(false);
                (part.closes, part.came_back) = (None, true);
                back.push(place.clone());
                continue;
            }
            tx.wake_after(std::time::Duration::from_secs_f64((until - now).max(0.0)));
        }
        left.push((place.clone(), page.left(false)));
        page.show(part.turn, "", false);
        told.extend(page.told().into_iter().map(|told| (place.clone(), told)));
    }
    for place in closed {
        parts.remove(&place);
        changed = true;
    }
    for (place, page) in pages {
        told.extend(page.told().into_iter().map(|told| (place.clone(), told)));
    }
    for (directory, path) in watch {
        let ticket = s.send(Command::Watch { directory: directory.clone(), path: path.clone() });
        if let Some(part) = s.editors_mut().parts.get_mut(&(directory, path)) {
            part.watch = Some(ticket);
        }
    }
    for (place, words) in left {
        changed |= !words.is_empty();
        crate::words::found(s.editors_mut(), &place, words);
    }
    changed |= !lost.is_empty() || !back.is_empty();
    lost.into_iter().for_each(|words| s.say(words));
    for (directory, path) in back {
        s.say(format!(
            "{path} is open again: the editor didn't finish what you are in the middle of. Closing it once more lets go of it."
        ));
        s.show_file(None, &directory, &path, tx);
    }
    for (path, why) in blind {
        s.say(format!("What others change in {path} doesn't show by itself: {why}"));
    }
    changed |= !told.is_empty();
    for (place, (what, done)) in told {
        let did = carry_out(s, &place, what, tx);
        // A page that was left meanwhile doesn't wait for it.
        done.send(did).ok();
    }
    let State { files, parts, shown, .. } = s.editors_mut();
    shown.get_mut().retain(|place, _| files.contains_key(place) || parts.contains_key(place));
    changed
}

/// Does what the page of the file at `place` told. Returns whether it could. The user knows when it couldn't.
fn carry_out<H: EditorsHost>(s: &mut H, place: &At, told: Value, tx: &mut Tx) -> bool {
    let path = &place.1;
    let told = match serde_json::from_value(told) {
        Ok(told) => told,
        Err(odd) => {
            s.say(format!("The editor of {path} asked for something odd: {odd}"));
            return false;
        }
    };
    // Not where the user is now: they may have gone elsewhere, and what they typed is on its way since then.
    let session = s.editors().shown.borrow().get(place).cloned();
    let session = session.filter(|session| !s.store().is_gone(session));
    match (told, session) {
        (Told::Say(words), _) => s.say(words),
        (Told::Keep(value), _) => keep(s, place, value),
        (Told::Present(on), _) => return s.present(place, on, tx),
        (Told::Comment { lines, about, text }, Some(session)) => {
            let insert = match lines {
                Some(lines) => Insert::Comment { path: path.clone(), lines, text: format!("On \"{about}\": {text}") },
                None => Insert::Text(format!("{path}, {about}: {text}\n")),
            };
            s.insert(&session, insert, tx);
        }
        (Told::Link(link), Some(session)) => match foreign(&link, path) {
            true => {
                s.say(format!("This link was left alone, because it leads outside the web and the project: {link}"))
            }
            false => s.follow(&session, &link, Some(path), false, tx),
        },
        (Told::Comment { about, text, .. }, None) => {
            s.say(format!("Your comment on {path} has no conversation to go to. On \"{about}\" you wrote: {text}"));
            return false;
        }
        (Told::Link(_), None) => {
            s.say("Open a conversation first.".to_owned());
            return false;
        }
    }
    true
}

/// Whether `link`, in the file at `path`, leads to neither the web, mail, nor a file in the project's folder. A link in a file that an agent wrote could otherwise start a program or show any file of this computer. This
/// looks at the words only: a file there can still be a link to one elsewhere, which whoever opens it has to see.
fn foreign(link: &str, path: &str) -> bool {
    // Browsers leave these out, so "java\nscript:" is a scheme too.
    let link: String = link.chars().filter(|c| !c.is_control()).collect();
    let link = link.trim();
    let small = link.to_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|web| small.starts_with(web)) {
        return false;
    }
    let file = link.split(['?', '#']).next().unwrap_or_default().replace("%2e", ".").replace("%2E", ".");
    if file.is_empty()
        || file.starts_with(['/', '~'])
        || file.contains(['\\', ':'])
        || ["%2f", "%5c", "%25", "%3a"].iter().any(|code| small.contains(code))
    {
        return true;
    }
    let mut depth = path.split('/').count() - 1;
    file.split('/').any(|step| match step {
        "" | "." => false,
        ".." if depth == 0 => true,
        ".." => {
            depth -= 1;
            false
        }
        _ => {
            depth += 1;
            false
        }
    })
}

fn name((directory, path): &At) -> String {
    format!("{directory}/{path}")
}

/// Keeps `value` for the file, and forgets the one that was kept longest ago when there are too many.
fn keep<H: EditorsHost>(s: &mut H, place: &At, value: Value) {
    let mut all = match s.kept(KEPT) {
        Some(Value::Object(all)) => all.clone(),
        _ => serde_json::Map::new(),
    };
    all.shift_remove(&name(place));
    if all.len() >= MOST_KEPT {
        let oldest = all.keys().next().cloned();
        oldest.map(|oldest| all.shift_remove(&oldest));
    }
    all.insert(name(place), value.clone());
    let State { parts, pages, .. } = s.editors_mut();
    let page = pages.get(place).or(parts.get(place).and_then(|part| part.page.as_ref()));
    page.into_iter().for_each(|page| page.keep(value.clone()));
    s.keep(KEPT, json!(all));
}

/// What was kept for the file at `place`.
pub fn kept<H: EditorsHost>(s: &H, place: &At) -> Value {
    s.kept(KEPT).map(|all| all[name(place)].clone()).unwrap_or_default()
}

pub fn view<H: EditorsHost>(s: &H, session: &str, part: &Part) -> El {
    if let Some(page) = &part.page {
        return s.page(session, &page.address);
    }
    let words = part.problem.as_ref().map(|why| format!("The editor couldn't start: {why}")).unwrap_or_default();
    let words = rune::text(words).font(look::text::BODY).color(s.look().muted);
    col().w_full().h_full().center().child(words)
}

#[cfg(test)]
mod tests {
    use host::{Done, Place, Stage};

    use super::*;

    #[test]
    fn a_comment_goes_to_the_conversation_whose_display_has_the_file() {
        let folder = std::env::temp_dir().join(format!("projectile-parts-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.csv"), "a\n1\n").unwrap();
        let mut s = Stage::new(State::default(), look::Look::dark(), &[], Place::Session("ses_file".into()));
        let mut tx = Tx::default();
        let place = (folder.to_string_lossy().into_owned(), "a.csv".to_owned());
        crate::open(&mut s, &place.0, &place.1, &mut tx);
        let comment = json!({"comment": {"about": "Row 1", "text": "All of\nthese words"}});

        assert!(!carry_out(&mut s, &place, comment.clone(), &mut tx), "it is on no display");
        let Some(Done::Said(words)) = s.done.last() else { panic!("{:?}", s.done) };
        assert!(words.contains("All of\nthese words"), "{words}");

        drop(crate::view(&s, "ses_file", &place.0, &place.1));
        for elsewhere in [Place::Home, Place::Session("ses_other".into())] {
            s.place = elsewhere;
            assert!(carry_out(&mut s, &place, comment.clone(), &mut tx));
            let Some(Done::Inserted(session, Insert::Text(words))) = s.done.last() else { panic!("{:?}", s.done) };
            assert_eq!((&**session, &**words), ("ses_file", "a.csv, Row 1: All of\nthese words\n"));
        }
        s.hear(Update::Gone("ses_file".into()));
        assert!(!carry_out(&mut s, &place, comment, &mut tx), "the conversation was deleted");
        std::fs::remove_dir_all(folder).unwrap();
    }

    /// The display opens each file that is on screen again before each frame. What comes in just then has to be drawn too.
    #[test]
    fn what_changes_while_a_file_is_opened_is_drawn() {
        let mut s = Stage::new(State::default(), look::Look::dark(), &[], Place::Session("ses_file".into()));
        let mut tx = Tx::default();
        crate::open(&mut s, "/nowhere", "a.csv", &mut tx);
        crate::open(&mut s, "/nowhere", "a.csv", &mut tx);
        assert!(crate::poll(&mut s, &mut tx), "its page has come");
        assert!(!crate::poll(&mut s, &mut tx), "once");
    }

    #[test]
    fn only_the_web_mail_and_the_files_of_the_project_are_followed() {
        for good in [
            "https://example.com/a?b=c:d",
            "HTTP://EXAMPLE.COM",
            "mailto:a@example.com",
            "notes.md",
            "../other/b.md#x:y",
            "../../top.md",
            "a%20b.md?c",
            "%2e%2e/b.md",
        ] {
            assert!(!foreign(good, "docs/talks/a.slides.html"), "{good}");
        }
        for bad in [
            "file:///etc/passwd",
            " FILE:///etc/passwd",
            "fi\nle:///etc/passwd",
            "javascript:alert(1)",
            "/etc/passwd",
            "//example.com/share",
            "\\\\example.com\\share",
            "~/.ssh/id",
            "vscode://file/x",
            "data:text/html,x",
            "",
            "c:\\x",
            "#x",
            "../../../etc/passwd",
            "../x/../../../b.md",
            "%2e%2e/%2E%2E/%2e./b.md",
            "..%2f..%2f..%2fetc",
            "..\\..\\..\\b.md",
            "%252e%252e/b.md",
        ] {
            assert!(foreign(bad, "docs/talks/a.slides.html"), "{bad}");
        }
        assert!(foreign("../b.md", "a.slides.html"));
    }
}
