//! The page "Set up", and what somebody types there: their name and address for Git, and a token for GitHub in a covered field.
//! What a field holds goes to the program behind the page when they press its button, whole and once. A letter of the token is
//! nowhere else.

use look::motion::TOO_SOON;
use setup::{Ask, Tell};

use super::*;

const TOKEN: &str = "setup-github_token-token";
const ROWS: [(&str, &[&str]); 2] = [("git", &["name", "email"]), ("github_token", &["token"])];

/// What the person knows of the page.
#[derive(Default)]
pub struct SetUp {
    /// What stands in each field, by its key.
    fields: BTreeMap<String, String>,
    /// The row whose step goes on.
    does: Option<String>,
    /// The row whose button they just pressed, until the program has its fields.
    sends: Option<&'static str>,
    /// The rows that are there already, so they have no field, unless they are changed all the same.
    there: HashSet<&'static str>,
    changes: HashSet<&'static str>,
    /// When it was said last that a row is there or isn't any more. Its button does something else since then.
    changed: BTreeMap<&'static str, Instant>,
    /// The rows were said once.
    known: bool,
    /// How many lines the window wrote to the program that are looked at.
    read: usize,
}

fn field(row: &str, field: &str) -> String {
    format!("setup-{row}-{field}")
}

/// Everything that the window writes to the program is in this file.
pub fn asked(home: &Path) -> PathBuf {
    home.join("asked-of-set-up")
}

/// The program behind the page. It says nothing by itself.
pub fn program(home: &Path) -> String {
    json!(["/bin/sh", "-c", "exec /bin/cat >> \"$0\"", asked(home)]).to_string()
}

impl Writer {
    pub fn is_on_set_up(&self) -> bool {
        self.app().page == Page::SetUp
    }

    /// Somebody has the token ready sometimes, and begins before they look.
    pub fn opens_set_up(&mut self) {
        self.say("opens Set up".into());
        self.used.drawn.update(|app, tx| app.go(Place::SetUp, tx));
        self.tells_the_rows();
        self.finds_the_keyboard();
        self.rule(self.focus().is_none(), || format!("the page gives the keyboard to {:?}", self.focus()));
        if self.used.dice.one_in(3) {
            self.say("begins with the token at once".into());
            self.writes = Some(At::Token);
        }
    }

    pub fn leaves_set_up(&mut self) {
        let session = self.app().here().to_owned();
        self.say(format!("leaves Set up for {session}"));
        self.set_up.fields.remove(TOKEN);
        self.writes = None;
        self.used.drawn.update(|app, tx| app.go(Place::Session(session), tx));
    }

    pub fn does_on_set_up(&mut self) {
        if ::projects::is_open(self.app()) {
            self.say("closes the search".into());
            self.key(Key::Escape, Mods::NONE);
            return self.finds_the_keyboard();
        }
        // They see what the last news changed before they click.
        self.frame();
        match self.used.dice.upto(10) {
            0..=4 => self.goes_to_a_field_of_set_up(),
            5..=7 => self.presses_the_button_of_a_row(),
            8 => {
                self.say("searches".into());
                self.key(Key::Command('k'), Mods { ctrl: true, ..Mods::NONE });
                self.finds_the_keyboard();
            }
            // Most of what can go wrong here needs several rows that come and go.
            _ if !self.used.dice.one_in(3) => self.goes_to_a_field_of_set_up(),
            _ => {
                self.leaves_set_up();
                self.finds_the_keyboard();
            }
        }
    }

    fn goes_to_a_field_of_set_up(&mut self) {
        let all = ROWS.iter().flat_map(|(row, fields)| fields.iter().map(|name| field(row, name)));
        let mut all: Vec<String> = all.collect();
        all.retain(|key| self.used.drawn.find(key).is_some());
        if all.is_empty() || self.set_up.does.is_some() {
            return;
        }
        let key = self.used.dice.of(&all);
        self.say(format!("clicks into {key}"));
        host::click(&mut self.used.drawn, &key);
        // Somewhere in the middle, which would make the order of the letters another one.
        self.key(Key::End, Mods::NONE);
        self.finds_the_keyboard();
        let goes = if key == TOKEN { At::Token } else { At::Field(key) };
        self.rule(self.writes == Some(goes), || format!("the click got them to {:?}", self.focus()));
    }

