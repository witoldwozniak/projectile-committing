//! What an approval, a question and the question about a used-up limit are drawn with.
//!
//! The card stands at the bottom of its column, and its buttons at the bottom of the card. So whatever changes above them,
//! such as another request that joins the line, never moves them under the pointer.

use look::{Look, Ringed, corner, motion, size, space, text};
use rune::{Anim, El, ScrollSpec, Transition, Tx, col, el, row};

use crate::ApprovalsHost;

/// What a card is about. The rest of it goes below.
pub struct Card<'a> {
    pub look: &'a Look,
    /// Names what waits, for the keys in it.
    pub id: &'a str,
    /// The session it stands in.
    pub place: &'a str,
    /// The whole card scrolls: see [`crate::Room`].
    pub low: bool,
    pub children: Vec<El>,
}

impl<'a> Card<'a> {
    pub fn new<H: ApprovalsHost>(s: &'a H, place: &'a str, id: &'a str) -> Card<'a> {
        Card { look: s.look(), id, place, low: s.approvals().low(place), children: Vec::new() }
    }

    pub fn add(&mut self, child: El) {
        self.children.push(child);
    }

    /// The whole of it. `buttons` stand at its bottom, on the right.
    pub fn view<H: ApprovalsHost>(self, buttons: Vec<El>) -> El {
        let look = self.look;
        let place = self.place.to_owned();
        let (card, session) = (key(self.id), crate::session_of(&place).0.to_owned());
        // What waits is where the pointer goes, so it appears in its place: it fades in, and nothing slides.
        let appears = Transition::opacity();
        let buttons =
            row().w_full().shrink_by(0.0).flex_wrap().justify_end().gap(space::S).children(buttons).instant_changes();
        let buttons =
            buttons.on_layout(move |s: &mut H, [_, y, _, h]| s.approvals_mut().room(&place).buttons = Some(y + h));
        let inside = col()
            .grow(1.0)
            .min_w(0.0)
            .min_h(0.0)
            .gap(space::S)
            .px(space::M)
            .py(space::M)
            .children(self.children)
            .child(buttons);
        row()
            .key(key(self.id))
            .role("alert")
            // It takes the keyboard from the text box when it appears, and no key does anything on it: what somebody was
            // typing must not press a button, and goes on in their message. Tab goes on to the first button.
            .focusable(true)
            .on_key(move |s: &mut H, ev: &rune::KeyEvent, tx: &mut Tx| {
                tx.focused() == Some(&*card) && s.typed(&session, ev)
            })
            .w_full()
            .min_h(0.0)
            .shrink()
            .radius(corner::ROW)
            .border(size::LINE, look.line)
            .fill(look.sunken)
            .child(el().w(3.0).h_full().shrink_by(0.0).fill(look.waits))
            .child(inside)
            .transition(appears)
            .transition_motion(motion::ARRIVE.enter, Anim::INSTANT)
    }
}

const KEY: &str = "request-";

/// The key of the card about `id`.
pub fn key(id: &str) -> String {
    format!("{KEY}{id}")
}

/// Whether Rune's path of an element leads to a card, or into one. A key with a slash has a mark in front there.
pub fn leads_here(path: &str) -> bool {
    path.split('/').any(|part| part.trim_start_matches("#!").starts_with(KEY))
}

/// The dot in front of who waits. It nods twice when the card appears.
pub fn waits(look: &Look, id: &str) -> El {
    let dot = el().key(format!("waits-{id}")).size(8.0, 8.0).shrink_by(0.0).radius(4.0).fill(look.waits);
    dot.sequence(motion::waits())
}

pub fn words(look: &Look, words: impl Into<String>) -> El {
    rune::text(words.into()).font(text::BODY).color(look.text).wrap_anywhere().min_w(0.0)
}

pub fn note(look: &Look, words: impl Into<String>) -> El {
    rune::text(words.into()).font(text::SMALL).color(look.muted).wrap_anywhere().min_w(0.0)
}

pub fn title(look: &Look, words: impl Into<String>) -> El {
    rune::text(words.into()).font(text::NAME).color(look.text).wrap_anywhere().min_w(0.0)
}

/// What a tool is given, exactly as it is, apart from [`plain`]. It wraps and is never cut.
pub fn code(look: &Look, words: &str) -> El {
    rune::text(plain(words)).font(text::CODE).color(look.text).wrap_anywhere().selectable(true).min_w(0.0)
}

/// A button. `press` is `None` while it can't be used.
///
/// A click never brings the keyboard to it, whether it counts or not: whoever goes on writing would press it with their next
/// space. Only Tab goes there.
pub fn button<H: ApprovalsHost>(
    look: &Look,
    key: String,
    says: &str,
    press: Option<impl Fn(&mut H, &mut Tx) + 'static>,
) -> El {
    let button = look::wrapping_button(look, &key, says).preserve_focus_on_press(true);
    match press {
        Some(press) => button.press_scale(motion::PRESSED).on_press(press).on_pressing_change(|s: &mut H, on, _| {
            let now = s.approvals().now();
            let press = &mut s.approvals_mut().press;
            match press {
                Some((_, ended)) if !on => *ended = true,
                _ if on => *press = Some((now, false)),
                _ => {}
            }
        }),
        None => button.opacity(0.5).disabled(true).focusable(false),
    }
}

/// The button that does what was asked for.
pub fn main(look: &Look, button: El) -> El {
    // The ring of the others has the color of this one.
    button.fill(look.accent).hover(look.accent.mix(rune::Color::WHITE, 0.12)).ring(look)
}

/// A line of code in its box: what scrolls gets this low and no lower.
const LEAST: f32 = 28.0;
/// The same for the line that says who asks.
const LEAST_HEAD: f32 = 23.0;

/// How tall the line that says who asks gets before it scrolls: names can be long.
const HEAD: f32 = 124.0;

/// How much of the missing room that line gives, where the other parts give 1: it names the tool, so it goes last.
const HEAD_GIVES: f32 = 0.05;

/// The room under the buttons, down to the end of the foot.
pub const UNDER: f32 = space::M + size::LINE + space::S;

impl Card<'_> {
    /// Adds something that can be long, in a box of at most `most`. When it doesn't fit, a line under it says so, and how
    /// much there is in all: nobody may think that they read all of it. `about` says it, such as "84 lines in all", or
    /// empty.
    pub fn long<H: ApprovalsHost>(&mut self, s: &H, name: &str, most: f32, about: &str, what: El) {
        let key = format!("{name}-{}", self.id);
        // When all of the card scrolls, nothing in it does by itself.
        let what = if self.low { what.key(key) } else { scrolls(s, key, (LEAST, most), about, what) };
        self.add(what);
    }

