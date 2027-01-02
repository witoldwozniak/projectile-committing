//! OpenCode's words in ours.

use std::path::Path;

use opencode_kit::client::{self, FileInput, SkillInput};
use opencode_kit::model::{
    self as theirs, CompactionStatus, Delivery, FieldKind, NoticeKind, Pending, SessionOutcome, ToolStatus,
};
use opencode_kit::path::encode_path;
use serde_json::{Value, json};
use types::agents::{Prompt, Waiting, When};
use types::{
    Agent, Answer, Approval, Ask, Attachment, Catalog, Change, ChangeKind, Choice, Compaction, Failure, Fits, Message,
    Model, ModelChoice, Notice, Outcome, Part, Project, Provider, Question, QuestionKind, Questions, Reply, Request,
    Retry, Session, Shortcut, ShortcutFrom, ShortcutKind, Step, StepState, Time, Tokens, UserMessage,
};

use crate::approvals::Rest;
use crate::authors;
use crate::catalog::Answers;
use crate::halts;
use crate::kinds::{Kind, Kinds};
use crate::requests::GLOBAL;
use crate::usage;

/// What the id of a shortcut begins with, before a colon and its name on the server.
const COMMAND: &str = "command";
const SKILL: &str = "skill";

/// How the words of an approval end that an "always" doesn't answer for good: `format/each-time.json`.
const EACH_TIME: &str = "This is asked about each time, so “Always allow” isn't offered.";

