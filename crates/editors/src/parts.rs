//! The files that aren't read whole: each has a page, and [`Answers`] that the page asks. What pages tell the window goes
//! through here too, also from those of a [`crate::File`].

use std::path::Path;

use host::{Insert, Place};
use rune::{El, Tx, col};
use serde_json::{Value, json};
use types::{Command, Ticket, Update};

use crate::server::{Page, Server};
use crate::{Answers, Asset, Editor, EditorsHost, State, Told};

/// Under which name the window keeps something for the pages, and for how many files.
const KEPT: &str = "editors";
const MOST_KEPT: usize = 200;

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
}

impl Part {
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
    if s.editors().parts.contains_key(place) {
        return true;
    }
    let Some(answers) = editor.answers(&Path::new(&place.0).join(&place.1)) else { return false };
    let assets = editor.page().expect("whoever answers has a page that asks");
    let (answers, turn) = (Some(answers), 1);
    let part = Part { assets, answers, new, page: None, problem: None, turn, watched: false, watch: None, blind: None };
    s.editors_mut().parts.insert(place.clone(), part);
    true
}

pub fn poll<H: EditorsHost>(s: &mut H, tx: &mut Tx) -> bool {
    let waker = s.waker();
    let kept = s.kept(KEPT).cloned().unwrap_or_default();
    let State { parts, pages, server, .. } = s.editors_mut();
    let (mut watch, mut blind, mut told) = (Vec::new(), Vec::new(), Vec::new());
    let mut changed = false;
    for (place, part) in parts {
        if !std::mem::replace(&mut part.watched, true) {
            watch.push(place.clone());
        }
        blind.extend(part.blind.take().map(|why| (place.1.clone(), why)));
        if let Some(answers) = part.answers.take() {
            changed = true;
            if server.is_none() {
                match Server::start() {
                    Ok(started) => *server = Some(started),
                    Err(why) => {
                        part.problem = Some(why);
                        continue;
                    }
                }
            }
            let server = server.as_ref().expect("started above");
            let page = server.page(part.assets, part.turn, "", waker.clone()).answered_by(answers, part.new);
            page.keep(kept[name(place)].clone());
            part.page = Some(page);
        }
        let Some(page) = &part.page else { continue };
        page.show(part.turn, "", false);
        told.extend(page.told().into_iter().map(|told| (place.clone(), told)));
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
    for (path, why) in blind {
        s.say(format!("What others change in {path} doesn't show by itself: {why}"));
    }
    changed |= !told.is_empty();
    told.into_iter().for_each(|(place, told)| carry_out(s, &place, told, tx));
    changed
}

/// Does what the page of the file at `place` told.
fn carry_out<H: EditorsHost>(s: &mut H, place: &At, told: Value, tx: &mut Tx) {
    let path = &place.1;
    let told = match serde_json::from_value(told) {
        Ok(told) => told,
        Err(odd) => return s.say(format!("The editor of {path} asked for something odd: {odd}")),
    };
    let here = match s.place() {
        Place::Session(session) => Some(session),
        Place::Message(message) => Some(message.session),
        _ => None,
    };
    match (told, here) {
        (Told::Say(words), _) => s.say(words),
        (Told::Keep(value), _) => keep(s, place, value),
        (Told::Comment { lines, about, text }, Some(session)) => {
            let insert = match lines {
                Some(lines) => Insert::Comment { path: path.clone(), lines, text: format!("On \"{about}\": {text}") },
                None => Insert::Text(format!("{path}, {about}: {text}\n")),
            };
            s.insert(&session, insert, tx);
        }
        (Told::Link(link), Some(session)) => match foreign(&link) {
            true => {
                s.say(format!("This link was left alone, because it leads outside the web and the project: {link}"))
            }
            false => s.follow(&session, &link, Some(path), false, tx),
        },
        (Told::Comment { .. } | Told::Link(_), None) => s.say("Open a conversation first.".to_owned()),
    }
}

/// Whether `link` leads to neither the web, mail, nor a file by its place beside this one. A link in a file that an agent
/// wrote could otherwise start a program or show any file of this computer.
fn foreign(link: &str) -> bool {
    // Browsers leave these out, so "java\nscript:" is a scheme too.
    let link: String = link.chars().filter(|c| !c.is_control()).collect();
    let link = link.trim().to_lowercase();
    if ["http://", "https://", "mailto:"].iter().any(|web| link.starts_with(web)) {
        return false;
    }
    let scheme = link.split(['/', '?', '#']).next().is_some_and(|first| first.contains(':'));
    link.is_empty() || scheme || link.starts_with(['/', '\\', '~'])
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
    use super::*;

    #[test]
    fn only_the_web_mail_and_the_files_beside_it_are_followed() {
        for good in
            ["https://example.com/a?b=c:d", "HTTP://EXAMPLE.COM", "mailto:a@example.com", "notes.md", "../a/b.md#x"]
        {
            assert!(!foreign(good), "{good}");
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
        ] {
            assert!(foreign(bad), "{bad}");
        }
    }
}
