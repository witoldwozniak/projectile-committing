//! Accounts at the services whose models answer: which there are, how to sign in to each, and who is signed in. The harness
//! keeps the keys. This app only hands one on, once, and never reads one back.

use std::fmt;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A key, or a code that a sign-in gives. It is for the harness alone, so it can't be shown, kept or sent by mistake.
#[derive(Clone, PartialEq, Eq)]
pub struct Key(String);

impl Key {
    /// `None`: there is nothing in it. Space around it came along when it was copied.
    pub fn new(typed: &str) -> Option<Key> {
        Some(typed.trim()).filter(|key| !key.is_empty()).map(|key| Key(key.to_owned()))
    }

    /// For whoever hands it to the harness.
    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Key {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        to.write_str("Key(hidden)")
    }
}

/// [`crate::Command`] can be written down, and one with a key can't.
impl Serialize for Key {
    fn serialize<S: Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom("a key is never written down"))
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(_: D) -> Result<Key, D::Error> {
        Err(serde::de::Error::custom("a key is never read from anywhere"))
    }
}

/// A service with models, such as OpenAI.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Service {
    pub id: String,
    pub name: String,
    pub ways: Vec<Way>,
    /// The one that is used comes first.
    pub accounts: Vec<Account>,
}

/// A way to sign in to a service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Way {
    /// What the harness calls it. `None` for a key.
    pub id: Option<String>,
    pub kind: WayKind,
    pub label: String,
    /// What the service has to know first.
    pub asks: Vec<Asked>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WayKind {
    Key,
    /// On the service's own page in the browser.
    Browser,
    /// With what another program on this computer is signed in with, such as Claude Code.
    Elsewhere,
}

/// Something that a service has to know, such as the name of a company's own server.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub name: String,
    pub title: String,
    pub about: Option<String>,
    pub needed: bool,
    /// An example.
    pub hint: Option<String>,
    /// What it is when nobody says anything else.
    pub usual: Option<String>,
    /// What there is to pick, by value and words. Empty: it is typed.
    pub choices: Vec<(String, String)>,
    /// Whether something else than the choices can be typed.
    pub open: bool,
    /// Only asked while these answers are so: the name of another one, whether it is or isn't, and the value.
    pub only_if: Vec<(String, bool, String)>,
}

/// Answers to [`Asked`], by name.
pub type Answers = std::collections::BTreeMap<String, String>;

/// Something that is signed in at a service.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// What the harness calls it, or the name of the variable that holds the key.
    pub id: String,
    pub label: String,
    pub from: From,
    /// Why it doesn't work now, in the words of the harness.
    pub trouble: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum From {
    Key,
    Browser,
    Elsewhere,
    /// A variable that the harness was started with. Nobody can sign out of that here.
    Variable,
}

