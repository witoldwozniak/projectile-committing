//! Every movement in `look::motion`. A click on the button plays all of them, and the next one plays them back.

use host::Scene;
use look::{Look, corner, motion, size, space, text};
use rune::{Cx, El, Tx, col, el, row, spacer};

const LANE: f32 = 300.0;

pub struct Moves {
    look: Look,
    moved: bool,
    /// Counts the clicks, so that what plays once plays again.
    plays: u32,
}

pub fn scenes() -> Vec<Scene> {
    let make = |look| Moves { look, moved: false, plays: 0 };
    vec![Scene::new("look/motion", "Every movement. The button plays them", (980.0, 720.0), make, sheet)]
}

fn sheet(s: &Moves, _: &mut Cx<Moves>) -> El {
    let look = &s.look;
    let words = |words: &str| rune::text(words.to_owned()).font(text::SMALL).color(look.muted);
    let lane = |name: &str, about: &str, what: El| {
        let name = rune::text(name.to_owned()).font(text::NAME).color(look.text);
        let label = col().w(130.0).shrink_by(0.0).child(name).child(words(about));
        let what = what.w(LANE).h(72.0).fill(look.sunken).radius(corner::ROW).px(space::M);
        row().items_center().gap(space::M).child(label).child(what)
    };
    let block = || el().size(size::PROJECT, size::PROJECT).shrink_by(0.0).fill(look.accent).radius(corner::PROJECT);
    let across = |thing: El| {
        let lane = row().items_center();
        if s.moved { lane.child(spacer()).child(thing) } else { lane.child(thing).child(spacer()) }
    };

    let touch = row().items_center().child(block().key("touch").scale(if s.moved { motion::PRESSED } else { 1.0 }));
    let touch = touch.motion(motion::TOUCH);
    // A card that turns into something larger.
    let card = |key: &str, side: (f32, f32)| {
        el().key(key.to_owned()).size(side.0, side.1).fill(look.accent).radius(corner::ROW).matched("card")
    };
    let turn = if s.moved { card("tab", (140.0, 56.0)) } else { card("card", (60.0, 28.0)) };
    let turn = across(turn.matched_motion(motion::TURN));
    let sent = el().key(format!("sent-{}", s.moved)).size(90.0, 26.0).fill(look.selected).radius(corner::ROW);
    let sent = across(sent.matched("sent").matched_motion(motion::SEND));

    let rows = (0..3).filter(|_| s.moved).map(|at| {
        let bar = el().key(format!("arrives-{at}")).size(200.0, 14.0).fill(look.selected).radius(corner::ROW);
        bar.transition(motion::arrive()).enter_delay(motion::delay(at, 3))
    });
    let arrive = col().justify_center().gap(space::XS).children(rows);
    let grow = el().key("grows").w(200.0).fill(look.selected).radius(corner::ROW);
    let grow = row().items_center().child(grow.animated_height(if s.moved { 56.0 } else { 16.0 }, motion::GROW));
    let folded = el().w(200.0).clip_soft(0.0).animated_height_auto(!s.moved, motion::FOLD);
    let folded = folded.key("folds").child(el().size(200.0, 40.0).fill(look.selected).radius(corner::ROW));
    let fold = col().justify_center().gap(space::XS).child(words("Worked for 2m 14s")).child(folded);
    let aside = row().items_center().gap(space::S).child(block()).children(s.moved.then(|| {
        let gap = el().key("gap").size(size::PROJECT, size::PROJECT).border(size::LINE, look.muted);
        gap.radius(corner::PROJECT).transition(rune::Transition::opacity())
    }));
    let aside = aside.child(block().key("aside")).motion(motion::ASIDE);
    let pop = row()
        .items_center()
        .children(s.moved.then(|| look::reaction(look, "👍", 1).key("reaction").transition(motion::pop())));

    // What an agent does shows only while it does it.
    let dot = || el().size(8.0, 8.0).radius(4.0).fill(look.text);
    let face = |name: &str| look::picture(look, name, size::PICTURE);
    let thinks = row().items_center().child(if s.moved { face("maps").looping(motion::THINKS) } else { face("maps") });
    let dots = (0..3).map(|at| if s.moved { dot().looping(motion::runs(at)) } else { dot() });
    let runs = row().items_center().gap(space::XS).children(dots);
    let mark = |key: &str, color| el().key(format!("{key}-{}", s.plays)).size(16.0, 16.0).radius(8.0).fill(color);
    let once = |mark: El, frames| if s.plays == 0 { mark } else { mark.sequence(frames) };
    let waits = row().items_center().child(once(mark("waits", look.waits), motion::waits()));
    let cheer = row().items_center().child(once(mark("cheer", look.done), motion::celebrate()));

    let left = [
        lane("TOUCH", "a press, a hover", touch),
        lane("TURN", "a card into its tab", turn),
        lane("GLIDE", "chat and display", across(block().key("glides")).motion(motion::GLIDE)),
        lane("SEND", "a sent message", sent),
        lane("ARRIVE", "new rows", arrive),
        lane("GROW", "a streamed answer", grow),
        lane("FOLD", "a finished turn", fold),
    ];
    let right = [
        lane("ASIDE", "what is dragged", aside),
        lane("POP", "a reaction", pop),
        lane("THINKS", "while it thinks", thinks),
        lane("runs", "while a tool runs", runs),
        lane("waits", "it begins to wait", waits),
        lane("celebrate", "a merge", cheer),
    ];
    let play = look::button(look, "play", if s.moved { "Back" } else { "Play" });
    let play = play.press_scale(motion::PRESSED).on_press(|s: &mut Moves, _: &mut Tx| {
        s.moved = !s.moved;
        s.plays += 1;
    });
    let column = |lanes: Vec<El>| col().gap(space::M).children(lanes);
    col()
        .w_full()
        .h_full()
        .fill(look.chat)
        .padding(space::XL)
        .gap(space::L)
        .child(row().child(play))
        .child(row().gap(space::XL).child(column(left.into())).child(column(right.into())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 60.0;

    fn drawn(less: bool) -> rune::Runtime<Moves> {
        let mut drawn = host::draw(Moves { look: Look::dark(), moved: false, plays: 0 }, (980.0, 720.0), sheet);
        drawn.set_system_reduced_motion(less);
        drawn.frame(FRAME);
        drawn
    }

    fn run(drawn: &mut rune::Runtime<Moves>, frames: usize) {
        for _ in 0..frames {
            drawn.frame(FRAME);
        }
    }

    /// Where the block that glides is.
    fn place(drawn: &mut rune::Runtime<Moves>) -> f32 {
        drawn.find("glides").unwrap().0
    }

    #[test]
    fn a_click_in_the_middle_turns_it_around() {
        for less in [false, true] {
            let mut drawn = drawn(less);
            let start = place(&mut drawn);
            host::click(&mut drawn, "play");
            run(&mut drawn, 5);
            let gone = place(&mut drawn) - start;
            let whole = LANE - 2.0 * space::M - size::PROJECT;
            // Less motion puts it there at once.
            let expected = if less { whole - 0.5..whole + 0.5 } else { 5.0..whole - 5.0 };
            assert!(expected.contains(&gone), "{gone} of {whole}, with less motion: {less}");
            host::click(&mut drawn, "play");
            assert!(!drawn.state.moved, "the button works while everything moves, with less motion: {less}");
            run(&mut drawn, 120);
            assert!((place(&mut drawn) - start).abs() < 0.5);
        }
    }

    #[test]
    fn what_has_moved_is_still() {
        let mut drawn = drawn(false);
        host::click(&mut drawn, "play");
        host::click(&mut drawn, "play");
        let busy = (0..600).take_while(|_| drawn.frame(FRAME)).count();
        assert!((10..200).contains(&busy), "it asked for {busy} frames");
        assert!((0..60).all(|_| !drawn.frame(FRAME)), "nothing changes, so nothing is drawn");
    }
}
