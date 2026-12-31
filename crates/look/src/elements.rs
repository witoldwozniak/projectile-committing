use rune::{Color, El, Icon, LinkPaint, Span, col, el, icon, row};
use rune_kit::Markdown;

use crate::{Look, Tint, corner, letters, size, space, text};

/// The round picture of a person or an agent.
pub fn picture(look: &Look, name: &str, size: f32) -> El {
    let letter = letters(name).chars().take(1).collect::<String>();
    lettered(look, look.tint(name), letter, size).radius(size / 2.0)
}

/// The square icon of a project.
pub fn project(look: &Look, name: &str, size: f32) -> El {
    lettered(look, look.tint(name), letters(name), size).radius(corner::PROJECT)
}

fn lettered(look: &Look, tint: Tint, letters: String, size: f32) -> El {
    let style = rune::TextStyle::new((size * 0.36).round(), 700.0);
    let letters = rune::text(letters).font(style).color(look.on_fill);
    el().size(size, size).shrink_by(0.0).center().fill(tint.fill).child(letters)
}

/// The small label behind a name: the model, or the project it comes from.
pub fn badge(look: &Look, words: &str) -> El {
    let words = rune::text(words.to_uppercase()).font(text::BADGE).color(look.text).nowrap();
    el().shrink_by(0.0).px(5.0).py(1.0).radius(corner::ROW).fill(look.selected).child(words)
}

/// A button with words on it. Add `on_press`.
pub fn button(look: &Look, key: &str, words: &str) -> El {
    pressable(look, key, words)
        .h(look.row)
        .px(space::M)
        .fill(look.raised)
        .border(size::LINE, look.edge())
        .child(rune::text(words.to_owned()).font(text::BODY).color(look.text).nowrap())
}

/// Makes `button` the one that does what the user most likely came for. It stays blue under the pointer.
pub fn main(look: &Look, button: El) -> El {
    // The ring of the others has the color of this one.
    button
        .fill(look.accent)
        .hover(look.accent.mix(Color::WHITE, 0.12))
        .press(look.accent)
        .border(0.0, look.accent)
        .ring(look)
}

/// The ground of a few choices beside each other, of which one holds: see [`choice`]. `says` is what is chosen, for a screen
/// reader.
pub fn choices(look: &Look, key: &str, says: &str) -> El {
    row()
        .key(key.to_owned())
        .role("radiogroup")
        .label(says.to_owned())
        .max_w_full()
        .flex_wrap()
        .items_center()
        .padding(AROUND)
        .gap(AROUND)
        .radius(corner::ROW)
        .fill(look.sunken)
}

/// How much of the ground of [`choices`] is seen around each.
const AROUND: f32 = 2.0;

/// One of them. `here`: it holds. Add `on_press`.
pub fn choice(look: &Look, key: &str, words: &str, here: bool) -> El {
    let color = if here { look.on_fill } else { look.muted };
    let cell = pressable(look, key, words)
        .role("radio")
        .checked(here)
        // A finger needs all of it.
        .h(if look.row >= size::TOUCH { look.row } else { look.row - 2.0 * AROUND })
        .px(space::M)
        .child(rune::text(words.to_owned()).font(text::BODY).color(color).nowrap());
    if here { main(look, cell) } else { cell }
}

/// The same for words that a narrow place can't hold in one line, as on a phone with large letters: they wrap, and the
/// button grows with them.
pub fn wrapping_button(look: &Look, key: &str, words: &str) -> El {
    let label = rune::text(words.to_owned()).font(text::BODY).color(look.text);
    pressable(look, key, words)
        .min_h(look.row)
        .max_w_full()
        .px(space::M)
        .py(space::XS)
        .fill(look.raised)
        .border(size::LINE, look.edge())
        .child(label.wrap().align(rune::Align::Center).min_w(0.0).shrink())
}

/// A button with a picture on it. `says` is what it does, for the tooltip and for a screen reader. Add `on_press`.
pub fn icon_button(look: &Look, key: &str, says: &str, glyph: &'static Icon) -> El {
    pressable(look, key, says)
        .size(look.icon, look.icon)
        .help(says.to_owned())
        .child(icon(glyph, size::SIGN).color(look.muted))
}

/// The one ring that shows what has the keyboard. Nothing else in the app sets one, so that it is always the same and always
/// in a color that can be seen: [`Look::text`], also on a button that is filled.
pub trait Ringed {
    /// Around it, outside.
    fn ring(self, look: &Look) -> El;
    /// Along its edge, inside: for what touches the next thing, or is cut off at its edge.
    fn ring_inside(self, look: &Look) -> El;
    /// Along its edge too, while something in it has the keyboard that draws no ring, such as a field without a box.
    fn ring_within(self, look: &Look) -> El;
}

