use super::*;
use host::{Place, Stage};
use look::Look;
use rune::{Cx, spacer};
use serde_json::{Value, json};
use types::recordings::{self, LIGHTHOUSE_COORDINATOR, Told};
use types::{
    Approval, Automation, Catalog, Change, ChangeKind, Model, Moved, Provider, QuestionKind, Questions, Runs, Session,
    Step,
};

type Window = Stage<State>;

const FOLDER: &str = "/work/lighthouse";
/// The conversation in [`recordings::usage`].
const HARBOR: &str = "ses_harbor";
/// A thread of the conversation in [`recordings::lighthouse`], made here.
const THREAD: &str = "ses_wind";

impl ApprovalsHost for Window {
    fn approvals(&self) -> &State {
        &self.part
    }
    fn approvals_mut(&mut self) -> &mut State {
        &mut self.part
    }
}

pub fn scenes() -> Vec<Scene> {
    let scene = |name, about, size, make| Scene::new(name, about, size, make, draw);
    let large = |name, about, size, make| Scene::new(name, about, size, make, draw_large);
    vec![
        scene("approvals/approval", "A tool that asks before it runs", (760.0, 420.0), approval),
        scene("approvals/approval-narrow", "The same in a narrow column", (320.0, 470.0), approval),
        scene("approvals/approval-long", "A script that doesn't fit says so", (760.0, 460.0), long),
        scene("approvals/approval-missing", "The whole call didn't load", (760.0, 300.0), missing),
        scene("approvals/approval-elsewhere", "It runs in another folder than the thread's", (760.0, 300.0), elsewhere),
        scene("approvals/approval-changed", "What will run isn't what the call says", (760.0, 360.0), changed),
        scene("approvals/approval-unsure", "The app can't tell what of it will run", (760.0, 380.0), unsure),
        scene("approvals/approval-anew", "It changed while it stood there", (760.0, 380.0), anew),
        scene("approvals/approval-file", "What a file would become", (760.0, 420.0), file),
        scene("approvals/approval-cut", "A change so large that only its beginning is there", (760.0, 520.0), cut),
        scene("approvals/approval-cut-narrow", "The same in a narrow column", (320.0, 620.0), cut),
        scene("approvals/approval-moved", "A file moves over another, and only blanks change", (760.0, 500.0), moved),
        scene("approvals/approval-outdated", "A file was changed after the agent asked", (760.0, 520.0), outdated),
        scene("approvals/approval-outdated-narrow", "The same in a narrow column", (320.0, 640.0), outdated),
        large("approvals/approval-long-large", "On a phone, with letters 1.6 times as large", (375.0, 900.0), long),
        large("approvals/approval-cut-large", "The same for a change that is there in part", (375.0, 1100.0), cut),
        large("approvals/automation-large", "The same for something that runs by itself", (375.0, 1100.0), automation),
        large("approvals/used-up-large", "The same for a used-up limit", (375.0, 1300.0), used_up_each),
        scene("approvals/automation", "Something that runs by itself from then on", (760.0, 340.0), automation),
        scene("approvals/approval-low", "In a low window what is above the buttons scrolls", (760.0, 240.0), low),
        scene("approvals/approval-lowest", "Or all of it, and the buttons come last", (320.0, 160.0), lowest),
        scene("approvals/question-one", "A question with one answer", (760.0, 350.0), one_answer),
        scene("approvals/question-several", "A question with several answers", (760.0, 350.0), several_answers),
        scene("approvals/questions-narrow", "Two questions at once in a narrow column", (320.0, 520.0), question),
        scene("approvals/questions-touch", "The same for a finger", (390.0, 700.0), touched),
        scene("approvals/approval-touch", "An approval for a finger", (390.0, 420.0), touched_approval),
        scene("approvals/held", "One that a duel holds back for a moment", (760.0, 200.0), held),
        scene("approvals/held-long", "The same when that lasts too long", (760.0, 260.0), held_long),
        scene("approvals/two", "Two that wait at once", (760.0, 420.0), two),
        scene("approvals/thread", "A thread waits, and one can go on writing", (760.0, 200.0), of_a_thread),
        scene("approvals/thread-opened", "What it asks, after a click on its line", (760.0, 440.0), of_a_thread_opened),
        scene("approvals/threads-narrow", "Several in a narrow column", (320.0, 200.0), of_threads),
        large("approvals/threads-large", "The same with letters 1.6 times as large", (375.0, 300.0), of_threads),
        scene("approvals/used-up", "A used-up limit with three threads behind it", (760.0, 600.0), used_up),
        scene("approvals/used-up-here", "It stopped the open conversation", (760.0, 520.0), used_up_here),
        scene("approvals/used-up-reset", "It has reset since", (760.0, 520.0), used_up_reset),
        scene("approvals/used-up-each", "Each thread goes on in its own way", (760.0, 600.0), used_up_each),
        scene("approvals/used-up-narrow", "The same in a narrow column", (320.0, 680.0), used_up_each),
        // As a row of pictures, with scripts/appears.json: "Building a part" in crates/README.md.
        Scene::new("approvals/appears", "The button lets an approval come", (760.0, 320.0), quiet, draw_quiet),
    ]
}

