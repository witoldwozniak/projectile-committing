//! What the page looks like.

use look::{Mark, corner, size, space, text};
use rune::{El, ScrollSpec, Tx, col, row};
use rune_kit::TextInput;

use crate::{Field, Group, Is, Link, Row, SetupHost, act, check};

/// How high the output of a step gets before it scrolls.
const OUTPUT: f32 = 180.0;
const WIDE: f32 = 720.0;

/// What the app is, for whoever opens it for the first time.
const WELCOME: &str = "Projectile Committing is a window for a team of AI agents that work in your projects, on your computer. You say what you want done, and look at what they do.";

/// What the page is for, in the words under its title.
fn intro<H: SetupHost>(s: &H) -> &'static str {
    match (s.starts(), s.setup().is_ready()) {
        (true, false) => "Before the team can start, this computer needs a few things.",
        (true, true) => "The team has all that it needs, and can start.",
        (false, _) => "What it needs from this computer, and what is missing.",
    }
}

pub fn view<H: SetupHost>(s: &H) -> El {
    let (look, state) = (s.look(), s.setup());
    let title = rune::text("Set up").role("heading").font(text::TITLE).color(look.text);
    let head = col().w_full().gap(space::XS).child(title).child(words(WELCOME).color(look.text).wrap());
    let head = head.child(words(intro(s)).color(look.muted).wrap());
    let broken = state.broken.as_ref().map(|why| {
        words(why).color(look.waits).wrap_anywhere().selectable(true).key("setup-broken").role("alert").w_full()
    });
    let looks =
        (state.rows.is_none() && broken.is_none()).then(|| words("Looking at this computer…").color(look.muted));
    let group = |of: Group, title: &str| {
        let rows: Vec<El> = state.rows.iter().flatten().filter(|row| row.group == of).map(|row| one(s, row)).collect();
        (!rows.is_empty()).then(|| {
            let title = rune::text(title.to_owned()).role("heading").font(text::NAME).color(look.text);
            col().w_full().gap(space::S).child(title).child(col().role("list").w_full().gap(space::S).children(rows))
        })
    };
    let again = look::button(look, "setup-check", "Check again").disabled(state.is_busy());
    let again = again.on_press(|s: &mut H, _: &mut Tx| check(s));
    let start = s.starts().then(|| {
        let ready = state.is_ready();
        let start = look::button(look, "setup-start", "Start the team").disabled(!ready);
        let start = if ready { start.fill(look.accent) } else { start.opacity(0.5) };
        start.on_press(|s: &mut H, tx: &mut Tx| {
            // It could be pressed in the moment in which something went missing.
            if s.setup().is_ready() {
                s.start(tx);
            }
        })
    });
    let lacks = (s.starts() && !state.is_ready() && !state.is_busy() && state.rows.is_some())
        .then(|| note(s, "It starts once nothing that it needs is missing.").wrap().shrink().min_w(0.0));
    let foot = row().w_full().flex_wrap().items_center().gap(space::S).children(start).child(again).children(lacks);
    // Whoever has a team needs somebody who answers next. Before that nobody can connect one.
    let start = group(Group::Start, "Needed for the team to start").into_iter().chain([foot]);
    let needed = group(Group::Needed, "Needed for agents to answer");
    let needs: Vec<El> =
        if s.has_team() { needed.into_iter().chain(start).collect() } else { start.chain(needed).collect() };
    let content = col()
        .w_full()
        .max_w(WIDE)
        .padding(space::XL)
        .gap(space::XL)
        .child(head)
        .children(broken)
        .children(looks)
        .children(needs)
        .children(group(Group::Extra, "Good to have"));
    col()
        .key("set-up")
        .role("main")
        .label("Set up")
        .w_full()
        .h_full()
        .fill(look.chat)
        .scroll(ScrollSpec::default())
        // A field that Tab goes to shows whole, not only its line.
        .scroll_margin(look.row)
        .child(col().w_full().items_center().child(content))
}

/// Without the marks that a terminal or Markdown would take for code.
fn words(what: &str) -> rune::El {
    rune::text(what.replace('`', "")).font(text::BODY)
}

fn note<H: SetupHost>(s: &H, what: &str) -> El {
    rune::text(what.replace('`', "")).font(text::SMALL).color(s.look().muted)
}

/// The row whose button is the next thing to press: the first that is missing and needed.
pub(crate) fn next<H: SetupHost>(s: &H) -> Option<&str> {
    let lacks = |of: Group| {
        let mut rows = s.setup().rows.iter().flatten();
        rows.find(|row| row.group == of && row.state == Is::Missing && (row.button.is_some() || row.goes.is_some()))
    };
    let provider = lacks(Group::Needed).filter(|_| s.has_team());
    provider.or_else(|| lacks(Group::Start)).map(|row| row.id.as_str())
}