/// What can be asked about accounts. Only a person does, on the page for it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Ask {
    /// Which services there are ([`Told::Services`]).
    Look,
    /// Saves a key ([`Told::Key`]). First it is tried, where that costs nothing, and one that the service doesn't know isn't saved,
    /// unless the user wants it `anyway`.
    Save { service: String, key: Key, answers: Answers, anyway: bool },
    /// Uses the sign-in of another program.
    Use { service: String, way: String, answers: Answers },
    /// Begins a sign-in in the browser ([`Told::SignIn`]).
    Begin { service: String, way: String, answers: Answers },
    /// How that is going ([`Told::Goes`]).
    HowIs { service: String, sign_in: String },
    /// The code that the page in the browser gave, or the address it went to.
    Code { service: String, sign_in: String, code: Key },
    /// Ends one that nobody waits for any more.
    Cancel { service: String, sign_in: String },
    /// Takes an account of ours from the harness. The key or sign-in still counts at the service.
    Remove { account: String },
    /// Uses this account from now on, when there are several.
    Prefer { account: String },
    /// Looks anew who is signed in to the other program that `account` of `service` uses, and which models it has.
    Again { service: String, account: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Told {
    Services(Vec<Service>),
    SignIn(SignIn),
    Goes(Goes),
    Key(KeyIs),
}

/// What became of a key that was to be saved.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "snake_case")]
pub enum KeyIs {
    /// The service takes it, and it is saved.
    Works,
    /// The service doesn't know it, so it isn't saved.
    Wrong,
    /// It is saved, and nobody knows whether it works.
    NotTried { why: String },
}

/// A sign-in that waits for the person in the browser.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignIn {
    pub id: String,
    /// Where the browser has to go. Only a page of the web.
    pub address: String,
    pub says: String,
    /// What the service wants to have said, such as terms.
    pub notice: Option<String>,
    /// The page gives a code, and nothing goes on without it.
    pub needs_code: bool,
    /// The address that the browser ends at can be given in its place, when it can't be opened there.
    pub takes_address: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Goes {
    Waits,
    Done,
    Failed(String),
    /// It took too long.
    Expired,
}

impl Asked {
    /// Whether it is asked now, with these answers. One that depends on something nobody said isn't.
    pub fn applies(&self, answers: &Answers) -> bool {
        self.only_if.iter().all(|(name, is, value)| answers.get(name).is_some_and(|said| (said == value) == *is))
    }
}

impl Way {
    /// `typed` with what is usual, and without what isn't asked. Or what is still missing, by its title.
    pub fn answers(&self, typed: &Answers) -> Result<Answers, String> {
        let mut all = Answers::new();
        for asked in &self.asks {
            if !asked.applies(&all) {
                continue;
            }
            let said = typed.get(&asked.name).map(|said| said.trim()).filter(|said| !said.is_empty());
            match said.or(asked.usual.as_deref()) {
                Some(said) => drop(all.insert(asked.name.clone(), said.to_owned())),
                None if asked.needed => return Err(asked.title.clone()),
                None => {}
            }
        }
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Command;

    #[test]
    fn a_key_shows_nowhere() {
        let key = Key::new("  sk-lamp-oil\n").unwrap();
        assert_eq!(key.reveal(), "sk-lamp-oil");
        assert_eq!(Key::new(" \n"), None);
        for ask in [
            Ask::Save { service: "openai".into(), key: key.clone(), answers: Answers::new(), anyway: false },
            Ask::Code { service: "openai".into(), sign_in: "con_1".into(), code: key.clone() },
        ] {
            let command = Command::Accounts(ask);
            assert!(!format!("{command:?} {command:#?}").contains("lamp-oil"));
            let written = serde_json::to_string(&command).unwrap_err().to_string();
            assert_eq!(written, "a key is never written down");
        }
        let read = serde_json::from_str::<Key>("\"sk-lamp-oil\"").unwrap_err().to_string();
        assert!(!read.contains("lamp-oil"), "{read}");
    }

    #[test]
    fn only_what_is_asked_is_answered() {
        let asked = |name: &str, only_if: &[(&str, bool, &str)], usual: Option<&str>| Asked {
            name: name.into(),
            title: name.to_uppercase(),
            needed: true,
            usual: usual.map(str::to_owned),
            only_if: only_if.iter().map(|(name, is, value)| ((*name).into(), *is, (*value).into())).collect(),
            ..Asked::default()
        };
        let asks = vec![
            asked("where", &[], None),
            asked("server", &[("where", true, "own")], None),
            asked("port", &[], Some("1")),
        ];
        let way = Way { id: None, kind: WayKind::Key, label: "Key".into(), asks };
        let said =
            |all: &[(&str, &str)]| all.iter().map(|(name, said)| ((*name).into(), (*said).into())).collect::<Answers>();
        assert_eq!(way.answers(&said(&[])), Err("WHERE".into()));
        assert_eq!(way.answers(&said(&[("where", " ")])), Err("WHERE".into()));
        assert_eq!(way.answers(&said(&[("where", "own")])), Err("SERVER".into()));
        assert_eq!(
            way.answers(&said(&[("where", "own"), ("server", "a")])),
            Ok(said(&[("where", "own"), ("server", "a"), ("port", "1")]))
        );
        // What was typed before something else was picked isn't sent.
        assert_eq!(
            way.answers(&said(&[("where", "theirs"), ("server", "a")])),
            Ok(said(&[("where", "theirs"), ("port", "1")]))
        );
    }
}
