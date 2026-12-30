//! The page of the accounts, and the key that somebody types there into a covered field. A letter of it is in nothing that the
//! window shows, sends or keeps, except once in the command that hands the key over.

use types::accounts::{Ask, KeyIs, Service, Told, Way, WayKind};

use super::*;

const FIELD: &str = "service-key";
const SERVICES: [&str; 2] = ["openai", "anthropic"];

/// What the person knows of the page.
#[derive(Default)]
pub struct Accounts {
    /// What stands in the covered field. `None`: there is none.
    field: Option<String>,
    /// What they typed before it was there. The last of it can still get in, when the field came in the same moment.
    early: String,
    /// The service whose way in is open.
    open: Option<String>,
    /// Its key is on its way, and it closes when that is saved.
    sent: bool,
    /// What was typed early, and the key that they just handed over, until the window sends it.
    gives: Option<(String, String)>,
    /// What the window asked for on the page and has no answer to.
    asked: VecDeque<(Ticket, Ask)>,
    /// The page knows the services. It keeps them when the server can't say it again.
    listed: bool,
    /// The server couldn't say which services there are, so the page has no field until it can.
    fails: bool,
}

fn services() -> Vec<Service> {
    let way = Way { id: None, kind: WayKind::Key, label: "API key".into(), asks: Vec::new() };
    let service =
        |id: &str| Service { id: id.into(), name: id.to_uppercase(), ways: vec![way.clone()], accounts: Vec::new() };
    SERVICES.map(service).into()
}

impl Writer {
    pub fn on_the_accounts(&self) -> bool {
        self.app().page == Page::Accounts
    }

    pub fn waits_for_the_accounts(&self) -> bool {
        self.on_the_accounts() && !self.accounts.asked.is_empty()
    }

    /// They want to connect something. Whoever has the key ready begins before a field is there.
    pub fn opens_the_accounts(&mut self) {
        let service = self.used.dice.one_in(3).then(|| self.used.dice.of(&SERVICES).to_owned());
        self.say(format!("opens the accounts, for {service:?}"));
        self.accounts.open.clone_from(&service);
        self.used.drawn.update(|app, tx| app.go(Place::Accounts(service), tx));
        self.finds_the_keyboard();
        if self.writes.is_none() && self.used.dice.one_in(2) {
            self.say("begins with the key at once".into());
            self.writes = Some(At::Key);
        }
    }

    /// The person left the page, and what they typed there went with it.
    pub fn leaves_the_accounts(&mut self) {
        let session = self.app().here().to_owned();
        self.say(format!("leaves the accounts for {session}"));
        self.closes_the_field();
        self.writes = None;
        self.used.drawn.update(|app, tx| app.go(Place::Session(session), tx));
    }

    fn closes_the_field(&mut self) {
        (self.accounts.field, self.accounts.open, self.accounts.sent) = (None, None, false);
        self.accounts.early.clear();
    }

    pub fn does_on_the_accounts(&mut self) {
        if ::projects::is_open(self.app()) {
            self.say("closes the search".into());
            self.key(Key::Escape, Mods::NONE);
            return self.finds_the_keyboard();
        }
        // They see what the last answer changed before they click.
        self.frame();
        match self.used.dice.upto(10) {
            0..=2 => self.picks_a_service(),
            3 | 4 => self.gives_the_key(),
            5 | 6 if self.used.drawn.find(FIELD).is_some() => {
                self.say("clicks into the covered field".into());
                host::click(&mut self.used.drawn, FIELD);
                // Somewhere in the middle, which would make the order of the letters another one.
                self.key(Key::End, Mods::NONE);
                self.finds_the_keyboard();
                self.rule(self.writes == Some(At::Key), || format!("the click got them to {:?}", self.focus()));
            }
            7 if self.used.drawn.find("find-service").is_some() => {
                self.say("looks for a service".into());
                host::click(&mut self.used.drawn, "find-service");
                self.finds_the_keyboard();
            }
            8 => {
                self.say("searches".into());
                self.key(Key::Command('k'), Mods { ctrl: true, ..Mods::NONE });
                self.finds_the_keyboard();
            }
            _ if self.used.dice.one_in(2) => self.picks_a_service(),
            _ => {
                self.leaves_the_accounts();
                self.finds_the_keyboard();
            }
        }
    }

