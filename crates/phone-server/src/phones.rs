//! The paired phones, and the code that pairs one. A phone shows a secret with every request, and only the secret's
//! fingerprint is kept here. Nothing that a server in front says about who is signed in is ever looked at.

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
    pub name: String,
    /// The SHA-256 of its secret, in hexadecimal.
    secret: String,
    pub paired: Time,
    /// `None`: it gets no notifications.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<Subscription>,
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
        Ok(Phones { file, all, code: None, changed: watch::channel(()).0 })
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

    /// Pairs the phone that shows `code`. Returns its secret, which isn't kept. `None`: the code is wrong, was used, or is
    /// too old. Which of them isn't said, because whoever guesses would learn from it.
    pub fn pair(&mut self, code: &str, name: &str, now: Time) -> Result<Option<String>, String> {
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
        let secret = hex(&random::<32>());
        let phone = Phone { name: self.free_name(name), secret: hex(&hash(&secret)), paired: now, push: None };
        self.all.push(phone);
        self.save()?;
        Ok(Some(secret))
    }

    /// A name for the list, which is shown in a terminal: short, readable, and not taken.
    fn free_name(&self, wanted: &str) -> String {
        let plain: String = wanted.chars().filter(|c| c.is_alphanumeric() || " -_.'".contains(*c)).take(40).collect();
        let plain = if plain.trim().is_empty() { "Phone" } else { plain.trim() };
        let taken = |name: &str| self.all.iter().any(|phone| phone.name == name);
        let names = std::iter::once(plain.to_owned()).chain((2..).map(|number| format!("{plain} {number}")));
        names.into_iter().find(|name| !taken(name)).expect("there are more numbers than phones")
    }

    /// The phone with this secret.
    pub fn who(&self, secret: &str) -> Option<&Phone> {
        let shown = hex(&hash(secret));
        // Looks at all of them, so the time it takes says nothing.
        let same: Vec<Choice> = self.all.iter().map(|phone| phone.secret.as_bytes().ct_eq(shown.as_bytes())).collect();
        self.all.iter().zip(same).find(|(_, same)| bool::from(*same)).map(|(phone, _)| phone)
    }

    /// Whether `phone` is still paired, and not another one that has its name now.
    pub fn has(&self, phone: &Phone) -> bool {
        self.all.iter().any(|known| known.secret == phone.secret)
    }

    /// Removes the phone called `name`. Returns whether there was one.
    pub fn remove(&mut self, name: &str) -> Result<bool, String> {
        let before = self.all.len();
        self.all.retain(|phone| phone.name != name);
        if self.all.len() == before {
            return Ok(false);
        }
        self.save()?;
        Ok(true)
    }

    pub fn subscribe(&mut self, phone: &Phone, push: Option<Subscription>) -> Result<(), String> {
        let Some(known) = self.all.iter_mut().find(|known| known.secret == phone.secret) else { return Ok(()) };
        if known.push == push {
            return Ok(());
        }
        known.push = push;
        self.save()
    }

    /// It holds from now on, also when it can't be written: a phone that was removed must not get in.
    fn save(&self) -> Result<(), String> {
        self.changed.send_replace(());
        files::write(&self.file, &self.all)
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
        let secret = phones.pair(&code, "iPhone", 1).unwrap().unwrap();
        assert_eq!(phones.who(&secret).unwrap().name, "iPhone");
        assert_eq!(phones.pair(&code, "iPhone", 2), Ok(None));
        let kept = std::fs::read_to_string(folder.0.join("phones.json")).unwrap();
        assert!(!kept.contains(&secret), "the secret itself is on the disk");
        assert!(Phones::read(&folder.0).unwrap().who(&secret).is_some());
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
        let mut pair = |phones: &mut Phones| {
            let code = phones.new_code(0);
            phones.pair(&code, "\u{1b}[31miPhone", 1).unwrap().unwrap()
        };
        let (first, second) = (pair(&mut phones), pair(&mut phones));
        let names: Vec<_> = phones.all().iter().map(|phone| phone.name.clone()).collect();
        assert_eq!(names, ["31miPhone", "31miPhone 2"]);
        let gone = phones.who(&first).unwrap().clone();
        let mut changes = phones.changes();
        assert_eq!(phones.remove("31miPhone"), Ok(true));
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();
        assert!(phones.who(&first).is_none() && !phones.has(&gone) && phones.who(&second).is_some());
        assert!(phones.who("").is_none());
        assert_eq!(phones.remove("31miPhone"), Ok(false));
    }
}
