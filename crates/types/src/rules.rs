//! Rules that contradict each other: which they are, what becomes of the old one, and how that is said. The note in the
//! chat and the page of the rules both ask here, so that they agree.

use crate::Store;
use crate::tracker::{Change, Content, Record, Records, Rule, RuleState};

/// A rule that holds and that contradicts another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contradicted {
    pub id: String,
    pub text: String,
    /// The id of the project's record that it is for. `None`: for all projects.
    pub project: Option<String>,
    pub becomes: Becomes,
}

/// What becomes of it when the other one begins to hold. The more special rule wins in its project, and the plugin tells
/// each agent only the one that counts for it (`team/config/setups/tracker.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Becomes {
    /// Both are for the same projects, so it is switched off. It stays in the list.
    Off,
    /// It is for all projects and stays on. The other one is an exception from it in its project.
    HoldsElsewhere,
    /// It is for one project and stays on there, as an exception from the other one, which is for all.
    HoldsThere,
}

/// The rules that hold now and that contradict `rule`, whichever of the two names the other. `rule` is the one with the id
/// `id` as it is going to be: a suggestion with the project it is taken for, or with `None` for all projects. Rules of two
/// different projects never meet.
pub fn contradicted(records: &Records, id: &str, rule: &Rule) -> Vec<Contradicted> {
    rivals(records, id, rule).into_iter().map(|(_, _, contradicted)| contradicted).collect()
}

/// The changes that switch those off whose place `rule` takes. Send them only after the tracker confirmed the change that
/// makes `rule` hold ([`crate::tracker::Update::Done`]), and ask for them only then: otherwise the old rule can be off
/// while nothing took its place.
pub fn switched_off(records: &Records, id: &str, rule: &Rule) -> Vec<Change> {
    let off = rivals(records, id, rule).into_iter().filter(|(.., one)| one.becomes == Becomes::Off);
    let off = off.map(|(record, now, _)| Change::Save {
        id: record.id.clone(),
        content: Content::Rule(Rule { state: RuleState::Off, ..now.clone() }),
        revision: record.revision,
    });
    off.collect()
}

fn rivals<'a>(records: &'a Records, id: &str, rule: &Rule) -> Vec<(&'a Record, &'a Rule, Contradicted)> {
    let found = records.iter().filter_map(|record| {
        let Content::Rule(other) = &record.content else { return None };
        let named = rule.against.as_ref() == Some(&record.id) || other.against.as_deref() == Some(id);
        if record.id == id || other.state != RuleState::On || !named {
            return None;
        }
        let becomes = match (&rule.project, &other.project) {
            (one, two) if one == two => Becomes::Off,
            (Some(_), None) => Becomes::HoldsElsewhere,
            (None, Some(_)) => Becomes::HoldsThere,
            _ => return None,
        };
        let (id, text, project) = (record.id.clone(), other.text.clone(), other.project.clone());
        Some((record, other, Contradicted { id, text, project, becomes }))
    });
    found.collect()
}

/// The project that `rule` is for, or that its suggestion comes from: the id of its record, and its name.
pub fn project_of<'a>(store: &'a Store, rule: &Rule) -> Option<(&'a str, &'a str)> {
    let named = rule.project.as_ref().and_then(|project| store.records.get(project));
    let record = named.or_else(|| store.records.project_at(store.home(&rule.from.session)?))?;
    Some((&record.id, name(record)?))
}

fn name(record: &Record) -> Option<&str> {
    if let Content::Project(project) = &record.content { Some(&project.name) } else { None }
}