/// What the window does before each frame.
fn poll(stage: &mut Window, tx: &mut Tx) -> bool {
    let sessions = match &stage.place {
        Place::Session(session) => vec![(session.clone(), FOLDER.to_owned())],
        _ => Vec::new(),
    };
    let focused = stage.part.front.is_some();
    crate::poll(stage, OnScreen { sessions, focused }, tx).changed
}

/// As the window has it when it draws.
fn ready(mut stage: Window) -> Window {
    poll(&mut stage, &mut Tx::default());
    stage
}

/// The recording up to the first request that `wanted` accepts, as `change` leaves it.
fn until(look: Look, wanted: fn(&Ask) -> bool, change: impl Fn(&mut Ask)) -> Window {
    let mut all = recordings::lighthouse();
    let asked = |told: &Told| matches!(&told.update, Update::Asked(request) if wanted(&request.ask));
    let at = all.iter().position(asked).expect("the recording has one of each");
    let Update::Asked(request) = &mut all[at].update else { unreachable!("just found") };
    change(&mut request.ask);
    let (id, session) = (request.id.clone(), request.session.clone().expect("asked in a conversation"));
    let mut stage = Stage::new(State::default(), look, &all[..=at], Place::Session(session));
    // Everything before it was answered.
    let before: Vec<String> = stage.store.requests().iter().map(|r| r.id.clone()).filter(|r| *r != id).collect();
    before.into_iter().for_each(|id| stage.hear(Update::Answered(id)));
    ready(stage)
}

fn approval_as(look: Look, change: impl Fn(&mut Approval)) -> Window {
    until(
        look,
        |ask| matches!(ask, Ask::Approval(_)),
        |ask| {
            let Ask::Approval(approval) = ask else { unreachable!("asked for") };
            change(approval);
        },
    )
}

/// The call of a shell, as the adapter tells it.
fn shell(approval: &mut Approval, input: Value) {
    let step = Step { id: "call_1".into(), tool: "shell".into(), input, ..Step::default() };
    (approval.step, approval.folder) = (Some(Box::new(step)), Some(FOLDER.into()));
}

fn approval(look: Look) -> Window {
    // The recording is older than these fields.
    approval_as(look, |approval| {
        shell(approval, json!({"command": "ls docs"}));
        approval.always = vec!["ls *".into()];
    })
}

fn missing(look: Look) -> Window {
    approval_as(look, |approval| {
        (approval.step, approval.folder) = (None, None);
        approval.always = vec!["ls *".into()];
    })
}