fn some(text: &str) -> Option<String> {
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn choice(model: &theirs::ModelRef) -> Option<ModelChoice> {
    let effort = some(&model.variant).filter(|effort| !theirs::is_default_effort(effort));
    (!model.is_empty()).then(|| ModelChoice { provider: model.provider.clone(), id: model.id.clone(), effort })
}

pub fn their_model(choice: &ModelChoice) -> theirs::ModelRef {
    let variant = choice.effort.clone().unwrap_or_default();
    theirs::ModelRef { id: choice.id.clone(), provider: choice.provider.clone(), variant }
}

/// The model as the server takes it.
pub fn model_body(model: &theirs::ModelRef) -> Value {
    let mut body = json!({"id": model.id, "providerID": model.provider});
    if !model.variant.is_empty() && !theirs::is_default_effort(&model.variant) {
        body["variant"] = model.variant.as_str().into();
    }
    body
}

/// A message of the server's inbox. `None` for those that no person wrote.
pub fn waiting(row: &Value) -> Option<Waiting> {
    let item = theirs::parse_inbox_item(row)?;
    let when = if item.delivery == Delivery::Queue { When::Queued } else { When::Now };
    let (created, files) = (row["time"]["created"].as_i64(), item.files.iter().map(attachment).collect());
    let by = authors::named(&row["payload"]["metadata"]);
    Some(Waiting { message: UserMessage { id: item.id, created, text: item.text, files, by }, when })
}

/// What a person sends, for a session that works in `directory`.
pub fn prompt(prompt: Prompt, when: When, directory: &str) -> Result<client::Prompt, String> {
    let Prompt { id, text, files, shortcut, agent, model, permissions: _ } = prompt;
    let file = |file: Attachment| {
        let uri = match file.data {
            Some(data) => format!("data:{};base64,{data}", file.mime),
            // A file of the project, which the server reads itself.
            None if file.name.starts_with('/') => format!("file://{}", encode_path(&file.name)),
            None => format!("file://{}", encode_path(&format!("{}/{}", directory.trim_end_matches('/'), file.name))),
        };
        FileInput { uri, name: file.name, mime: Some(file.mime), ..FileInput::default() }
    };
    let (mut command, mut skills) = (None, Vec::new());
    match shortcut.as_deref().map(|id| id.split_once(':').unwrap_or((id, ""))) {
        None => {}
        Some((COMMAND, name)) => command = Some(name.to_owned()),
        Some((SKILL, id)) => skills.push(SkillInput { id: id.to_owned(), name: id.to_owned(), mention: None }),
        Some((other, _)) => return Err(format!("There is no shortcut {other}.")),
    }
    let model = model.as_ref().map(their_model);
    let delivery = Some(if when == When::Queued { Delivery::Queue } else { Delivery::Steer });
    let files = files.into_iter().map(file).collect();
    Ok(client::Prompt {
        id: Some(id),
        text,
        files,
        command,
        skills,
        agent,
        model,
        delivery,
        ..client::Prompt::default()
    })
}

/// `viewed` is up to when the server was told that a person read it.
pub fn session(info: &theirs::SessionInfo, viewed: Option<i64>) -> Session {
    Session {
        id: info.id.to_string(),
        parent: info.parent.as_deref().map(str::to_owned),
        // The id under which OpenCode puts everything outside a repository.
        project: some(info.project.as_str()).filter(|id| id != "global"),
        title: info.title.to_string(),
        directory: info.directory.to_string(),
        // The server has to be asked for it (checkouts.rs).
        checkout: types::Checkout::Own,
        agent: some(info.agent.as_str()),
        model: info.model.as_deref().and_then(choice),
        cost: info.cost,
        created: info.created,
        began: info.busy.get(),
        idle: info.idle.get(),
        viewed: info.viewed.get().max(viewed),
        archived: info.archived().get(),
        outcome: match info.outcome {
            SessionOutcome::Succeeded => Some(Outcome::Succeeded),
            SessionOutcome::Failed => Some(Outcome::Failed),
            SessionOutcome::Interrupted => Some(Outcome::Stopped),
            SessionOutcome::None | SessionOutcome::Custom => None,
        },
        // OpenCode's client doesn't hand these on (halts.rs).
        permissions: None,
        halted: None,
        no_network: false,
        rewound_to: info.revert().map(str::to_owned),
        forked_from: info.fork_source().map(str::to_owned),
    }
}

/// `None` for the entry that holds everything outside a repository.
pub fn project(project: &theirs::Project) -> Option<Project> {
    (project.id != "global").then(|| Project {
        id: project.id.clone(),
        name: project.name.clone(),
        directory: project.directory.clone(),
        color: some(&project.icon.color),
        picture: project.icon.source(&project.id).map(str::to_owned),
    })
}

/// `rest` is what `pending` doesn't say about an approval.
pub fn request(pending: &Pending, rest: &Rest) -> Request {
    let session = Some(pending.session()).filter(|session| *session != GLOBAL).map(str::to_owned);
    let ask = match pending {
        Pending::Permission { action, resources, message, input, can_save, .. } => {
            let approval = Approval {
                action: action.clone(),
                resources: resources.clone(),
                message: message.clone(),
                input: input.as_deref().map_or_else(Vec::new, inputs),
                can_always: *can_save && !message.ends_with(EACH_TIME),
                always: rest.always.clone(),
                automation: rest.automation.clone(),
                step: rest.step.clone(),
                folder: rest.folder.clone(),
                cut: rest.cut.clone(),
                input_cut: rest.input_cut,
                uncompared: rest.found.uncompared.clone(),
                moves: rest.found.moves.clone(),
                replaces: rest.found.replaces.clone(),
            };
            // Maybe a hook changed the command, and the folder with it.
            let folder = approval.folder.clone().filter(|_| approval.fits() == Fits::Yes);
            Ask::Approval(Approval { folder, ..approval })
        }
        Pending::Form { title, fields, .. } => {
            Ask::Questions(Questions { title: title.clone(), questions: fields.iter().map(question).collect() })
        }
    };
    Request { id: pending.id().to_owned(), session, directory: pending.directory().map(str::to_owned), ask }
}

fn inputs(input: &theirs::PermissionInput) -> Vec<(String, String)> {
    match input {
        theirs::PermissionInput::Arguments(arguments) => arguments.clone(),
        theirs::PermissionInput::Publish { title, provider, destination, visibility } => {
            let named = [("title", title), ("provider", provider), ("destination", destination)];
            let named = named.into_iter().chain([("visibility", visibility)]);
            named.map(|(name, value)| (name.to_owned(), value.clone())).collect()
        }
    }
}

fn question(field: &theirs::Field) -> Question {
    let option = |option: &theirs::FieldOption| Choice {
        value: option.value.clone(),
        label: option.label.clone(),
        description: option.description.clone(),
    };
    Question {
        key: field.key.clone(),
        title: field.title.clone(),
        text: field.description.clone(),
        kind: match field.kind {
            FieldKind::Text => QuestionKind::Text,
            FieldKind::Number => QuestionKind::Number,
            FieldKind::Boolean => QuestionKind::YesNo,
            FieldKind::Multi => QuestionKind::Many,
        },
        options: field.options.iter().map(option).collect(),
        own_answer: field.custom,
        required: field.required,
        fewest: field.min_items,
        most: field.max_items,
    }
}

/// What OpenCode calls the answer to an approval. `None` for the answer to a question.
pub fn decision(answer: &Answer) -> Option<&'static str> {
    match answer {
        Answer::Once | Answer::Anyway => Some("once"),
        Answer::Always => Some("always"),
        Answer::Reject | Answer::RejectWith(_) => Some("reject"),
        Answer::Answers(_) | Answer::Dismiss => None,
    }
}

