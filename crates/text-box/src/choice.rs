//! Who answers the next message: the agent, the provider and the model, how hard it thinks, and what it may do without
//! asking.

use types::agents::PermissionMode;
use types::{COORDINATOR, Message, Model, ModelChoice};

use crate::draft::Picked;
use crate::keep::{self, Last};
use crate::menu::{Does, Kind, Row};
use crate::{TextBoxHost, begins_another, commands, has_begun};

/// The role of a conversation beside the Coordinator. OpenCode always has it, and it may start no tasks.
const BESIDE: &str = "build";

/// What the next message of `session` goes out with: what was picked, otherwise what the session runs with, otherwise
/// what new ones start with. The model is the one that answers, also when it is only the [`standard`] one.
pub fn now<H: TextBoxHost>(s: &H, session: &str) -> Picked {
    let pick = s.text_box().draft(session).map(|draft| draft.pick.clone()).unwrap_or_default();
    let runs = s.store().session(session);
    let agent = may_have(s, session, pick.agent).or_else(|| runs?.agent.clone()).or_else(|| role(s, session));
    Picked {
        model: chosen(s, session).or_else(|| standard(s, session, agent.as_deref())),
        agent,
        permissions: pick.permissions.or_else(|| runs?.permissions).or_else(|| mode(s, session)),
    }
}

/// What a message that is kept until the turn is over goes out with: all that the buttons show, but no model that nobody
/// chose. That one would become the conversation's own, and it would no longer follow its agent or the default.
pub(crate) fn to_keep<H: TextBoxHost>(s: &H, session: &str) -> Picked {
    Picked { model: chosen(s, session), ..now(s, session) }
}

/// The model that somebody chose for the next message of `session`: here, for the conversation, or in the settings.
fn chosen<H: TextBoxHost>(s: &H, session: &str) -> Option<ModelChoice> {
    let pick = s.text_box().draft(session).and_then(|draft| draft.pick.model.clone());
    pick.or_else(|| s.store().session(session)?.model.clone()).or_else(|| default(s, session))
}

/// The model that answers the next message of `session` when nobody chose one. The harness decides it like this: the one
/// of the agent, otherwise the one that answered last in the conversation, otherwise its own default. `agent` is who
/// answers, and `None` is whoever the harness takes. `None`: it can't be known yet.
fn standard<H: TextBoxHost>(s: &H, session: &str, agent: Option<&str>) -> Option<ModelChoice> {
    // In the first seconds after its start the server lists no models, and not yet the agents of the settings either.
    let catalog = commands::catalog(s, session).filter(|catalog| !catalog.models.is_empty())?;
    // One that isn't there is passed over.
    let is_there = |model: &ModelChoice| catalog.model(model).is_some();
    // Without one, the first of the list answers.
    let people = || catalog.agents.first().filter(|first| first.for_people);
    let agent = agent.map_or_else(people, |id| catalog.agents.iter().find(|agent| agent.id == id));
    if let Some(own) = agent.and_then(|agent| agent.model.clone()).filter(is_there) {
        return Some(own);
    }
    if has_begun(s, session) {
        // Until its messages are here, nobody knows who answered last.
        let talk = s.store().talk(session).filter(|talk| talk.loaded)?;
        let replies = talk.messages.iter().rev().filter_map(|message| match message {
            Message::Reply(reply) => Some(reply),
            _ => None,
        });
        if let Some(last) = replies.take(1).find_map(|reply| reply.model.clone()).filter(is_there) {
            return Some(last);
        }
    }
    catalog.default_model.clone()
}

