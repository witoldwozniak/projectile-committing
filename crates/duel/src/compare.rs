//! The attempts of a duel side by side, and the choice between them.

use host::Host;
use look::{Look, Mark, corner, size, space, text};
use rune::{El, TextEdit, Tx, col, row, spacer};
use rune_kit::TextArea;
use rune_kit::diff::DiffView;
use types::blind::is_open;
use types::tracker::{self, Author, Content, Duel, Happened, Record, Task, TaskState, Verdict};

use crate::{Changes, DuelHost, bits, event, stands, task, was_read};

/// The narrowest that an attempt can be read in. With less room for all, they scroll sideways.
const NARROW: f32 = 340.0;

/// Whether every attempt has ended.
pub fn are_through<H: Host>(s: &H, duel: &Duel) -> bool {
    let through = |state: TaskState| matches!(state, TaskState::Done | TaskState::Failed);
    duel.attempts.iter().all(|id| task(s, id).is_some_and(|(_, task)| through(task.state)))
}

/// Whether an attempt waits for the user.
pub fn needs<H: Host>(s: &H, duel: &Duel) -> bool {
    duel.attempts.iter().any(|id| task(s, id).is_some_and(|(_, task)| task.state == TaskState::NeedsUser))
}

/// The duel with the id `id`.
pub fn view<H: DuelHost>(s: &H, id: &str) -> El {
    let look = s.look();
    let Some((record, duel)) = crate::duel(s, id) else {
        let why = if s.store().records.offline.is_some() {
            "The duels can't be read right now."
        } else {
            "This duel isn't there."
        };
        return col().key(format!("duel-{id}")).w_full().h_full().center().child(bits::note(look, why));
    };
    let open = is_open(record, duel);
    let goal = task(s, &duel.task).map_or("A task that was removed", |(_, task)| &task.goal);
    let through = are_through(s, duel);
    let words = |words: String| bits::note(look, words).wrap();
    let models = s.blind().models(id);
    let takes_part: Vec<String> = models.iter().map(|model| bits::model(s, model)).collect();
    let about = if open {
        let who = if takes_part.is_empty() { String::new() } else { format!(" between {}", bits::listed(&takes_part)) };
        let hidden = "Model, provider, time and cost are hidden until you choose. The letters were drawn by lot.";
        words(format!("A duel{who}. {hidden}"))
    } else {
        words(format!("Decided. Kind of work: {}.", bits::line(&duel.kind_of_work)))
    };
    let head = col()
        .w_full()
        .shrink_by(0.0)
        .padding(space::L)
        .gap(space::XS)
        .child(rune::text(goal.to_owned()).font(text::NAME).color(look.text).max_lines(3).wrap_anywhere())
        .child(about);
    let whole = ((through || !open) && !s.is_whole(id)).then(|| {
        let id = id.to_owned();
        let button = look::button(look, "duel-whole", "Compare on the whole page");
        let button = button.on_press(move |s: &mut H, tx: &mut Tx| s.compare_duel(&id, tx));
        row().w_full().shrink_by(0.0).px(space::L).pb(space::M).child(button)
    });
    let columns = duel.attempts.iter().enumerate().map(|(at, task)| attempt(s, id, duel, open, through, at, task));
    let columns = row().key(format!("duel-columns-{id}")).w_full().grow(1.0).min_h(0.0).scroll_x().children(columns);
    let foot = if open { choice(s, id, duel, through) } else { verdict(s, duel) };
    let needs = NARROW * duel.attempts.len() as f32;
    let all = s.duels().wide.get(id).filter(|wide| **wide < needs).map(|_| leads(s, id, duel, open));
    let wanted = id.to_owned();
    col()
        .key(format!("duel-{id}"))
        .w_full()
        .h_full()
        .fill(look.chat)
        .child(head)
        .children(whole)
        .child(look::line_across(look))
        .children(all)
        .child(columns)
        .child(look::line_across(look))
        .child(foot)
        .on_layout_tx(move |s: &mut H, [_, _, wide, _], _| {
            s.duels_mut().seen.insert(wanted.clone());
            s.duels_mut().wide.insert(wanted.clone(), wide);
        })
}