    /// Adds the line that says who asks.
    pub fn head<H: ApprovalsHost>(&mut self, s: &H, what: El) {
        let key = format!("asks-{}", self.id);
        self.add(if self.low {
            what.key(key)
        } else {
            scrolls(s, key, (LEAST_HEAD, HEAD), "", what).shrink_by(HEAD_GIVES)
        });
        let changed = s.approvals().places.get(self.place).and_then(|stands| stands.changed);
        self.children.extend(changed.map(|says| note(self.look, says).color(self.look.waits).shrink_by(0.0)));
    }
}

fn scrolls<H: ApprovalsHost>(s: &H, key: String, (least, most): (f32, f32), about: &str, what: El) -> El {
    let look = s.look();
    let at_end = s.approvals().ends.get(&key).copied();
    let area = col().key(key.clone()).w_full().max_h(most).min_h(least).shrink().scroll(ScrollSpec::default());
    let area = area.on_at_bottom(at_bottom::<H>(key)).child(what);
    let line = at_end.map(|end| more(look, end, if end { "The end" } else { "More below, scroll to read it" }, about));
    // The line under it can need several lines of its own, so the whole is as high as both need.
    col().w_full().shrink().gap(space::XS).child(area).children(line)
}

/// Notes whether the end of what has the key `key` is on screen.
pub fn at_bottom<H: ApprovalsHost>(key: String) -> impl Fn(&mut H, bool) + 'static {
    move |s: &mut H, end| {
        let ends = &mut s.approvals_mut().ends;
        // What fits is at its end from the start, and has no line under it.
        if !end || ends.contains_key(&key) {
            ends.insert(key.clone(), end);
        }
    }
}