fn long(look: Look) -> Window {
    approval_as(look, |approval| {
        let rooms = (1..=40).map(|room| format!("  cp plans/room-{room}.txt docs/rooms/{room}.txt"));
        let script: Vec<String> = ["set -e".into()].into_iter().chain(rooms).chain(["rm -r plans".into()]).collect();
        shell(approval, json!({"command": script.join("\n")}));
        approval.resources = script.iter().map(|line| line.trim().to_owned()).collect();
        approval.always = vec!["set *".into(), "cp *".into(), "rm *".into()];
    })
}

/// The harness names only the last command of it.
fn elsewhere(look: Look) -> Window {
    approval_as(look, |approval| {
        shell(
            approval,
            json!({"command": "cd drafts && ls | wc -l && rm -rf *", "workdir": "docs", "description": "Clean up the drafts"}),
        );
        approval.folder = Some("/work/lighthouse/docs".into());
        approval.resources = vec!["rm -rf *".into()];
        approval.can_always = false;
    })
}

/// Another plugin changed the command after the model wrote it.
fn changed(look: Look) -> Window {
    approval_as(look, |approval| {
        shell(approval, json!({"command": "ls docs"}));
        approval.resources = vec!["rm -rf docs".into()];
        approval.always = vec!["rm *".into()];
    })
}

/// The harness takes backslashes away inside backticks, so its words aren't in the line.
fn unsure(look: Look) -> Window {
    approval_as(look, |approval| {
        let command = "echo `echo \\`rm -r docs\\``";
        shell(approval, json!({"command": command}));
        approval.resources = vec![command.into(), "echo `rm -r docs`".into(), "rm -r docs".into()];
        approval.always = vec!["echo *".into(), "rm *".into()];
    })
}

/// First only what the harness makes of it was known, and then the whole call.
fn anew(look: Look) -> Window {
    let mut stage = missing(look);
    let whole = approval(look).store.requests()[0].clone();
    stage.hear(Update::Answered(whole.id.clone()));
    stage.hear(Update::Asked(whole));
    ready(stage)
}

fn file(look: Look) -> Window {
    approval_as(look, |approval| {
        let patch = "Index: docs/guide.md\n=====\n--- docs/guide.md\n+++ docs/guide.md\n@@ -1,2 +1,2 @@\n # The first room\n-Bring a lamp.\n+Bring a small lamp.\n";
        let change = Change {
            path: "docs/guide.md".into(),
            change: ChangeKind::Modified,
            added: 1,
            removed: 1,
            patch: Some(patch.into()),
        };
        let input = json!({"path": "docs/guide.md", "oldString": "a lamp", "newString": "a small lamp"});
        // OpenCode asks for "edit" whatever the tool is called.
        let step = Step { tool: "write".into(), input, changes: vec![change], ..Step::default() };
        *approval = Approval {
            action: "edit".into(),
            resources: vec!["docs/guide.md".into()],
            can_always: true,
            always: vec!["*".into()],
            step: Some(Box::new(step)),
            ..Approval::default()
        };
    })
}

/// The person allowed it, and the harness found that somebody had changed the file.
fn outdated(look: Look) -> Window {
    let mut stage = file(look);
    refuse(&mut stage, &["docs/guide.md"]);
    stage
}

/// The answer to the first request comes back, because `files` were changed.
fn refuse(stage: &mut Window, files: &[&str]) {
    let request = stage.store.requests()[0].id.clone();
    let files = files.iter().map(|file| (*file).to_owned()).collect();
    let (why, ticket) = ("docs/guide.md was changed since the agent asked.".into(), Ticket(u64::MAX));
    // It says first that no answer got through.
    crate::hear(stage, &Update::Answering { request: request.clone(), sent: false }, &mut Tx::default());
    stage.part.sent.insert(ticket, Sent { request, typed: None, failed: true });
    crate::hear(stage, &Update::Refused { ticket, why: Refusal::Outdated { why, files } }, &mut Tx::default());
    poll(stage, &mut Tx::default());
    stage.part.shown_for(TOO_SOON);
}