impl Ringed for El {
    fn ring(self, look: &Look) -> El {
        self.focus_ring(size::RING, 0.0, look.text)
    }
    fn ring_inside(self, look: &Look) -> El {
        self.focus_ring(size::RING, -size::RING, look.text)
    }
    fn ring_within(self, look: &Look) -> El {
        self.focus_visible_within_ring(size::RING, -size::RING, look.text)
    }
}

/// The ring inside the element with the key `key`, as its last child: for one whose other children reach its edge, and would be
/// drawn over its own ring. Give that one `no_focus_ring`.
pub fn ring_over(look: &Look, key: &str) -> El {
    let over = el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0));
    over.focus_ring_for(key.to_owned(), size::RING, -size::RING, look.text)
}

/// Gives the same ring to whatever sets none, such as a part of Rune's. Call it in the view of each window.
pub fn rings<S: 'static>(look: &Look, cx: &mut rune::Cx<S>) {
    cx.focus_ring(size::RING, 0.0, look.text);
}

/// Draws the ring around the links to `focused` in `words`, which is where the link with the keyboard leads. Rune draws none
/// there by itself.
pub fn ringed_link(words: Markdown, look: &Look, focused: Option<&str>) -> Markdown {
    let Some(focused) = focused.map(str::to_owned) else { return words };
    let (link, under, ring) = (look.link, look.selected, (look.text, size::RING));
    let is = focused.clone();
    let style = move |to: &str| {
        let paint = LinkPaint::new().color(link).bg(under);
        (to == is).then(|| (Span::new(0, 0).color(link).bg(under, size::RING), LinkPaint { ring: Some(ring), ..paint }))
    };
    words.link_style(style).link_ring(move |to| (to == focused).then_some(ring))
}

fn pressable(look: &Look, key: &str, says: &str) -> El {
    el().key(key.to_owned())
        .role("button")
        .label(says.to_owned())
        .focusable(true)
        .shrink_by(0.0)
        .center()
        .radius(corner::ROW)
        .hover(look.selected)
        .press(look.line)
        .ring(look)
}

/// An emoji under a message, with how many gave it. Add `key` and `on_press`.
pub fn reaction(look: &Look, emoji: &str, count: usize) -> El {
    row()
        .shrink_by(0.0)
        .items_center()
        .gap(space::XS)
        .px(space::S)
        .h(size::LOW)
        .radius(corner::MENU)
        .fill(look.raised)
        .hover(look.selected)
        .child(rune::text(emoji.to_owned()).font(text::BODY))
        .child(rune::text(count.to_string()).font(text::SMALL).color(look.muted))
}

/// What goes on, as a word at the end of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Waits,
    Works,
    Done,
    Failed,
    Quiet,
}

impl Mark {
    pub const ALL: [Mark; 5] = [Mark::Waits, Mark::Works, Mark::Done, Mark::Failed, Mark::Quiet];

    /// The sign before its word. What ended well has one, so that it differs from the rest without a color. It is a letter
    /// of the font and stands in the same text as the word, so whoever draws it still says how the words break.
    pub fn sign(self) -> Option<char> {
        (self == Mark::Done).then_some('\u{2713}')
    }
}

impl Look {
    /// The color of a state, for every view. Only what needs the user and what failed has one: the rest asks nothing of
    /// them, and is told by its word or its sign.
    pub fn state(&self, mark: Mark) -> Color {
        match mark {
            Mark::Waits => self.waits,
            Mark::Failed => self.failed,
            Mark::Works | Mark::Done | Mark::Quiet => self.muted,
        }
    }
}

/// The word of a state in its color, with its sign. It is one text that doesn't break: add `wrap` or `truncate` for
/// another way.
pub fn mark(look: &Look, mark: Mark, words: &str) -> El {
    let said = match mark.sign().filter(|_| !words.is_empty()) {
        Some(sign) => format!("{sign} {words}"),
        None => words.to_owned(),
    };
    rune::text(said).font(text::SMALL).color(look.state(mark)).nowrap()
}

/// The small word behind a name that says where it belongs, such as the project of a task. It is quiet: [`badge`] is for
/// what a name can't be told without.
pub fn label(look: &Look, words: &str) -> El {
    rune::text(words.to_owned()).font(text::SMALL).color(look.muted).nowrap().shrink_by(0.0)
}

/// The line between two columns.
pub fn line_down(look: &Look) -> El {
    col().w(size::LINE).h_full().shrink_by(0.0).fill(look.line)
}

/// The line under a heading.
pub fn line_across(look: &Look) -> El {
    row().h(size::LINE).w_full().shrink_by(0.0).fill(look.line)
}
