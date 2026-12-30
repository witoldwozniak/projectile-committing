//! What can be opened or made, as rows with a line icon and as tiles in the color of a kind of file.

use rune::{Color, El, Icon, el, icon, row};
use rune_theme_opencode::icons;

use crate::{Look, Ringed, corner, space, text};

/// How far apart the rows are on a page of their own.
const ROOMY: f32 = 48.0;
/// And above something else.
const COMPACT: f32 = 36.0;
/// The square with the icon of a kind, on a page of its own and above something else.
const TILES: [f32; 2] = [34.0, 28.0];
/// How much of its color a tile has.
const SHADE: f32 = 0.16;

/// The kinds of files that can be made, in the order in which they are offered.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Document,
    Slides,
    Design,
    Sheet,
    Data,
    Whiteboard,
    Build,
}

impl Kind {
    pub const ALL: [Kind; 7] =
        [Kind::Document, Kind::Slides, Kind::Design, Kind::Sheet, Kind::Data, Kind::Whiteboard, Kind::Build];

    /// What stands beside its icon.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Document => "Document",
            Kind::Slides => "Presentation",
            Kind::Design => "Design",
            Kind::Sheet => "Sheet",
            Kind::Data => "Data",
            Kind::Whiteboard => "Whiteboard",
            Kind::Build => "3D build",
        }
    }

    pub fn glyph(self) -> &'static Icon {
        match self {
            Kind::Document => &DOCUMENT,
            Kind::Slides => &SLIDES,
            Kind::Design => &DESIGN,
            Kind::Sheet => &SHEET,
            Kind::Data => &DATA,
            Kind::Whiteboard => &WHITEBOARD,
            Kind::Build => &icons::CUBE,
        }
    }
}

macro_rules! drawn {
    ($($name:ident $body:literal)*) => {
        $(pub static $name: Icon = Icon {
            name: stringify!($name),
            view: 16.0,
            body: concat!(
                r#"<g fill="none" stroke="currentColor" stroke-linecap="round" stroke-linejoin="round">"#,
                $body,
                "</g>"
            ),
        };)*
    };
}

// Drawn for this app, in the size and weight of OpenCode's icons.
drawn! {
    DOCUMENT r#"<path d="M3.5 1.5H9.5L12.5 4.5V14.5H3.5ZM9.5 1.5V4.5H12.5M6 8H10M6 11H10"/>"#
    SLIDES r#"<path d="M1.5 2.5H14.5V10.5H1.5ZM8 10.5V12.5M4.5 14.5L8 12.5L11.5 14.5"/>"#
    DESIGN r#"<path d="M6.5 9.5H1.5V1.5H9.5V6.5"/><circle cx="10.5" cy="10.5" r="4"/>"#
    SHEET r#"<path d="M1.5 2.5H14.5V13.5H1.5ZM1.5 6.5H14.5M1.5 10H14.5M6 2.5V13.5"/>"#
    DATA r#"<ellipse cx="8" cy="3.5" rx="5.5" ry="2"/><path d="M2.5 3.5V12.5C2.5 13.6 5 14.5 8 14.5S13.5 13.6 13.5 12.5V3.5M2.5 8C2.5 9.1 5 10 8 10S13.5 9.1 13.5 8"/>"#
    WHITEBOARD r#"<path d="M1.5 2.5H14.5V13.5H1.5ZM4 9.5C5 5.5 6.8 5.5 7.2 8S9.2 10.5 12 6"/>"#
    CHANGES r#"<path d="M2.5 1.5H13.5V14.5H2.5ZM8 4V8M6 6H10M6 11H10"/>"#
    DUEL r#"<path d="M1.5 3.5H6.5V12.5H1.5ZM9.5 3.5H14.5V12.5H9.5Z"/>"#
    TEMPORARY r#"<circle cx="8" cy="8" r="6.5"/><path d="M8 4.5V8L10.5 9.5"/>"#
}