/// `pick` in words. Empty when nothing was picked.
pub(crate) fn words<H: TextBoxHost>(s: &H, session: &str, pick: &Picked) -> String {
    let catalog = commands::catalog(s, session);
    let agent = pick.agent.as_ref().map(|id| {
        let known = catalog.and_then(|catalog| catalog.agents.iter().find(|agent| agent.id == *id));
        known.map_or_else(|| id.clone(), |agent| agent.name.clone())
    });
    let model = pick.model.as_ref().map(|choice| {
        let (name, through) = names(s, session, choice);
        let name = through.map_or(name.clone(), |provider| format!("{name} through {provider}"));
        choice.effort.iter().fold(name, |name, effort| format!("{name} ({effort})"))
    });
    let mode = pick.permissions.map(|mode| mode_name(mode).to_owned());
    agent.into_iter().chain(model).chain(mode).collect::<Vec<_>>().join(", ")
}

/// What the next message of `session` changes about it.
pub(crate) fn changed<H: TextBoxHost>(s: &H, session: &str) -> Picked {
    let pick = to_send(s, session);
    let runs = s.store().session(session);
    Picked {
        agent: pick.agent.filter(|agent| runs.is_none_or(|runs| runs.agent.as_ref() != Some(agent))),
        model: pick.model.filter(|model| runs.is_none_or(|runs| runs.model.as_ref() != Some(model))),
        permissions: pick.permissions.filter(|mode| runs.is_none_or(|runs| runs.permissions != Some(*mode))),
    }
}

/// What has to go out with the next message. A new conversation starts with what the user set for the project or the app,
/// and what neither names is left to the harness.
pub(crate) fn to_send<H: TextBoxHost>(s: &H, session: &str) -> Picked {
    if s.only_answers(session) {
        return Picked::default();
    }
    let mut pick = s.text_box().draft(session).map(|draft| draft.pick.clone()).unwrap_or_default();
    pick.agent = may_have(s, session, pick.agent);
    if !has_begun(s, session) {
        pick.model = pick.model.or_else(|| default(s, session));
        pick.agent = pick.agent.or_else(|| role(s, session));
        pick.permissions = pick.permissions.or_else(|| mode(s, session));
    }
    pick
}

/// What the user picked last in the project, for a conversation that hasn't begun.
fn last<H: TextBoxHost>(s: &H, session: &str) -> Last {
    let draft = s.text_box().draft(session).filter(|_| !has_begun(s, session));
    draft.map(|draft| keep::last(s, s.store().projects.around(&draft.directory))).unwrap_or_default()
}

/// Keeps what the user picks for the next new conversation in the project. A thread's choices are those of its task.
pub(crate) fn remember<H: TextBoxHost>(s: &mut H, session: &str, does: &Does) {
    if s.store().root(session) != session {
        return;
    }
    let Some(draft) = s.text_box().draft(session) else { return };
    let home = s.store().projects.around(&draft.directory).to_owned();
    let instead_of = set(s, &home);
    let model = now(s, session).model;
    let kept = keep::remember(s, &home, |last| match does {
        Does::Agent(agent) => last.agent = Some(agent.clone()),
        Does::Model(_) | Does::Effort(_) => (last.model, last.instead_of) = (model, instead_of),
        Does::Permissions(mode) => last.permissions = *mode,
        _ => unreachable!("only these four are picked"),
    });
    if let Err(why) = kept {
        s.say(format!("This choice isn't kept for new conversations: {why}"));
    }
}

/// What the agent may do in a new conversation. `None`: what its role has.
fn mode<H: TextBoxHost>(s: &H, session: &str) -> Option<PermissionMode> {
    last(s, session).permissions
}