pub fn message(message: &theirs::Message, kinds: &Kinds) -> Message {
    match message {
        theirs::Message::User { id, text } => Message::User(UserMessage {
            id: id.clone(),
            created: theirs::message_created(message),
            text: text.to_string(),
            files: theirs::user_files(id).iter().map(attachment).collect(),
            by: types::Author::Unknown,
        }),
        theirs::Message::Assistant(assistant) => Message::Reply(Box::new(reply(assistant, kinds))),
        // A command that a person ran, as the step that it is.
        theirs::Message::Note { id, step, .. } => {
            Message::Reply(Box::new(Reply { id: id.clone(), ..reply(step, kinds) }))
        }
        theirs::Message::Compaction(compaction) => Message::Compaction(Compaction {
            id: compaction.id.clone(),
            created: compaction.created,
            state: match compaction.status {
                CompactionStatus::Running => StepState::Running,
                CompactionStatus::Completed => StepState::Done,
                CompactionStatus::Failed => StepState::Failed,
            },
            summary: compaction.summary.clone(),
            failure: compaction.error.clone().map(|(kind, message)| Failure {
                kind,
                message,
                used_up: None,
                stopped: false,
            }),
        }),
        theirs::Message::Notice(notice) => Message::Notice(self::notice(notice)),
    }
}

fn reply(assistant: &theirs::Assistant, kinds: &Kinds) -> Reply {
    let provider = assistant.model.as_deref().map(|model| model.provider.as_str()).unwrap_or_default();
    let ended = assistant.completed.get().unwrap_or(assistant.created);
    // Whatever follows it: with some providers a text ends only with the whole answer.
    let last = assistant.parts.iter().rev().find_map(|part| match part {
        theirs::Part::Text { text } => Some(text.as_cow().is_empty()),
        _ => None,
    });
    let is_lost = last.unwrap_or(false);
    let said = assistant.error().map(|message| Failure {
        kind: String::new(),
        message: message.to_owned(),
        used_up: None,
        stopped: false,
    });
    Reply {
        id: assistant.id.clone(),
        agent: assistant.agent.as_ref().map(|agent| agent.to_string()),
        model: assistant.model.as_deref().and_then(choice),
        created: assistant.created,
        completed: assistant.completed.get(),
        parts: assistant.parts.iter().map(|one| part(one, |call| kinds.get(&assistant.id, call))).collect(),
        failure: assistant.failure().map(|error| failure(error, provider, ended)).or(said).map(
            |failure| match failure {
                // The server writes a text down when it is done, also when somebody stops it. So the server itself went away.
                Failure { stopped: true, .. } if is_lost => Failure { message: LOST.into(), ..failure },
                failure => failure,
            },
        ),
        retry: assistant.retry().map(|retry| Retry {
            attempt: retry.attempt,
            at: retry.at,
            message: retry.message.clone(),
        }),
        changed: assistant.changed().to_vec(),
        tokens: assistant.tokens().map(|tokens| Tokens {
            input: tokens.input,
            output: tokens.output,
            cache_read: tokens.cache_read,
            cache_write: tokens.cache_write,
            reasoning: tokens.reasoning,
        }),
        cost: assistant.cost,
    }
}

const LOST: &str = "It was cut off here, and what it was writing is lost.";

/// What OpenCode says about work that was stopped.
const INTERRUPTED: [&str; 2] = ["Step interrupted", "Tool execution interrupted"];

/// Whether an error only says that a person, an agent or the end of the server stopped the work. For a step, OpenCode's
/// client passes on the words and not the kind.
fn is_stop(message: &str) -> bool {
    INTERRUPTED.iter().any(|stop| {
        message
            .strip_prefix(stop)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(": ") || rest.starts_with(" (sessionID: "))
    })
}

/// Whether the error of a command says that it was stopped. One that ran keeps what it printed, and OpenCode's notice stands
/// below that.
fn is_stopped_command(error: &str) -> bool {
    let stopped = |line: &str| line.starts_with("Command interrupted by the user") && line.ends_with('.');
    error.lines().next_back().is_some_and(stopped)
}

/// How the message of a refusal begins, for which the person wrote what to do instead. The agent reads it, and it is
/// recognized by that later. OpenCode itself says only the words.
pub(crate) const REFUSED: &str = "The user refused this and says: ";