    fn picks_a_service(&mut self) {
        let mut ways: Vec<&str> = SERVICES.into();
        // Only what is in sight: below the list stands what went wrong.
        let (list, _) = self.used.drawn.presented("accounts-scroll").expect("they are on the page");
        let in_sight = |y: f32| (list[1]..list[1] + list[3]).contains(&y);
        ways.retain(|id| self.used.drawn.find(&format!("way-{id}-0")).is_some_and(|(_, y)| in_sight(y)));
        if ways.is_empty() {
            return;
        }
        let id = self.used.dice.of(&ways);
        self.say(format!("picks {id}"));
        // The same button closes it again.
        let closes = self.accounts.open.as_deref() == Some(id);
        self.accounts.open = (!closes).then(|| id.to_owned());
        self.accounts.sent = false;
        self.accounts.field = (!closes).then(String::new);
        self.accounts.early.clear();
        self.writes = None;
        host::click(&mut self.used.drawn, &format!("way-{id}-0"));
        if closes {
            return;
        }
        // Whoever has the key ready types right after the click.
        (0..3).for_each(|_| self.frame());
        self.writes = Some(At::Key);
        let focus = self.focus();
        self.rule(focus.as_ref().is_some_and(|path| path.contains(FIELD)), || {
            format!("the field for the key is there, and the keyboard is in {focus:?}")
        });
    }

    /// With the button, or with Enter in the field.
    fn gives_the_key(&mut self) {
        self.look_at_what_was_asked();
        let enter = self.writes == Some(At::Key) && self.used.dice.one_in(2);
        if !enter && self.used.drawn.find("do-way").is_none() {
            return;
        }
        // Only one at a time is on its way.
        let busy = self.accounts.asked.iter().any(|(_, ask)| matches!(ask, Ask::Save { .. }));
        if !busy && !self.accounts.fails && self.accounts.open.is_some() {
            let field = self.accounts.field.as_mut().map(std::mem::take).unwrap_or_default();
            self.accounts.gives = Some((std::mem::take(&mut self.accounts.early), field));
        }
        let gives = self.accounts.gives.as_ref().is_some_and(|(_, key)| !key.trim().is_empty());
        self.say(format!("hands over the key with Enter: {enter}. There is one: {gives}"));
        if enter {
            self.key(Key::Enter, Mods::NONE);
        } else {
            self.writes = None;
            host::click(&mut self.used.drawn, "do-way");
        }
        self.settle();
        self.rule(!gives || self.accounts.gives.is_none(), || {
            "the key was handed over, and the window didn't send it".into()
        });
        self.accounts.gives = None;
        self.writes = self.sees_the_cursor();
    }

    /// Whether they look up from the key that they type, because no field takes it. Whoever saw one before does so at once.
    pub fn looks_up_from_the_key(&mut self) -> bool {
        self.types_the_key_nowhere() && (self.accounts.field.is_some() || self.used.dice.one_in(2))
    }

    /// Whether they type a key, and nothing is there that takes it.
    fn types_the_key_nowhere(&self) -> bool {
        self.writes == Some(At::Key) && self.used.drawn.find(FIELD).is_none()
    }

    /// Types `letter` where a key is meant to go.
    pub fn types_for_the_key(&mut self, letter: &str) {
        // Right after it went, it is still drawn.
        if self.accounts.open.is_some() && self.focus().is_some_and(|path| path.contains(FIELD)) {
            self.accounts.field.get_or_insert_default().push_str(letter);
        } else {
            self.accounts.early.push_str(letter);
        }
    }

