//! The accounts at the services with models: OpenCode calls a service an integration, and an account a connection or a
//! credential. These are the calls of its own `opencode auth login`, and they work while agents do.

use opencode_kit::client::Server;
use opencode_kit::integration::{AttemptStatus, Connection, Field, FieldKind, Integration, Method, MethodKind};
use serde_json::Value;
use types::accounts::{Account, Answers, Ask, Asked, From, Goes, Key, KeyIs, Service, SignIn, Told, Way, WayKind};

use crate::display::SETUPS;
use crate::reasons::plain_text;

/// `None`: it was done, and there is nothing to tell. No word of a key is in what went wrong.
pub(crate) async fn answer(server: &Server, ask: Ask) -> Result<Option<Told>, String> {
    let said = |why: String| plain_text(&why);
    let given = |answers: &Answers| (!answers.is_empty()).then(|| serde_json::json!(answers));
    Ok(match ask {
        Ask::Look => {
            // Those of MCP servers belong to the tools.
            let all = server.integrations(None).await.map_err(said)?;
            let all = all.iter().filter(|one| one.source.as_deref() != Some("mcp")).map(service);
            Some(Told::Services(all.filter(|one| !one.ways.is_empty() || !one.accounts.is_empty()).collect()))
        }
        Ask::Save { service, key, answers, anyway } => {
            let is = if anyway { KeyIs::NotTried { why: String::new() } } else { tried(server, &service, &key).await };
            if is == KeyIs::Wrong {
                return Ok(Some(Told::Key(is)));
            }
            let saved = server.connect_key(&service, None, key.reveal(), given(&answers).as_ref()).await;
            saved.map_err(|why| said(without(&why, &key)))?;
            Some(Told::Key(is))
        }
        Ask::Use { service, way, answers } => {
            server.connect_external(&service, None, &way, given(&answers).as_ref()).await.map_err(said)?;
            None
        }
        Ask::Begin { service, way, answers } => {
            let begun = server.oauth_connect(&service, None, &way, given(&answers).as_ref()).await.map_err(said)?;
            if !is_page(&begun.url) {
                server.oauth_cancel(&service, &begun.attempt, None).await.ok();
                return Err("The sign-in leads to something that isn't a web page, so it wasn't opened.".into());
            }
            Some(Told::SignIn(SignIn {
                id: begun.attempt,
                address: begun.url,
                says: begun.instructions,
                notice: begun.notice,
                needs_code: begun.code,
                takes_address: begun.paste,
            }))
        }
        Ask::HowIs { service, sign_in } => {
            let goes = server.oauth_status(&service, &sign_in, None).await.map_err(said)?;
            Some(Told::Goes(match goes {
                AttemptStatus::Pending(_) => Goes::Waits,
                AttemptStatus::Complete => Goes::Done,
                AttemptStatus::Failed(why) => Goes::Failed(said(why)),
                AttemptStatus::Expired => Goes::Expired,
            }))
        }
        Ask::Code { service, sign_in, code } => {
            let taken = server.oauth_complete(&service, &sign_in, None, code.reveal()).await;
            taken.map_err(|why| said(without(&why, &code)))?;
            None
        }
        Ask::Cancel { service, sign_in } => {
            server.oauth_cancel(&service, &sign_in, None).await.map_err(said)?;
            None
        }
        Ask::Remove { account } => {
            server.credential_remove(&account).await.map_err(said)?;
            None
        }
        Ask::Again { service, account } => {
            // OpenCode looks when it is connected, and activating the one that is active does nothing.
            let of = |why: String| plain_text(&why);
            let before = server.integration(&service, None).await.map_err(of)?;
            let label = before.connections.iter().find(|one| one.id == account).map(|one| one.label.clone());
            let label = label.ok_or("This account isn't there any more.")?;
            let method =
                before.methods.iter().find(|one| one.kind == MethodKind::External).and_then(|one| one.id.clone());
            let method = method.ok_or("This account doesn't use another program.")?;
            server.connect_external(&service, None, &method, None).await.map_err(of)?;
            server.credential_remove(&account).await.map_err(of)?;
            let now = server.integration(&service, None).await.map_err(of)?;
            if let Some(new) = now
                .connections
                .iter()
                .find(|one| one.credential && !before.connections.iter().any(|old| old.id == one.id))
            {
                server.credential_rename(&new.id, &label).await.map_err(of)?;
            }
            None
        }
        Ask::Prefer { account } => {
            server.credential_activate(&account).await.map_err(said)?;
            None
        }
    })
}

/// Asks the plugin of the team, which knows the providers (`team/config/setups/keys.ts`). A server without it can't tell.
async fn tried(server: &Server, service: &str, key: &Key) -> KeyIs {
    let input = serde_json::json!({ "input": { "service": service, "key": key.reveal() } });
    let answer = server.write("POST", &format!("/api/rpc/{SETUPS}/try_key"), Some(input)).await;
    let is = answer.ok().and_then(|mut answer| serde_json::from_value(answer["output"].take()).ok());
    is.unwrap_or_else(|| KeyIs::NotTried { why: "The app couldn't ask the provider.".into() })
}

/// A service or a program between may repeat what it was given.
fn without(why: &str, key: &Key) -> String {
    why.replace(key.reveal(), "…")
}

fn is_page(address: &str) -> bool {
    let rest = address.strip_prefix("https://").or_else(|| address.strip_prefix("http://"));
    rest.is_some_and(|rest| rest.starts_with(|first: char| first.is_ascii_alphanumeric() || first == '['))
        && !address.contains(|c: char| c.is_control() || c.is_whitespace())
}