fn one<H: SetupHost>(s: &H, one: &Row) -> El {
    let main = if next(s) == Some(one.id.as_str()) { s.look().accent } else { s.look().selected };
    let (look, state) = (s.look(), s.setup());
    let id = &one.id;
    let does = state.does.as_ref() == Some(id);
    let (mark, says) = match one.state {
        _ if does => (Mark::Works, "Working…"),
        Is::There if one.fields.is_empty() && one.button.is_some() => (Mark::Quiet, "There"),
        Is::There => (Mark::Done, "Done"),
        Is::Missing if one.group != Group::Extra => (Mark::Waits, "Missing"),
        Is::Missing => (Mark::Quiet, "Not there"),
        // The page that it leads to says how it is.
        Is::Unknown if one.goes.is_some() => (Mark::Quiet, ""),
        Is::Unknown => (Mark::Quiet, "Not known"),
    };
    let title = rune::text(one.title.clone()).font(text::NAME).color(look.text).wrap().grow(1.0).min_w(0.0);
    let top = row().w_full().items_center().gap(space::M).child(title).child(look::mark(look, mark, says));
    let why = note(s, &one.why).wrap().w_full();
    let is = one.says.as_ref().map(|says| words(says).color(look.text).wrap_anywhere().selectable(true).w_full());

    // What is there needs no fields and no button, unless somebody wants to change it.
    let there = one.state == Is::There;
    // One with a button and no fields can still do more, such as get a newer version.
    let more = there && one.fields.is_empty() && one.button.is_some();
    let changes = !there || more || state.changes.contains(id);
    let mut parts = Vec::new();
    if changes {
        parts.extend((!one.steps.is_empty()).then(|| steps(s, one)));
        parts.extend(one.link.as_ref().map(|link| row().child(opens(s, &format!("setup-link-{id}"), link))));
        parts.extend(one.fields.iter().map(|field| input(s, one, field, does)));
        parts.extend(one.shows.as_ref().map(|shows| note(s, shows).wrap_anywhere().selectable(true).w_full()));
        parts.extend(one.copy.as_ref().map(|command| copies(s, id, command)));
    }
    let mut buttons = Vec::new();
    if let Some(link) = state.links.get(id).filter(|_| does) {
        buttons.push(opens(s, &format!("setup-goes-{id}"), link));
    }
    if let Some(link) = one.link.as_ref().filter(|_| !changes) {
        buttons.push(opens(s, &format!("setup-link-{id}"), link));
    }
    if let Some(goes) = one.goes.as_ref().filter(|_| s.has_team()) {
        let (page, button) = (goes.page, look::button(look, &format!("setup-opens-{id}"), &goes.label));
        buttons.push(button.fill(main).on_press(move |s: &mut H, tx: &mut Tx| s.open_page(page, tx)));
    }
    if let Some(says) = one.button.as_ref().filter(|_| changes) {
        let failed = state.problems.contains_key(id) && one.fields.is_empty();
        let button = look::button(look, &format!("setup-do-{id}"), if failed { "Try again" } else { says }).fill(main);
        // A click leaves the keyboard where it was: whoever goes on writing would press the button with their next space.
        let button = button.preserve_focus_on_press(true);
        let button = button.disabled(state.is_busy()).opacity(if state.is_busy() { 0.5 } else { 1.0 });
        let id = id.clone();
        buttons.push(button.on_press(move |s: &mut H, _: &mut Tx| act(s, &id)));
    } else if there && !one.fields.is_empty() {
        let id = id.clone();
        let change = look::button(look, &format!("setup-change-{id}"), "Change").fill(look.selected);
        buttons.push(change.on_press(move |s: &mut H, _: &mut Tx| crate::change(s, &id)));
    }
    let wrote = state.wrote.get(id).filter(|lines| !lines.is_empty());
    let shown = state.unfolded.contains(id);
    if wrote.is_some() {
        let id = id.clone();
        let words = if shown { "Hide what it says" } else { "Show what it says" };
        let fold = look::button(look, &format!("setup-says-{id}"), words).expanded(shown);
        buttons.push(fold.on_press(move |s: &mut H, _: &mut Tx| {
            let unfolded = &mut s.setup_mut().unfolded;
            if !unfolded.remove(&id) {
                unfolded.insert(id.clone());
            }
        }));
    }
    // Somebody who waits sees that it goes on.
    let last = wrote.filter(|_| does && !shown).and_then(|lines| lines.iter().rfind(|line| !line.trim().is_empty()));
    let last = last.map(|line| note(s, line).truncate().w_full());
    let output = wrote.filter(|_| shown).map(|lines| {
        let lines = rune::text(lines.join("\n")).font(text::CODE).color(look.text).wrap_anywhere().selectable(true);
        col()
            .key(format!("setup-output-{id}"))
            .w_full()
            .max_h(OUTPUT)
            .padding(space::S)
            .radius(corner::ROW)
            .fill(look.sunken)
            .scroll(ScrollSpec { stick_bottom: true })
            .child(lines.w_full())
    });
    let problem = state.problems.get(id).filter(|_| !does).map(|problem| {
        let problem = words(problem).color(look.failed).wrap_anywhere().selectable(true);
        problem.key(format!("setup-problem-{id}")).role("alert").w_full()
    });
    let buttons = (!buttons.is_empty()).then(|| row().w_full().flex_wrap().gap(space::S).children(buttons));
    col()
        .key(format!("setup-{id}"))
        .role("listitem")
        .w_full()
        .gap(space::S)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.raised)
        .child(top)
        .child(why)
        .children(is)
        .children(parts)
        .children(problem)
        .children(last)
        .children(buttons)
        .children(output)
}

