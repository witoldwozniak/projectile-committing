//! Questions of an agent. All of one request stand below each other, so picking an answer never puts another question under
//! the pointer. Nothing is sent before the button is pressed.

use look::{badge, corner, size, space, text};
use rune::{El, TextEdit, Tx, col, row, text_input};
use serde_json::{Map, Value};
use types::{Answer, Question, QuestionKind, Questions, Request};

use crate::card::{self, Card, Pick};
use crate::{ApprovalsHost, asks, give, usable};

/// How tall the questions get before they scroll.
const QUESTIONS: f32 = 450.0;

/// What stands in the card of a request that a duel holds back, and what stands there when that lasts.
const HELD: &str = "Hidden for a moment, because it could give away which model this is in your duel.";
const LASTS: &str = "This takes longer than it should. You can wait, or reject it without having seen it.";

/// What was picked and written for the questions of a request. Nobody has it yet.
#[derive(Default)]
pub struct Given {
    /// Who asked.
    pub session: Option<String>,
    /// In the order of the questions: the [`Question::key`], what the question is called, and the choice.
    choices: Vec<(String, String, Choice)>,
}

impl Given {
    pub fn new(session: Option<String>, questions: &Questions) -> Given {
        let choice = |question: &Question| (question.key.clone(), name(question).to_owned(), Choice::default());
        Given { session, choices: questions.questions.iter().map(choice).collect() }
    }

    pub fn is_for(&self, questions: &Questions) -> bool {
        self.choices.iter().map(|(key, ..)| key).eq(questions.questions.iter().map(|question| &question.key))
    }

    /// Takes what was picked and typed for the questions that are still there.
    pub fn take_over(&mut self, old: Given) {
        for (key, _, choice) in old.choices {
            if let Some(new) = self.choice_mut(&key) {
                *new = choice;
            }
        }
    }

    /// What is written in the fields, by the question.
    pub fn written(&self) -> impl Iterator<Item = (&str, &str)> {
        self.choices.iter().map(|(key, _, choice)| (&**key, &*choice.own.text))
    }

    /// Puts words that an earlier window left into the field of `question`, if there is one.
    pub fn write(&mut self, question: &Question, words: &str) {
        let choice = self.choice_mut(&question.key).filter(|_| writes(question));
        choice.into_iter().for_each(|choice| {
            choice.own = TextEdit::new(words);
            choice.write(question.kind);
        });
    }

    fn choice(&self, question: &str) -> Option<&Choice> {
        self.choices.iter().find(|(key, ..)| key == question).map(|(.., choice)| choice)
    }

    pub fn choice_mut(&mut self, question: &str) -> Option<&mut Choice> {
        self.choices.iter_mut().find(|(key, ..)| key == question).map(|(.., choice)| choice)
    }

    pub fn unfocus(&mut self, which: impl Fn(&str) -> bool) {
        let choices = self.choices.iter_mut().filter(|(key, ..)| which(key));
        choices.for_each(|(.., choice)| choice.own.focused = false);
    }

    /// All that was typed, with the names of the questions when there are several.
    pub fn typed(&self) -> Option<String> {
        let typed = self.choices.iter().map(|(_, name, choice)| (name, choice.own.text.trim()));
        let typed: Vec<_> = typed.filter(|(_, own)| !own.is_empty()).collect();
        let several = self.choices.len() > 1;
        let line = |(name, own): (&String, &str)| if several { format!("{name}: {own}") } else { own.to_owned() };
        (!typed.is_empty()).then(|| typed.into_iter().map(line).collect::<Vec<_>>().join("\n"))
    }
}

#[derive(Default)]
pub struct Choice {
    /// The [`types::Choice::value`]s.
    picks: Vec<String>,
    own: TextEdit,
    /// Whether what stands in the field counts. Picking another answer lets it stand there unused.
    own_counts: bool,
}

