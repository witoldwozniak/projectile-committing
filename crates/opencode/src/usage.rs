//! What was used, what is left of subscriptions, and what is new. OpenCode knows the use of its own sessions and the limits
//! of its own plans. Claude's and ChatGPT's come from their own programs, which nobody reads a sign-in of.

use std::collections::{HashMap, HashSet};

use opencode_kit::client::Server;
use opencode_kit::wire_error::{WireError, WireKind};
use serde_json::{Value, json};
use types::{BankedReset, Limit, ModelChoice, Plan, Spent, Time, Tokens, UsageOf, Version, Versions};

use crate::computer::Computer;
use crate::reasons::{note, plain};
use crate::server::encode;

/// OpenCode's provider for Claude's own program.
const CLAUDE: &str = "claude-agent";
const CHATGPT: &str = "openai";
/// Where OpenCode Go's models come from.
const GO: &str = "opencode";

/// The providers whose sign-in is a subscription, and whose prices by the token stand in the list of prices.
const SUBSCRIPTIONS: [(&str, &str); 3] =
    [(CLAUDE, "anthropic"), (CHATGPT, "openai"), ("github-copilot", "github-copilot")];

/// The public list of models and prices that OpenCode itself reads.
const PRICES: &str = "https://models.dev";
const REGISTRY: &str = "https://registry.npmjs.org";
/// How many messages the server gives at once.
const MESSAGES: usize = 200;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60;
const WEEK: i64 = 7 * 24 * HOUR;
const MONTH: i64 = 30 * 24 * HOUR;

/// The connections of `integrations` say who is signed in, and how.
pub fn is_subscription(provider: &str, integrations: &Value) -> bool {
    let known = SUBSCRIPTIONS.iter().any(|(id, _)| *id == provider);
    // It is the program with its own sign-in, whatever OpenCode keeps for it.
    known && (provider == CLAUDE || connections(provider, integrations).any(|by| by["method"] == "oauth"))
}

pub fn connections<'a>(provider: &str, integrations: &'a Value) -> impl Iterator<Item = &'a Value> {
    let rows = integrations.as_array().into_iter().flatten();
    let row = rows.into_iter().find(|row| row["id"] == *provider);
    row.and_then(|row| row["connections"].as_array()).into_iter().flatten()
}

// Tokens and money

pub async fn spent(server: &Server, of: UsageOf, from: Time, to: Time) -> Result<Vec<Spent>, String> {
    let said = |error: WireError| format!("What was used didn't load: {}", plain(&error));
    let mut all = match of {
        UsageOf::Session(session) => session_use(server, &session, from, to).await.map_err(said)?,
        UsageOf::All | UsageOf::Project(_) => {
            let project =
                if let UsageOf::Project(id) = &of { format!("&project={}", encode(id)) } else { String::new() };
            let path = format!("/api/experimental/session/stats?from={from}&to={to}&tools=none{project}");
            let stats = server.get(&path).await.map_err(said)?;
            let rows = stats["data"]["models"].as_array().ok_or("The statistics name no models.")?;
            rows.iter().map(|row| entry(row, &row["model"])).collect()
        }
    };
    let integrations = server.get("/api/integration").await.map_err(said)?["data"].take();
    all.iter_mut().for_each(|entry| entry.subscription = is_subscription(&entry.model.provider, &integrations));
    if all.iter().any(|entry| entry.subscription) {
        // Without the list the prices are unknown, and said to be.
        let prices = Server::anonymous(PRICES).read("/api.json").await.unwrap_or_default();
        price(&mut all, &prices);
    }
    Ok(all)
}

/// With which model `session` wrote the last reply that began no later than `at`. `None` only when every reply was read.
///
/// The rows are taken as the server orders them, not by their times: a reply that takes long to begin can have an earlier
/// time than what stands before it.
pub async fn ran_with(server: &Server, session: &str, at: Time) -> Result<Option<ModelChoice>, WireError> {
    let first = format!("/api/session/{session}/message?limit={MESSAGES}&type=assistant");
    let mut path = format!("{first}&order=desc");
    loop {
        let page = server.get(&path).await?;
        let shape = || WireError::new("GET", &path, WireKind::Shape("no list of messages in the reply".into()));
        let rows = page["data"].as_array().ok_or_else(shape)?;
        if let Some(reply) = before(rows, at) {
            return Ok(model_of(reply));
        }
        // Behind the last page comes an empty one, which names no other.
        match page["cursor"]["next"].as_str() {
            Some(cursor) => path = format!("{first}&cursor={}", encode(cursor)),
            None => return Ok(None),
        }
    }
}

