//! OpenCode's words in ours.

use opencode_kit::client;
use opencode_kit::model::{
    self as theirs, CompactionStatus, FieldKind, NoticeKind, Pending, SessionOutcome, ToolStatus,
};
use serde_json::{Value, json};
use types::{
    Agent, Answer, Approval, Ask, Attachment, Catalog, Change, ChangeKind, Choice, Compaction, Failure, Message, Model,
    ModelChoice, Notice, Outcome, Part, Project, Question, QuestionKind, Questions, Reply, Request, Retry, Session,
    Step, StepState, Tokens, UserMessage,
};

use crate::catalog::Answers;
use crate::requests::GLOBAL;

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

/// `viewed` is up to when the server was told that a person read it.
pub fn session(info: &theirs::SessionInfo, viewed: Option<i64>) -> Session {
    Session {
        id: info.id.to_string(),
        parent: info.parent.as_deref().map(str::to_owned),
        // The id under which OpenCode puts everything outside a repository.
        project: some(info.project.as_str()).filter(|id| id != "global"),
        title: info.title.to_string(),
        directory: info.directory.to_string(),
        agent: some(info.agent.as_str()),
        model: info.model.as_deref().and_then(choice),
        cost: info.cost,
        created: info.created,
        idle: info.idle.get(),
        viewed: info.viewed.get().max(viewed),
        archived: info.archived().get(),
        outcome: match info.outcome {
            SessionOutcome::Succeeded => Some(Outcome::Succeeded),
            SessionOutcome::Failed => Some(Outcome::Failed),
            SessionOutcome::Interrupted => Some(Outcome::Stopped),
            SessionOutcome::None | SessionOutcome::Custom => None,
        },
        // Not read yet: README.md.
        permissions: None,
        halted: None,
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

pub fn request(pending: &Pending) -> Request {
    let session = Some(pending.session()).filter(|session| *session != GLOBAL).map(str::to_owned);
    let ask = match pending {
        Pending::Permission { action, resources, message, input, can_save, .. } => Ask::Approval(Approval {
            action: action.clone(),
            resources: resources.clone(),
            message: message.clone(),
            input: input.as_deref().map_or_else(Vec::new, inputs),
            can_always: *can_save,
            always: Vec::new(),
        }),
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
        Answer::Once => Some("once"),
        Answer::Always => Some("always"),
        Answer::Reject => Some("reject"),
        Answer::Answers(_) | Answer::Dismiss => None,
    }
}

pub fn message(message: &theirs::Message) -> Message {
    match message {
        theirs::Message::User { id, text } => Message::User(UserMessage {
            id: id.clone(),
            created: theirs::message_created(message),
            text: text.to_string(),
            files: theirs::user_files(id).iter().map(attachment).collect(),
        }),
        theirs::Message::Assistant(assistant) => Message::Reply(Box::new(reply(assistant))),
        // A command that a person ran, as the step that it is.
        theirs::Message::Note { id, step, .. } => Message::Reply(Box::new(Reply { id: id.clone(), ..reply(step) })),
        theirs::Message::Compaction(compaction) => Message::Compaction(Compaction {
            id: compaction.id.clone(),
            created: compaction.created,
            state: match compaction.status {
                CompactionStatus::Running => StepState::Running,
                CompactionStatus::Completed => StepState::Done,
                CompactionStatus::Failed => StepState::Failed,
            },
            summary: compaction.summary.clone(),
            failure: compaction.error.clone().map(|(kind, message)| Failure { kind, message, used_up: None }),
        }),
        theirs::Message::Notice(notice) => Message::Notice(self::notice(notice)),
    }
}

fn reply(assistant: &theirs::Assistant) -> Reply {
    let failure = |failure: &theirs::StepError| Failure {
        kind: failure.kind.clone(),
        message: failure.message.clone(),
        used_up: None,
    };
    let said =
        assistant.error().map(|message| Failure { kind: String::new(), message: message.to_owned(), used_up: None });
    Reply {
        id: assistant.id.clone(),
        agent: assistant.agent.as_ref().map(|agent| agent.to_string()),
        model: assistant.model.as_deref().and_then(choice),
        created: assistant.created,
        completed: assistant.completed.get(),
        parts: assistant.parts.iter().map(part).collect(),
        failure: assistant.failure().map(failure).or(said),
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

fn part(part: &theirs::Part) -> Part {
    match part {
        theirs::Part::Text { text } => Part::Text { text: text.to_string() },
        theirs::Part::Reasoning { text, started, completed } => {
            Part::Reasoning { text: text.as_cow().into_owned(), started: *started, completed: completed.get() }
        }
        theirs::Part::Tool(tool) => Part::Step(Box::new(step(tool))),
    }
}

fn step(tool: &theirs::ToolPart) -> Step {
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
    Step {
        id: tool.id.to_string(),
        tool: tool.name.to_string(),
        title: tool.title(),
        state: match tool.status {
            ToolStatus::Pending => StepState::Waiting,
            ToolStatus::Running => StepState::Running,
            ToolStatus::Completed => StepState::Done,
            ToolStatus::Error => StepState::Failed,
        },
        output: payload.output(&tool.status).unwrap_or_default().into_owned(),
        error: payload.summary().error().map(str::to_owned),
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

fn notice(notice: &theirs::Notice) -> Notice {
    let model = |model: &theirs::ModelRef| model.display();
    let text = match &notice.kind {
        NoticeKind::Agent { agent, .. } => format!("{agent} answers from here on."),
        NoticeKind::Model { model: now, .. } => format!("The model is {} from here on.", model(now)),
        NoticeKind::Moved { directory, .. } => format!("It works in {directory} from here on."),
        NoticeKind::Instructions { sources } => format!("The instructions changed: {}", sources.join(", ")),
        NoticeKind::Restart => "The server restarted.".to_owned(),
        NoticeKind::Finished(finished) => {
            let who = if finished.subagent { finished.agent.as_deref().unwrap_or("A thread") } else { "A command" };
            let what = finished.data.as_deref().map(|data| format!(": {data}")).unwrap_or_default();
            format!("{who} {}{what}", ended(finished.outcome))
        }
        NoticeKind::Job { description, script, .. } => match script {
            Some(outcome) => format!("A script {}: {description}", ended(*outcome)),
            None => format!("Work in the background: {description}"),
        },
        NoticeKind::Text(text) => text.clone(),
        NoticeKind::Idle(_) => String::new(),
    };
    let failure = notice.idle_error();
    let failure =
        failure.map(|failure| Failure { kind: failure.kind.clone(), message: failure.message.clone(), used_up: None });
    Notice { id: notice.id.clone(), text, ends_turn: notice.is_idle(), failure }
}

fn ended(outcome: theirs::Outcome) -> &'static str {
    match outcome {
        theirs::Outcome::Completed => "finished",
        theirs::Outcome::Error => "failed",
        theirs::Outcome::Cancelled => "was stopped",
    }
}

/// What can be picked. The commands, the skills and who is signed in aren't read yet, so `shortcuts` and `providers` are
/// empty.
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
    // The last document that names one decides.
    let configured = rows(&answers.config).iter().rev().find_map(|document| model_in(&document["info"]["model"]));
    Catalog { agents: agents.collect(), models: models.collect(), default_model: configured, ..Catalog::default() }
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
        let approval = request(&parse_permission(&approval).unwrap());
        assert_eq!(approval.session.as_deref(), Some("s"));
        assert!(
            matches!(&approval.ask, Ask::Approval(approval) if approval.can_always && approval.resources == ["ls"])
        );
        let field = json!({"key": "k", "type": "multiselect", "title": "Place", "description": "Where?",
            "options": [{"value": "top", "label": "Top", "description": ""}], "minItems": 1});
        let place = json!({"directory": "/work"});
        let form = json!({"id": "f", "sessionID": GLOBAL, "fields": [field], "location": place});
        let form = request(&parse_form(&form).unwrap());
        assert_eq!((form.session, form.directory.as_deref()), (None, Some("/work")));
        let Ask::Questions(questions) = form.ask else { panic!("no question") };
        assert_eq!((questions.questions[0].kind, questions.questions[0].fewest), (QuestionKind::Many, Some(1)));
        assert_eq!(questions.questions[0].options[0].value, "top");
    }

    #[test]
    fn the_last_settings_that_name_a_model_decide() {
        let answers = Answers {
            providers: json!([{"id": "p", "name": "Provider"}]),
            config: json!([{"info": {"model": "p/old"}}, {"info": {"model": "p/family/new"}}, {"info": {}}]),
            models: json!([{"id": "m", "providerID": "p", "name": "M", "variants": [{"id": "low"}, {"id": "high"}]}]),
            agents: json!([{"id": "build", "mode": "primary"}, {"id": "helper", "mode": "subagent"}]),
        };
        let catalog = catalog(&answers);
        assert_eq!(catalog.default_model.unwrap().id, "family/new");
        assert_eq!((&*catalog.models[0].provider_name, catalog.models[0].efforts.len()), ("Provider", 2));
        assert_eq!(catalog.agents.iter().map(|agent| agent.for_people).collect::<Vec<_>>(), [true, false]);
    }
}