/// What OpenCode says when the person refused a step or didn't answer a question.
const DECLINED: [&str; 2] = ["The user declined this tool call", "The user dismissed this question"];

/// What a step of `tool` that failed really is, and what the person said to it. The words count only with the `kind` that
/// OpenCode gives them: any tool can write them. OpenCode names no kind for a command that was stopped, but no other tool
/// than its own has that name.
fn how_failed(error: &str, kind: Option<Kind>, tool: &str) -> (StepState, Option<String>) {
    match (kind, error.strip_prefix(REFUSED)) {
        (Some(Kind::Rejected), Some(words)) => (StepState::Refused, Some(words.to_owned())),
        (Some(Kind::Rejected), None) if error.starts_with("Permission denied: ") => (StepState::Denied, None),
        (Some(Kind::Aborted), _) if DECLINED.contains(&error) => (StepState::Refused, None),
        (Some(Kind::Aborted), _) if is_stop(error) => (StepState::Stopped, None),
        (None, _) if tool == "shell" && is_stopped_command(error) => (StepState::Stopped, None),
        _ => (StepState::Failed, None),
    }
}

/// The answers to a question in a line.
fn answered(metadata: &Value) -> Option<String> {
    let answers = metadata["answers"].as_array()?.iter();
    let answers: Vec<&str> =
        answers.flat_map(|one| one.as_array().into_iter().flatten()).filter_map(Value::as_str).collect();
    (!answers.is_empty()).then(|| answers.join(" · "))
}

/// The reason of a failure. OpenCode's own words for a missing provider only name the session.
fn in_our_words(message: &str) -> String {
    if is_stop(message) {
        return "It was stopped here.".into();
    }
    if message.starts_with("No model is available for session") {
        return "No model could answer, because no model provider is connected.".into();
    }
    message.to_owned()
}

fn failure(error: &theirs::StepError, provider: &str, at: Time) -> Failure {
    let used_up = halts::used_up(error, provider, at);
    let stopped = error.kind == "aborted";
    Failure { kind: error.kind.clone(), message: in_our_words(&error.message), used_up, stopped }
}

fn part(part: &theirs::Part, kind: impl Fn(&str) -> Option<Kind>) -> Part {
    match part {
        theirs::Part::Text { text } => Part::Text { text: text.to_string() },
        theirs::Part::Reasoning { text, started, completed } => {
            Part::Reasoning { text: text.as_cow().into_owned(), started: *started, completed: completed.get() }
        }
        theirs::Part::Tool(tool) => Part::Step(Box::new(step(tool, kind(&tool.id)))),
    }
}

fn step(tool: &theirs::ToolPart, kind: Option<Kind>) -> Step {
    let payload = &tool.payload;
    let (input, metadata) = (payload.input(), payload.metadata());
    let changes = payload.summary().files().iter().map(|file| Change {
        path: file.file.to_string(),
        change: match file.status {
            Some(theirs::FileChangeStatus::Added) => ChangeKind::Added,
            Some(theirs::FileChangeStatus::Deleted) => ChangeKind::Deleted,
            Some(theirs::FileChangeStatus::Modified) | None => ChangeKind::Modified,
        },
        added: u32::try_from(file.additions).unwrap_or(u32::MAX),
        removed: u32::try_from(file.deletions).unwrap_or(u32::MAX),
        patch: if file.has_patch { payload.file_patch(file.raw_index) } else { None },
    });
    let error = payload.summary().error();
    let (failed, words) = error.map_or((StepState::Failed, None), |error| how_failed(error, kind, &tool.name));
    let error = error.and_then(|error| match failed {
        StepState::Refused | StepState::Denied => None,
        // A tool that writes this wasn't stopped.
        StepState::Failed if is_stop(error) => Some(error.to_owned()),
        _ => Some(in_our_words(error)),
    });
    Step {
        id: tool.id.to_string(),
        tool: tool.name.to_string(),
        title: tool.title(),
        state: match tool.status {
            ToolStatus::Pending => StepState::Waiting,
            ToolStatus::Running => StepState::Running,
            ToolStatus::Completed => StepState::Done,
            ToolStatus::Error => failed,
        },
        output: payload.output(&tool.status).unwrap_or_default().into_owned(),
        error,
        said: words.or_else(|| answered(&metadata).filter(|_| tool.name == *"question")),
        thread: theirs::subagent_session(&input, &metadata).map(str::to_owned),
        input,
        changes: changes.collect(),
        files: tool.files().iter().map(attachment).collect(),
    }
}