/// Whether `session` is the main channel of its project, or will be once it begins. Only the Coordinator answers there, and
/// it answers nowhere else. `None`: the harness has no Coordinator, or hasn't said yet whether it has one.
pub fn leads<H: TextBoxHost>(s: &H, session: &str) -> Option<bool> {
    let store = s.store();
    let has_role = commands::catalog(s, session).and_then(|catalog| {
        let mut people = catalog.agents.iter().filter(|agent| agent.for_people);
        let is_there = people.any(|agent| agent.id == COORDINATOR);
        // In the first seconds after its start the server lists no models, and not yet the agents of the settings either.
        (is_there || !catalog.models.is_empty()).then_some(is_there)
    });
    if has_role == Some(false) {
        return None;
    }
    let main = |home: &str| store.coordinator(home).map(|main| &*main.id);
    if store.session(session).is_some() {
        return Some(main(store.home(session)?) == Some(session));
    }
    let draft = s.text_box().draft(session)?;
    if draft.has_begun() {
        // It is archived, or the harness's list isn't here yet.
        return None;
    }
    if draft.is_afresh() {
        return Some(true);
    }
    let home = store.projects.around(&draft.directory);
    if main(home).is_some() {
        return Some(false);
    }
    // Until all are known there may be one, and a second one would take over from it. The first of two that begin at once is
    // it.
    has_role.map(|_| s.knows_all() && draft.directory == home && !begins_another(s, session))
}

/// `picked`, unless `session` can't have that agent: nobody but the Coordinator answers in the main channel, and there is
/// only one. An older conversation that already runs with the role keeps it.
pub(crate) fn may_have<H: TextBoxHost>(s: &H, session: &str, picked: Option<String>) -> Option<String> {
    let leads = leads(s, session);
    if leads == Some(true) {
        return None;
    }
    picked.filter(|agent| {
        let runs = s.store().session(session);
        let has_it = || runs.is_some_and(|runs| runs.agent.as_deref() == Some(COORDINATOR));
        // The one that a project has none of yet.
        let free = || {
            let home = runs.and_then(|runs| Some((runs, s.store().home(session)?)));
            home.is_some_and(|(runs, home)| runs.directory == home && s.store().coordinator(home).is_none())
        };
        agent != COORDINATOR || leads.is_none() || has_it() || free()
    })
}

/// Who answers in a new conversation unless the user picks somebody. `None`: whoever the harness takes.
pub(crate) fn role<H: TextBoxHost>(s: &H, session: &str) -> Option<String> {
    if has_begun(s, session) {
        return None;
    }
    let draft = s.text_box().draft(session)?;
    let leads = leads(s, session);
    if leads == Some(true) {
        return Some(COORDINATOR.to_owned());
    }
    let catalog = commands::catalog(s, session);
    // Until the harness has said whom it has, this may be the main channel.
    if leads.is_some() || catalog.is_some() {
        let is_there =
            |id: &String| catalog.is_none_or(|all| all.agents.iter().any(|one| one.for_people && one.id == *id));
        let picked = may_have(s, session, last(s, session).agent.filter(is_there));
        if picked.is_some() {
            return picked;
        }
    }
    let store = s.store();
    if leads.is_none() && store.coordinator(store.projects.around(&draft.directory)).is_none() {
        return None;
    }
    Some(beside(s, session))
}

/// Who answers in a channel beside the main one. The settings can switch "build" off. Then somebody else answers, and never
/// another Coordinator.
pub(crate) fn beside<H: TextBoxHost>(s: &H, session: &str) -> String {
    let agents = commands::catalog(s, session).map_or(&[][..], |catalog| &catalog.agents);
    let mut others = agents.iter().filter(|agent| agent.for_people && agent.id != COORDINATOR).map(|agent| &*agent.id);
    let first = others.clone().next();
    others.find(|id| *id == BESIDE).or(first).unwrap_or(BESIDE).to_owned()
}

fn default<H: TextBoxHost>(s: &H, session: &str) -> Option<ModelChoice> {
    if has_begun(s, session) {
        return None;
    }
    let home = s.store().projects.around(&s.text_box().draft(session)?.directory);
    let set = set(s, home);
    let last = last(s, session);
    // One that no provider has any more would only be refused.
    let is_there = |model: &ModelChoice| commands::catalog(s, session).is_none_or(|all| all.model(model).is_some());
    last.model.filter(|_| last.instead_of == set).filter(is_there).or(set)
}