/// What becomes of the rule that contradicts `rule`, before the user decides. For the same projects one takes the place of
/// the other. A rule for one project is an exception from one for all, and both hold.
pub fn outcome(store: &Store, rule: &Rule, other: &Contradicted) -> String {
    let own = project_of(store, rule);
    let here = own.map_or("this project", |(_, name)| name);
    let there = other.project.as_ref().and_then(|project| store.records.get(project)).and_then(name);
    let there = there.unwrap_or("another project");
    match (rule.state, &rule.project, &other.project) {
        // It can still be taken for either.
        (RuleState::Suggested, _, None) if own.is_none() => {
            "This rule for all projects says something else. The new one takes its place:".into()
        }
        (RuleState::Suggested, _, None) => format!(
            "This rule for all projects says something else. Taken for {here}, the new one is an exception there. Taken for all projects, it takes the place of this one:"
        ),
        (RuleState::Suggested, _, Some(project)) if own.is_some_and(|(own, _)| own == project) => format!(
            "This rule for {here} says something else. Taken for {here}, the new one takes its place. Taken for all projects, this one stays as an exception there:"
        ),
        // The new one can't be taken for that project.
        (RuleState::Suggested, _, Some(_)) => format!(
            "This rule for {there} says something else. Taken for all projects, the new one leaves it as an exception there:"
        ),
        (RuleState::On, Some(_), None) => format!("An exception in {here} from this rule for all projects:"),
        (RuleState::On, one, two) if one == two => "This rule says something else, and both hold now:".into(),
        (RuleState::On, _, _) => format!("In {there}, this rule holds instead:"),
        (RuleState::Off, Some(_), None) => format!(
            "This rule for all projects says something else. Switched on, the one above is an exception in {here}:"
        ),
        (RuleState::Off, None, Some(_)) => {
            format!(
                "This rule for {there} says something else. It stays as an exception there when you switch on the one above:"
            )
        }
        (RuleState::Off, _, _) => {
            "This rule says something else and holds now. It is switched off when you switch on the one above:".into()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tracker::{Author, MessageRef, Project, ProjectState, sample};

    fn rule(id: &str, state: RuleState, project: Option<&str>, against: Option<&str>) -> Record {
        let from = MessageRef { session: "ses_1".into(), message: "msg_1".into() };
        let (project, against) = (project.map(str::to_owned), against.map(str::to_owned));
        sample(id, Author::User, 1, Content::Rule(Rule { project, text: id.into(), state, from, against }))
    }

    fn project(id: &str, name: &str) -> Record {
        let (directory, state) = (format!("/work/{id}"), ProjectState::Active);
        sample(id, Author::User, 1, Content::Project(Project { name: name.into(), directory, state }))
    }

    /// A store with a new rule, and an old one for `project` that contradicts it.
    fn store(names: bool, project_of_old: Option<&str>) -> Store {
        let against = |yes: bool, id| if yes { Some(id) } else { None };
        let records = vec![
            project("one", "Lighthouse"),
            project("two", "Harbor"),
            rule("new", RuleState::Suggested, None, against(names, "old")),
            rule("old", RuleState::On, project_of_old, against(!names, "new")),
            rule("other", RuleState::On, None, None),
            rule("off", RuleState::Off, None, Some("new")),
        ];
        let mut store = Store::default();
        store.records.apply(crate::tracker::Update::All(records));
        store
    }

    #[test]
    fn the_more_special_rule_wins_in_its_project() {
        use Becomes::{HoldsElsewhere, HoldsThere, Off};
        // The project of the old rule, the one that the new rule is taken for, and what becomes of the old one.
        for (old, taken, becomes) in [
            (None, None, Some(Off)),
            (None, Some("one"), Some(HoldsElsewhere)),
            (Some("one"), None, Some(HoldsThere)),
            (Some("one"), Some("one"), Some(Off)),
            (Some("one"), Some("two"), None),
        ] {
            // Whichever of the two names the other.
            for names in [true, false] {
                let store = store(names, old);
                let Content::Rule(new) = store.records.get("new").unwrap().content.clone() else { unreachable!() };
                let new = Rule { project: taken.map(str::to_owned), ..new };
                let found = contradicted(&store.records, "new", &new);
                assert_eq!(found.iter().map(|one| (&*one.id, one.becomes)).next(), becomes.map(|it| ("old", it)));
                assert!(found.len() < 2, "neither one that is off nor one that says nothing: {found:?}");
                let off = switched_off(&store.records, "new", &new);
                assert_eq!(off.len(), usize::from(becomes == Some(Off)));
                assert!(
                    off.iter()
                        .all(|change| matches!(change, Change::Save { id, revision: 1, content: Content::Rule(rule) }
                    if id == "old" && rule.state == RuleState::Off))
                );
            }
        }
    }

    #[test]
    fn a_suggestion_says_what_becomes_of_the_other_rule() {
        let says = |own: Option<&str>, old: Option<&str>| {
            let store = store(true, old);
            let Content::Rule(new) = store.records.get("new").unwrap().content.clone() else { unreachable!() };
            let found = contradicted(&store.records, "new", &new);
            outcome(&store, &Rule { project: own.map(str::to_owned), ..new }, &found[0])
        };
        assert!(says(Some("one"), None).contains("Taken for Lighthouse, the new one is an exception there."));
        assert!(says(Some("one"), Some("one")).contains("Taken for Lighthouse, the new one takes its place."));
        let harbor = says(Some("one"), Some("two"));
        assert!(harbor.contains("rule for Harbor") && !harbor.contains("Taken for Harbor"), "{harbor}");
        assert!(says(None, None).ends_with("The new one takes its place:"), "no project is known");
    }
}