fn attachment(file: &theirs::Attachment) -> Attachment {
    let data = (!file.bytes.is_empty()).then(|| {
        let address = client::data_url(&file.mime, &file.bytes);
        address.split_once("base64,").expect("a data address holds base64").1.to_owned()
    });
    Attachment { name: file.name.clone(), mime: file.mime.clone(), data }
}

/// What OpenCode calls the files with instructions among all that it tells an agent (`core/src/instruction-discovery.ts`).
const INSTRUCTION_FILES: &str = "core/instructions";

fn notice(notice: &theirs::Notice) -> Notice {
    let model = |model: &theirs::ModelRef| model.display();
    let text = match &notice.kind {
        NoticeKind::Agent { agent, .. } => format!("{agent} answers from here on."),
        NoticeKind::Model { model: now, .. } => format!("The model is {} from here on.", model(now)),
        NoticeKind::Moved { directory, .. } => format!("It works in {directory} from here on."),
        // The rest are what OpenCode tells the agent by itself, such as the date or its tools. Nobody has to know of it.
        NoticeKind::Instructions { sources } if sources.iter().any(|source| source == INSTRUCTION_FILES) => {
            "The instruction files changed, such as AGENTS.md. The agent has read them again.".to_owned()
        }
        NoticeKind::Instructions { .. } => String::new(),
        NoticeKind::Restart => "The app restarted.".to_owned(),
        NoticeKind::Finished(finished) => {
            let who = if finished.subagent { finished.agent.as_deref().unwrap_or("A thread") } else { "A command" };
            let what = finished.data.as_deref().map(|data| format!(": {data}")).unwrap_or_default();
            format!("{who} {}{what}", ended(finished.outcome))
        }
        NoticeKind::Job { description, script, required, .. } => match script {
            Some(outcome) => format!("A script {}: {description}", ended(*outcome)),
            None if *required => format!("Work in the background failed: {description}"),
            None => format!("Work in the background: {description}"),
        },
        NoticeKind::Text(text) => text.clone(),
        NoticeKind::Idle(_) => String::new(),
    };
    // The reply before it names the provider.
    let failure = notice.idle_error().map(|error| failure(error, "", notice.kind.idle_created_ms()));
    let failed = match &notice.kind {
        NoticeKind::Finished(finished) => matches!(finished.outcome, theirs::Outcome::Error),
        NoticeKind::Job { script, required, .. } => *required || matches!(script, Some(theirs::Outcome::Error)),
        _ => false,
    };
    // The client leaves out what the message is about (talk.rs).
    Notice { id: notice.id.clone(), text, about: None, ends_turn: notice.is_idle(), failure, failed, for_user: false }
}

fn ended(outcome: theirs::Outcome) -> &'static str {
    match outcome {
        theirs::Outcome::Completed => "finished",
        theirs::Outcome::Error => "failed",
        theirs::Outcome::Cancelled => "was stopped",
    }
}

/// What can be picked.
pub fn catalog(answers: &Answers) -> Catalog {
    let rows = |list: &Value| list.as_array().cloned().expect("the reader takes nothing but lists");
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let providers: Vec<(String, String)> =
        rows(&answers.providers).iter().map(|row| (text(row, "id"), text(row, "name"))).collect();
    let named = |id: &str| providers.iter().find(|(known, _)| known == id).map(|(_, name)| name.clone());
    let agents = rows(&answers.agents).into_iter().filter(|row| row["hidden"] != json!(true)).map(|row| Agent {
        id: text(&row, "id"),
        name: some(row["name"].as_str().unwrap_or_default()).unwrap_or_else(|| text(&row, "id")),
        description: text(&row, "description"),
        for_people: row["mode"] != json!("subagent"),
        model: model_in(&row["model"]),
    });
    let models = rows(&answers.models).into_iter().filter(|row| row["enabled"] != json!(false)).map(|row| {
        let provider = text(&row, "providerID");
        let variants = row["variants"].as_array().into_iter().flatten();
        let efforts = variants.filter_map(|variant| variant["id"].as_str().or(variant.as_str())).map(str::to_owned);
        Model {
            provider_name: named(&provider).unwrap_or_else(|| provider.clone()),
            id: text(&row, "id"),
            name: some(row["name"].as_str().unwrap_or_default()).unwrap_or_else(|| text(&row, "id")),
            efforts: efforts.collect(),
            holds: row["limit"]["context"].as_u64().filter(|holds| *holds > 0),
            provider,
        }
    });
    // The server says which one it takes: the one of the settings, otherwise the one of the conversation that was used
    // last, otherwise the first that it has. The settings alone may name one that isn't there.
    let default_model = default_model(&answers.default_model);
    let models: Vec<Model> = models.collect();
    Catalog {
        agents: agents.collect(),
        providers: self::providers(&providers, &answers.integrations),
        models,
        default_model,
        shortcuts: shortcuts(answers),
    }
}