fn pressed(look: &Look, key: &str, says: &str) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(says.to_owned())
        .focusable(true)
        .shrink_by(0.0)
        .items_center()
        .gap(space::M)
        .px(space::S)
        .radius(corner::ROW)
        .hover(look.hover)
        .press(look.selected)
        .ring_inside(look)
}

/// How high a row and a tile are. `roomy`: on a page of its own.
pub fn entry_height(look: &Look, roomy: bool) -> f32 {
    look.row.max(if roomy { ROOMY } else { COMPACT })
}

/// A row for something that can be opened: its icon and its name. `says` is what it does, for a screen reader. Add what else
/// is to be known as [`detail`], and `on_press`.
pub fn entry(look: &Look, key: &str, says: &str, glyph: &'static Icon, name: &str, roomy: bool) -> El {
    named(look, key, says, glyph, name, look.text).h(entry_height(look, roomy))
}

fn named(look: &Look, key: &str, says: &str, glyph: &'static Icon, name: &str, color: Color) -> El {
    pressed(look, key, says)
        .w_full()
        .child(icon(glyph, 20.0).color(look.muted).shrink_by(0.0))
        .child(rune::text(name.to_owned()).font(text::BODY).color(color).truncate().min_w(0.0))
}

/// The same for something at the end of the list that is seldom needed.
pub fn seldom_entry(look: &Look, key: &str, says: &str, glyph: &'static Icon, name: &str) -> El {
    named(look, key, says, glyph, name, look.muted).h(entry_height(look, false))
}

/// The same for something that matters less, or belongs to the row above. Its name begins where theirs do.
pub fn quiet_entry(look: &Look, key: &str, says: &str, name: &str) -> El {
    pressed(look, key, says)
        .w_full()
        .h(look.row)
        .pl(space::S + 20.0 + space::M)
        .child(rune::text(name.to_owned()).font(text::BODY).color(look.muted).truncate().min_w(0.0))
}

/// What is quietly said behind a name. Where there is no room for both, it is cut first.
pub fn detail(words: impl Into<String>, color: Color) -> El {
    rune::text(words.into()).font(text::SMALL).color(color).truncate().min_w(0.0).shrink_by(1000.0)
}

/// The small heading above a group of them.
pub fn entries_heading(look: &Look, words: &str) -> El {
    row()
        .px(space::S)
        .py(space::XS)
        .child(rune::text(words.to_owned()).role("heading").font(text::SMALL).color(look.muted))
}

/// Something that can be made: a square in the color of its kind, and its name. Add `on_press`.
pub fn tile(look: &Look, key: &str, says: &str, kind: Kind, roomy: bool) -> El {
    let color = look.kind(kind);
    let (side, glyph) = if roomy { (TILES[0], 18.0) } else { (TILES[1], 16.0) };
    let square = el().size(side, side).shrink_by(0.0).center().radius(corner::ROW).fill(color.alpha(SHADE));
    pressed(look, key, says)
        .h(entry_height(look, roomy))
        .child(square.child(icon(kind.glyph(), glyph).color(color)))
        .child(rune::text(kind.name()).font(text::BODY).color(look.text).truncate().min_w(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 3 to 1 is what WCAG wants for a picture. The name beside it is plain text.
    #[test]
    fn the_icon_of_each_kind_can_be_seen_on_its_tile() {
        for look in [Look::dark(), Look::lighter()] {
            for kind in Kind::ALL {
                let color = look.kind(kind);
                for ground in [look.chat, look.side] {
                    let seen = crate::tests::contrast(color, ground.mix(color, SHADE));
                    assert!(seen >= 3.0, "{kind:?}: {seen:.1}");
                }
            }
        }
    }

    #[test]
    fn each_kind_has_a_color_and_an_icon_of_its_own() {
        let look = Look::dark();
        for (at, kind) in Kind::ALL.into_iter().enumerate() {
            for other in &Kind::ALL[at + 1..] {
                assert_ne!(look.kind(kind), look.kind(*other));
                assert_ne!(kind.glyph().body, other.glyph().body);
            }
        }
    }
}