/// The line under something that doesn't fit.
pub fn more(look: &Look, end: bool, says: &str, about: &str) -> El {
    let about = if about.is_empty() { String::new() } else { format!(" · {about}") };
    let color = if end { look.muted } else { look.waits };
    note(look, format!("{says}{about}")).color(color).shrink_by(0.0)
}

/// How much there is of `text`.
pub fn amount(text: &str) -> String {
    match (text.lines().count(), text.chars().count()) {
        (0 | 1, 1) => "1 character".into(),
        (0 | 1, characters) => format!("{characters} characters"),
        // Long lines say more than their number.
        (lines, characters) if characters > lines * 200 => format!("{lines} lines, {characters} characters"),
        (lines, _) => format!("{lines} lines"),
    }
}

/// A row that can be picked, with a mark in front. `square`: several can be.
pub struct Pick<'a> {
    pub key: String,
    pub label: &'a str,
    pub about: &'a str,
    pub on: bool,
    pub square: bool,
}

impl Pick<'_> {
    pub fn view<H: ApprovalsHost>(self, look: &Look, press: Option<impl Fn(&mut H, &mut Tx) + 'static>) -> El {
        let edge = if self.square { 3.0 } else { 7.0 };
        let mark = el()
            .size(16.0, 16.0)
            .shrink_by(0.0)
            .center()
            .radius(edge)
            .border(size::LINE, if self.on { look.link } else { look.muted })
            .children(self.on.then(|| el().size(8.0, 8.0).radius(edge / 2.0).fill(look.link)));
        let about = (!self.about.is_empty()).then(|| note(look, self.about));
        let says = col().grow(1.0).min_w(0.0).child(words(look, self.label)).children(about);
        let row = row()
            .key(self.key)
            .role(if self.square { "checkbox" } else { "radio" })
            .label(self.label.to_owned())
            .checked(self.on)
            .w_full()
            .shrink_by(0.0)
            .items_center()
            .gap(space::S)
            .px(space::S)
            .py(space::XS)
            .min_h(look.row)
            // As for [`button`].
            .preserve_focus_on_press(true)
            .radius(corner::ROW)
            .fill(if self.on { look.selected } else { look.sunken })
            .motion(motion::TOUCH)
            .child(mark)
            .child(says);
        match press {
            Some(press) => row.focusable(true).ring(look).hover(look.raised).on_press(press),
            None => row.opacity(0.5).disabled(true),
        }
    }
}

/// Everything on a card that somebody decides by goes through this.
pub use look::unseen::{name, spelled as plain};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_in_a_command_hides() {
        assert_eq!(plain("rm a\n\tls"), "rm a\n\tls");
        assert_eq!(plain("ls \u{202e}txt.sh\r\u{200b}\u{a0}"), "ls ⟨U+202E⟩txt.sh⟨U+000D⟩⟨U+200B⟩⟨U+00A0⟩");
        assert_eq!(plain("żółw 🐢"), "żółw 🐢");
        assert_eq!(plain("a\u{e000}b\u{fe00}"), "a⟨U+E000⟩b⟨U+FE00⟩");
    }

    #[test]
    fn an_amount_is_in_lines_or_in_characters() {
        assert_eq!([amount("ls"), amount("a\nb\nc")], ["2 characters", "3 lines"]);
        assert_eq!(amount(&format!("a\n{}", "b".repeat(7000))), "2 lines, 7002 characters");
    }
}