    /// With Enter in one of its fields, or with a click. A row that is there gets its fields back first.
    fn presses_the_button_of_a_row(&mut self) {
        if self.set_up.does.is_some() {
            return;
        }
        let of = |at: &At| match at {
            At::Token => Some("github_token"),
            At::Field(key) if key.starts_with("setup-git-") => Some("git"),
            _ => None,
        };
        let is_in = self.writes.as_ref().and_then(of).filter(|_| self.set_up_has_keyboard());
        let (row, enter) = match is_in.filter(|_| self.used.dice.one_in(2)) {
            Some(row) => (row, true),
            None => (self.used.dice.of(&ROWS).0, false),
        };
        let change = format!("setup-change-{row}");
        if !enter && self.used.drawn.find(&change).is_some() {
            self.say(format!("changes {row}"));
            host::click(&mut self.used.drawn, &change);
            self.set_up.changes.insert(row);
            self.finds_the_keyboard();
            let first = field(row, ROWS.iter().find(|(id, _)| *id == row).expect("it is one of them").1[0]);
            let goes = if first == TOKEN { At::Token } else { At::Field(first) };
            return self.rule(self.writes == Some(goes), || format!("the keyboard is in {:?}", self.focus()));
        }
        let button = format!("setup-do-{row}");
        if !enter && self.used.drawn.find(&button).is_none() {
            return;
        }
        let changed = self.set_up.changed.get(row).copied();
        let reads = self.used.dice.one_in(2);
        if reads && changed.is_some_and(|changed| changed.elapsed() < 4 * TOO_SOON) {
            // They read the new words first. The window heard of it by now.
            std::thread::sleep(TOO_SOON);
        }
        self.say(format!("sends what is in {row}, with Enter: {enter}"));
        if enter {
            self.key(Key::Enter, Mods::NONE);
            self.frame();
        } else {
            host::click(&mut self.used.drawn, &button);
        }
        let sends = setup::SetupHost::setup(self.app()).is_busy();
        let too_soon = changed.is_some_and(|changed| changed.elapsed() < TOO_SOON);
        self.rule(!sends || !too_soon, || format!("the button of {row} works right after it changed"));
        if !sends && !reads && changed.is_some_and(|changed| changed.elapsed() < 2 * TOO_SOON) {
            self.say("that was too soon".into());
            return self.finds_the_keyboard();
        }
        self.set_up.sends = Some(row);
        self.writes = None;
        self.set_up.does = Some(row.to_owned());
        self.settle();
        self.did.set_up += 1;
    }