    pub fn accounts_are_asked(&mut self, ticket: Ticket, ask: Ask) {
        if let Ask::Save { key, .. } = &ask {
            let gives = self.accounts.gives.take();
            let is_it = gives.as_ref().is_some_and(|(early, typed)| {
                let all = format!("{early}{typed}");
                let from = early.char_indices().map(|(at, _)| at).chain([early.len()]);
                from.into_iter().any(|from| all[from..].trim() == key.reveal())
            });
            self.rule(is_it, || format!("{:?} is handed over as the key, and they typed {gives:?}", key.reveal()));
            self.did.keys += 1;
            self.accounts.sent = true;
        }
        self.accounts.asked.push_back((ticket, ask));
    }

    /// The server answers what the page asked for, or says that something changed.
    pub fn accounts_are_told(&mut self) {
        self.look_at_what_was_asked();
        let Some((ticket, ask)) = self.accounts.asked.pop_front() else {
            return self.hears(Update::AccountsChanged);
        };
        let refuses = self.used.dice.one_in(4);
        self.say(format!("the server answers {ask:?}, and refuses it: {refuses}"));
        match &ask {
            // The page takes only the answer to what it asked last.
            Ask::Look if self.accounts.asked.iter().any(|(_, later)| matches!(later, Ask::Look)) => {}
            Ask::Look => {
                self.accounts.listed |= !refuses;
                self.accounts.fails = !self.accounts.listed;
                if self.accounts.fails && self.writes.as_ref().is_some_and(|at| *at == At::Field("find-service".into()))
                {
                    self.writes = None;
                }
            }
            // The field goes, also under whoever types already. One that was opened since stays.
            Ask::Save { .. } if refuses => self.accounts.sent = false,
            Ask::Save { .. } if self.accounts.sent => self.closes_the_field(),
            _ => {}
        }
        self.hears(match ask {
            _ if refuses => Update::Refused { ticket, why: Refusal::Failed("The server refused it.".into()) },
            Ask::Look => Update::Accounts { ticket, told: Told::Services(services()) },
            Ask::Save { .. } => Update::Accounts { ticket, told: Told::Key(KeyIs::Works) },
            _ => Update::Done(ticket),
        });
    }

    pub fn check_the_key(&self) {
        let letters: Vec<char> =
            self.letters.iter().filter(|(_, at)| at.is_secret()).map(|(letter, _)| *letter).collect();
        let finds = |text: &str| letters.iter().find(|letter| text.contains(**letter));
        let tree = self.used.drawn.accessibility_tree();
        let words = tree.nodes.iter().flat_map(|(_, node)| [node.label(), node.value()]).flatten();
        let shown = words.collect::<Vec<_>>().join("\n");
        self.rule(finds(&shown).is_none(), || format!("{:?} of the key shows in the window", finds(&shown)));
        if self.on_the_accounts() && self.accounts.field.is_some() && !self.accounts.fails {
            self.rule(self.used.drawn.find(FIELD).is_some(), || "the field for the key went away".into());
        }
        let types = self.writes == Some(At::Key) && !self.types_the_key_nowhere();
        self.rule(!types || self.keyboard() == Some(At::Key), || {
            format!("they type a key, and the keyboard is in {:?}", self.focus())
        });
    }

    /// Nothing that the window asks of anybody has a letter of the key.
    pub fn has_no_key(&self, asked: &str) {
        let of_key = |letter: &char| self.letters.get(letter).is_some_and(At::is_secret);
        let found = asked.chars().find(of_key);
        self.rule(found.is_none(), || format!("{found:?} of the key is in {asked}"));
    }

    /// Reads all that the window keeps.
    pub fn looks_for_the_key_in(&mut self, home: &Path) {
        ::text_box::save(&mut self.used.drawn.state);
        let mut paths = vec![home.to_owned()];
        while let Some(path) = paths.pop() {
            if path.is_dir() {
                // The keys that were handed over stand in the file of who got them.
                paths.extend(std::fs::read_dir(&path).unwrap().map(|entry| entry.unwrap().path()));
                paths.retain(|path| *path != set_up::asked(home));
            } else {
                let kept = std::fs::read(&path).unwrap();
                let found = String::from_utf8_lossy(&kept)
                    .chars()
                    .find(|letter| self.letters.get(letter).is_some_and(At::is_secret));
                self.rule(found.is_none(), || format!("{found:?} of the key is kept in {}", path.display()));
            }
        }
    }
}