/// How many attempts there are and a way to each, where not all of them fit side by side.
/// One that needs the user says so here, because it may be out of sight.
fn leads<H: DuelHost>(s: &H, id: &str, duel: &Duel, open: bool) -> El {
    let look = s.look();
    let to = duel.attempts.iter().enumerate().map(|(at, attempt)| {
        let letter = bits::letter(at);
        let waits = open && task(s, attempt).is_some_and(|(_, task)| task.state == TaskState::NeedsUser);
        let words = if waits { format!("{letter} needs you") } else { letter.to_string() };
        let columns = format!("duel-columns-{id}");
        let button = look::button(look, &format!("duel-to-{letter}"), &words);
        let button = if waits { button.border(size::LINE, look.waits) } else { button };
        button
            .label(format!("Go to attempt {words}"))
            // Each is as narrow as it gets, because they don't fit.
            .on_press(move |_: &mut H, tx: &mut Tx| tx.scroll_to_x(columns.clone(), NARROW * at as f32))
    });
    let words = bits::note(look, format!("{} attempts, and not all fit here. Go to", duel.attempts.len()));
    let bar = row().key("duel-leads").w_full().shrink_by(0.0).flex_wrap().items_center().gap(space::XS);
    bar.px(space::L).py(space::S).child(words).children(to)
}

fn attempt<H: DuelHost>(s: &H, duel: &str, all: &Duel, open: bool, through: bool, at: usize, id: &str) -> El {
    let look = s.look();
    let letter = bits::letter(at);
    let found = task(s, id).map(|(_, task)| task);
    let won = matches!(&all.choice, Some(Verdict::Winner(winner)) if winner == id);
    // After the choice that stays as it was. What becomes of the winner's work is said below.
    let ended = first_end(s, id).filter(|_| !open).map(|event| match event.what {
        Happened::Finished => TaskState::Done,
        _ => TaskState::Failed,
    });
    let (mark, words) = match ended.or(found.map(|task| task.state)) {
        None => (Mark::Quiet, "being saved"),
        Some(TaskState::Next) => (Mark::Quiet, "not started"),
        Some(TaskState::Working) => (Mark::Works, "working"),
        Some(TaskState::NeedsUser) => (Mark::Waits, "needs you"),
        Some(TaskState::Done) => (Mark::Done, "finished"),
        Some(TaskState::Failed) => (Mark::Failed, "didn't finish"),
    };
    let badge = won.then(|| look::badge(look, "chosen").fill(look.accent));
    let head = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .child(rune::text(letter.to_string()).font(text::TITLE).color(look.text))
        .children(badge)
        .child(spacer())
        .child(look::mark(look, mark, words));
    let mut inside = vec![head];
    let state = found.map(|task| task.state);
    if let Some(task) = found.filter(|_| !open) {
        inside.push(whose(s, id, task));
    }
    match (found, state) {
        (Some(task), Some(TaskState::NeedsUser)) if open => inside.extend(wants(s, id, task, letter)),
        // What one has to say before the others would tell which one is fast.
        (Some(_), Some(TaskState::Working)) if open => {
            let words = "Its result is shown when all have finished.";
            inside.push(bits::note(look, words).wrap());
        }
        (Some(_), _) if through || !open => inside.extend(result(s, id)),
        _ => {}
    }
    if let Some(problem) = s.duels().problems.get(id) {
        inside.push(rune::text(problem.clone()).font(text::SMALL).color(look.failed).wrap());
    }
    let begun = found.is_some_and(|task| task.session.is_some());
    if open && begun && matches!(state, Some(TaskState::Working | TaskState::NeedsUser)) {
        let (name, id) = (format!("duel-stop-{id}"), id.to_owned());
        let seen = name.clone();
        let stop = look::button(look, &name, "Stop this one").on_press(move |s: &mut H, _: &mut Tx| {
            if was_read(s, &seen) {
                crate::stop(s, &id, letter);
            }
        });
        inside.push(stands::<H>(row().w_full().child(stop), name));
    }
    let shown = through || !open;
    let changes = shown.then(|| changes(s, id, open));
    let choose = (open && through && state == Some(TaskState::Done)).then(|| {
        let (duel, id) = (duel.to_owned(), id.to_owned());
        let name = format!("results-{duel}");
        let button = look::button(look, &format!("duel-best-{letter}"), &format!("{letter} is the best"));
        let button = button.fill(look.accent).on_press(move |s: &mut H, tx: &mut Tx| {
            if was_read(s, &name) {
                asks(s, &duel, Verdict::Winner(id.clone()), tx);
            }
        });
        row().key("choose").w_full().padding(space::M).child(button)
    });
    col()
        .key(format!("duel-attempt-{letter}"))
        .role("group")
        .label(format!("Attempt {letter}"))
        .h_full()
        .grow(1.0)
        .flex_basis(NARROW)
        .shrink_by(0.0)
        .min_w(0.0)
        .border_sides([0.0, size::LINE, 0.0, 0.0], look.line)
        .child(
            col()
                .key("said")
                .w_full()
                .shrink_by(1.0)
                .max_h_frac(if shown { 0.5 } else { 1.0 })
                .scroll(rune::ScrollSpec::default())
                .padding(space::M)
                .gap(space::S)
                .children(inside),
        )
        .children(changes.map(|changes| col().key("changes").w_full().grow(1.0).min_h(0.0).child(changes)))
        .children(choose)
}