    /// Reads what the window wrote to the program, which has it a moment later.
    fn look_at_what_set_up_was_asked(&mut self) {
        let path = asked(self.used.folder.parent().expect("it is in the home"));
        for _ in 0..500 {
            let all = std::fs::read_to_string(&path).unwrap_or_default();
            // The last one can be half written.
            let lines: Vec<&str> = all.split_inclusive('\n').filter(|line| line.ends_with('\n')).collect();
            for line in &lines[self.set_up.read..] {
                let Ok(Ask::Do { id, given, .. }) = serde_json::from_str(line) else {
                    self.has_no_key(line);
                    continue;
                };
                let sends = self.set_up.sends.take();
                self.rule(sends == Some(&*id), || format!("{id} is done, and nobody pressed its button"));
                for (name, given) in given {
                    let key = field(&id, &name);
                    let typed = self.set_up.fields.get(&key).cloned().unwrap_or_default();
                    self.rule(given.0 == typed, || format!("{key} is sent as {:?}, and they typed {typed:?}", given.0));
                    if key == TOKEN {
                        self.set_up.fields.remove(&key);
                    }
                }
            }
            self.set_up.read = lines.len();
            if self.set_up.sends.is_none() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.rule(false, || format!("{:?} never came to the program", self.set_up.sends));
    }

    /// Whether what they type now gets into a field of the page.
    fn set_up_has_keyboard(&self) -> bool {
        let is_field = |at| at == At::Token || matches!(at, At::Field(key) if key.starts_with("setup-"));
        self.set_up.does.is_none() && self.keyboard().is_some_and(is_field)
    }

    /// Nobody types a name while the page says that it is saved: the field takes nothing then.
    pub fn waits_for_set_up(&self) -> bool {
        self.set_up.does.is_some() && matches!(&self.writes, Some(At::Field(key)) if key.starts_with("setup-"))
    }

    pub fn types_on_set_up(&mut self, at: &At, letter: &str) {
        let key = match at {
            At::Token => TOKEN,
            At::Field(key) if key.starts_with("setup-") => key,
            _ => return,
        };
        if self.set_up_has_keyboard() {
            self.set_up.fields.entry(key.to_owned()).or_default().push_str(letter);
        }
    }

    /// The program says something. While a step goes on it says nothing but how that goes.
    pub fn set_up_is_told(&mut self) {
        // A letter that comes in the same moment as the news can go with its field.
        self.frame();
        let Some(does) = self.set_up.does.clone() else { return self.tells_the_rows() };
        if self.used.dice.one_in(3) {
            return self.tells(Tell::Wrote { id: does, line: "Something goes on.".into() });
        }
        let works = self.used.dice.one_in(2);
        self.set_up.does = None;
        self.tells_that(|row, was| if row == does { works } else { was });
        if works {
            self.set_up.changes.retain(|row| *row != does);
        }
        let problem = (!works).then(|| "It didn't work.".to_owned());
        self.tells(Tell::Ended { id: does, problem });
        self.writes = None;
        self.settle();
        self.writes = self.sees_the_cursor();
    }

    fn tells_the_rows(&mut self) {
        if self.set_up.does.is_some() {
            return;
        }
        let changes = self.used.dice.one_in(2).then(|| self.used.dice.of(&ROWS).0);
        self.tells_that(|row, was| was != (changes == Some(row)));
        // They see that their field went.
        let gone = |at: &At| match at {
            At::Token => Some("github_token"),
            At::Field(key) if key.starts_with("setup-git-") => Some("git"),
            _ => None,
        };
        let is_gone = |row: &str| self.set_up.there.contains(row) && !self.set_up.changes.contains(row);
        if self.writes.as_ref().and_then(gone).is_some_and(is_gone) {
            self.writes = None;
        }
    }

    /// Says how each row is now, by how it was.
    fn tells_that(&mut self, is_there: impl Fn(&str, bool) -> bool) {
        let there = ROWS.map(|(row, _)| row).into_iter();
        let there: HashSet<_> = there.filter(|row| is_there(row, self.set_up.there.contains(row))).collect();
        if std::mem::replace(&mut self.set_up.known, true) {
            let changed = there.symmetric_difference(&self.set_up.there);
            self.set_up.changed.extend(changed.map(|row| (*row, Instant::now())));
        }
        self.set_up.there = there;
        let rows = ROWS.map(|(id, fields)| {
            let fields = fields
                .iter()
                .map(|name| json!({"id": name, "label": format!("The {name}"), "secret": field(id, name) == TOKEN}));
            let state = if self.set_up.there.contains(id) { "there" } else { "missing" };
            json!({"id": id, "group": "start", "title": id, "why": "It is needed.", "state": state, "button": "Save",
                "fields": fields.collect::<Vec<_>>()})
        });
        self.tells(serde_json::from_value(json!({"tell": "rows", "rows": rows})).unwrap());
    }

    fn tells(&mut self, tell: Tell) {
        self.say(format!("the program says {}", format!("{tell:?}").chars().take(60).collect::<String>()));
        NEWS.with_borrow_mut(|news| news.push(News::SetUp(tell)));
    }

    pub fn check_set_up(&mut self) {
        self.look_at_what_set_up_was_asked();
        // Before a field is there, or after it went, they may still type.
        let types = self.writes == Some(At::Token) && self.is_on_set_up() && self.set_up.does.is_none();
        let begun = self.set_up.fields.get(TOKEN).is_some_and(|typed| !typed.is_empty());
        self.rule(!types || !begun || self.keyboard() == Some(At::Token), || {
            format!("they type a token, and the keyboard is in {:?}", self.focus())
        });
    }
}
