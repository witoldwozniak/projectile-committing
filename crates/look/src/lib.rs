//! How the app looks: colors, corners, type and spacing, as in "What the window looks like" in docs/plan.md, and the few
//! elements that every part draws the same way. Every value has one place, here.
//!
//! The gallery shows all of it: `cargo run -p gallery -- look --snap look.png`.

mod elements;

use std::sync::Arc;

use rune::{Color, TextStyle};
use rune_kit::Kit;

pub use elements::{Mark, badge, button, icon_button, line_across, line_down, mark, picture, project, reaction};

/// The fonts, for `AppSpec::fonts` and `AppSpec::families`: Inter and IBM Plex Mono, both under the SIL Open Font License.
pub const FONTS: &[&[u8]] = rune_theme_opencode::FONTS;
pub const FAMILIES: (&str, &str) = rune_theme_opencode::FAMILIES;

/// How round corners are. Columns and tabs have none, and only people and agents have round pictures.
pub mod corner {
    /// The icon of a project.
    pub const PROJECT: f32 = 8.0;
    /// Reactions and menus.
    pub const MENU: f32 = 6.0;
    /// Rows, buttons and the text box.
    pub const ROW: f32 = 4.0;
}

pub mod size {
    /// Lines between columns, and around the text box.
    pub const LINE: f32 = 1.0;
    /// The strip of projects.
    pub const STRIP: f32 = 58.0;
    /// The column of channels.
    pub const CHANNELS: f32 = 250.0;
    /// The heading of each column.
    pub const HEADING: f32 = 40.0;
    /// The icon of a project.
    pub const PROJECT: f32 = 36.0;
    /// The picture beside a message.
    pub const PICTURE: f32 = 34.0;
    /// A row in a list, and a button.
    pub const ROW: f32 = 30.0;
    /// The least width of each side when two things stand beside each other on the display.
    pub const BESIDE: f32 = 480.0;
}

/// The steps that distances are made of.
pub mod space {
    pub const XS: f32 = 4.0;
    pub const S: f32 = 8.0;
    pub const M: f32 = 12.0;
    pub const L: f32 = 16.0;
    pub const XL: f32 = 24.0;
    /// Where the text of a message starts, from the left edge of the chat.
    pub const MESSAGE: f32 = L + super::size::PICTURE + L;
}

/// The styles of text.
pub mod text {
    use super::TextStyle;

    /// What people and agents say.
    pub const BODY: TextStyle = TextStyle::new(14.0, 400.0).lh(20.0);
    /// Who says it, and the name of something that is new or open.
    pub const NAME: TextStyle = TextStyle::new(14.0, 600.0).lh(20.0);
    /// Times, notes, and the rows of lists.
    pub const SMALL: TextStyle = TextStyle::new(12.0, 400.0).lh(16.0);
    /// The label with the model or the project.
    pub const BADGE: TextStyle = TextStyle::new(9.5, 700.0).lh(12.0);
    /// What stands at the top of a column.
    pub const HEADING: TextStyle = TextStyle::new(14.0, 600.0).lh(20.0);
    /// What a page is about.
    pub const TITLE: TextStyle = TextStyle::new(20.0, 700.0).lh(26.0);
    pub const CODE: TextStyle = TextStyle::new(13.0, 400.0).lh(19.0).mono();
}

/// The colors of a person's, an agent's or a project's icon, and of its name.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tint {
    /// Behind the letters.
    pub fill: Color,
    /// The name, on the chat.
    pub name: Color,
}

/// What everything is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// The strip of projects and the channels.
    pub side: Color,
    /// The chat and the display.
    pub chat: Color,
    /// The row that is open.
    pub selected: Color,
    /// The text box, buttons and reactions.
    pub raised: Color,
    /// Between columns, and around the text box and menus.
    pub line: Color,
    /// A row under the pointer. It lies over whatever is behind it.
    pub hover: Color,
    /// A card in a message, such as a reply thread.
    pub sunken: Color,
    pub text: Color,
    /// Text that matters less: times, notes, channels without news.
    pub muted: Color,
    /// Text on [`Self::news`] and on a [`Tint::fill`].
    pub on_fill: Color,
    /// The line at the open tab, and the ring around what has the keyboard.
    pub accent: Color,
    pub link: Color,
    /// Something waits for the user.
    pub waits: Color,
    pub done: Color,
    pub failed: Color,
    /// The line where new messages begin.
    pub news: Color,
    pub tints: [Tint; 8],
}