fn ends(event: &tracker::Event) -> bool {
    matches!(event.what, Happened::Finished | Happened::Failed)
}

/// What the attempt `id` wrote when it was through. A winner ends its task once more after the choice.
fn first_end<'a, H: DuelHost>(s: &'a H, id: &str) -> Option<&'a tracker::Event> {
    let ends = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Event(event) if event.task.as_deref() == Some(id) && ends(event) && types::blind::is_told(record) => {
            Some((record.revision, event))
        }
        _ => None,
    });
    ends.min_by_key(|(revision, event)| (event.at, *revision)).map(|(_, event)| event)
}

/// What the attempt said when it was through, and how its check went.
fn result<H: DuelHost>(s: &H, id: &str) -> Vec<El> {
    let look = s.look();
    let Some(event) = first_end(s, id) else { return vec![bits::note(look, "It said nothing.")] };
    let mut said = vec![bits::said(look, &event.text)];
    if let Some(why) = &event.why {
        let words = if event.what == Happened::Finished { "How it checked" } else { "Why" };
        said.push(bits::note(look, words));
        said.push(bits::said(look, why));
    }
    said
}

/// Whose it was, how long it took and what it cost. Only after the choice.
fn whose<H: DuelHost>(s: &H, id: &str, task: &Task) -> El {
    let look = s.look();
    let name =
        task.model.as_ref().map_or_else(|| "The model isn't known yet".to_owned(), |model| bits::model(s, model));
    // The program for tasks wrote it down at the choice. The winner's conversation has gone on since.
    let spent = event(s, id, |event| event.what == Happened::Decided && event.text.starts_with("Attempt "));
    let spent = spent.and_then(|event| event.why.clone()).map(|why| bits::note(look, why).wrap());
    let name = rune::text(name).font(text::NAME).color(look.link).wrap();
    let open = task.session.clone().map(|session| {
        look::button(look, &format!("duel-chat-{session}"), "Open its conversation")
            .on_press(move |s: &mut H, tx: &mut Tx| s.go(host::Place::Session(session.clone()), tx))
    });
    let id = format!("duel-whose-{}", task.session.as_deref().unwrap_or(""));
    col().key(id).w_full().gap(space::XS).child(name).children(spent).child(row().w_full().children(open))
}