/// OpenCode's `patch` names only the new path, and leaves out the indentation that all lines share.
fn moved(look: Look) -> Window {
    approval_as(look, |approval| {
        let old = "/work/lighthouse/docs/guide.py";
        let change = Change {
            path: "docs/rooms/guide.py".into(),
            change: ChangeKind::Modified,
            added: 1,
            removed: 1,
            patch: Some(format!("--- {old}\n+++ {old}\n@@ -7,2 +7,2 @@\n if lamp:\n-    light()\n+    light()  \n")),
        };
        let written = "*** Begin Patch\n*** Update File: docs/guide.py\n*** Move to: docs/rooms/guide.py\n@@\n     if lamp:\n-        light()\n+        light()  \n*** End Patch";
        approval.action = "edit".into();
        approval.resources = vec!["docs/guide.py".into(), "docs/rooms/guide.py".into()];
        approval.always = vec!["*".into()];
        approval.moves = vec![Moved { from: "docs/guide.py".into(), to: "docs/rooms/guide.py".into() }];
        approval.replaces = vec!["docs/rooms/guide.py".into()];
        let input = json!({"patchText": written});
        approval.step = Some(Box::new(Step { tool: "patch".into(), input, changes: vec![change], ..Step::default() }));
    })
}

fn cut(look: Look) -> Window {
    approval_as(look, |approval| {
        let lines: String = (1..5000).map(|at| format!("+{at}. Bring a lamp to room {at}.\n")).collect();
        let change = Change {
            path: "docs/rooms.md".into(),
            change: ChangeKind::Modified,
            added: 41_000,
            removed: 12,
            patch: Some(format!("--- docs/rooms.md\n+++ docs/rooms.md\n@@ -1,12 +1,41000 @@\n{lines}")),
        };
        approval.action = "edit".into();
        approval.resources = vec!["docs/rooms.md".into()];
        approval.always = vec!["*".into()];
        approval.cut = vec!["docs/rooms.md".into()];
        let step = Step { tool: "edit".into(), changes: vec![change], ..Step::default() };
        approval.step = Some(Box::new(step));
    })
}

fn automation(look: Look) -> Window {
    approval_as(look, |approval| {
        approval.automation = Some(Automation {
            name: "Lamp check".into(),
            when: Some("Every minute".into()),
            unattended: true,
            runs: Some(Runs::Command("./check-lamps.sh >> lamps.log".into())),
        });
        shell(approval, json!({"name": "Lamp check"}));
        approval.resources = vec!["./check-lamps.sh".into()];
        approval.can_always = false;
    })
}

/// `stage` after it was laid out in a window of this size.
fn laid_out(stage: Window, size: (f32, f32)) -> Window {
    let mut drawn = host::draw(stage, size, draw);
    for _ in 0..4 {
        drawn.update(|s, tx| {
            poll(s, tx);
        });
        drawn.frame(1.0 / 60.0);
    }
    drawn.state
}

fn low(look: Look) -> Window {
    laid_out(long(look), (760.0, 240.0))
}

fn lowest(look: Look) -> Window {
    laid_out(approval(look), (320.0, 160.0))
}

fn questions_as(look: Look, change: impl Fn(&mut Questions)) -> Window {
    until(
        look,
        |ask| matches!(ask, Ask::Questions(_)),
        |ask| {
            let Ask::Questions(questions) = ask else { unreachable!("asked for") };
            change(questions);
        },
    )
}

fn question(look: Look) -> Window {
    questions_as(look, |_| {})
}

fn held(look: Look) -> Window {
    questions_as(look, |all| *all = Questions { title: types::blind::HELD.into(), questions: Vec::new() })
}

fn held_long(look: Look) -> Window {
    let mut stage = held(look);
    let id = stage.store.requests()[0].id.clone();
    let since = stage.part.now().checked_sub(crate::LASTS).expect("the clock is older than that");
    stage.part.held.insert(id, since);
    stage
}

