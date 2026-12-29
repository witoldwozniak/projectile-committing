//! The paired phones, and the code that pairs one. A phone shows two secrets with every request: one in a cookie, which no
//! script can read, and one that the page keeps for itself, because a browser sends a cookie to every port of a computer.
//! Only their fingerprints are kept here. Nothing that a server in front says about who is signed in is ever looked at.

use std::path::{Path, PathBuf};

use ring::digest::{SHA256, digest};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use subtle::{Choice, ConstantTimeEq};
use tokio::sync::watch;
use types::Time;

use crate::files;

/// How long a code can be used.
pub const CODE_MINUTES: i64 = 5;
/// How often a wrong code may be entered before the right one doesn't count any more either.
const TRIES: u8 = 5;
/// How long the user has to say on the computer that a new phone is theirs. After that the pairing ends. The program that
/// delivers counts the same (`crates/delivery`).
pub const MINUTES_TO_SAY: i64 = 10;
/// How long a phone stays paired. No browser keeps a cookie for longer.
pub const DAYS: i64 = 400;
/// Letters and digits that can't be taken for each other. There are 32, so 5 random bits pick one.
const ALPHABET: &[u8; 32] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";
const CODE_LENGTH: usize = 8;
/// More phones than a person has. It keeps a mistake from filling the file.
const MOST: usize = 20;

/// Where the push service takes messages for a phone, and the keys that they are encrypted for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    pub endpoint: String,
    /// The phone's public key and its secret, in base64 for addresses.
    pub p256dh: String,
    pub auth: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    /// Names this pairing. No other one ever gets it.
    pub id: String,
    pub name: String,
    /// The user said on the computer that it's theirs. Until then it sees and does nothing.
    pub mine: bool,
    /// The SHA-256 of the secret in its cookie, in hexadecimal.
    secret: String,
    /// The same of the one that the page keeps.
    page: String,
    pub paired: Time,
    /// The ids of phones that were paired after it and that its user hasn't said anything about.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    newer: Vec<String>,
    /// A command let it in and not the user's touch on the note. An agent can run commands too, so the note says it.
    #[serde(default)]
    pub let_in: bool,
    /// Whether the program that delivers has all this, and so tells the user.
    #[serde(default)]
    pub told: bool,
    /// `None`: it gets no notifications.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Subscription>,
}

/// What a phone shows with each request. It is given out once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Secrets {
    pub cookie: String,
    pub page: String,
}

struct Code {
    hash: [u8; 32],
    until: Time,
    tries: u8,
}

pub struct Phones {
    file: PathBuf,
    all: Vec<Phone>,
    code: Option<Code>,
    /// A change couldn't be written, so the file has something older.
    unsaved: bool,
    /// Rings when the phones change, so what a removed one still has open is closed at once.
    changed: watch::Sender<()>,
}

fn hash(text: &str) -> [u8; 32] {
    digest(&SHA256, text.as_bytes()).as_ref().try_into().expect("SHA-256 has 32 bytes")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).expect("the system has random numbers");
    bytes
}

