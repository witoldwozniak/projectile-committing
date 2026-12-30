//! What is written in the fields of the parts and went nowhere yet: replies, corrections, answers and the like. `crash.rs`
//! keeps copies of them, which are there for the next window also when this one closes as it should.

use std::collections::BTreeMap;

use approvals::ApprovalsHost as _;
use conversation::ConversationHost as _;
use host::Field;
use serde_json::{Value, json};

use crate::app::App;

/// Every field with something in it, by a name that no other one has. A part can have two texts for one field, such as what
/// two windows left for a question that isn't here yet: both count. `closes`: see `conversation::fields`.
pub fn written(s: &App, closes: bool) -> BTreeMap<String, Field> {
    let conversation = conversation::fields(s.conversation(), closes);
    let parts = [
        ("conversation", conversation),
        ("approvals", approvals::fields(s.approvals())),
        ("duel", duel::fields(&s.duels)),
    ];
    let named = |(part, fields): (&str, Vec<Field>)| -> Vec<(String, Field)> {
        fields.into_iter().map(|field| (format!("{part} {}", json!(field.of)), field)).collect()
    };
    let mut all = BTreeMap::<String, Field>::new();
    for (name, field) in parts.into_iter().flat_map(named) {
        let words = all.get(&name).map_or(field.words.clone(), |there| there.before(&field.words));
        all.insert(name, Field { words, ..field });
    }
    all
}

/// Puts back what an earlier window left under `name`.
pub fn take_over(s: &mut App, name: &str, what: Value) -> Result<(), String> {
    let field: Field = serde_json::from_value(what).map_err(|why| why.to_string())?;
    match name.split_once(' ') {
        Some(("conversation", _)) => conversation::take_field(s.conversation_mut(), &field),
        Some(("approvals", _)) => approvals::take_field(s.approvals_mut(), field),
        Some(("duel", _)) => duel::take_field(&mut s.duels, field),
        _ => Err(format!("nobody knows \"{name}\"")),
    }
}
