//! Rules out of the user's corrections: the note below the message that one came from, and the list on the page. Agents
//! only suggest them. What makes one hold is the user's yes, and the tracker refuses it from anybody else.

use look::{Mark, corner, space, text};
use rune::{El, TextEdit, Tx, col, el, row, spacer};
use rune_kit::TextArea;
use types::tracker::{Change, Content, MessageRef, Record, Rule, RuleState};

use crate::ToolsHost;
use crate::page::{icon, line, section, small_button, words, written};
use crate::write::{self, Block};

/// The suggestions out of a message, for whoever draws it. A rule isn't among the records on a message.
pub fn suggested<'a>(records: &'a types::tracker::Records, message: &MessageRef) -> Vec<&'a Record> {
    let waits = |record: &&Record| matches!(&record.content, Content::Rule(rule) if rule.state == RuleState::Suggested && rule.from == *message);
    records.iter().filter(waits).collect()
}

/// The small note below a message with a suggestion. Without one it is empty.
pub fn note<H: ToolsHost>(s: &H, message: &MessageRef) -> El {
    let look = s.look();
    let notes = suggested(&s.store().records, message).into_iter().filter_map(|record| {
        let Content::Rule(rule) = &record.content else { return None };
        let title = row().items_center().gap(space::S).child(words(
            "Keep to this from now on?".into(),
            text::SMALL,
            look.muted,
        ));
        Some(
            col()
                .key(format!("suggestion-{}", record.id))
                .w_full()
                .max_w(560.0)
                .gap(space::XS)
                .padding(space::S)
                .radius(corner::ROW)
                .fill(look.sunken)
                .child(title)
                .child(wording(s, record, rule))
                .children(contradicts(s, record, rule))
                .child(choices(s, record, rule)),
        )
    });
    col().w_full().gap(space::XS).children(notes)
}

/// The rules that hold now and that contradict `rule`: one of the two names the other. A rule of another project isn't
/// among them, because the two never meet.
fn rivals<'a>(records: &'a types::tracker::Records, id: &str, rule: &Rule) -> Vec<(&'a Record, &'a Rule)> {
    let others = records.iter().filter_map(|record| match &record.content {
        Content::Rule(other) if record.id != id && other.state == RuleState::On => Some((record, other)),
        _ => None,
    });
    let meet = |other: &Rule| rule.project.is_none() || other.project.is_none() || rule.project == other.project;
    others
        .filter(|(record, other)| rule.against.as_ref() == Some(&record.id) || other.against.as_deref() == Some(id))
        .filter(|(_, other)| meet(other))
        .collect()
}

/// What becomes of the rule that contradicts `rule`, before the user decides. For the same projects one takes the place of
/// the other. A rule for one project is an exception from one for all, and both hold.
fn outcome<H: ToolsHost>(s: &H, rule: &Rule, other: &Rule) -> String {
    let name = |project: &Option<String>| {
        let record = project.as_ref().and_then(|id| s.store().records.get(id));
        match record.map(|record| &record.content) {
            Some(Content::Project(project)) => project.name.clone(),
            _ => "this project".to_owned(),
        }
    };
    let here = name(&if other.project.is_some() { other.project.clone() } else { project_of(s, rule) });
    match (rule.state, &rule.project, &other.project) {
        // It can still be taken for either.
        (RuleState::Suggested, _, None) => format!(
            "This rule for all projects says something else. Taken for {here}, the new one is an exception there. Taken for all projects, it takes the place of this one:"
        ),
        (RuleState::Suggested, _, Some(_)) => format!(
            "This rule for {here} says something else. Taken for {here}, the new one takes its place. Taken for all projects, this one stays as an exception there:"
        ),
        (RuleState::On, Some(_), None) => format!("An exception in {here} from this rule for all projects:"),
        (RuleState::On, here, there) if here == there => "This rule says something else, and both hold now:".into(),
        (RuleState::On, _, _) => format!("In {here}, this rule holds instead:"),
        (RuleState::Off, Some(_), None) => format!(
            "This rule for all projects says something else. Switched on, the one above is an exception in {here}:"
        ),
        (RuleState::Off, None, Some(_)) => {
            format!(
                "This rule for {here} says something else. It stays as an exception there when you switch on the one above:"
            )
        }
        (RuleState::Off, _, _) => {
            "This rule says something else and holds now. It is switched off when you switch on the one above:".into()
        }
    }
}

/// The project that a rule is for, or that its suggestion comes from.
fn project_of<H: ToolsHost>(s: &H, rule: &Rule) -> Option<String> {
    let from = || s.store().home(&rule.from.session).and_then(|home| s.store().records.project_at(home));
    rule.project.clone().or_else(|| from().map(|record| record.id.clone()))
}