/// What somebody can write when they refuse something, as a question of its own: so it is kept, moved and given back like any
/// other answer.
pub fn instead() -> Questions {
    let question = Question {
        key: INSTEAD.into(),
        title: String::new(),
        text: SAYS_INSTEAD.into(),
        kind: QuestionKind::Text,
        options: Vec::new(),
        own_answer: true,
        required: false,
        fewest: None,
        most: None,
    };
    Questions { title: String::new(), questions: vec![question] }
}

pub const INSTEAD: &str = "instead";
const SAYS_INSTEAD: &str = "Tell the agent what to do instead";

/// The field for that, and what stands in it.
pub fn instead_field<H: ApprovalsHost>(s: &H, id: &str, live: bool) -> (Option<El>, Option<String>) {
    let given = s.approvals().given.get(id).and_then(|given| given.choice(INSTEAD));
    let all = instead();
    let field = given.map(|given| field(s, id, &all.questions[0], given, SAYS_INSTEAD, live));
    (field, given.and_then(Choice::own).map(str::to_owned))
}

/// The key of a field for an answer in one's own words begins like this.
const OWN: &str = "own-";

pub fn field_key(request: &str, question: &str) -> String {
    format!("{OWN}{request}-{question}")
}

/// The key of the field for an answer in one's own words that Rune's path `path` leads into.
pub fn field_at(path: &str) -> Option<String> {
    let part = path.split('/').map(|part| part.trim_start_matches("#!")).find(|part| part.starts_with(OWN))?;
    Some(part.replace("%2F", "/").replace("%25", "%"))
}

/// Whether the person can write an answer.
fn writes(question: &Question) -> bool {
    match question.kind {
        QuestionKind::Number => true,
        QuestionKind::YesNo => false,
        QuestionKind::Text | QuestionKind::Many => question.own_answer || question.options.is_empty(),
    }
}

impl Choice {
    fn own(&self) -> Option<&str> {
        Some(self.own.text.trim()).filter(|own| self.own_counts && !own.is_empty())
    }

    pub fn pick(&mut self, question: QuestionKind, value: &str) {
        let had = self.picks.iter().position(|pick| pick == value);
        if question != QuestionKind::Many {
            self.picks.clear();
            self.own_counts = false;
        }
        match had {
            Some(at) if question == QuestionKind::Many => drop(self.picks.remove(at)),
            // A second click takes it back.
            Some(_) => {}
            None => self.picks.push(value.to_owned()),
        }
    }

    #[cfg(test)]
    pub fn write_for_test(&mut self, words: &str) {
        self.own = TextEdit::new(words);
        self.write(QuestionKind::Many);
    }

    /// A key for the field that isn't drawn now.
    pub fn key(&mut self, ev: &rune::KeyEvent, question: QuestionKind) {
        drop(self.own.key(ev, None));
        self.write(question);
    }

    fn write(&mut self, question: QuestionKind) {
        self.own_counts = !self.own.text.trim().is_empty();
        if self.own_counts && question != QuestionKind::Many {
            self.picks.clear();
        }
    }

    /// The answer. `Ok(None)`: there is none yet. `Err`: what is wrong with it.
    fn answer(&self, question: &Question) -> Result<Option<Value>, String> {
        let own = self.own().map(str::to_owned);
        match question.kind {
            QuestionKind::Text => Ok(own.or_else(|| self.picks.first().cloned()).map(Value::from)),
            QuestionKind::YesNo => Ok(self.picks.first().map(|pick| Value::Bool(pick == YES))),
            QuestionKind::Number => match own.map(|own| own.parse::<f64>().ok().filter(|number| number.is_finite())) {
                None => Ok(None),
                Some(Some(number)) => Ok(Some(Value::from(number))),
                Some(None) => Err("needs a number".into()),
            },
            QuestionKind::Many => {
                let all: Vec<String> = self.picks.iter().cloned().chain(own).collect();
                match (all.len(), question.fewest, question.most) {
                    (0, ..) => Ok(None),
                    (count, Some(fewest), _) if count < fewest => Err(format!("needs {fewest} answers at least")),
                    (count, _, Some(most)) if count > most => Err(format!("takes {most} answers at most")),
                    _ => Ok(Some(Value::from(all))),
                }
            }
        }
    }
}