fn touched(look: Look) -> Window {
    question(look.for_touch())
}

/// An approval on a phone, where nobody sees a hint on a button.
fn touched_approval(look: Look) -> Window {
    approval(look.for_touch())
}

/// Those of one kind, with the first option picked.
fn only(look: Look, kind: QuestionKind) -> Window {
    let mut stage = questions_as(look, |all| all.questions.retain(|question| question.kind == kind));
    let request = stage.store.requests()[0].clone();
    let Ask::Questions(questions) = &request.ask else { unreachable!("asked for") };
    let question = &questions.questions[0];
    let given = stage.part.choice(&request.id, &question.key).expect("made ready");
    question
        .options
        .iter()
        .take(if kind == QuestionKind::Many { 2 } else { 1 })
        .for_each(|o| given.pick(kind, &o.value));
    stage
}

fn one_answer(look: Look) -> Window {
    only(look, QuestionKind::Text)
}

fn several_answers(look: Look) -> Window {
    only(look, QuestionKind::Many)
}

/// An approval that a thread waits for.
fn of_thread() -> Request {
    Request { id: "per_thread".into(), session: Some(THREAD.into()), ..recordings::approval() }
}

fn thread() -> Session {
    Session {
        id: THREAD.into(),
        parent: Some(LIGHTHOUSE_COORDINATOR.into()),
        title: "measure-the-wind".into(),
        directory: "/work/lighthouse-wind".into(),
        ..Session::default()
    }
}

/// The conversation itself asks for another thing.
fn second() -> Request {
    Request { id: "per_next".into(), session: Some(LIGHTHOUSE_COORDINATOR.into()), ..recordings::approval() }
}

fn two(look: Look) -> Window {
    let mut stage = approval(look);
    stage.hear(Update::Asked(second()));
    ready(stage)
}

/// A thread waits, and one can write to its conversation all the same.
fn of_a_thread(look: Look) -> Window {
    let mut stage = quiet(look);
    stage.hear(Update::Session(Box::new(thread())));
    stage.hear(Update::Asked(of_thread()));
    ready(stage)
}

fn opened(mut stage: Window, session: &str, whose: &str) -> Window {
    stage.part.opened.insert(session.into(), whose.into());
    ready(stage)
}

fn of_a_thread_opened(look: Look) -> Window {
    opened(of_a_thread(look), LIGHTHOUSE_COORDINATOR, THREAD)
}

/// Two threads wait, one of them for two answers.
fn of_threads(look: Look) -> Window {
    let mut stage = of_a_thread(look);
    let other =
        Session { id: "ses_other".into(), title: "Paint the railing in the color of the pier".into(), ..thread() };
    stage.hear(Update::Session(Box::new(other)));
    for (id, session) in [("per_more", THREAD), ("per_other", "ses_other")] {
        stage.hear(Update::Asked(Request { id: id.into(), session: Some(session.into()), ..of_thread() }));
    }
    ready(stage)
}

fn models() -> Catalog {
    let provider = |id: &str, name: &str, subscription| Provider {
        id: id.into(),
        name: name.into(),
        signed_in: true,
        subscription,
    };
    let model = |provider: &str, provider_name: &str, id: &str, name: &str, efforts: &[&str]| Model {
        provider: provider.into(),
        provider_name: provider_name.into(),
        id: id.into(),
        name: name.into(),
        efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
        holds: None,
    };
    Catalog {
        providers: vec![
            provider("claude", "Claude Max", true),
            provider("claude-api", "Claude API", false),
            provider("chatgpt", "ChatGPT Pro", true),
        ],
        models: vec![
            model("claude", "Claude Max", "large", "Large", &["low", "high"]),
            model("claude-api", "Claude API", "large", "Large", &["low", "high"]),
            model("chatgpt", "ChatGPT Pro", "wide", "Wide", &["low"]),
        ],
        ..Catalog::default()
    }
}