/// Those that can be used, and those that somebody could sign in to. `usable` are the first, by id and name.
fn providers(usable: &[(String, String)], integrations: &Value) -> Vec<Provider> {
    let provider = |id: &str, name: &str, signed_in| Provider {
        id: id.to_owned(),
        name: some(name).unwrap_or_else(|| id.to_owned()),
        signed_in,
        subscription: usage::is_subscription(id, integrations),
    };
    let known = usable.iter().map(|(id, name)| provider(id, name, true));
    let rows = integrations.as_array().into_iter().flatten();
    let others = rows.filter_map(|row| Some((row["id"].as_str()?, row["name"].as_str().unwrap_or_default())));
    let others = others.filter(|(id, _)| !usable.iter().any(|(known, _)| known == id));
    let connected = |id: &str| usage::connections(id, integrations).next().is_some();
    known.chain(others.map(|(id, name)| provider(id, name, connected(id)))).collect()
}

/// The commands that come with OpenCode. Its list doesn't say where one is from.
const OWN_COMMANDS: [&str; 4] = ["init", "review", "goal", "automation"];

fn shortcuts(answers: &Answers) -> Vec<Shortcut> {
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_owned();
    let rows = |list: &Value| list.as_array().cloned().unwrap_or_default();
    let commands = rows(&answers.commands).into_iter().map(|row| {
        let name = text(&row, "name");
        let from = if answers.own_commands.contains(&name) {
            ShortcutFrom::Project
        } else if OWN_COMMANDS.contains(&name.as_str()) {
            ShortcutFrom::Harness
        } else {
            ShortcutFrom::User
        };
        let (id, description) = (format!("{COMMAND}:{name}"), text(&row, "description"));
        Shortcut { id, name, description, kind: ShortcutKind::Command, from }
    });
    let skills = rows(&answers.skills).into_iter().map(|row| {
        let path = text(&row, "path");
        let from = if path.starts_with("skill://") {
            ShortcutFrom::Harness
        } else if Path::new(&path).starts_with(&answers.directory) {
            ShortcutFrom::Project
        } else {
            ShortcutFrom::User
        };
        let (id, description) = (format!("{SKILL}:{}", text(&row, "id")), text(&row, "description"));
        Shortcut { id, name: text(&row, "name"), description, kind: ShortcutKind::Skill, from }
    });
    commands.chain(skills).collect()
}

/// The server's answer about its default model.
pub fn default_model(answer: &Value) -> Option<ModelChoice> {
    model_in(answer)
}