const YES: &str = "yes";

fn name(question: &Question) -> &str {
    if question.title.is_empty() { &question.text } else { &question.title }
}

/// The answers to send. `Err` says what is missing.
fn answers(questions: &Questions, given: Option<&Given>) -> Result<Map<String, Value>, String> {
    let mut answers = Map::new();
    for question in &questions.questions {
        let answer =
            given.and_then(|given| given.choice(&question.key)).map_or(Ok(None), |given| given.answer(question));
        match answer.map_err(|wrong| format!("“{}” {wrong}", name(question)))? {
            Some(answer) => drop(answers.insert(question.key.clone(), answer)),
            None if question.required => return Err(format!("“{}” needs an answer", name(question))),
            None => {}
        }
    }
    if answers.is_empty() { Err("Nothing is answered yet".into()) } else { Ok(answers) }
}

pub fn view<H: ApprovalsHost>(s: &H, session: &str, request: &Request, questions: &Questions) -> El {
    let look = s.look();
    let id = &*request.id;
    let live = usable(s, session, id);
    let given = s.approvals().given.get(id);
    let answers = answers(questions, given);
    let count = questions.questions.len();

    let mut card = Card::new(s, session, id);
    if let Some(no) = types::blind::held(request) {
        // Not a word of OpenCode's own app, which would show the model.
        card.head(s, asks(s, session, request, "asks for something", None));
        card.add(card::words(look, HELD));
        if !s.approvals().lasts(id) {
            return card.view::<H>(Vec::new());
        }
        card.add(card::words(look, LASTS));
        let (place, request) = (session.to_owned(), id.to_owned());
        let refuse = move |s: &mut H, tx: &mut Tx| give(s, &place, &request, no.clone(), tx);
        return card.view::<H>(vec![card::button(look, format!("refuse-{id}"), "Reject", live.then_some(refuse))]);
    }
    let verb = if count == 1 { "asks a question" } else { "asks questions" };
    card.head(s, asks(s, session, request, verb, None));
    if count == 0 {
        card.add(card::words(
            look,
            "It asks something that this app can't show. Stop the agent and tell it what to do instead.",
        ));
    } else {
        let all = questions.questions.iter().map(|question| one(s, id, question, given, live));
        let all = col().w_full().shrink_by(0.0).gap(space::L).children(all);
        let about = if count == 1 { "1 question in all".into() } else { format!("{count} questions in all") };
        card.long(s, "questions", QUESTIONS, &about, all);
        let says = match &answers {
            Ok(answers) if answers.len() < count => format!("{} of {count} questions are answered", answers.len()),
            Ok(_) => "Everything is answered".into(),
            Err(missing) => missing.clone(),
        };
        card.add(card::note(look, says).shrink_by(0.0));
    }

    let answer = |answer: Answer| {
        let (place, request) = (session.to_owned(), id.to_owned());
        move |s: &mut H, tx: &mut Tx| give(s, &place, &request, answer.clone(), tx)
    };
    let mut buttons =
        vec![card::button(look, format!("dismiss-{id}"), "Don't answer", live.then(|| answer(Answer::Dismiss)))];
    if count > 0 {
        let send = answers.ok().filter(|_| live).map(|answers| answer(Answer::Answers(Value::Object(answers))));
        buttons.push(card::main(look, card::button(look, format!("send-{id}"), "Send answer", send)));
    }
    card.view::<H>(buttons)
}