/// The model that the settings name for the project in `home`, or for all.
fn set<H: TextBoxHost>(s: &H, home: &str) -> Option<ModelChoice> {
    s.settings().project_models.get(home).or(s.settings().model.as_ref()).cloned()
}

pub(crate) fn pick<H: TextBoxHost>(s: &mut H, session: &str, change: impl FnOnce(&mut Picked)) {
    let runs = s.store().session(session).cloned();
    let draft = s.text_box_mut().draft_mut(session).expect("an open session has a text box");
    change(&mut draft.pick);
    draft.touched = true;
    // Picking what it runs with is picking nothing.
    runs.iter().for_each(|runs| draft.settle(runs));
}

pub(crate) fn pick_effort<H: TextBoxHost>(s: &mut H, session: &str, effort: Option<String>) {
    if let Some(model) = now(s, session).model {
        pick(s, session, |pick| pick.model = Some(ModelChoice { effort, ..model }));
    }
}

fn is(model: &Model, choice: &ModelChoice) -> bool {
    model.provider == choice.provider && model.id == choice.id
}

/// The models on offer: the favorites, then those of each provider, then what leads to more.
pub(crate) fn models<H: TextBoxHost>(s: &H, session: &str, words: &str) -> Vec<Row> {
    let Some(catalog) = commands::catalog(s, session) else { return Vec::new() };
    let now = now(s, session).model.unwrap_or_default();
    let context = s.store().talk(session).and_then(|talk| talk.context);
    let search = words.to_lowercase();
    let fits = |model: &&Model| {
        let names = [&model.name, &model.provider_name, &model.id].map(|name| name.to_lowercase());
        search.split_whitespace().all(|word| names.iter().any(|name| name.contains(word)))
    };
    let favorites = &s.settings().favorites;
    let favorite = |model: &Model| favorites.iter().any(|favorite| is(model, favorite));
    let row = |model: &Model, group: &str| {
        let effort = now.effort.clone().filter(|effort| model.efforts.contains(effort));
        let choice = ModelChoice { provider: model.provider.clone(), id: model.id.clone(), effort };
        let used = context.map_or(0, |context| context.used);
        let small = model.holds.filter(|holds| *holds < used);
        let says = match (small, model.holds) {
            (Some(holds), _) => format!("Too small ({} of {})", tokens(used), tokens(holds)),
            (None, Some(holds)) => tokens(holds),
            (None, None) => String::new(),
        };
        let duels = if small.is_some() { None } else { s.duels(&choice) };
        let says = [Some(says), duels].into_iter().flatten().filter(|words| !words.is_empty());
        let says = says.collect::<Vec<_>>().join(" · ");
        let key = format!("{group}:{}/{}", model.provider, model.id);
        Row {
            warns: small.is_some(),
            checked: is(model, &now),
            star: Some(favorite(model)),
            ..Row::new(key, model.name.clone(), says, Does::Model(choice))
        }
    };
    let mut rows: Vec<Row> = Vec::new();
    let mut group = |head: String, mut found: Vec<Row>| {
        found.first_mut().into_iter().for_each(|first| first.head = Some(head.clone()));
        rows.append(&mut found);
    };
    let starred = catalog.models.iter().filter(fits).filter(|model| favorite(model));
    let starred =
        starred.map(|model| Row { tag: model.provider_name.clone(), checked: false, ..row(model, "favorite") });
    group("Favorites".into(), starred.collect());
    let mut providers: Vec<&str> = Vec::new();
    for model in &catalog.models {
        if !providers.contains(&&*model.provider) {
            providers.push(&model.provider);
        }
    }
    for id in providers {
        let theirs: Vec<&Model> = catalog.models.iter().filter(|model| model.provider == id).filter(fits).collect();
        let Some(first) = theirs.first() else { continue };
        let paid = catalog.providers.iter().find(|provider| provider.id == id).map(|provider| provider.subscription);
        let how = match paid {
            Some(true) => " · subscription",
            Some(false) => " · paid by use",
            None => "",
        };
        group(format!("{}{how}", first.provider_name), theirs.into_iter().map(|model| row(model, "all")).collect());
    }
    let out = catalog.providers.iter().filter(|provider| !provider.signed_in);
    // There are over a hundred, so they show only to who looks for one.
    let out = out.filter(|provider| !search.is_empty() && provider.name.to_lowercase().contains(&search));
    let mut out = out.peekable();
    let leads_on = search.is_empty() || out.peek().is_some();
    rows.extend(out.map(|provider| Row {
        head: Some(format!("{} · signed out", provider.name)),
        ..Row::note(format!("out:{}", provider.id), "", "")
    }));
    // Never the only thing that Enter could pick after words that fit nothing.
    rows.extend(leads_on.then(|| Row {
        head: Some("More providers".into()),
        ..Row::new("connect", "Connect one", "With an API key or a sign-in", Does::Connect)
    }));
    rows
}