/// What the attempt needs from the user, without a word about whose it is.
fn wants<H: DuelHost>(s: &H, id: &str, task: &Task, letter: char) -> Vec<El> {
    let look = s.look();
    let Some(session) = &task.session else { return Vec::new() };
    let request = s.store().requests().iter().find(|request| request.session.as_ref() == Some(session));
    if let Some(request) = request {
        let place = host::Place::Request(request.id.clone());
        let name = format!("duel-request-{}", request.id);
        let button = look::button(look, &name, "Open the request").fill(look.accent);
        let button = button.on_press(move |s: &mut H, tx: &mut Tx| s.go(place.clone(), tx));
        return vec![bits::said(look, &request.words()), row().w_full().child(button)];
    }
    if s.blind().stands_still(session) {
        let words = "Its provider refuses to go on now. Which limit that is would tell you the model. Try again later, or \
                     stop it and compare the others.";
        let (name, task) = (format!("duel-again-{id}"), id.to_owned());
        let seen = name.clone();
        let again = look::button(look, &name, "Try again").on_press(move |s: &mut H, _: &mut Tx| {
            if was_read(s, &seen) {
                crate::go_on(s, &task);
            }
        });
        return vec![bits::body(look, words).wrap(), stands::<H>(row().w_full().child(again), name)];
    }
    let question = event(s, id, |event| event.what == Happened::Asked);
    let words = question.map_or("It stopped, and continues when you write to it.", |event| &event.text);
    let nothing = TextEdit::new("");
    let field = {
        let (edited, sent) = (id.to_owned(), id.to_owned());
        TextArea::new(s.duels().answers.get(id).unwrap_or(&nothing))
            .label(format!("Your answer to attempt {letter}"))
            .placeholder("Your answer")
            .width(None)
            .auto_grow(2, 6)
            .on_edit(move |s: &mut H| s.duels_mut().answers.entry(edited.clone()).or_insert_with(|| TextEdit::new("")))
            .on_submit(move |s: &mut H, tx: &mut Tx| {
                // The field goes when the agent works on. From a field the window gives the keyboard to the message in the text box,
                // which another Enter would send, and from a button it doesn't.
                if crate::answer(s, &sent) {
                    tx.focus(format!("duel-send-{sent}"), true);
                }
            })
            .build(&look.kit())
            .key(format!("duel-answer-{id}"))
            .w_full()
    };
    let task = id.to_owned();
    let send = look::button(look, &format!("duel-send-{id}"), "Send").fill(look.accent);
    let send = send.on_press(move |s: &mut H, _: &mut Tx| _ = crate::answer(s, &task));
    vec![bits::said(look, words), field, row().w_full().child(send)]
}

fn changes<H: DuelHost>(s: &H, id: &str, open: bool) -> El {
    let look = s.look();
    let middle = |words: &str| col().w_full().h_full().center().padding(space::M).child(bits::note(look, words).wrap());
    match s.duels().changes.get(id) {
        Some(Changes::Here(state, _)) if state.files().is_empty() => middle("It changed nothing."),
        Some(Changes::Here(state, (more, less))) => {
            let count = |words: String, color| rune::text(words).font(text::SMALL).color(color);
            let files = bits::count(state.files().len(), "file", "files");
            let bar = row()
                .w_full()
                .h(look.row)
                .shrink_by(0.0)
                .items_center()
                .gap(space::S)
                .px(space::M)
                .fill(look.side)
                .child(bits::note(look, files))
                .child(count(format!("+{more}"), look.done))
                .child(count(format!("−{less}"), look.failed));
            let (get, get_mut) = (id.to_owned(), id.to_owned());
            let diff = DiffView::new(
                move |s: &H| match s.duels().changes.get(&get) {
                    Some(Changes::Here(state, _)) => state,
                    _ => &s.duels().no_changes,
                },
                move |s: &mut H| {
                    let state = s.duels_mut();
                    match state.changes.get_mut(&get_mut) {
                        Some(Changes::Here(here, _)) => here,
                        _ => &mut state.no_changes,
                    }
                },
            );
            // After the choice they are read again with all names. Under the same key the old ones would stay on screen.
            let read = if open { "hidden" } else { "whole" };
            let diff = diff
                .code_font(text::CODE)
                .key(format!("duel-diff-{read}-{id}"))
                .build(s, &look.kit())
                .w_full()
                .h_full();
            col().w_full().h_full().child(bar).child(col().w_full().grow(1.0).min_h(0.0).child(diff))
        }
        Some(Changes::Failed(why)) => middle(&format!("What it changed didn't load. {why}")),
        Some(Changes::Asked) => middle("Reading what it changed."),
        None => middle("What it changed isn't there any more."),
    }
}

