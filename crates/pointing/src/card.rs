//! The card above the text box: everything that would go into the message, before anything does.

use look::{Look, corner, size, space, text};
use rune::{El, SurfaceFit, Tx, col, el, row};
use rune_theme_opencode::icons;

use crate::{Offer, PointingHost, add, dismiss, message, words};

/// How high a picture is, small and large, and all of what goes out together. The rest scrolls.
const SMALL: f32 = 120.0;
const LARGE: f32 = 420.0;
const MOST: f32 = 460.0;

/// The recording that waits, above the text box of `session` or of the thread it is. `None` when there is none.
pub fn view<H: PointingHost>(s: &H, session: &str) -> Option<El> {
    let look: &Look = s.look();
    let state = s.pointing();
    let offer = state.offers.first()?;
    let root = s.store().root(session).to_owned();
    let to = offer.session.clone().unwrap_or(root);
    let id = offer.pointed.id.clone();
    let more = match state.offers.len() - 1 {
        0 => String::new(),
        more => format!(" ({more} more after this)"),
    };
    let title = format!("A capture from Hex, {} long{more}", words::clock(offer.pointed.length));
    let close = look::icon_button(look, "capture-dismiss", "Don't use it. Hex keeps it.", &icons::CLOSE_SMALL);
    let close = {
        let id = id.clone();
        close.on_press(move |s: &mut H, _: &mut Tx| dismiss(s, &id))
    };
    let heading = row()
        .w_full()
        .shrink_by(0.0)
        .items_center()
        .gap(space::S)
        .child(rune::text(title.clone()).font(text::NAME).color(look.text).truncate().grow(1.0).min_w(0.0))
        .child(close);
    let notes = [
        offer.deleted.then(|| "The conversation it was made in was deleted. It can go into this one.".to_owned()),
        (to != session).then(|| format!("It was made in # {}.", s.name(&to))),
        offer
            .pointed
            .sent
            .then(|| "Hex has sent it to an agent already. Adding it here sends it once more.".to_owned()),
    ];
    let notes = notes.into_iter().flatten().map(|note| say(note, look.waits));
    let body = (to == session).then(|| body(s, look, offer, session));
    let go = if to == session {
        let button = look::button(look, "capture-add", "Add to the message").fill(look.accent).hover(look.accent);
        button.on_press(move |s: &mut H, tx: &mut Tx| add(s, &id, &to, tx))
    } else {
        look::button(look, "capture-go", "Go there").on_press(move |s: &mut H, tx: &mut Tx| {
            if crate::settled(s) {
                s.go(host::Place::Session(to.clone()), tx);
            }
        })
    };
    let foot = row()
        .w_full()
        .shrink_by(0.0)
        .items_center()
        .gap(space::M)
        .child(go)
        .child(say("Nothing is sent until you send the message.".to_owned(), look.muted).grow(1.0));
    let card = col()
        .key("capture")
        .role("group")
        .label(title)
        .w_full()
        .shrink_by(1.0)
        .min_h(0.0)
        .gap(space::S)
        .padding(space::M)
        .radius(corner::ROW)
        .fill(look.sunken)
        .border(size::LINE, look.line)
        .transition(look::motion::arrive())
        .child(heading)
        .children(notes)
        .children(body)
        .child(foot);
    Some(col().w_full().shrink_by(1.0).min_h(0.0).px(space::L).pb(space::S).child(card))
}

/// The pictures and the words, as they go out.
fn body<H: PointingHost>(s: &H, look: &Look, offer: &Offer, session: &str) -> El {
    let large = s.pointing().large;
    let pictures = offer.pointed.pictures.iter().enumerate().map(|(at, picture)| {
        let open = large == Some(at);
        let [width, height] = picture.size.map(|side| side.max(1) as f32);
        let high = if open { LARGE.min(height) } else { SMALL };
        let says = format!("Picture {}, {}", at + 1, if open { "make it smaller" } else { "look at it larger" });
        el().key(format!("capture-picture-{at}"))
            .role("button")
            .label(says.clone())
            .help(says)
            .focusable(true)
            .focus_ring(2.0, 0.0, look.accent)
            // It gets smaller with the card and keeps its shape.
            .w_full()
            .max_w(high * width / height)
            .aspect_fit(width / height)
            .radius(corner::ROW)
            .pixels_fit(&picture.pixels, SurfaceFit::Fit)
            .on_press(move |s: &mut H, _: &mut Tx| {
                let large = &mut s.pointing_mut().large;
                *large = if *large == Some(at) { None } else { Some(at) };
            })
    });
    let pictures: Vec<El> = pictures.collect();
    let pictures = (!pictures.is_empty())
        .then(|| row().key("capture-pictures").w_full().flex_wrap().gap(space::S).children(pictures));
    let silent = offer.pointed.said.is_empty().then(|| match &offer.pointed.silent {
        Some(why) => format!("There are no words: {why}"),
        None => "Nothing was said.".to_owned(),
    });
    let goes =
        rune::text(message(s, offer, session)).key("capture-words").font(text::BODY).color(look.text).wrap().w_full();
    let silent = silent.map(|silent| say(silent, look.muted));
    let all = col().w_full().shrink_by(0.0).gap(space::S).children(silent).child(goes).children(pictures);
    // The text box and the buttons stay on screen, also in a low window.
    col()
        .key("capture-scroll")
        .w_full()
        .shrink_by(1.0)
        .min_h(0.0)
        .max_h(MOST)
        .scroll(rune::ScrollSpec { stick_bottom: false })
        .child(all)
}

fn say(words: String, color: rune::Color) -> El {
    rune::text(words).font(text::SMALL).color(color).wrap().min_w(0.0)
}