/// The first of `replies`, which come with the newest first, that began no later than `at`.
fn before(replies: &[Value], at: Time) -> Option<&Value> {
    replies.iter().find(|reply| reply["time"]["created"].as_i64().is_some_and(|began| began <= at))
}

fn model_of(reply: &Value) -> Option<ModelChoice> {
    Some(choice(&reply["model"])).filter(|model| !model.provider.is_empty() && !model.id.is_empty())
}

fn choice(model: &Value) -> ModelChoice {
    let text = |key: &str| model[key].as_str().map(str::to_owned);
    ModelChoice {
        provider: text("providerID").unwrap_or_default(),
        id: text("id").unwrap_or_default(),
        effort: text("variant").filter(|effort| effort != "default"),
    }
}

fn entry(row: &Value, model: &Value) -> Spent {
    let model = choice(model);
    Spent { model, tokens: tokens(&row["tokens"]), cost: row["cost"].as_f64(), subscription: false }
}

fn tokens(row: &Value) -> Tokens {
    let count = |value: &Value| value.as_u64().unwrap_or(0);
    Tokens {
        input: count(&row["input"]),
        output: count(&row["output"]),
        reasoning: count(&row["reasoning"]),
        cache_read: count(&row["cache"]["read"]),
        cache_write: count(&row["cache"]["write"]),
    }
}

/// OpenCode's statistics know no single session, so its messages are added up.
async fn session_use(server: &Server, session: &str, from: Time, to: Time) -> Result<Vec<Spent>, WireError> {
    let mut all = Vec::new();
    let first = format!("/api/session/{session}/message?limit={MESSAGES}&type=assistant");
    let mut path = format!("{first}&order=desc");
    loop {
        let page = server.get(&path).await?;
        let rows = page["data"].as_array().cloned().unwrap_or_default();
        add_up(&mut all, &rows, from, to);
        let created = |row: &Value| row["time"]["created"].as_i64().unwrap_or(0);
        let done = rows.len() < MESSAGES || rows.last().is_none_or(|row| created(row) < from);
        match page["cursor"]["next"].as_str().filter(|_| !done) {
            Some(cursor) => path = format!("{first}&cursor={}", encode(cursor)),
            None => return Ok(all),
        }
    }
}

fn add_up(all: &mut Vec<Spent>, replies: &[Value], from: Time, to: Time) {
    let within = |row: &&Value| row["time"]["created"].as_i64().is_some_and(|at| (from..to).contains(&at));
    for reply in replies.iter().filter(within) {
        let new = entry(reply, &reply["model"]);
        let Some(known) = all.iter_mut().find(|known| known.model == new.model) else {
            all.push(new);
            continue;
        };
        let (sum, more) = (&mut known.tokens, new.tokens);
        sum.input += more.input;
        sum.output += more.output;
        sum.reasoning += more.reasoning;
        sum.cache_read += more.cache_read;
        sum.cache_write += more.cache_write;
        known.cost = known.cost.zip(new.cost).map(|(a, b)| a + b);
    }
}

/// What a subscription's use would have cost by the token. `prices` is by provider and model, in dollars for a million.
fn price(all: &mut [Spent], prices: &Value) {
    for entry in all.iter_mut().filter(|entry| entry.subscription) {
        let listed = SUBSCRIPTIONS.iter().find(|(id, _)| *id == entry.model.provider).expect("it is one of them").1;
        let cost = &prices[listed]["models"][&entry.model.id]["cost"];
        let rate = |key: &str| cost[key].as_f64();
        let Tokens { input, output, reasoning, cache_read, cache_write } = entry.tokens;
        let of =
            |tokens: u64, rate: Option<f64>| if tokens == 0 { Some(0.0) } else { Some(tokens as f64 * rate? / 1e6) };
        let parts = [
            of(input, rate("input")),
            of(output + reasoning, rate("output")),
            of(cache_read, rate("cache_read")),
            of(cache_write, rate("cache_write")),
        ];
        entry.cost = parts.into_iter().sum();
    }
}