fn input<H: SetupHost>(s: &H, one: &Row, field: &Field, does: bool) -> El {
    let look = s.look();
    let key = (one.id.clone(), field.id.clone());
    // News may take the row away in the moment in which a letter comes.
    let (edits, id, empty) = (key.clone(), one.id.clone(), field.clone());
    let label = note(s, &field.label);
    let Some(edit) = s.setup().edits.get(&key) else { return label };
    let input = TextInput::new(edit);
    let input = if field.secret { input.secure() } else { input };
    let input = input
        .label(field.label.clone())
        .width(None)
        .read_only(does)
        .on_edit(move |s: &mut H| {
            let edits_of = &mut s.setup_mut().edits;
            edits_of.entry(edits.clone()).or_insert_with(|| empty.edit())
        })
        .on_submit(move |s: &mut H, _: &mut Tx| act(s, &id))
        .build(&look.kit())
        .key(format!("setup-{}-{}", one.id, field.id));
    col().w_full().max_w(480.0).gap(space::XS).child(label).child(input.w_full().min_h(look.row))
}

/// What the user does before the button, with a number each.
fn steps<H: SetupHost>(s: &H, one: &Row) -> El {
    let each = one.steps.iter().enumerate().map(|(at, step)| {
        let number = words(&format!("{}.", at + 1)).color(s.look().muted).w(20.0).shrink_by(0.0);
        let step = words(step).color(s.look().text).wrap_anywhere().selectable(true).grow(1.0).min_w(0.0);
        row().role("listitem").w_full().items_start().gap(space::S).child(number).child(step)
    });
    col().role("list").w_full().gap(space::XS).children(each)
}

/// A button that opens a page of the web, and nothing else.
fn opens<H: SetupHost>(s: &H, key: &str, link: &Link) -> El {
    let address = link.address.clone();
    let button = look::button(s.look(), key, &link.label).fill(s.look().selected);
    button.on_press(move |s: &mut H, tx: &mut Tx| {
        let opened = if address.starts_with("https://") {
            tx.open_url(&address).map_err(|why| why.to_string())
        } else {
            Err("it is no page of the web".into())
        };
        if let Err(why) = opened {
            s.say(format!("The browser doesn't open: {why}."));
        }
    })
}

/// A command that the user has to run themselves.
fn copies<H: SetupHost>(s: &H, id: &str, command: &str) -> El {
    let look = s.look();
    let copied = s.setup().copied.as_deref() == Some(id);
    let (what, of) = (command.to_owned(), id.to_owned());
    let copy = look::button(look, &format!("setup-copy-{id}"), if copied { "Copied" } else { "Copy" });
    let copy = copy.fill(look.selected).on_press(move |s: &mut H, tx: &mut Tx| {
        tx.copy(what.clone());
        s.setup_mut().copied = Some(of.clone());
    });
    let shown = rune::text(command.to_owned()).font(text::CODE).color(look.text).wrap_anywhere().selectable(true);
    let command = row()
        .w_full()
        .items_center()
        .gap(space::S)
        .padding(space::S)
        .radius(corner::ROW)
        .border(size::LINE, look.line)
        .child(shown.grow(1.0).min_w(0.0))
        .children(s.has_team().then(|| {
            let what = command.to_owned();
            look::button(look, &format!("setup-run-{id}"), "Run it here")
                .fill(look.selected)
                .help("It opens in a terminal of this app.")
                .on_press(move |s: &mut H, tx: &mut Tx| s.run(&what, tx))
        }))
        .child(copy);
    let says = note(s, "Run this in a terminal, then come back here:").wrap().w_full();
    col().w_full().gap(space::XS).child(says).child(command)
}