impl Look {
    /// The look the app has by default.
    pub fn dark() -> Look {
        Look {
            side: Color::srgb(0x12_12_14),
            chat: Color::srgb(0x1a_1a_1e),
            selected: Color::srgb(0x2c_2c_30),
            raised: Color::srgb(0x22_23_27),
            line: Color::srgb(0x28_28_2d),
            hover: Color::WHITE.alpha(0.035),
            sunken: Color::srgb(0x13_14_16),
            text: Color::srgb(0xdf_e0_e3),
            muted: Color::srgb(0x94_97_9f),
            on_fill: Color::WHITE,
            accent: Color::srgb(0x58_65_a8),
            link: Color::srgb(0x5a_a7_f0),
            waits: Color::srgb(0xf0_b2_32),
            done: Color::srgb(0x4f_b4_77),
            failed: Color::srgb(0xe5_5b_60),
            news: Color::srgb(0xd8_39_3f),
            tints: [
                (0x5b_67_c7, 0x8d_9b_f0),
                (0x4c_8a_5c, 0x6c_c3_86),
                (0xa9_55_7b, 0xe0_7f_a8),
                (0x6f_62_b8, 0xa8_9b_ec),
                (0x3d_82_ae, 0x6c_b8_e6),
                (0x96_71_3a, 0xd9_ae_68),
                (0x3f_87_86, 0x68_c4_c2),
                (0xa8_5c_48, 0xe7_94_7d),
            ]
            .map(|(fill, name)| Tint { fill: Color::srgb(fill), name: Color::srgb(name) }),
        }
    }

    /// The second set: dark too, but lighter.
    pub fn lighter() -> Look {
        let dark = Look::dark();
        Look {
            side: Color::srgb(0x2c_2d_31),
            chat: Color::srgb(0x32_33_39),
            selected: Color::srgb(0x41_42_48),
            raised: Color::srgb(0x39_3a_40),
            line: Color::srgb(0x3c_3d_43),
            sunken: Color::srgb(0x2a_2b_2f),
            text: Color::srgb(0xe6_e7_ea),
            muted: Color::srgb(0xa9_ac_b4),
            link: Color::srgb(0x70_b6_f6),
            done: Color::srgb(0x5f_c4_87),
            tints: dark.tints.map(|tint| Tint { name: tint.name.mix(Color::WHITE, 0.15), ..tint }),
            ..dark
        }
    }

    /// The colors for `name`. The same one always gets the same.
    pub fn tint(&self, name: &str) -> Tint {
        let sum = name
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
        self.tints[(sum >> 32) as usize % self.tints.len()]
    }

    /// Rune's own parts (text areas, menus, Markdown, diffs) in these colors and corners.
    pub fn kit(&self) -> Arc<Kit> {
        let mut kit = rune_theme_opencode::kit(true).clone();
        let c = &mut kit.c;
        (c.page, c.bg_base, c.bg_deep) = (self.chat, self.chat, self.side);
        (c.layer_01, c.layer_02, c.layer_03, c.layer_04) = (self.raised, self.raised, self.selected, self.selected);
        (c.bg_button_neutral, c.bg_accent) = (self.raised, self.accent);
        (c.text_base, c.text_muted, c.text_faint, c.text_accent) = (self.text, self.muted, self.muted, self.link);
        (c.icon_base, c.icon_muted, c.icon_faint, c.icon_accent) = (self.text, self.muted, self.muted, self.link);
        (c.border_base, c.border_muted, c.border_strong) = (self.line, self.line, self.muted);
        (c.border_focus, c.hover) = (self.accent, self.hover);
        for (state, color) in [
            (&mut c.success, self.done),
            (&mut c.warning, self.waits),
            (&mut c.danger, self.failed),
            (&mut c.info, self.link),
        ] {
            (state.fg, state.icon) = (color, color);
        }
        let corners = &mut kit.radius;
        (corners.xs, corners.sm, corners.md) = (corner::ROW, corner::ROW, corner::ROW);
        (corners.lg, corners.xl) = (corner::MENU, corner::MENU);
        Arc::new(kit)
    }
}

/// The letters on the icon of `name`, such as "Pc" for "projectile-committing".
pub fn letters(name: &str) -> String {
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    let (first, second) = (words.next().unwrap_or("?"), words.next());
    let mut start = first.chars();
    let one = start.next().expect("empty words are left out").to_uppercase().to_string();
    let two = second.map_or_else(|| start.next(), |word| word.chars().next());
    one + &two.map(|c| c.to_lowercase().to_string()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_come_from_the_first_words() {
        let all = [("projectile-committing", "Pc"), ("Lighthouse", "Li"), ("x", "X"), ("", "?"), ("żółw", "Żó")];
        for (name, wanted) in all {
            assert_eq!(letters(name), wanted);
        }
    }

    /// How much two colors differ, as WCAG counts it.
    fn contrast(a: Color, b: Color) -> f32 {
        // Rune keeps colors in linear light.
        let light = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color::srgb(0x77_77_77), Color::WHITE) - 4.48).abs() < 0.01);
    }

    #[test]
    fn text_can_be_read_in_both_sets() {
        for look in [Look::dark(), Look::lighter()] {
            for ground in [look.side, look.chat, look.raised, look.sunken] {
                let words = [look.text, look.muted, look.link, look.waits, look.done];
                for color in words.into_iter().chain(look.tints.map(|tint| tint.name)) {
                    assert!(contrast(color, ground) >= 4.5, "{color:?} on {ground:?}: {}", contrast(color, ground));
                }
            }
        }
    }
}