pub(crate) fn efforts<H: TextBoxHost>(s: &H, session: &str, words: &str) -> Vec<Row> {
    let Some(now) = now(s, session).model else { return Vec::new() };
    let Some(model) = commands::catalog(s, session).and_then(|catalog| catalog.model(&now)) else { return Vec::new() };
    if model.efforts.is_empty() {
        return Vec::new();
    }
    let search = words.to_lowercase();
    let row = |effort: Option<&String>, title: String, says: String| Row {
        checked: now.effort.as_ref() == effort,
        ..Row::new(title.clone(), title, says, Does::Effort(effort.cloned()))
    };
    let own = row(None, "Default".into(), format!("What {} uses by itself", model.name));
    let theirs = model.efforts.iter().map(|effort| row(Some(effort), capital(effort), String::new()));
    [own].into_iter().chain(theirs).filter(|row| row.title.to_lowercase().contains(&search)).collect()
}

/// What holds while nobody picked one of the four.
pub(crate) const DEFAULT_PERMISSIONS: &str = "Default permissions";

pub(crate) fn permissions<H: TextBoxHost>(s: &H, session: &str) -> Vec<Row> {
    let now = now(s, session).permissions;
    // A conversation that has one of the four doesn't get back to what it was before.
    let had_none = s.store().session(session).is_none_or(|runs| runs.permissions.is_none());
    let own = had_none.then(|| Row {
        checked: now.is_none(),
        below: true,
        ..Row::new("default", DEFAULT_PERMISSIONS, "What the role itself may do", Does::Permissions(None))
    });
    let all = [
        (PermissionMode::AskFirst, "Asks before commands and changes"),
        (
            PermissionMode::AcceptEdits,
            "Asks before commands. Changes files without asking, except secrets such as .env",
        ),
        (
            PermissionMode::Auto,
            "A small model checks each command. It stops dangerous ones, and asks you when it isn't sure",
        ),
        (PermissionMode::FullAccess, "Runs commands and changes files without asking"),
    ];
    let row = |(mode, says): (PermissionMode, &str)| Row {
        checked: now == Some(mode),
        below: true,
        ..Row::new(mode_name(mode), capital(mode_name(mode)), says, Does::Permissions(Some(mode)))
    };
    own.into_iter()
        .chain(all.into_iter().filter(|(mode, _)| mode.is_offered() || now == Some(*mode)).map(row))
        .collect()
}

/// Whom the user can pick. Nobody in the main channel.
pub(crate) fn agents<H: TextBoxHost>(s: &H, session: &str) -> Vec<Row> {
    let now = now(s, session).agent;
    let Some(catalog) = commands::catalog(s, session) else { return Vec::new() };
    let may_have = |agent: &&types::Agent| may_have(s, session, Some(agent.id.clone())).is_some();
    let people = catalog.agents.iter().filter(|agent| agent.for_people).filter(may_have);
    let row = |agent: &types::Agent| Row {
        checked: now.as_ref() == Some(&agent.id),
        below: true,
        ..Row::new(&*agent.id, &*agent.name, does(agent), Does::Agent(agent.id.clone()))
    };
    people.map(row).collect()
}