fn used_up(look: Look) -> Window {
    let mut stage = Stage::new(State::default(), look, &recordings::usage(), Place::Session(HARBOR.into()));
    stage.hear(Update::Catalog { directory: FOLDER.into(), catalog: Ok(models()) });
    opened(ready(stage), HARBOR, LIMIT)
}

/// It stopped the conversation that is open, and there are many models to go on with.
fn used_up_here(look: Look) -> Window {
    let mut stage = used_up(look);
    let mut catalog = models();
    let more = ["Broad", "Tall", "Deep"].map(|name| Model {
        id: name.to_lowercase(),
        name: name.into(),
        ..catalog.models[2].clone()
    });
    catalog.models.extend(more);
    let mut stopped: Vec<Session> =
        stage.store.used_up()[0].sessions.iter().map(|session| (*session).clone()).collect();
    let here = stopped.remove(0);
    for session in stopped {
        stage.hear(Update::Session(Box::new(Session { halted: None, ..session })));
    }
    stage.hear(Update::Catalog { directory: here.directory.clone(), catalog: Ok(catalog) });
    stage.place = Place::Session(here.id);
    ready(stage)
}

fn used_up_reset(look: Look) -> Window {
    let mut stage = used_up_here(look);
    stage.now = stage.store.used_up()[0].used_up.renews.expect("a time") + 60 * 60 * 1000;
    ready(stage)
}

const LIMIT: &str = "used-up-claude-5 hours";

fn used_up_each(look: Look) -> Window {
    let mut drawn = host::draw(used_up(look), (760.0, 600.0), draw);
    drawn.state.part.shown_for(TOO_SOON);
    host::click(&mut drawn, &format!("for-{LIMIT}-ses_lamps"));
    host::click(&mut drawn, &format!("way-{LIMIT}-chatgpt/wide"));
    host::click(&mut drawn, &format!("for-{LIMIT}-ses_stairs"));
    host::click(&mut drawn, &format!("way-{LIMIT}-claude-api/large"));
    drawn.state
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let Place::Session(session) = &s.place else { unreachable!("the scenes open one") };
    let foot = view(s, session, FOLDER).unwrap_or_else(|| text_box(&s.look));
    let foot = col().w_full().min_h(0.0).shrink().instant_changes().children(threads(s, session, FOLDER)).child(foot);
    col().w_full().h_full().fill(s.look.chat).child(spacer()).child(foot)
}

/// Stands for the real one.
fn text_box(look: &Look) -> El {
    let words = rune::text("The text box").font(text::BODY).color(look.muted);
    row().key("text-box").h(44.0).w_full().shrink_by(0.0).items_center().px(space::L).fill(look.raised).child(words)
}

/// As the phone's app draws it for somebody who reads large letters: all of it is larger.
fn draw_large(s: &Window, cx: &mut Cx<Window>) -> El {
    cx.zoom(1.6);
    draw(s, cx)
}

/// Nothing waits yet.
fn quiet(look: Look) -> Window {
    let mut stage = approval(look);
    let request = stage.store.requests()[0].id.clone();
    stage.hear(Update::Answered(request));
    ready(stage)
}

fn draw_quiet(s: &Window, _: &mut Cx<Window>) -> El {
    let ask = look::button(&s.look, "ask", "An agent asks").on_press(|s: &mut Window, tx: &mut Tx| {
        s.hear(Update::Asked(recordings::approval()));
        poll(s, tx);
    });
    let foot = view(s, LIGHTHOUSE_COORDINATOR, FOLDER).unwrap_or_else(|| text_box(&s.look));
    let ask = row().padding(space::S).child(ask);
    col().w_full().h_full().fill(s.look.chat).child(ask).child(spacer()).child(foot)
}

#[cfg(test)]
mod tests;