// Limits

/// Every subscription that could be asked, and why others couldn't.
pub async fn limits(server: &Server, computer: Option<&dyn Computer>) -> (Vec<Plan>, Vec<String>) {
    let (mut plans, mut problems) = (Vec::new(), Vec::new());
    match server.get("/api/experimental/usage/limits").await {
        Ok(answer) => plans.extend(go(&answer["data"])),
        Err(error) => problems.push(format!("The limits of OpenCode Go couldn't be read: {}", plain(&error))),
    }
    if let Some(computer) = computer {
        for plan in [ask_claude(computer), ask_chatgpt(computer)] {
            match plan {
                Ok(plan) => plans.extend(plan),
                Err(why) => problems.push(why),
            }
        }
    }
    plans.iter_mut().for_each(only_told);
    (plans, problems)
}

/// Leaves out the limits of which the provider says nothing but a name.
fn only_told(plan: &mut Plan) {
    plan.limits.retain(|limit| limit.percent.is_some() || limit.used_up);
}

/// Its program answers this without a model and without a session.
fn ask_claude(computer: &dyn Computer) -> Result<Option<Plan>, String> {
    let talks = ["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose"];
    // Without these it runs the person's hooks and starts their MCP servers, only to be asked for a number.
    let alone = ["--setting-sources", "", "--strict-mcp-config", "--settings", r#"{"disableAllHooks":true}"#];
    let args = [&talks[..], &alone[..], &["--no-session-persistence"]].concat();
    let request = json!({"subtype": "get_usage", "skip_behaviors": true});
    let question = json!({"type": "control_request", "request_id": "limits", "request": request});
    let wanted = |line: &str| line.contains("\"control_response\"");
    let answer = computer.ask("claude", &args, &format!("{question}\n"), &wanted)?;
    answer.map_or(Ok(None), |line| claude(&parsed("Claude Code", &line)?))
}

fn ask_chatgpt(computer: &dyn Computer) -> Result<Option<Plan>, String> {
    let client = json!({"name": "projectile-committing", "version": env!("CARGO_PKG_VERSION")});
    let input = [
        json!({"id": 0, "method": "initialize", "params": {"clientInfo": client}}),
        json!({"method": "initialized"}),
        json!({"id": 1, "method": "account/rateLimits/read"}),
    ];
    let input: String = input.iter().map(|line| format!("{line}\n")).collect();
    let wanted = |line: &str| serde_json::from_str::<Value>(line).is_ok_and(|answer| answer["id"] == 1);
    let answer = computer.ask("codex", &["app-server"], &input, &wanted)?;
    answer.map_or(Ok(None), |line| chatgpt(&parsed("Codex", &line)?))
}

fn parsed(who: &str, line: &str) -> Result<Value, String> {
    serde_json::from_str(line).map_err(|e| {
        note(&format!("the limits of {who}: {e}"));
        format!("{who} said its limits in a way this app doesn't understand. Another version of it may be needed.")
    })
}

fn title(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// How the names of Claude's limits begin, what we call them, and how many minutes they last. What follows is a model or a
/// use.
const CLAUDES: [(&str, &str, i64); 2] = [("five_hour", "5 hours", 5 * HOUR), ("seven_day", "Week", WEEK)];

/// Claude's name for a limit in ours, such as "Week" for `seven_day`.
pub fn claudes_limit(name: &str) -> String {
    let known = CLAUDES.iter().find_map(|(start, ours, _)| Some((ours, name.strip_prefix(start)?)));
    let words = |name: &str| title(name.trim_start_matches('_')).replace('_', " ");
    match known {
        Some((ours, "")) => (*ours).to_owned(),
        Some((ours, of)) => format!("{ours} ({})", words(of)),
        None => words(name),
    }
}

/// `None` when nobody is signed in, or by a key, which has no limits of a plan.
fn claude(answer: &Value) -> Result<Option<Plan>, String> {
    let response = &answer["response"];
    if response["subtype"] != "success" {
        let why = response["error"].as_str().unwrap_or("no reason given");
        return Err(format!("Claude Code didn't say its limits: {why}"));
    }
    let usage = &response["response"];
    if usage["rate_limits_available"] != json!(true) {
        return Ok(None);
    }
    let rates = &usage["rate_limits"];
    let limit = |name: String, minutes: i64, row: &Value| {
        let percent = row["utilization"].as_f64();
        Limit {
            name,
            percent: row["utilization_precise"].as_f64().or(percent),
            renews: row["resets_at"].as_str().and_then(moment),
            lasts: Some(minutes * MINUTE),
            used_up: percent.is_some_and(|percent| percent >= 100.0),
            models: Vec::new(),
        }
    };
    let rows = rates.as_object().into_iter().flatten().filter(|(_, row)| row.is_object());
    let lasts = |key: &str| CLAUDES.iter().find(|(start, ..)| key.starts_with(start)).map(|(.., minutes)| *minutes);
    let mut limits: Vec<Limit> =
        rows.filter_map(|(key, row)| Some(limit(claudes_limit(key), lasts(key)?, row))).collect();
    for row in rates["model_scoped"].as_array().into_iter().flatten() {
        let name = format!("Week ({})", row["display_name"].as_str().unwrap_or("one model"));
        if !limits.iter().any(|known| known.name == name) {
            limits.push(limit(name, WEEK, row));
        }
    }
    // It says "max" for Claude Ultra too, and nothing else in its answer tells the two apart (2.1.358). A plan's name that
    // may be wrong is left out.
    let name = usage["subscription_type"].as_str().filter(|name| *name != "max").map(title).unwrap_or_default();
    // Its program doesn't tell the banked resets.
    Ok(Some(Plan { provider: CLAUDE.into(), name: format!("Claude {name}").trim().into(), limits, resets: None }))
}

/// `None` when nobody is signed in with ChatGPT.
fn chatgpt(answer: &Value) -> Result<Option<Plan>, String> {
    if let Some(why) = answer["error"]["message"].as_str() {
        let signed_out = why.contains("authentication required");
        return if signed_out { Ok(None) } else { Err(format!("Codex didn't say its limits: {why}")) };
    }
    let result = &answer["result"];
    let main = &result["rateLimitsByLimitId"]["codex"];
    let main = if main.is_object() { main } else { &result["rateLimits"] };
    let mut limits = windows(main, None);
    let others = result["rateLimitsByLimitId"].as_object().into_iter().flatten().filter(|(id, _)| *id != "codex");
    limits.extend(others.flat_map(|(id, row)| windows(row, Some(row["limitName"].as_str().unwrap_or(id)))));
    let credits = result["rateLimitResetCredits"]["credits"].as_array();
    let resets = credits.map(|credits| {
        let kept = credits.iter().filter(|credit| credit["status"] == "available");
        kept.filter_map(|credit| Some(BankedReset { until: credit["expiresAt"].as_i64()? * 1000 })).collect()
    });
    // None at all needs no dates.
    let none = result["rateLimitResetCredits"]["availableCount"] == json!(0);
    let resets = resets.or(none.then(Vec::new));
    let name = format!("ChatGPT {}", title(main["planType"].as_str().unwrap_or_default()));
    Ok(Some(Plan { provider: CHATGPT.into(), name: name.trim().into(), limits, resets }))
}

/// The limits in one of Codex's snapshots. `of` is the model that they count.
fn windows(row: &Value, of: Option<&str>) -> Vec<Limit> {
    let reached = row["rateLimitReachedType"].is_string();
    let windows = [&row["primary"], &row["secondary"]].into_iter().filter(|window| window.is_object());
    let windows = windows.map(|window| {
        let percent = window["usedPercent"].as_f64();
        let name = window["windowDurationMins"].as_i64().map_or_else(|| "Limit".to_owned(), duration);
        Limit {
            name: of.map_or(name.clone(), |of| format!("{name} ({of})")),
            percent,
            renews: window["resetsAt"].as_i64().map(|seconds| seconds * 1000),
            lasts: window["windowDurationMins"].as_i64().map(|minutes| minutes * MINUTE),
            used_up: percent.is_some_and(|percent| percent >= 100.0),
            models: row["normalModelSlug"].as_str().filter(|_| of.is_some()).map(str::to_owned).into_iter().collect(),
        }
    });
    let mut limits: Vec<Limit> = windows.collect();
    let own = &row["individualLimit"];
    if own.is_object() && own["limit"] != "unlimited" {
        let left = own["remainingPercent"].as_f64();
        limits.push(Limit {
            name: "Credits".into(),
            percent: left.map(|left| 100.0 - left),
            renews: own["resetsAt"].as_i64().map(|seconds| seconds * 1000),
            lasts: None,
            used_up: left.is_some_and(|left| left <= 0.0),
            models: Vec::new(),
        });
    }
    // The provider refuses, though its numbers are rounded down.
    if reached && !limits.iter().any(|limit| limit.used_up) {
        let fullest = limits.iter_mut().max_by(|a, b| a.percent.unwrap_or(0.0).total_cmp(&b.percent.unwrap_or(0.0)));
        fullest.into_iter().for_each(|limit| limit.used_up = true);
    }
    limits
}

fn duration(minutes: i64) -> String {
    match minutes {
        MONTH.. => "Month".into(),
        WEEK => "Week".into(),
        _ if minutes % (24 * HOUR) == 0 => format!("{} days", minutes / (24 * HOUR)),
        _ if minutes % HOUR == 0 => format!("{} hours", minutes / HOUR),
        _ => format!("{minutes} minutes"),
    }
}

/// OpenCode's own plan, and the budgets of its workspaces.
fn go(info: &Value) -> Option<Plan> {
    let mut limits = Vec::new();
    // Months aren't all as long.
    for (key, name, minutes) in
        [("rolling", "5 hours", Some(5 * HOUR)), ("weekly", "Week", Some(WEEK)), ("monthly", "Month", None)]
    {
        let meter = &info["go"][key];
        if meter.is_object() {
            limits.push(Limit {
                name: name.into(),
                percent: meter["percent"].as_f64(),
                renews: meter["resetsAt"].as_f64().map(|at| at as Time),
                lasts: minutes.map(|minutes| minutes * MINUTE),
                used_up: meter["limited"] == json!(true),
                models: Vec::new(),
            });
        }
    }
    for budget in info["budgets"].as_array().into_iter().flatten() {
        let (limit, spent) = (budget["limit"].as_f64()?, budget["spent"].as_f64()?);
        let models = budget["models"].as_array().into_iter().flatten();
        limits.push(Limit {
            name: "Budget".into(),
            percent: (limit > 0.0).then(|| (spent / limit * 100.0).min(100.0)),
            renews: budget["resetsAt"].as_f64().map(|at| at as Time),
            lasts: None,
            used_up: spent >= limit,
            models: models.filter_map(|model| model["modelID"].as_str()).map(str::to_owned).collect(),
        });
    }
    let name = if info["go"].is_object() { "OpenCode Go" } else { "OpenCode" };
    (!limits.is_empty()).then(|| Plan { provider: GO.into(), name: name.into(), limits, resets: None })
}

/// A moment written as `2026-01-31T08:00:00Z`, with or without a fraction and an offset.
fn moment(text: &str) -> Option<Time> {
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let rest = text.get(19..)?.trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match rest {
        "Z" | "" => 0,
        _ => {
            let (sign, rest) = (if rest.starts_with('-') { -1 } else { 1 }, rest.get(1..)?);
            let (hours, minutes) = rest.split_once(':')?;
            sign * (hours.parse::<i64>().ok()? * HOUR + minutes.parse::<i64>().ok()?)
        }
    };
    // The days since 1970 of a date (Howard Hinnant's `days_from_civil`): years start in March, so a leap day is last.
    let year = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era = year.rem_euclid(400);
    let days = year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468;
    Some(((days * 24 + hour) * HOUR + minute - offset) * MINUTE + second * 1000)
}

// What is new

/// The programs that the app looks after: what a person calls each, its command, and its package.
const PROGRAMS: [(&str, &str, &str); 2] =
    [("Claude Code", "claude", "@anthropic-ai/claude-code"), ("Codex", "codex", "@openai/codex")];
const OPENCODE: &str = "@opencode/cli";
/// Under which name the models are kept that were there the last time.
const MODELS: &str = "models.json";

pub async fn versions(server: &Server, computer: Option<&dyn Computer>) -> Result<Versions, String> {
    let info = server
        .get("/api/info")
        .await
        .map_err(|e| format!("The version of the part that runs the agents couldn't be read: {}", plain(&e)))?;
    let installed = info["version"].as_str().map(str::to_owned);
    let mut programs = vec![Version { program: "OpenCode".into(), installed, newest: newest(OPENCODE).await }];
    let mut models = Vec::new();
    if let Some(computer) = computer {
        for (name, command, package) in PROGRAMS {
            let line = computer.ask(command, &["--version"], "", &|line| number(line).is_some())?;
            let installed = line.as_deref().and_then(number);
            programs.push(Version { program: name.into(), installed, newest: newest(package).await });
        }
        let said = |e: WireError| format!("The models didn't load: {}", plain(&e));
        let listed = server.get("/api/model").await.map_err(said)?;
        let before = computer.recall(MODELS)?;
        let (new, kept) = new_models(&listed["data"], before.as_deref())?;
        computer.keep(MODELS, &kept)?;
        models = new;
    }
    Ok(Versions { programs, models })
}

/// The newest one that is meant for everybody. `None` when it couldn't be found out.
async fn newest(package: &str) -> Option<String> {
    let tags = Server::anonymous(REGISTRY).read(&format!("/-/package/{package}/dist-tags")).await.ok()?;
    tags["latest"].as_str().map(str::to_owned)
}

/// The first word that is a version.
fn number(line: &str) -> Option<String> {
    let version = |word: &&str| word.contains('.') && word.starts_with(|c: char| c.is_ascii_digit());
    line.split_whitespace().find(version).map(str::to_owned)
}

/// The models that weren't in `before`, and what to keep for the next time. Nothing is new the first time. A provider
/// that was signed out brings no news when it's back, so nothing is ever taken off.
fn new_models(listed: &Value, before: Option<&str>) -> Result<(Vec<ModelChoice>, String), String> {
    let rows = listed.as_array().ok_or("The list of models isn't one.")?;
    let pair = |row: &Value| Some((row["providerID"].as_str()?.to_owned(), row["id"].as_str()?.to_owned()));
    let now: Vec<(String, String)> = rows.iter().filter_map(pair).collect();
    let known: Option<HashSet<(String, String)>> = before.map(serde_json::from_str).transpose().map_err(|e| {
        note(&format!("{MODELS}: {e}"));
        format!("The models of the last time can't be read ({MODELS}), so nobody knows which are new.")
    })?;
    // All models of a provider that is new are no news either: it was just connected.
    let mut providers: HashMap<&str, usize> = HashMap::new();
    known.iter().flatten().for_each(|(provider, _)| *providers.entry(provider).or_default() += 1);
    let is_new = |model: &&(String, String)| {
        known.as_ref().is_some_and(|known| !known.contains(*model)) && providers.contains_key(model.0.as_str())
    };
    let new = now.iter().filter(is_new);
    let new = new.map(|(provider, id)| ModelChoice { provider: provider.clone(), id: id.clone(), effort: None });
    let new = new.collect();
    let mut kept: Vec<(String, String)> = known.into_iter().flatten().chain(now).collect();
    kept.sort_unstable();
    kept.dedup();
    Ok((new, json!(kept).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::live::Recorded;

    /// The server gives the newest reply first.
    #[test]
    fn a_reply_counts_only_when_it_began_in_time() {
        let reply = |model: &str, at: Time| json!({"model": {"providerID": model, "id": "m"}, "time": {"created": at}});
        let rows = [reply("later", 9), reply("last", 7), reply("first", 5)];
        let provider = |at| before(&rows, at).and_then(model_of).map(|model| model.provider);
        assert_eq!(
            [4, 6, 7, 8, 9].map(provider),
            [None, Some("first"), Some("last"), Some("last"), Some("later")].map(|name| name.map(str::to_owned))
        );
        assert_eq!(model_of(&json!({"model": null})), None);
    }

    /// Notes how it was asked, and has no such program.
    struct Asked(std::sync::Mutex<Vec<String>>);

    impl Computer for Asked {
        fn ask(&self, _: &str, args: &[&str], _: &str, _: &dyn Fn(&str) -> bool) -> Result<Option<String>, String> {
            *self.0.lock().unwrap() = args.iter().map(|arg| (*arg).to_owned()).collect();
            Ok(None)
        }

        fn recall(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn keep(&self, _: &str, _: &str) -> Result<(), String> {
            Ok(())
        }

        fn checkout_of(&self, _: &str) -> Option<String> {
            None
        }

        fn started(&self, _: u32, _: &str) -> Option<types::Time> {
            None
        }
    }

    #[test]
    fn claude_is_asked_without_the_hooks_and_servers_of_the_person() {
        let asked = Asked(std::sync::Mutex::default());
        assert!(matches!(ask_claude(&asked), Ok(None)));
        let args = asked.0.into_inner().unwrap();
        let after = |name: &str| args.iter().position(|arg| arg == name).map(|at| args.get(at + 1).cloned());
        assert_eq!(after("--setting-sources"), Some(Some(String::new())), "no settings, plugins or hooks");
        assert!(after("--strict-mcp-config").is_some());
        assert_eq!(after("--settings"), Some(Some(r#"{"disableAllHooks":true}"#.into())));
    }

    #[test]
    fn the_limits_of_claude_are_read_from_its_programs_answer() {
        let mut plan = ask_claude(&Recorded::default()).unwrap().unwrap();
        assert_eq!((&*plan.provider, &*plan.name, &plan.resets), ("claude-agent", "Claude", &None));
        let named: Vec<_> =
            plan.limits.iter().map(|limit| (limit.name.as_str(), limit.percent, limit.used_up)).collect();
        let all = [("5 hours", Some(100.0), true), ("Week", Some(41.5), false), ("Week (Large)", None, false)];
        assert_eq!(named, all);
        assert_eq!(plan.limits[0].renews, Some(1_767_258_000_000));
        assert_eq!(plan.limits[0].lasts.zip(plan.limits[1].lasts), Some((5 * HOUR * MINUTE, WEEK * MINUTE)));
        only_told(&mut plan);
        assert_eq!(plan.limits.len(), 2, "one without a number says nothing");
    }

    #[test]
    fn the_limits_and_banked_resets_of_chatgpt_are_read_from_its_programs_answer() {
        let plan = ask_chatgpt(&Recorded::default()).unwrap().unwrap();
        assert_eq!((plan.provider.as_str(), plan.name.as_str()), ("openai", "ChatGPT Pro"));
        let named: Vec<_> = plan.limits.iter().map(|limit| (limit.name.as_str(), limit.percent)).collect();
        assert_eq!(named, [("5 hours", Some(12.0)), ("Week", Some(80.0)), ("Week (Small model)", Some(5.0))]);
        assert_eq!(plan.limits[1].renews, Some(1_767_600_000_000));
        // The third was used already.
        let until = [1_768_000_000_000, 1_769_000_000_000].map(|until| BankedReset { until });
        assert_eq!(plan.resets, Some(until.to_vec()));
    }

    #[test]
    fn who_is_signed_out_has_no_plan_and_a_failure_is_said() {
        let usage = json!({"rate_limits_available": false, "rate_limits": null, "subscription_type": null});
        assert_eq!(claude(&json!({"response": {"subtype": "success", "response": usage}})), Ok(None));
        assert!(
            claude(&json!({"response": {"subtype": "error", "error": "too old"}})).unwrap_err().contains("too old")
        );
        let error = |message: &str| json!({"id": 1, "error": {"code": -32600, "message": message}});
        assert_eq!(chatgpt(&error("codex account authentication required to read rate limits")), Ok(None));
        assert!(chatgpt(&error("broken")).unwrap_err().contains("broken"));
        let counted = json!({"result": {"rateLimits": {}, "rateLimitResetCredits": {"availableCount": 2}}});
        assert_eq!(chatgpt(&counted).unwrap().unwrap().resets, None, "how many, but not until when");
    }

    /// Claude Code says "max" for Claude Ultra too.
    #[test]
    fn a_plan_that_may_be_another_has_no_name_of_its_own() {
        let name = |plan: Value| {
            let usage = json!({"rate_limits_available": true, "rate_limits": {}, "subscription_type": plan});
            claude(&json!({"response": {"subtype": "success", "response": usage}})).unwrap().unwrap().name
        };
        let named = [json!("max"), json!("pro"), json!("ultra"), json!(null)].map(name);
        assert_eq!(named, ["Claude", "Claude Pro", "Claude Ultra", "Claude"]);
    }

    #[test]
    fn a_limit_of_a_model_that_nobody_knows_yet_has_a_name() {
        let named = ["five_hour", "seven_day", "seven_day_new_model", "overage"].map(claudes_limit);
        assert_eq!(named, ["5 hours", "Week", "Week (New model)", "Overage"]);
    }

    #[test]
    fn moments_are_read_with_their_offset() {
        assert_eq!(moment("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(moment("2024-02-29T12:30:05.250Z"), Some(1_709_209_805_000));
        assert_eq!(moment("2026-01-01T10:00:00+01:00"), Some(1_767_258_000_000));
        assert_eq!(moment("tomorrow"), None);
    }

    #[test]
    fn a_reply_counts_in_its_time_and_for_its_model() {
        let reply = |at: i64, model: &str, input: u64| {
            let model = json!({"providerID": "p", "id": model});
            json!({"time": {"created": at}, "model": model, "tokens": {"input": input, "output": 1}, "cost": 0.5})
        };
        let mut all = Vec::new();
        let replies = [reply(1, "a", 1), reply(2, "a", 10), reply(3, "b", 100), reply(4, "a", 1000), reply(5, "a", 7)];
        add_up(&mut all, &replies, 2, 5);
        let sums: Vec<_> = all.iter().map(|entry| (&*entry.model.id, entry.tokens.input, entry.cost)).collect();
        assert_eq!(sums, [("a", 1010, Some(1.0)), ("b", 100, Some(0.5))]);
    }

    #[test]
    fn a_subscriptions_use_costs_what_it_would_have_cost_or_is_unknown() {
        let entry = |id: &str| Spent {
            model: ModelChoice { provider: CLAUDE.into(), id: id.into(), effort: None },
            tokens: Tokens { input: 1_000_000, output: 500_000, reasoning: 500_000, ..Tokens::default() },
            cost: Some(0.0),
            subscription: true,
        };
        let mut all = [entry("known"), entry("new")];
        let cost = json!({"input": 3, "output": 15});
        price(&mut all, &json!({"anthropic": {"models": {"known": {"cost": cost}}}}));
        assert_eq!((all[0].cost, all[1].cost), (Some(18.0), None));
        let oauth = json!([{"id": "openai", "connections": [{"type": "credential", "method": "oauth"}]}]);
        let key = json!([{"id": "openai", "connections": [{"type": "credential", "method": "key"}]}]);
        assert!(is_subscription("openai", &oauth) && !is_subscription("openai", &key));
        assert!(!is_subscription("other", &oauth));
    }

    #[test]
    fn a_model_is_new_when_its_provider_was_there_without_it() {
        let list = |all: &[(&str, &str)]| {
            json!(all.iter().map(|(provider, id)| json!({"providerID": provider, "id": id})).collect::<Vec<_>>())
        };
        let (new, kept) = new_models(&list(&[("p", "a")]), None).unwrap();
        assert!(new.is_empty(), "nothing is new the first time");
        let (new, kept) = new_models(&list(&[("p", "b"), ("q", "c")]), Some(&kept)).unwrap();
        assert_eq!(new.iter().map(|model| &*model.id).collect::<Vec<_>>(), ["b"]);
        let (new, _) = new_models(&list(&[("p", "a"), ("p", "b"), ("q", "c")]), Some(&kept)).unwrap();
        assert!(new.is_empty(), "one that was away for a while is back");
        assert!(new_models(&list(&[]), Some("broken")).is_err());
    }

    #[test]
    fn a_version_is_found_among_other_words() {
        assert_eq!(number("2.1.358 (Claude Code)").as_deref(), Some("2.1.358"));
        assert_eq!(number("codex-cli 0.180.0").as_deref(), Some("0.180.0"));
        assert_eq!(number("Update available"), None);
    }
}