/// What an agent does, in our words for those that everybody has: OpenCode calls Build the default agent, which it isn't
/// here.
fn does(agent: &types::Agent) -> &str {
    match &*agent.id {
        COORDINATOR => "Plans, gives work to Workers and reports to you",
        BESIDE => "Does the work itself, in this conversation",
        "plan" => "Works out a plan with you, and doesn't edit files",
        _ => &agent.description,
    }
}

/// Why a list is empty.
pub(crate) fn nothing<H: TextBoxHost>(s: &H, session: &str, kind: &Kind) -> &'static str {
    let directory = commands::directory(s, session);
    let catalog = s.store().catalog(&directory);
    match kind {
        Kind::Model | Kind::Agent if matches!(catalog, Some(Err(_))) => "The models didn't load.",
        Kind::Model | Kind::Agent if catalog.is_none() => "The models are still loading.",
        Kind::Effort => "This model has no effort levels.",
        _ => "Nothing found.",
    }
}

/// Makes `model` a favorite, or takes it off.
pub(crate) fn star<H: TextBoxHost>(s: &mut H, model: &ModelChoice) {
    let mut settings = s.settings().clone();
    let same = |favorite: &ModelChoice| favorite.provider == model.provider && favorite.id == model.id;
    if settings.favorites.iter().any(same) {
        settings.favorites.retain(|favorite| !same(favorite));
    } else {
        settings.favorites.push(ModelChoice { effort: None, ..model.clone() });
    }
    s.change_settings(settings);
}

/// What stands behind the name of a model that nobody chose.
pub(crate) const DEFAULT_MODEL: &str = "(default)";

/// The name on the button, and whether nobody chose that model. It names the provider too when the same model is there
/// through another. `None` while nobody can know which one answers.
pub(crate) fn model_name<H: TextBoxHost>(s: &H, session: &str) -> Option<(String, bool)> {
    let now = now(s, session).model?;
    let (name, through) = names(s, session, &now);
    let name = through.map_or(name.clone(), |provider| format!("{name}, {provider}"));
    Some((name, chosen(s, session).is_none()))
}

/// The name of a model, and that of its provider when another one offers the same.
fn names<H: TextBoxHost>(s: &H, session: &str, choice: &ModelChoice) -> (String, Option<String>) {
    let known = commands::catalog(s, session).and_then(|catalog| Some((catalog, catalog.model(choice)?)));
    let Some((catalog, model)) = known else { return (choice.id.clone(), None) };
    let twice = catalog.models.iter().filter(|other| other.name == model.name).count() > 1;
    (model.name.clone(), twice.then(|| model.provider_name.clone()))
}

pub(crate) fn mode_name(mode: PermissionMode) -> &'static str {
    match mode {
        PermissionMode::AskFirst => "Ask first",
        PermissionMode::AcceptEdits => "Accept edits",
        PermissionMode::Auto => "Auto",
        PermissionMode::FullAccess => "Full access",
    }
}

pub(crate) fn capital(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A number of tokens, short.
pub(crate) fn tokens(count: u64) -> String {
    match count {
        0..1000 => count.to_string(),
        // From here on it would round to a thousand thousands.
        1000..999_500 => format!("{}k", (count + 500) / 1000),
        _ if count % 1_000_000 < 50_000 => format!("{}M", count / 1_000_000),
        _ => format!("{:.1}M", count as f64 / 1_000_000.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_short() {
        let all = [(0, "0"), (999, "999"), (1000, "1k"), (148_400, "148k"), (999_600, "1.0M"), (1_000_000, "1M")];
        for (count, wanted) in all.into_iter().chain([(1_048_576, "1M"), (1_500_000, "1.5M")]) {
            assert_eq!(tokens(count), wanted, "{count}");
        }
    }
}