fn foot(look: &Look) -> El {
    row().w_full().shrink_by(0.0).flex_wrap().items_center().gap(space::S).padding(space::M).fill(look.side)
}

/// What the user can choose now, or the question whether they mean it.
fn choice<H: DuelHost>(s: &H, id: &str, duel: &Duel, through: bool) -> El {
    let look = s.look();
    if let Some(verdict) = s.duels().chooses.get(id) {
        return sure(s, id, duel, verdict);
    }
    let button = |key: &str, words: &str, verdict: Verdict| {
        let (id, name) = (id.to_owned(), format!("{}-{id}", if through { "results" } else { "runs" }));
        look::button(look, key, words).on_press(move |s: &mut H, tx: &mut Tx| {
            if was_read(s, &name) {
                asks(s, &id, verdict.clone(), tx);
            }
        })
    };
    if !through {
        let words = if duel.attempts.iter().any(|id| task(s, id).is_none()) {
            "A part of this duel isn't saved yet. If that doesn't change, cancel it and start another one."
        } else {
            "You can choose once all have finished."
        };
        let words = bits::note(look, words).wrap().grow(1.0).min_w(0.0);
        let bar = foot(look).child(words).child(button("duel-give-up", "Cancel the duel", Verdict::None));
        return stands::<H>(bar, format!("runs-{id}"));
    }
    // With nothing to compare there is no tie, which would count for the models.
    let done = duel.attempts.iter().any(|id| task(s, id).is_some_and(|(_, task)| task.state == TaskState::Done));
    let words = if done { "Pick the best one above, or:" } else { "No attempt has a result." };
    let bar = foot(look)
        .child(bits::note(look, words).wrap())
        .children(done.then(|| button("duel-tie", "It's a tie", Verdict::Tie)))
        .child(button("duel-none", "None is good enough", Verdict::None));
    stands::<H>(bar, format!("results-{id}"))
}

/// Asks whether the user means it, because the names are shown afterwards. The question takes the place of the button that was
/// pressed, and so it gets the keyboard, on what changes nothing.
fn asks<H: DuelHost>(s: &mut H, id: &str, verdict: Verdict, tx: &mut Tx) {
    let state = s.duels_mut();
    state.since.remove(&sure_name(id, &verdict));
    state.chooses.insert(id.to_owned(), verdict);
    tx.focus_in(format!("duel-{id}"), "duel-back", tx.by_keys());
}

/// The name of the question. Another one can take its place while it stands there.
fn sure_name(id: &str, verdict: &Verdict) -> String {
    match verdict {
        Verdict::Winner(winner) => format!("sure-{id}-{winner}"),
        Verdict::Tie => format!("sure-{id}-tie"),
        Verdict::None => format!("sure-{id}-none"),
    }
}

