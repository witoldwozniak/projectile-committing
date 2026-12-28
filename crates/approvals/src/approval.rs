//! A tool that asks before it runs. What is allowed, where and for how long stands above the buttons.

use std::collections::BTreeSet;

use look::{corner, space, text};
use rune::{El, Tx, col, row};
use types::{Answer, Approval, Request};

use crate::card::{self, Card};
use crate::{ApprovalsHost, asks, give};

/// How tall the commands get before they scroll, and what the buttons cover.
const COMMANDS: f32 = 220.0;
const COVERS: f32 = 200.0;

pub fn view<H: ApprovalsHost>(s: &H, session: &str, request: &Request, approval: &Approval) -> El {
    let look = s.look();
    let id = &*request.id;
    let mut card = Card::new(s, session, id);
    // Its name as it is, also when it is long: a server for tools can name them as it likes.
    let tool = card::code(look, &approval.action).shrink().px(space::XS).fill(look.selected).radius(corner::ROW);
    card.long(s, "asks", card::HEAD, "", asks(s, session, request, "wants to use", Some(tool)));

    // All that is known of it. It is one text to scroll, so nothing of it can be missed.
    let mut all: Vec<String> = approval.resources.iter().map(|to| card::plain(to)).collect();
    all.extend(approval.input.iter().map(|(name, value)| format!("{name}: {value}")));
    let message = (!approval.message.is_empty()).then(|| card::plain(&approval.message));
    if !all.is_empty() || message.is_some() {
        let line = |words: &String| {
            let line = card::code(look, words).w_full();
            col().w_full().shrink_by(0.0).px(space::S).py(space::XS).fill(look.chat).radius(corner::ROW).child(line)
        };
        let lines = col()
            .w_full()
            .shrink_by(0.0)
            .gap(space::XS)
            .children(message.as_ref().map(|message| card::words(look, message)))
            .children(all.iter().map(line));
        card.long(
            s,
            "commands",
            COMMANDS,
            &card::amount(&message.into_iter().chain(all).collect::<Vec<_>>().join("\n")),
            lines,
        );
    }

    let store = s.store();
    let works_in = request.session.as_deref().and_then(|asker| store.session(asker)).map(|asker| &*asker.directory);
    let folder = works_in.or(request.directory.as_deref());
    let fact = |name: &str, what: El| {
        let name = rune::text(name.to_owned()).font(text::SMALL).color(look.muted).w(92.0).shrink_by(0.0);
        row().w_full().shrink_by(0.0).gap(space::S).child(name).child(what.grow(1.0).min_w(0.0))
    };
    let folder = card::note(look, card::plain(folder.unwrap_or("Not known yet"))).color(look.text);
    let folder_of = if request.session.is_some() { "Thread's folder" } else { "Folder" };
    let mut facts = vec![fact(folder_of, folder)];
    let once =
        if approval.input.is_empty() && approval.resources.is_empty() { "this tool" } else { "what stands above" };
    facts.push(fact("Allow once", card::note(look, format!("Only {once}, this one time")).color(look.text)));
    if approval.can_always {
        facts.push(fact("Always allow", covers(s, request, approval)));
    }
    let rejects = "Also what else its message asks for, and ends what the agent does now";
    facts.push(fact("Reject", card::note(look, rejects).color(look.text)));
    card.long(s, "covers", COVERS, "", col().w_full().shrink_by(0.0).gap(space::S).children(facts));

    let live = !store.answering(id);
    // Nobody allows something for good while what it covers is still below the edge.
    let covers_read = s.approvals().ends.get(&format!("covers-{id}")) != Some(&false);
    let answer = |key: &str, says: &str, answer: Answer| {
        let (place, request) = (session.to_owned(), id.to_owned());
        let press = move |s: &mut H, tx: &mut Tx| give(s, &place, &request, answer.clone(), tx);
        let can = live && (covers_read || key != "always");
        card::button(look, format!("{key}-{id}"), says, can.then_some(press))
    };
    let mut buttons = vec![answer("reject", "Reject", Answer::Reject)];
    if approval.can_always && !approval.always.is_empty() {
        buttons.push(answer("always", "Always allow", Answer::Always));
    }
    buttons.push(card::main(look, answer("once", "Allow once", Answer::Once)));
    card.view::<H>(buttons)
}

/// What "Always allow" would allow, for whom and for how long.
fn covers<H: ApprovalsHost>(s: &H, request: &Request, approval: &Approval) -> El {
    let (look, store) = (s.look(), s.store());
    if approval.always.is_empty() {
        return card::note(look, "Not offered here: it isn't known what it would cover");
    }
    let action = card::plain(&approval.action);
    let (says, patterns) = if approval.always.iter().any(|pattern| pattern == "*") {
        (format!("Every use of {action}, whatever it is given"), None)
    } else {
        // Two commands of one line can lead to the same one.
        let patterns: BTreeSet<String> = approval.always.iter().map(|pattern| card::plain(pattern)).collect();
        let patterns = patterns.into_iter().collect::<Vec<_>>().join("\n");
        let says = format!("Every use of {action} that fits this, where * is anything:");
        (says, Some(card::code(look, &patterns).w_full()))
    };
    let project = store.home_of_request(request).map(|home| store.projects.name(home));
    let project = project.map_or_else(|| "the project".to_owned(), |name| format!("the project {}", card::plain(name)));
    let whom = format!(
        "For every agent in {project} and in other clones of it, from now on. What waits already and fits this goes on too. \
         This window can't take it back."
    );
    let says = card::note(look, says).color(look.text);
    col().gap(2.0).child(says).children(patterns).child(card::note(look, whom).color(look.waits))
}