/// What a person typed as a code, without what they may have put between.
fn typed(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

impl Phones {
    pub fn read(folder: &Path) -> Result<Phones, String> {
        let file = folder.join("phones.json");
        let all = files::read(&file)?.unwrap_or_default();
        Ok(Phones { file, all, code: None, unsaved: false, changed: watch::channel(()).0 })
    }

    pub fn all(&self) -> &[Phone] {
        &self.all
    }

    pub fn changes(&self) -> watch::Receiver<()> {
        self.changed.subscribe()
    }

    /// Makes a code that pairs one phone. One made before doesn't count any more.
    pub fn new_code(&mut self, now: Time) -> String {
        let code: String =
            random::<CODE_LENGTH>().iter().map(|byte| char::from(ALPHABET[usize::from(byte & 31)])).collect();
        self.code = Some(Code { hash: hash(&code), until: now + CODE_MINUTES * 60_000, tries: 0 });
        format!("{}-{}", &code[..CODE_LENGTH / 2], &code[CODE_LENGTH / 2..])
    }

    /// Pairs the phone that shows `code`. Returns its secrets, which aren't kept. `None`: the code is wrong, was used, or is
    /// too old. Which of them isn't said, because whoever guesses would learn from it.
    pub fn pair(&mut self, code: &str, name: &str, now: Time) -> Result<Option<Secrets>, String> {
        let Some(open) = &mut self.code else { return Ok(None) };
        if now >= open.until || open.tries >= TRIES {
            self.code = None;
            return Ok(None);
        }
        open.tries += 1;
        if !bool::from(hash(&typed(code)).ct_eq(&open.hash)) {
            return Ok(None);
        }
        self.code = None;
        if self.all.len() >= MOST {
            return Err(format!("{MOST} phones are paired already. Remove one first."));
        }
        let secrets = Secrets { cookie: hex(&random::<32>()), page: hex(&random::<32>()) };
        let (id, name) = (hex(&random::<16>()), self.free_name(name));
        self.all.iter_mut().for_each(|phone| phone.newer.push(id.clone()));
        self.all.push(Phone {
            id,
            name,
            mine: false,
            secret: hex(&hash(&secrets.cookie)),
            page: hex(&hash(&secrets.page)),
            paired: now,
            newer: Vec::new(),
            let_in: false,
            told: false,
            push: None,
        });
        self.save()?;
        Ok(Some(secrets))
    }

    /// A name for the list, which is shown in a terminal: short, readable, and not taken.
    fn free_name(&self, wanted: &str) -> String {
        let plain: String = wanted.chars().filter(|c| c.is_alphanumeric() || " -_.'".contains(*c)).take(40).collect();
        let plain = if plain.trim().is_empty() { "Phone" } else { plain.trim() };
        let taken = |name: &str| self.all.iter().any(|phone| phone.name == name);
        let names = std::iter::once(plain.to_owned()).chain((2..).map(|number| format!("{plain} {number}")));
        names.into_iter().find(|name| !taken(name)).expect("there are more numbers than phones")
    }

    /// The phone with these secrets.
    pub fn who(&self, secrets: &Secrets) -> Option<&Phone> {
        let (cookie, page) = (hex(&hash(&secrets.cookie)), hex(&hash(&secrets.page)));
        let same = |kept: &str, shown: &str| kept.as_bytes().ct_eq(shown.as_bytes());
        // Looks at all of them and at both secrets, so the time it takes says nothing.
        let same: Vec<Choice> =
            self.all.iter().map(|phone| same(&phone.secret, &cookie) & same(&phone.page, &page)).collect();
        self.all.iter().zip(same).find(|(_, same)| bool::from(*same)).map(|(phone, _)| phone)
    }

    /// Whether `phone` is still paired, and not another one that has its name now.
    pub fn has(&self, phone: &Phone) -> bool {
        self.all.iter().any(|known| known.id == phone.id)
    }

    /// Lets the phone with this id in, because the user said on the computer that it's theirs. `false`: there is none any
    /// more. `command`: it was said with a command, which the user is told of.
    pub fn keep(&mut self, id: &str, command: bool, now: Time) -> Result<bool, String> {
        self.end_old(now)?;
        let Some(at) = self.all.iter().position(|phone| phone.id == id) else { return Ok(false) };
        if self.all[at].mine && !self.unsaved {
            return Ok(true);
        }
        let before = self.all[at].clone();
        self.all[at].mine = true;
        if command {
            (self.all[at].let_in, self.all[at].told) = (true, false);
        }
        if let Err(problem) = self.save_all() {
            // It isn't in before that is written down.
            self.all[at] = before;
            return Err(problem);
        }
        Ok(true)
    }

    /// Removes the phone with this id. Returns whether there was one.
    pub fn remove(&mut self, id: &str) -> Result<bool, String> {
        self.let_go(|phone| phone.id == id)
    }

    /// Ends the pairings that nobody said anything about in time, and those that are [`DAYS`] old.
    pub fn end_old(&mut self, now: Time) -> Result<(), String> {
        let minute = 60 * 1000;
        let lasts = |phone: &Phone| if phone.mine { DAYS * 24 * 60 * minute } else { MINUTES_TO_SAY * minute };
        self.let_go(|phone| now >= phone.paired + lasts(phone)).map(drop)
    }

    fn let_go(&mut self, goes: impl Fn(&Phone) -> bool) -> Result<bool, String> {
        let gone: Vec<Phone> = self.all.extract_if(.., |phone| goes(phone)).collect();
        if !gone.is_empty() {
            self.all.iter_mut().for_each(|phone| phone.newer.retain(|id| gone.iter().all(|gone| gone.id != *id)));
        }
        // Also when an earlier one couldn't be written: it would come back with the next start.
        if !gone.is_empty() || self.unsaved {
            self.save()?;
        }
        Ok(!gone.is_empty())
    }

    /// The phones that were paired after `phone` and that its user hasn't said anything about.
    pub fn newer(&self, phone: &Phone) -> Vec<&Phone> {
        self.all.iter().filter(|other| phone.newer.contains(&other.id)).collect()
    }

    /// The user of `phone` has seen that the phone with this id was paired later, or wants it gone. Only a later one can be
    /// removed like this: whoever paired a phone behind the user's back can't lock out the user's own. Returns whether it
    /// was one of those.
    pub fn say_of_newer(&mut self, phone: &Phone, id: &str, stays: bool) -> Result<bool, String> {
        let known = self.all.iter_mut().find(|known| known.id == phone.id);
        let Some(known) = known.filter(|known| known.newer.iter().any(|newer| newer == id)) else {
            return Ok(false);
        };
        if !stays {
            return self.remove(id);
        }
        known.newer.retain(|newer| newer != id);
        self.save()?;
        Ok(true)
    }

    /// The program that delivers has the notice about `phone` as it was then.
    pub fn was_told(&mut self, phone: &Phone) -> Result<(), String> {
        let same = |known: &&mut Phone| known.id == phone.id && known.let_in == phone.let_in;
        let Some(phone) = self.all.iter_mut().find(same) else { return Ok(()) };
        phone.told = true;
        self.save()
    }

    pub fn subscribe(&mut self, phone: &Phone, push: Option<Subscription>) -> Result<(), String> {
        let Some(known) = self.all.iter_mut().find(|known| known.id == phone.id) else { return Ok(()) };
        if known.push == push {
            return Ok(());
        }
        known.push = push;
        self.save()
    }

    /// It holds from now on, also when it can't be written: a phone that was removed must not get in.
    fn save(&mut self) -> Result<(), String> {
        self.changed.send_replace(());
        self.save_all()
    }

    fn save_all(&mut self) -> Result<(), String> {
        let written = files::write(&self.file, &self.all);
        self.unsaved = written.is_err();
        written
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A folder that is removed with whoever holds it.
    pub struct Folder(pub PathBuf);

    impl Folder {
        pub fn new() -> Folder {
            let folder = std::env::temp_dir().join(format!("projectile-phone-{}", hex(&random::<8>())));
            std::fs::create_dir(&folder).unwrap();
            Folder(folder)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn a_code_works_once_however_it_is_typed() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let code = phones.new_code(0).to_lowercase().replace('-', " ");
        let secrets = phones.pair(&code, "iPhone", 1).unwrap().unwrap();
        assert_eq!(phones.who(&secrets).unwrap().name, "iPhone");
        assert_eq!(phones.pair(&code, "iPhone", 2), Ok(None));
        let kept = std::fs::read_to_string(folder.0.join("phones.json")).unwrap();
        assert!(!kept.contains(&secrets.cookie) && !kept.contains(&secrets.page), "a secret itself is on the disk");
        assert!(Phones::read(&folder.0).unwrap().who(&secrets).is_some());
    }

    #[test]
    fn a_code_ends_after_some_minutes_and_after_wrong_ones() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let end = CODE_MINUTES * 60_000;
        let code = phones.new_code(0);
        assert_eq!(phones.pair(&code, "a", end), Ok(None));
        let code = phones.new_code(0);
        for _ in 0..TRIES - 1 {
            assert_eq!(phones.pair("AAAA-AAAA", "a", 1), Ok(None));
        }
        assert!(phones.pair(&code, "a", end - 1).unwrap().is_some());
        let code = phones.new_code(0);
        for _ in 0..TRIES {
            assert_eq!(phones.pair("AAAA-AAAA", "a", 1), Ok(None));
        }
        assert_eq!(phones.pair(&code, "a", 1), Ok(None));
    }

    #[test]
    fn a_new_code_ends_the_one_before() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let (first, second) = (phones.new_code(0), phones.new_code(0));
        assert_eq!(phones.pair(&first, "a", 1), Ok(None));
        assert!(phones.pair(&second, "a", 1).unwrap().is_some());
    }

    #[test]
    fn a_removed_phone_is_nobody() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let pair = |phones: &mut Phones| {
            let code = phones.new_code(0);
            phones.pair(&code, "\u{1b}[31miPhone", 1).unwrap().unwrap()
        };
        let (first, second) = (pair(&mut phones), pair(&mut phones));
        let names: Vec<_> = phones.all().iter().map(|phone| phone.name.clone()).collect();
        assert_eq!(names, ["31miPhone", "31miPhone 2"]);
        let gone = phones.who(&first).unwrap().clone();
        let mut changes = phones.changes();
        assert_eq!(phones.remove(&gone.id), Ok(true));
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();
        assert!(phones.who(&first).is_none() && !phones.has(&gone) && phones.who(&second).is_some());
        assert!(phones.who(&Secrets { cookie: String::new(), page: String::new() }).is_none());
        assert_eq!(phones.remove(&gone.id), Ok(false));
    }

    fn paired(phones: &mut Phones, name: &str, now: Time) -> (Secrets, Phone) {
        let code = phones.new_code(now);
        let secrets = phones.pair(&code, name, now).unwrap().unwrap();
        let phone = phones.who(&secrets).unwrap().clone();
        (secrets, phone)
    }

    #[test]
    fn one_secret_is_nothing_without_the_other() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let ((one, _), (two, _)) = (paired(&mut phones, "one", 1), paired(&mut phones, "two", 1));
        for (cookie, page) in [(&one.cookie, &two.page), (&two.cookie, &one.page), (&one.cookie, &one.cookie)] {
            assert!(phones.who(&Secrets { cookie: cookie.clone(), page: page.clone() }).is_none());
        }
        assert!(phones.who(&Secrets { page: String::new(), ..one.clone() }).is_none());
        assert!(phones.who(&Secrets { cookie: String::new(), ..one.clone() }).is_none());
        assert!(phones.who(&one).is_some());
    }

    const MINUTE: i64 = 60 * 1000;

    #[test]
    fn a_new_phone_waits_for_the_user_and_ends_after_a_while() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let ((kept, first), (late, second)) = (paired(&mut phones, "kept", 0), paired(&mut phones, "late", 0));
        assert!(!first.mine && !second.mine);
        let end = MINUTES_TO_SAY * MINUTE;
        assert_eq!(phones.keep(&first.id, false, end - 1), Ok(true));
        assert!(phones.who(&kept).unwrap().mine && !phones.who(&late).unwrap().mine);
        // The user's word that comes too late lets nobody in.
        assert_eq!(phones.keep(&second.id, false, end), Ok(false));
        assert!(phones.who(&late).is_none());
        assert_eq!(phones.keep(&first.id, false, 2 * end), Ok(true), "it was let in already");
        let mut after = Phones::read(&folder.0).unwrap();
        after.end_old(2 * end).unwrap();
        assert!(after.who(&kept).unwrap().mine && after.who(&late).is_none());
    }

    #[test]
    fn a_pairing_ends_by_itself() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let day = 24 * 60 * MINUTE;
        let ((old, first), (new, second)) = (paired(&mut phones, "old", 0), paired(&mut phones, "new", 1));
        assert!(phones.keep(&first.id, false, 1).unwrap() && phones.keep(&second.id, false, 1).unwrap());
        phones.end_old(DAYS * day - 1).unwrap();
        assert!(phones.who(&old).is_some());
        let changes = phones.changes();
        phones.end_old(DAYS * day).unwrap();
        assert!(phones.who(&old).is_none() && phones.who(&new).is_some());
        assert!(changes.has_changed().unwrap(), "what it has open isn't closed");
        assert!(Phones::read(&folder.0).unwrap().who(&old).is_none());
    }

    #[test]
    fn what_could_not_be_written_is_not_said_to_be_done() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let ((one, first), (two, second)) = (paired(&mut phones, "one", 0), paired(&mut phones, "two", 0));
        assert_eq!(phones.keep(&second.id, false, 1), Ok(true));
        // A folder in the place of the new file.
        let block = folder.0.join("phones.new");
        std::fs::create_dir(&block).unwrap();
        assert!(phones.keep(&first.id, false, 1).is_err());
        assert!(!phones.who(&one).unwrap().mine, "it is in, and the next start doesn't know it");
        assert!(phones.remove(&second.id).is_err());
        assert!(phones.who(&two).is_none(), "a removed phone gets in");
        std::fs::remove_dir(&block).unwrap();
        assert_eq!(phones.remove(&second.id), Ok(false));
        assert!(Phones::read(&folder.0).unwrap().who(&two).is_none(), "it comes back with the next start");
    }

    #[test]
    fn an_older_phone_removes_a_newer_one_and_never_the_other_way_around() {
        let folder = Folder::new();
        let mut phones = Phones::read(&folder.0).unwrap();
        let (_, mine) = paired(&mut phones, "mine", 1);
        let (_, theirs) = paired(&mut phones, "theirs", 2);
        let newer = |phones: &Phones, at: usize| -> Vec<String> {
            phones.newer(&phones.all()[at]).iter().map(|phone| phone.name.clone()).collect()
        };
        assert_eq!((newer(&phones, 0), newer(&phones, 1)), (vec!["theirs".to_owned()], Vec::new()));
        for stays in [true, false] {
            assert_eq!(phones.say_of_newer(&theirs, &mine.id, stays), Ok(false));
            assert_eq!(phones.say_of_newer(&mine, &mine.id, stays), Ok(false));
        }
        assert!(phones.has(&mine) && phones.has(&theirs));
        assert_eq!(phones.say_of_newer(&mine, &theirs.id, false), Ok(true));
        assert!(!phones.has(&theirs) && newer(&phones, 0).is_empty());

        let (_, own) = paired(&mut phones, "own", 3);
        assert_eq!(phones.say_of_newer(&mine, &own.id, true), Ok(true));
        assert!(phones.has(&own) && newer(&phones, 0).is_empty());
        assert!(!phones.all()[1].mine, "only the computer lets it in");
        assert_eq!(phones.say_of_newer(&mine, &own.id, false), Ok(false), "its user has seen it");
    }
}