fn sure<H: DuelHost>(s: &H, id: &str, duel: &Duel, verdict: &Verdict) -> El {
    let look = s.look();
    let through = are_through(s, duel);
    let (words, yes) = match verdict {
        Verdict::Winner(winner) => {
            let letter = duel.attempts.iter().position(|id| id == winner).map_or('?', bits::letter);
            (format!("{letter} goes on to review."), format!("Yes, {letter} wins"))
        }
        Verdict::Tie => ("No attempt goes on to review.".to_owned(), "Yes, a tie".to_owned()),
        Verdict::None if !through => ("Whoever still works is stopped.".to_owned(), "Yes, cancel it".to_owned()),
        Verdict::None => ("No attempt goes on to review.".to_owned(), "Yes, none".to_owned()),
    };
    let words = format!("{words} Then you see whose each one is, so you can't change it afterwards.");
    let name = sure_name(id, verdict);
    let (chosen, seen, verdict) = (id.to_owned(), name.clone(), verdict.clone());
    let yes = look::button(look, "duel-sure", &yes).fill(look.accent).on_press(move |s: &mut H, _: &mut Tx| {
        if was_read(s, &seen) {
            crate::choose(s, &chosen, verdict.clone());
        }
    });
    let back = id.to_owned();
    let back = look::button(look, "duel-back", "Back").on_press(move |s: &mut H, tx: &mut Tx| {
        let Some(verdict) = s.duels_mut().chooses.remove(&back) else { return };
        // Where they were before.
        let button = crate::duel(s, &back).map(|(_, duel)| match &verdict {
            Verdict::Winner(id) => {
                let at = duel.attempts.iter().position(|attempt| attempt == id);
                format!("duel-best-{}", at.map_or('?', bits::letter))
            }
            Verdict::Tie => "duel-tie".to_owned(),
            Verdict::None if are_through(s, duel) => "duel-none".to_owned(),
            Verdict::None => "duel-give-up".to_owned(),
        });
        button.into_iter().for_each(|button| tx.focus_in(format!("duel-{back}"), button, tx.by_keys()));
    });
    let words = bits::body(look, words).wrap().grow(1.0).min_w(0.0);
    stands::<H>(foot(look).role("alert").child(words).child(back).child(yes), name)
}

/// Whether `author` leads the project of the winner's `task`: only the Coordinator's conversation merges. Every agent can
/// write an event that says so, but none in another one's name.
fn leads_project<H: DuelHost>(s: &H, author: &Author, task: &Task) -> bool {
    let Author::Agent(session) = author else { return false };
    // Any other conversation can be given a tool that writes records.
    let leads = |info: &&types::Session| info.parent.is_none() && info.agent.as_deref() == Some(types::COORDINATOR);
    let Some(info) = s.store().session(session).filter(leads) else { return false };
    // A Worker that the user started without a Coordinator stands under none either.
    let works =
        |record: &Record| matches!(&record.content, Content::Task(task) if task.session.as_ref() == Some(session));
    if types::blind::is_attempt(session) || s.store().records.iter().any(works) {
        return false;
    }
    s.store().records.project_at(s.store().projects.home(info)).is_some_and(|project| project.id == task.project)
}

