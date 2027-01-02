//! Requests that were denied because nobody answered, and the late answer.

use types::{Denied, Overdue, Update};

use super::*;
use crate::scenes::{denied, one_denied};
use crate::waits::{self, Waiting};

fn sent(drawn: &Runtime<Window>) -> Vec<(String, bool)> {
    let late = |done: &Done| match done {
        Done::Sent(Command::AnswerLate { request, allow }) => Some((request.clone(), *allow)),
        _ => None,
    };
    drawn.state.done.iter().filter_map(late).collect()
}

fn home(stage: Window) -> Runtime<Window> {
    let mut drawn = drawn(stage);
    drawn.frame(1.0);
    drawn.frame(1.0);
    drawn
}

#[test]
fn what_one_agent_wanted_stands_together_and_each_has_its_answer() {
    let mut drawn = home(denied(Look::dark()));
    let groups = waits::all(&drawn.state).into_iter().filter_map(|waiting| match waiting {
        Waiting::Denied(root, all) => Some((root.to_owned(), all.len())),
        _ => None,
    });
    assert_eq!(groups.collect::<Vec<_>>(), [("ses_player_guide".to_owned(), 3), ("ses_land".to_owned(), 1)]);
    let said = words(&mut drawn);
    assert!(
        said.contains("Wants to run: git push origin player-guide") && said.contains("because you didn't answer"),
        "{said}"
    );
    assert!(said.contains("the agent asks once more"), "{said}");
    click(&mut drawn, "allow-per_push");
    click(&mut drawn, "no-per_land");
    assert_eq!(sent(&drawn), [("per_push".to_owned(), true), ("per_land".to_owned(), false)]);
}

#[test]
fn nobody_allows_what_is_not_shown_whole() {
    let mut drawn = home(denied(Look::dark()));
    assert!(drawn.find("allow-per_notes").is_none());
    click(&mut drawn, "show-denied-per_notes");
    drawn.frame(1.0);
    drawn.frame(1.0);
    click(&mut drawn, "allow-per_notes");
    assert_eq!(sent(&drawn), [("per_notes".to_owned(), true)]);
}

#[test]
fn a_click_that_comes_too_soon_and_one_after_the_answer_do_nothing() {
    let mut drawn = drawn(denied(Look::dark()));
    click(&mut drawn, "allow-per_push");
    assert_eq!(sent(&drawn), []);
    assert!(words(&mut drawn).contains("click again"));
    drawn.update(|s, _| s.hear(Update::Answering { request: "per_push".into(), sent: true }));
    drawn.frame(5.0);
    click(&mut drawn, "allow-per_push");
    assert_eq!(sent(&drawn), [], "an answer is on its way");
}

#[test]
fn a_worker_that_stays_put_for_it_is_listed_once() {
    let mut stage = crate::scenes::answer(Look::dark());
    let of = |stage: &Window| {
        let all = waits::all(stage);
        let talks = all.iter().filter(|one| matches!(one, Waiting::Talk(.., "ses_player_guide"))).count();
        (talks, all.iter().filter(|one| matches!(one, Waiting::Denied(..))).count(), all.len())
    };
    let (talks, late, all) = of(&stage);
    assert_eq!((talks, late), (1, 0));
    let denied: Vec<Denied> = vec![one_denied("per_push", "ses_player_guide", "git push", stage.now)];
    stage.hear(Update::Overdue(Overdue { waits: Vec::new(), denied }));
    assert_eq!(of(&stage), (0, 1, all));
    stage.hear(Update::Overdue(Overdue::default()));
    assert_eq!(of(&stage), (talks, late, all));
}

#[test]
fn it_stands_in_the_conversation_and_in_the_one_above_it() {
    let stage = denied(Look::dark());
    let root = stage.store.root("ses_player_guide").to_owned();
    for (session, is_there) in [("ses_player_guide", true), (&*root, true), ("ses_nowhere", false)] {
        assert_eq!(crate::denied(&stage, session).is_some(), is_there, "{session}");
    }
}

#[test]
fn each_line_says_where_it_would_have_run() {
    let mut stage = denied(Look::dark());
    let own = stage.store.session("ses_player_guide").unwrap().directory.to_string();
    let one = one_denied("per_push", "ses_player_guide", "git push", stage.now);
    let other = Denied { id: "per_other".into(), folder: "/work/gar\u{202e}den".into(), ..one.clone() };
    let here = Denied { folder: own.clone(), ..one };
    stage.hear(Update::Overdue(Overdue { waits: Vec::new(), denied: vec![here, other] }));
    let said = words(&mut home(stage));
    assert!(said.contains(&format!("In {own}")), "{said}");
    assert!(said.contains("In another folder: /work/gar⟨U+202E⟩den"), "{said}");
}