/// Shows the rules that contradict this one, so that the user decides with both in sight.
fn contradicts<H: ToolsHost>(s: &H, record: &Record, rule: &Rule) -> Option<El> {
    let look = s.look();
    let rivals = rivals(&s.store().records, &record.id, rule);
    let rows = rivals.iter().map(|(other, against)| {
        col()
            .key(format!("against-{}-{}", record.id, other.id))
            .w_full()
            .gap(space::XS)
            .child(words(outcome(s, rule, against), text::SMALL, look.muted).w_full().wrap())
            .child(words(against.text.clone(), text::BODY, look.text).w_full().wrap_anywhere())
    });
    (!rivals.is_empty()).then(|| col().w_full().gap(space::XS).children(rows))
}

/// What the user can do with a suggestion.
fn choices<H: ToolsHost>(s: &H, record: &Record, rule: &Rule) -> El {
    let look = s.look();
    let here =
        s.store().records.iter().find(|one| rule.project.as_ref() == Some(&one.id)).map(|one| match &one.content {
            Content::Project(project) => project.name.clone(),
            _ => one.id.clone(),
        });
    // A suggestion for all projects can also be taken for the project that it came from.
    let home = s.store().home(&rule.from.session).and_then(|home| s.store().records.project_at(home));
    let project = rule.project.clone().or_else(|| home.map(|record| record.id.clone()));
    let name = here.or_else(|| {
        home.and_then(|record| match &record.content {
            Content::Project(project) => Some(project.name.clone()),
            _ => None,
        })
    });
    let accept = |key: &str, says: String, project: Option<String>| {
        let (record, rule) = (record.clone(), rule.clone());
        small_button(look, &format!("{key}-{}", record.id), &says).on_press(move |s: &mut H, _: &mut Tx| {
            let text = typed(s, &record.id).unwrap_or_else(|| rule.text.clone());
            save(s, &record, Rule { project: project.clone(), text, state: RuleState::On, ..rule.clone() });
        })
    };
    let one = project.zip(name).map(|(id, name)| accept("accept-here", format!("For {name}"), Some(id)));
    row()
        .w_full()
        .items_center()
        .gap(space::S)
        .children(one)
        .child(accept("accept-all", "For all projects".into(), None))
        .children(rewrite(s, record, rule))
        .child(remove(s, record, "wave-away", "No"))
}

/// The rule's words, or the field to change them.
fn wording<H: ToolsHost>(s: &H, record: &Record, rule: &Rule) -> El {
    let look = s.look();
    match &s.tools().rewriting {
        Some((id, edit)) if *id == record.id => {
            let kit = look.kit();
            let field = TextArea::new(edit)
                .label("The rule")
                .width(None)
                .auto_grow(1, 8)
                .on_edit(|s: &mut H| &mut s.tools_mut().rewriting.as_mut().expect("it is drawn only then").1);
            field.build(&kit).key(format!("words-{}", record.id))
        }
        _ => words(rule.text.clone(), text::BODY, look.text).w_full().wrap_anywhere(),
    }
}