/// How many answers a question takes, when that isn't plain.
fn how_many(question: &Question) -> Option<String> {
    let many = question.kind == QuestionKind::Many;
    let says = match (question.fewest, question.most) {
        _ if !many => return question.required.then(|| "Needs an answer".to_owned()),
        (Some(fewest), Some(most)) if fewest == most => format!("Pick {fewest}"),
        (Some(fewest), Some(most)) => format!("Pick {fewest} to {most}"),
        (Some(fewest), None) if fewest > 1 => format!("Pick {fewest} or more"),
        (_, Some(most)) => format!("Pick up to {most}"),
        _ => "Pick one or more".to_owned(),
    };
    Some(if question.required { format!("{says}. Needs an answer") } else { says })
}

fn one<H: ApprovalsHost>(s: &H, id: &str, question: &Question, given: Option<&Given>, live: bool) -> El {
    let look = s.look();
    let given = given.and_then(|given| given.choice(&question.key));
    let kind = question.kind;
    let title = (!question.title.is_empty() && !question.text.is_empty()).then(|| badge(look, &question.title));
    let how_many = how_many(question).map(|says| card::note(look, says));
    let above = title.is_some() || how_many.is_some();
    let above = above.then(|| row().items_center().flex_wrap().gap(space::S).children(title).children(how_many));
    let asked = if question.text.is_empty() { &question.title } else { &question.text };

    let yes_no = [(YES, "Yes", ""), ("no", "No", "")];
    let options: Vec<(&str, &str, &str)> = match kind {
        QuestionKind::YesNo => yes_no.into(),
        _ => question.options.iter().map(|o| (&*o.value, &*o.label, &*o.description)).collect(),
    };
    let options = options.into_iter().map(|(value, label, about)| {
        let (request, asked, picked) = (id.to_owned(), question.key.clone(), value.to_owned());
        let press = move |s: &mut H, _: &mut Tx| {
            if let Some(given) = s.approvals_mut().choice(&request, &asked) {
                given.pick(kind, &picked);
            }
        };
        let on = given.is_some_and(|given| given.picks.iter().any(|pick| pick == value));
        let key = format!("pick-{id}-{}-{value}", question.key);
        Pick { key, label, about, on, square: kind == QuestionKind::Many }.view(look, live.then_some(press))
    });
    let options: Vec<El> = options.collect();
    let field = given.filter(|_| writes(question)).map(|given| {
        let says = match kind {
            QuestionKind::Number => "A number",
            _ if options.is_empty() => "Your answer",
            _ => "Or your own answer",
        };
        field(s, id, question, given, says, live)
    });
    col()
        .w_full()
        .shrink_by(0.0)
        .gap(space::XS)
        .children(above)
        .child(card::words(look, asked).font(text::NAME))
        .child(col().w_full().gap(2.0).children(options))
        .children(field)
}