/// What became of the winner's work after the choice. Its task is one like any other then, so its events are signed by whoever
/// made them, and no more by the program for tasks.
fn went<H: DuelHost>(s: &H, winner: &str) -> String {
    let goes_on = "Its work goes on to review.".to_owned();
    let (Some((_, task)), Some(first)) = (task(s, winner), first_end(s, winner)) else { return goes_on };
    let events = s.store().records.iter().filter_map(|record| match &record.content {
        Content::Event(event) if event.task.as_deref() == Some(winner) => Some((record, event)),
        _ => None,
    });
    let mut events: Vec<(&Record, &tracker::Event)> = events.filter(|(_, event)| *event != first).collect();
    events.sort_by_key(|(record, _)| record.revision);
    let led = events.iter().rev().find(|(record, event)| {
        matches!(event.what, Happened::Merged | Happened::Undone) && leads_project(s, &record.made.by, task)
    });
    match led.map(|(_, event)| event.what) {
        Some(Happened::Undone) => return "Its work was merged, and taken back later.".into(),
        Some(_) => return "Its work is merged.".into(),
        None => {}
    }
    // Until the program for tasks has told its Worker, the task still stands as the attempt ended it.
    let again = events.iter().rev().find(|(record, event)| {
        let own = matches!(&record.made.by, Author::Agent(by) if task.session.as_ref() == Some(by));
        ends(event) && (own || record.made.by == Author::User || types::blind::is_told(record))
    });
    match (task.state, again) {
        (TaskState::Working, _) => "Its agent prepares the work for the review now.".into(),
        (TaskState::NeedsUser, _) => "Its agent prepares the work for the review and needs you.".into(),
        (TaskState::Failed, Some((record, _))) if record.made.by == Author::User => {
            "Then you stopped its agent, so the work isn't at the review.".into()
        }
        (TaskState::Failed, Some((_, last))) => {
            let words = [Some(bits::without_goal(&last.text, &task.goal)), last.why.clone()];
            let words = words.into_iter().flatten().filter(|words| !words.is_empty()).collect::<Vec<_>>().join(" ");
            format!("But its agent couldn't bring the work to the review: {words}")
        }
        (TaskState::Failed, None) => "But its agent couldn't bring the work to the review.".into(),
        (TaskState::Done, Some(_)) => "Its agent is done, and the work waits for the review and the merge.".into(),
        _ => goes_on,
    }
}

/// What the user chose, and what becomes of the others.
fn verdict<H: DuelHost>(s: &H, duel: &Duel) -> El {
    let look = s.look();
    let words = match &duel.choice {
        Some(Verdict::Winner(winner)) => {
            let letter = duel.attempts.iter().position(|id| id == winner).map_or('?', bits::letter);
            format!("You chose {letter}. {}", went(s, winner))
        }
        Some(Verdict::Tie) => "You called it a tie. No attempt goes on to review.".to_owned(),
        Some(Verdict::None) => "None was good enough. No attempt goes on to review.".to_owned(),
        None => "An agent suggested this duel, and it hasn't begun.".to_owned(),
    };
    // What the program for tasks says of the copies: that one stays and why, or on which branch its commits are. Events from
    // before call it a worktree.
    let of_a_copy = |text: &str| ["The separate copy ", "The worktree "].iter().any(|copy| text.starts_with(copy));
    let kept = duel
        .attempts
        .iter()
        .filter_map(|id| event(s, id, |event| event.what == Happened::Decided && of_a_copy(&event.text)));
    let kept: Vec<String> = kept
        .map(|event| {
            [Some(event.text.as_str()), event.why.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(". ")
        })
        .collect();
    let kept = if kept.is_empty() && duel.choice.is_some() {
        vec!["The copies that the others worked in are kept for a week.".to_owned()]
    } else {
        kept
    };
    let lines = kept.into_iter().map(|words| bits::note(look, words).selectable(true).wrap());
    // Where the user can answer it, or tell it how to go on.
    let next = match &duel.choice {
        Some(Verdict::Winner(winner)) => task(s, winner).map(|(_, task)| task),
        _ => None,
    };
    let next = next.and_then(|task| {
        let words = match task.state {
            TaskState::NeedsUser => "Look at what it needs",
            TaskState::Failed => "Tell it how to go on",
            _ => return None,
        };
        let session = task.session.clone()?;
        let button = look::button(look, "duel-next", words).fill(look.accent);
        Some(button.on_press(move |s: &mut H, tx: &mut Tx| s.go(host::Place::Session(session.clone()), tx)))
    });
    let radius = corner::ROW;
    let said = col().grow(1.0).min_w(0.0).gap(space::XS).radius(radius);
    foot(look).child(said.child(bits::body(look, words).wrap()).children(lines)).children(next)
}