fn typed<H: ToolsHost>(s: &H, id: &str) -> Option<String> {
    let (_, edit) = s.tools().rewriting.as_ref().filter(|(record, _)| record == id)?;
    Some(edit.text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// Begins to change the words, and saves what was changed.
fn rewrite<H: ToolsHost>(s: &H, record: &Record, rule: &Rule) -> Vec<El> {
    let look = s.look();
    let open = s.tools().rewriting.as_ref().is_some_and(|(id, _)| *id == record.id);
    let (id, rule_now, record_now) = (record.id.clone(), rule.clone(), record.clone());
    if !open {
        let text = rule.text.clone();
        let begin = small_button(look, &format!("rewrite-{id}"), "Change").on_press(move |s: &mut H, _: &mut Tx| {
            s.tools_mut().rewriting = Some((id.clone(), TextEdit::new(text.clone())));
        });
        return vec![begin];
    }
    // The words of a suggestion are saved with the user's yes.
    let save = (rule.state != RuleState::Suggested).then(|| {
        small_button(look, &format!("save-{id}"), "Save").on_press(move |s: &mut H, _: &mut Tx| {
            let text = typed(s, &record_now.id).unwrap_or_else(|| rule_now.text.clone());
            save(s, &record_now, Rule { text, ..rule_now.clone() });
        })
    });
    let cancel = small_button(look, &format!("leave-{}", record.id), "Leave it")
        .on_press(|s: &mut H, _: &mut Tx| s.tools_mut().rewriting = None);
    save.into_iter().chain([cancel]).collect()
}

/// Saves a rule. When it begins to hold, those for the same projects that it contradicts are switched off, and stay in the
/// list. One for all projects stays on beside its exception, and the plugin tells each agent the one that counts for it.
fn save<H: ToolsHost>(s: &mut H, record: &Record, rule: Rule) {
    s.tools_mut().rewriting = None;
    let begins =
        rule.state == RuleState::On && !matches!(&record.content, Content::Rule(now) if now.state == RuleState::On);
    let off: Vec<Change> = if begins {
        let rivals = rivals(&s.store().records, &record.id, &rule);
        let off = rivals.into_iter().filter(|(_, now)| now.project == rule.project).map(|(other, now)| Change::Save {
            id: other.id.clone(),
            content: Content::Rule(Rule { state: RuleState::Off, ..now.clone() }),
            revision: other.revision,
        });
        off.collect()
    } else {
        Vec::new()
    };
    s.save(Change::Save { id: record.id.clone(), content: Content::Rule(rule), revision: record.revision });
    for change in off {
        s.save(change);
    }
}

fn remove<H: ToolsHost>(s: &H, record: &Record, key: &str, says: &str) -> El {
    let (id, revision) = (record.id.clone(), record.revision);
    small_button(s.look(), &format!("{key}-{id}"), says).on_press(move |s: &mut H, _: &mut Tx| {
        s.save(Change::Remove { id: id.clone(), revision });
    })
}

/// The list on the page: the rules for all projects, and on a project's page those that are for it too.
pub(crate) fn section_of<H: ToolsHost>(s: &H, home: Option<&str>) -> El {
    let look = s.look();
    let records = &s.store().records;
    let project = home.and_then(|home| records.project_at(home)).map(|record| record.id.clone());
    let shown = records.iter().filter_map(|record| match &record.content {
        Content::Rule(rule) if rule.project.is_none() || rule.project == project => Some((record, rule)),
        _ => None,
    });
    let shown: Vec<(&Record, &Rule)> = shown.collect();
    let rows = shown.iter().map(|(record, rule)| {
        let id = &record.id;
        let from = rule.from.clone();
        let mut top = line(look, &format!("rule-{id}"))
            .items_start()
            .child(col().grow(1.0).min_w(0.0).child(wording(s, record, rule)));
        if home.is_some() && rule.project.is_none() {
            top = top.child(words("all projects".into(), text::SMALL, look.muted).nowrap());
        }
        top = top.child(match rule.state {
            RuleState::Suggested => look::mark(look, Mark::Waits, "suggested"),
            RuleState::On => look::mark(look, Mark::Done, "holds"),
            RuleState::Off => look::mark(look, Mark::Quiet, "off"),
        });
        let source = icon(look, &format!("source-{id}"), "To the message it came from", "↗")
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(host::Place::Message(from.clone()), tx));
        let actions = match rule.state {
            RuleState::Suggested => choices(s, record, rule),
            now => {
                let (on, says) =
                    if now == RuleState::On { (RuleState::Off, "Switch off") } else { (RuleState::On, "Switch on") };
                let (record_now, rule_now) = ((*record).clone(), (*rule).clone());
                let switch =
                    small_button(look, &format!("switch-{id}"), says).on_press(move |s: &mut H, _: &mut Tx| {
                        save(s, &record_now, Rule { state: on, ..rule_now.clone() });
                    });
                row()
                    .w_full()
                    .gap(space::S)
                    .child(switch)
                    .children(rewrite(s, record, rule))
                    .child(remove(s, record, "delete", "Delete"))
            }
        };
        let against = contradicts(s, record, rule);
        col().w_full().gap(space::XS).child(top.child(source)).children(against).child(actions)
    });
    let mut rows: Vec<El> = rows.collect();
    if rows.is_empty() {
        let says =
            records.offline.as_ref().map_or(
                "None yet. When you correct an agent, it may suggest one below your message.".to_owned(),
                |why| format!("The rules can't be shown now: {why}"),
            );
        rows.push(words(says, text::SMALL, look.muted).w_full().wrap());
    }
    let own: Vec<String> = shown
        .iter()
        .filter(|(_, rule)| rule.state == RuleState::On && rule.project.is_some())
        .map(|(_, rule)| rule.text.clone())
        .collect();
    let share = home.filter(|_| !own.is_empty()).map(|home| {
        let home = home.to_owned();
        let here = home.clone();
        let button = look::button(look, "write-rules", "Write into AGENTS.md")
            .help("Those of this project that hold, for others who work in it");
        let button = button.on_press(move |s: &mut H, _: &mut Tx| {
            let texts: Vec<&str> = own.iter().map(String::as_str).collect();
            s.write(&home, Block::Rules, write::rules(&texts));
        });
        row().w_full().pt(space::S).child(written(s, Some(&here), Block::Rules, button)).child(spacer())
    });
    section(
        look,
        "Rules",
        "Out of your corrections. Every agent they are for is told of them with its next message. An agent only suggests one, and nothing holds until you accept it.",
        rows,
        share.or_else(|| Some(el())),
    )
}