fn field<H: ApprovalsHost>(s: &H, id: &str, question: &Question, given: &Choice, says: &str, live: bool) -> El {
    let look = s.look();
    let (request, asked, kind) = (id.to_owned(), question.key.clone(), question.kind);
    let (written, key) = ((request.clone(), asked.clone()), field_key(id, &question.key));
    let field = key.clone();
    let input = text_input(&given.own, text::BODY)
        .key(key)
        .label(if says == name(question) { says.to_owned() } else { format!("{says}: {}", name(question)) })
        .placeholder(says, look.muted)
        .color(look.text)
        .w_full()
        // All of the box takes a finger, and not only its text.
        .py(((look.row - text::BODY.line_px()) / 2.0).max(4.0))
        .on_edit_opt(move |s: &mut H| s.approvals_mut().choice(&request, &asked).map(|given| &mut given.own))
        .on_input_change(move |s: &mut H, _: &mut Tx| {
            if let Some(given) = s.approvals_mut().choice(&written.0, &written.1) {
                given.write(kind);
            }
        })
        // Enter makes a new line. It doesn't send: somebody who was writing a message may hit it.
        .return_inserts_newline(true)
        .read_only(!live);
    col()
        .w_full()
        .px(space::S)
        // A finger may hit the edge around the text.
        .key(format!("around-{field}"))
        .on_press(move |_: &mut H, tx: &mut Tx| tx.focus(field.clone(), false))
        .radius(corner::ROW)
        .border(size::LINE, if given.own().is_some() { look.link } else { look.line })
        .fill(look.raised)
        .child(input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn question(kind: QuestionKind) -> Question {
        let option = |value: &str| types::Choice { value: value.into(), label: value.into(), description: "".into() };
        Question {
            key: "k".into(),
            title: "Lamp".into(),
            text: "Which lamp?".into(),
            kind,
            options: vec![option("small"), option("big"), option("none")],
            own_answer: true,
            required: false,
            fewest: None,
            most: None,
        }
    }

    fn written(kind: QuestionKind, words: &str) -> Choice {
        let mut choice = Choice { own: TextEdit::new(words), ..Choice::default() };
        choice.write(kind);
        choice
    }

    #[test]
    fn the_last_answer_counts_when_there_can_be_one() {
        let one = question(QuestionKind::Text);
        let mut choice = Choice::default();
        assert_eq!(choice.answer(&one), Ok(None));
        choice.pick(one.kind, "small");
        choice.pick(one.kind, "big");
        assert_eq!(choice.answer(&one), Ok(Some(json!("big"))));
        choice.own = TextEdit::new(" a candle ");
        choice.write(one.kind);
        assert_eq!(choice.answer(&one), Ok(Some(json!("a candle"))));
        assert!(choice.picks.is_empty());
        choice.pick(one.kind, "small");
        assert_eq!(choice.answer(&one), Ok(Some(json!("small"))), "what was written stands there unused");
        choice.pick(one.kind, "small");
        assert_eq!(choice.answer(&one), Ok(None), "a second click takes it back");
    }

    #[test]
    fn several_answers_are_a_list_within_its_limits() {
        let many = Question { fewest: Some(2), most: Some(2), ..question(QuestionKind::Many) };
        let mut choice = written(many.kind, "a candle");
        assert_eq!(choice.answer(&many), Err("needs 2 answers at least".into()));
        choice.pick(many.kind, "small");
        assert_eq!(choice.answer(&many), Ok(Some(json!(["small", "a candle"]))));
        choice.pick(many.kind, "big");
        assert_eq!(choice.answer(&many), Err("takes 2 answers at most".into()));
        choice.pick(many.kind, "small");
        assert_eq!(choice.answer(&many), Ok(Some(json!(["big", "a candle"]))));
    }

    #[test]
    fn numbers_and_yes_or_no_have_their_own_kind() {
        let number = question(QuestionKind::Number);
        assert_eq!(written(number.kind, "2.5").answer(&number), Ok(Some(json!(2.5))));
        assert_eq!(written(number.kind, "two").answer(&number), Err("needs a number".into()));
        assert_eq!(written(number.kind, "inf").answer(&number), Err("needs a number".into()));
        let yes_no = question(QuestionKind::YesNo);
        for (value, answer) in [(YES, true), ("no", false)] {
            let mut choice = Choice::default();
            choice.pick(yes_no.kind, value);
            assert_eq!(choice.answer(&yes_no), Ok(Some(json!(answer))));
        }
    }

    #[test]
    fn what_is_needed_has_to_be_answered() {
        let needed = Question { required: true, ..question(QuestionKind::Text) };
        let other = Question { key: "other".into(), title: "Pictures".into(), ..question(QuestionKind::Many) };
        let questions = Questions { title: String::new(), questions: vec![needed, other] };
        assert_eq!(answers(&questions, None), Err("“Lamp” needs an answer".into()));
        let mut given = Given::new(None, &questions);
        given.choice_mut("other").unwrap().pick(QuestionKind::Many, "big");
        assert_eq!(answers(&questions, Some(&given)), Err("“Lamp” needs an answer".into()));
        given.choice_mut("k").unwrap().pick(QuestionKind::Text, "small");
        let answers = answers(&questions, Some(&given)).unwrap();
        assert_eq!(Value::Object(answers), json!({"k": "small", "other": ["big"]}));
    }
}