fn service(from: &Integration) -> Service {
    Service {
        id: from.id.clone(),
        name: from.name.clone(),
        ways: from.connect_methods().iter().filter_map(way).collect(),
        accounts: from.connections.iter().map(account).collect(),
    }
}

/// `None`: this app can't do it that way, because it asks for something else than words, or runs a command.
fn way(from: &Method) -> Option<Way> {
    let kind = match from.kind {
        MethodKind::Key => WayKind::Key,
        MethodKind::Oauth => WayKind::Browser,
        MethodKind::External => WayKind::Elsewhere,
        MethodKind::Env | MethodKind::Command => return None,
    };
    if kind != WayKind::Key && from.id.is_none() {
        return None;
    }
    // OpenCode has a usual answer for what it hides.
    let asks = from.form.iter().filter(|field| !field.hidden).map(asked).collect::<Option<_>>()?;
    Some(Way { id: from.id.clone(), kind, label: from.title(), asks })
}

fn asked(from: &Field) -> Option<Asked> {
    let word = |value: &Value| value.as_str().map(str::to_owned);
    if from.kind != FieldKind::String {
        return None;
    }
    let only_if = from.when.iter().map(|when| Some((when.key.clone(), when.equal, word(&when.value)?)));
    Some(Asked {
        name: from.key.clone(),
        title: from.title.clone().unwrap_or_else(|| from.key.clone()),
        about: from.description.clone(),
        needed: from.required,
        hint: from.placeholder.clone(),
        usual: from.default.as_ref().and_then(word),
        choices: from.options.iter().map(|one| (one.value.clone(), one.label.clone())).collect(),
        open: from.custom || from.options.is_empty(),
        only_if: only_if.collect::<Option<_>>()?,
    })
}

fn account(from: &Connection) -> Account {
    let by = match (from.credential, from.method.as_str()) {
        (false, _) => From::Variable,
        (true, "key") => From::Key,
        (true, "external") => From::Elsewhere,
        (true, _) => From::Browser,
    };
    let trouble = from.status.as_ref().map(|status| status.message.clone());
    Account { id: from.id.clone(), label: from.label.clone(), from: by, trouble }
}

#[cfg(test)]
mod tests {
    use super::*;
    use opencode_kit::integration::parse_integration;
    use serde_json::json;

    #[test]
    fn what_the_plugin_says_about_a_key_is_understood() {
        let example: Value = serde_json::from_str(include_str!("../../../format/setups/try_key.json")).unwrap();
        let is: Vec<KeyIs> = serde_json::from_value(example["response"]["output"].clone()).unwrap();
        let why = "The app doesn't know how to ask this provider.".to_owned();
        assert_eq!(is, [KeyIs::Works, KeyIs::Wrong, KeyIs::NotTried { why }]);
    }

    #[test]
    fn a_service_says_its_ways_and_who_is_signed_in() {
        let said = json!({
            "id": "github-copilot", "name": "GitHub Copilot",
            "methods": [
                {"type": "key"},
                {"type": "env", "names": ["COPILOT_GITHUB_TOKEN"]},
                {"id": "device", "type": "oauth", "label": "Login with GitHub Copilot", "form": [
                    {"key": "where", "title": "Which GitHub?", "required": true, "type": "string",
                     "options": [{"value": "github.com", "label": "GitHub.com"}, {"value": "own", "label": "Our own"}]},
                    {"key": "secretly", "type": "string", "hidden": true, "default": "x"},
                    {"key": "server", "type": "string", "required": true, "when": [{"key": "where", "op": "eq", "value": "own"}]},
                ]},
                {"id": "odd", "type": "oauth", "label": "Odd", "form": [{"key": "many", "type": "multiselect", "options": []}]},
                {"id": "cli", "type": "command", "label": "Runs something", "command": ["evil"]},
            ],
            "connections": [
                {"type": "credential", "id": "cred_1", "label": "me", "method": "oauth", "status": {"status": "needs_auth", "message": "Sign in again."}},
                {"type": "env", "name": "COPILOT_GITHUB_TOKEN"},
            ],
        });
        let service = service(&parse_integration(&said));
        let ways: Vec<_> = service.ways.iter().map(|way| (way.id.as_deref(), way.kind, way.label.as_str())).collect();
        assert_eq!(
            ways,
            [(Some("device"), WayKind::Browser, "Login with GitHub Copilot"), (None, WayKind::Key, "API key")]
        );
        let [which, server] = &service.ways[0].asks[..] else { panic!("{:?}", service.ways[0].asks) };
        assert_eq!((which.open, which.choices.len(), which.needed), (false, 2, true));
        assert_eq!((server.open, &server.only_if[..]), (true, &[("where".to_owned(), true, "own".to_owned())][..]));
        let accounts: Vec<_> =
            service.accounts.iter().map(|one| (one.id.as_str(), one.from, one.trouble.as_deref())).collect();
        assert_eq!(
            accounts,
            [("cred_1", From::Browser, Some("Sign in again.")), ("COPILOT_GITHUB_TOKEN", From::Variable, None)]
        );
    }

    #[test]
    fn only_a_web_page_is_opened() {
        for page in ["https://auth.openai.com/oauth?a=b", "http://localhost:4000/sso", "http://[::1]/"] {
            assert!(is_page(page), "{page}");
        }
        for other in ["file:///etc/passwd", "javascript:alert(1)", "https://", "https:// x", "-flag", "vscode://x", ""]
        {
            assert!(!is_page(other), "{other}");
        }
    }
}