/// A model in the settings: `provider/model`, or an object with both.
fn model_in(value: &Value) -> Option<ModelChoice> {
    if let Some((provider, id)) = value.as_str().and_then(|name| name.split_once('/')) {
        return Some(ModelChoice { provider: provider.to_owned(), id: id.to_owned(), effort: None });
    }
    let id = value["model"].as_str().or(value["id"].as_str())?.to_owned();
    let effort = value["variant"].as_str().map(str::to_owned);
    Some(ModelChoice { provider: value["providerID"].as_str()?.to_owned(), id, effort })
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_kit::model::{parse_form, parse_permission, parse_project, parse_session};

    #[test]
    fn a_refusal_and_a_rule_are_no_failures() {
        let words = format!("{REFUSED}Read the plan first.");
        let refused = (StepState::Refused, None);
        let known = [
            (Kind::Rejected, &*words, (StepState::Refused, Some("Read the plan first.".into()))),
            (Kind::Aborted, DECLINED[0], refused.clone()),
            (Kind::Aborted, DECLINED[1], refused),
            (Kind::Rejected, "Permission denied: shell", (StepState::Denied, None)),
            (Kind::Aborted, "Tool execution interrupted", (StepState::Stopped, None)),
        ];
        for (kind, error, how) in known {
            assert_eq!(how_failed(error, Some(kind), "notes_write"), how);
            // Any tool can write the same.
            let other = if kind == Kind::Aborted { Kind::Rejected } else { Kind::Aborted };
            for kind in [None, Some(other)] {
                assert_eq!(how_failed(error, kind, "notes_write"), (StepState::Failed, None), "{error}");
            }
        }
        // What a program printed isn't what OpenCode says.
        for failed in ["cat: a: Permission denied", "The user declined this tool call, it said", "Overloaded"] {
            assert_eq!(how_failed(failed, Some(Kind::Aborted), "shell"), (StepState::Failed, None));
        }
        let stopped = "two lamps\n\nCommand interrupted by the user (shell ID: sh_1).";
        assert_eq!(how_failed(stopped, None, "shell"), (StepState::Stopped, None));
        assert_eq!(how_failed(stopped, None, "notes_write"), (StepState::Failed, None));
        assert_eq!(
            answered(&json!({"answers": [["Warm white"], [], ["Pier", "Roof"]]})).unwrap(),
            "Warm white · Pier · Roof"
        );
        assert_eq!(answered(&json!({"answers": [[]]})), None);
    }

    #[test]
    fn a_missing_provider_is_said_without_the_name_of_the_session() {
        assert!(in_our_words("No model is available for session ses_abc").contains("no model provider is connected"));
        assert_eq!(in_our_words("Overloaded"), "Overloaded");
        assert_eq!(in_our_words("Step interrupted"), "It was stopped here.");
        for stopped in ["Tool execution interrupted", "Tool execution interrupted: subagent (sessionID: ses_1)"] {
            assert!(is_stop(stopped), "{stopped}");
        }
        assert!(!is_stop("Step interrupted the build"));
        assert!(is_stopped_command("two lamps\n\nCommand interrupted by the user (shell ID: sh_1)."));
        assert!(is_stopped_command("Command interrupted by the user before it started."));
        assert!(!is_stopped_command(
            "Command interrupted by the user (shell ID: sh_1).\n\nCommand exited with code 1."
        ));
    }

    #[test]
    fn only_a_change_of_the_instruction_files_is_said() {
        let said = |sources: &[&str]| {
            let sources = sources.iter().map(|source| (*source).to_owned()).collect();
            notice(&theirs::Notice { id: "msg_1".into(), kind: NoticeKind::Instructions { sources } }).text
        };
        assert_eq!(said(&["core/date", "core/mcp-guidance", "api/rules"]), "");
        assert!(said(&["core/date", "core/instructions"]).contains("AGENTS.md"));
    }

    #[test]
    fn a_notice_says_whether_something_failed() {
        let job = |script, required| {
            let (id, description) = ("job_1".into(), "Light the pier".into());
            let kind = NoticeKind::Job { id, description, script, required, body: None };
            let said = notice(&theirs::Notice { id: "msg_1".into(), kind });
            assert_eq!(said.text.contains("failed"), said.failed, "{}", said.text);
            said.failed
        };
        assert!(job(Some(theirs::Outcome::Error), false) && job(None, true));
        assert!(!job(Some(theirs::Outcome::Completed), false) && !job(None, false));
        assert!(!notice(&theirs::Notice { id: "msg_1".into(), kind: NoticeKind::Restart }).failed);
    }

    #[test]
    fn an_approval_says_what_is_there_only_in_part() {
        let approval = json!({"id": "p", "sessionID": "s", "action": "edit", "resources": ["a"]});
        let rest = Rest { cut: vec!["a".into()], ..Rest::default() };
        let Ask::Approval(approval) = request(&parse_permission(&approval).unwrap(), &rest).ask else { panic!() };
        assert_eq!(approval.cut, ["a"]);
    }

    #[test]
    fn what_is_asked_about_each_time_can_not_be_allowed_for_good() {
        let example = include_str!("../../../format/each-time.json");
        let example: Value = serde_json::from_str(example).unwrap();
        assert_eq!(example, json!({"ends": EACH_TIME}));
        for (message, can) in [(format!("“.env”.\n{EACH_TIME}"), false), (format!("{EACH_TIME} No."), true)] {
            let approval = json!({"id": "p", "sessionID": "s", "action": "edit", "resources": [".env"], "save": ["*"], "message": message});
            let Ask::Approval(approval) = request(&parse_permission(&approval).unwrap(), &Rest::default()).ask else {
                panic!()
            };
            assert_eq!((approval.can_always, approval.message), (can, message));
        }
    }

    #[test]
    fn what_is_outside_a_repository_has_no_project() {
        let entry = |id: &str| parse_project(&json!({"id": id, "canonical": "/", "vcs": "git", "time": {}})).unwrap();
        assert_eq!(project(&entry("global")), None);
        assert_eq!(project(&entry("p")).unwrap().directory, "/");
        let info = parse_session(&json!({"id": "s", "projectID": "global", "time": {"created": 1, "updated": 1}}));
        assert_eq!(session(&info, None).project, None);
    }

    #[test]
    fn a_session_is_read_up_to_what_the_server_was_told() {
        let time = json!({"created": 1, "updated": 1, "idle": 5, "viewed": 3});
        let info = parse_session(&json!({"id": "s", "time": time}));
        assert!(session(&info, None).unread() && session(&info, Some(4)).unread());
        assert!(!session(&info, Some(5)).unread());
    }

    #[test]
    fn requests_keep_who_asks_and_what() {
        let approval = json!({"id": "a", "sessionID": "s", "action": "shell", "resources": ["ls"], "save": ["ls *"]});
        let approval = request(&parse_permission(&approval).unwrap(), &Rest::default());
        assert_eq!(approval.session.as_deref(), Some("s"));
        assert!(
            matches!(&approval.ask, Ask::Approval(approval) if approval.can_always && approval.resources == ["ls"])
        );
        let field = json!({"key": "k", "type": "multiselect", "title": "Place", "description": "Where?",
            "options": [{"value": "top", "label": "Top", "description": ""}], "minItems": 1});
        let place = json!({"directory": "/work"});
        let form = json!({"id": "f", "sessionID": GLOBAL, "fields": [field], "location": place});
        let form = request(&parse_form(&form).unwrap(), &Rest::default());
        assert_eq!((form.session, form.directory.as_deref()), (None, Some("/work")));
        let Ask::Questions(questions) = form.ask else { panic!("no question") };
        assert_eq!((questions.questions[0].kind, questions.questions[0].fewest), (QuestionKind::Many, Some(1)));
        assert_eq!(questions.questions[0].options[0].value, "top");
    }

    #[test]
    fn what_can_be_picked_is_read_from_the_servers_lists() {
        let answers = Answers {
            providers: json!([{"id": "p", "name": "Provider"}]),
            models: json!([{"id": "m", "providerID": "p", "name": "M", "variants": [{"id": "low"}, {"id": "high"}]}]),
            default_model: json!({"id": "family/new", "providerID": "p", "name": "New"}),
            agents: json!([
                {"id": "build", "mode": "primary", "model": {"id": "m", "providerID": "p", "variant": "high"}},
                {"id": "helper", "mode": "subagent"},
            ]),
            integrations: json!([{"id": "q", "name": "Other", "connections": []}, {"id": "p", "name": "Provider"}]),
            commands: json!([{"name": "review"}, {"name": "ship"}, {"name": "mine"}]),
            skills: json!([
                {"id": "report", "name": "ship", "path": "skill://report/SKILL.md"},
                {"id": "own", "name": "Own", "path": "/work/.opencode/skills/own/SKILL.md"},
                {"id": "home", "name": "Home", "path": "/workshop/skills/home/SKILL.md"},
            ]),
            own_commands: vec!["ship".into()],
            directory: "/work".into(),
        };
        let catalog = catalog(&answers);
        // What the settings name is one of the things that the server goes by, so only its own answer counts.
        assert_eq!(
            catalog.default_model,
            Some(ModelChoice { provider: "p".into(), id: "family/new".into(), effort: None })
        );
        let high = ModelChoice { provider: "p".into(), id: "m".into(), effort: Some("high".into()) };
        assert_eq!(catalog.agents.iter().map(|agent| agent.model.clone()).collect::<Vec<_>>(), [Some(high), None]);
        let nothing = super::catalog(&Answers { default_model: Value::Null, ..answers });
        assert_eq!(nothing.default_model, None, "a server that has no model yet");
        assert_eq!((&*catalog.models[0].provider_name, catalog.models[0].efforts.len()), ("Provider", 2));
        assert_eq!(catalog.agents.iter().map(|agent| agent.for_people).collect::<Vec<_>>(), [true, false]);
        let signed_in: Vec<_> = catalog.providers.iter().map(|one| (one.id.as_str(), one.signed_in)).collect();
        assert_eq!(signed_in, [("p", true), ("q", false)]);
        use ShortcutFrom::{Harness, Project, User};
        let from: Vec<_> = catalog.shortcuts.iter().map(|one| (one.id.as_str(), one.from)).collect();
        let commands = [("command:review", Harness), ("command:ship", Project), ("command:mine", User)];
        assert_eq!(from[..3], commands);
        assert_eq!(from[3..], [("skill:report", Harness), ("skill:own", Project), ("skill:home", User)]);
    }
}
