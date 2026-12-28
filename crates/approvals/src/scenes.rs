use super::*;
use host::{Place, Stage};
use look::Look;
use rune::{Cx, spacer};
use types::recordings::{self, LIGHTHOUSE_COORDINATOR, Told};
use types::{Approval, Catalog, Model, Provider, QuestionKind, Questions, Session};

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
    vec![
        scene("approvals/approval", "A tool that asks before it runs", (760.0, 280.0), approval),
        scene("approvals/approval-narrow", "The same in a narrow column", (320.0, 380.0), approval),
        scene("approvals/approval-long", "A script that doesn't fit says so", (760.0, 460.0), long),
        scene("approvals/approval-unknown", "What it would always cover isn't known", (760.0, 280.0), unknown),
        scene("approvals/approval-low", "In a low window what is above the buttons scrolls", (760.0, 240.0), low),
        scene("approvals/approval-lowest", "Or all of it, and the buttons come last", (320.0, 160.0), lowest),
        scene("approvals/question-one", "A question with one answer", (760.0, 300.0), one_answer),
        scene("approvals/question-several", "A question with several answers", (760.0, 300.0), several_answers),
        scene("approvals/questions-narrow", "Two questions at once in a narrow column", (320.0, 520.0), question),
        scene("approvals/questions-touch", "The same for a finger", (390.0, 700.0), touched),
        scene("approvals/two", "Two that wait at once, one of them a thread's", (760.0, 340.0), two),
        scene("approvals/used-up", "A used-up limit with three threads behind it", (760.0, 600.0), used_up),
        scene("approvals/used-up-each", "Each thread goes on in its own way", (760.0, 600.0), used_up_each),
        scene("approvals/used-up-narrow", "The same in a narrow column", (320.0, 680.0), used_up_each),
        // As a row of pictures, with scripts/appears.json: "Building a part" in crates/README.md.
        Scene::new("approvals/appears", "The button lets an approval come", (760.0, 300.0), quiet, draw_quiet),
    ]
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

fn approval(look: Look) -> Window {
    // OpenCode's adapter doesn't tell it yet, so the recording has none.
    approval_as(look, |approval| approval.always = vec!["ls *".into()])
}

fn unknown(look: Look) -> Window {
    approval_as(look, |approval| approval.always.clear())
}

fn long(look: Look) -> Window {
    approval_as(look, |approval| {
        let rooms = (1..=40).map(|room| format!("  cp plans/room-{room}.txt docs/rooms/{room}.txt"));
        let script: Vec<String> = ["set -e".into()].into_iter().chain(rooms).chain(["rm -r plans".into()]).collect();
        approval.resources = vec![script.join("\n")];
        approval.always = vec!["set *".into(), "cp *".into(), "rm *".into()];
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

fn touched(look: Look) -> Window {
    question(look.for_touch())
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

fn two(look: Look) -> Window {
    let mut stage = approval(look);
    stage.hear(Update::Session(Box::new(thread())));
    stage.hear(Update::Asked(of_thread()));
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
    ready(stage)
}

const LIMIT: &str = "used-up-claude-5 hours";

fn used_up_each(look: Look) -> Window {
    let mut drawn = host::draw(used_up(look), (760.0, 600.0), draw);
    drawn.state.part.grow_old();
    host::click(&mut drawn, &format!("for-{LIMIT}-ses_lamps"));
    host::click(&mut drawn, &format!("way-{LIMIT}-chatgpt/wide"));
    host::click(&mut drawn, &format!("for-{LIMIT}-ses_stairs"));
    host::click(&mut drawn, &format!("way-{LIMIT}-claude-api/large"));
    drawn.state
}

fn draw(s: &Window, _: &mut Cx<Window>) -> El {
    let Place::Session(session) = &s.place else { unreachable!("the scenes open one") };
    let foot = view(s, session, FOLDER);
    col().w_full().h_full().fill(s.look.chat).child(spacer()).children(foot)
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
    let foot = view(s, LIGHTHOUSE_COORDINATOR, FOLDER).unwrap_or_else(|| {
        let words = rune::text("The text box").font(text::BODY).color(s.look.muted);
        row().h(44.0).items_center().px(space::L).fill(s.look.raised).child(words)
    });
    let ask = row().padding(space::S).child(ask);
    col().w_full().h_full().fill(s.look.chat).child(ask).child(spacer()).child(foot)
}

#[cfg(test)]
mod tests;
