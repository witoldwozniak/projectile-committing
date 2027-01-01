//! How the app looks: colors, corners, type and spacing, as in "What the window looks like" in docs/plan.md, how it moves
//! ([`motion`]), and the few elements that every part draws the same way. Every value has one place, here.
//!
//! The gallery shows all of it, in the scenes `look` and `look/motion`.

mod elements;
mod entries;
pub mod motion;
pub mod page;
mod piled;
mod plain;
pub mod small;

use std::sync::Arc;

use rune::{Color, TextStyle};
use rune_kit::{Kit, MarkdownStyle};

pub use elements::{
    Mark, Ringed, badge, button, choice, choices, icon_button, label, line_across, line_down, main, mark, picture,
    project, reaction, ring_over, ringed_link, rings, wrapping_button,
};
pub use page::{Pages, Part, column, page};
/// Letters that nobody sees. The types need it too, for the line that says what an agent waits for.
pub use types::unseen;

pub use entries::{
    CHANGES, DUEL, Kind, TEMPORARY, detail, entries_heading, entry, entry_height, quiet_entry, seldom_entry, tile,
};

pub use piled::unpiled;
pub use plain::{gapped, plain};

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
    /// The ring around what has the keyboard.
    pub const RING: f32 = 2.0;
    /// The strip of projects.
    pub const STRIP: f32 = 68.0;
    /// The column of channels.
    pub const CHANNELS: f32 = 280.0;
    /// The heading of each column.
    pub const HEADING: f32 = 48.0;
    /// The icon of a project.
    pub const PROJECT: f32 = 44.0;
    /// The picture beside a message.
    pub const PICTURE: f32 = 40.0;
    /// A row in a list, and a button.
    pub const ROW: f32 = 34.0;
    /// What is lower than a row: a button in one, or a line under a message.
    pub const LOW: f32 = 28.0;
    /// A button with only a sign on it.
    pub const BUTTON: f32 = 32.0;
    /// The sign on such a button, and beside [`super::text::BODY`].
    pub const SIGN: f32 = 18.0;
    /// A sign beside [`super::text::SMALL`].
    pub const SMALL_SIGN: f32 = 16.0;
    /// The arrow that folds something, and the sign on a mark.
    pub const ARROW: f32 = 14.0;
    /// The least height of whatever a finger touches.
    pub const TOUCH: f32 = 44.0;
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
    pub const BODY: TextStyle = TextStyle::new(16.0, 400.0).lh(22.0);
    /// What somebody reads for a while: the running text of a message. The same letters as [`BODY`], with more room
    /// between the lines, because the eye has to find the next one.
    pub const PROSE: TextStyle = TextStyle::new(16.0, 400.0).lh(24.0);
    /// How many letters a line of running text has at most. With more, the eye loses the line on its way back.
    pub const LETTERS: f32 = 75.0;
    /// How wide a letter of running text is, as a part of its size: Inter, over English sentences with their spaces.
    pub const LETTER: f32 = 0.44;
    /// How wide running text is at most. It counts in the points of the window, which grow with the size of text that
    /// the user has set, so it is as many letters at every size.
    pub const MEASURE: f32 = LETTERS * LETTER * PROSE.size;
    /// How wide a letter of [`CODE`] is, as a part of its size. All of them are.
    pub const CODE_LETTER: f32 = 0.6;
    /// Who says it, and the name of something that is new or open.
    pub const NAME: TextStyle = TextStyle::new(16.0, 600.0).lh(22.0);
    /// Times, notes, and the rows of lists.
    pub const SMALL: TextStyle = TextStyle::new(14.0, 400.0).lh(18.0);
    /// The label with the model or the project.
    pub const BADGE: TextStyle = TextStyle::new(12.0, 700.0).lh(16.0);
    /// What stands at the top of a column.
    pub const HEADING: TextStyle = TextStyle::new(16.0, 600.0).lh(22.0);
    /// What a page is about.
    pub const TITLE: TextStyle = TextStyle::new(24.0, 700.0).lh(30.0);
    pub const CODE: TextStyle = TextStyle::new(14.0, 400.0).lh(20.0).mono();

    /// The text of Rune's own parts, in whole numbers.
    pub(crate) fn of_kit(theirs: rune_kit::Type) -> rune_kit::Type {
        let sized = |style: TextStyle, size: f32, line: f32| TextStyle { size, line_height: line, ..style };
        rune_kit::Type {
            ui: sized(theirs.ui, 15.0, 22.0),
            ui_medium: sized(theirs.ui_medium, 15.0, 22.0),
            ui_compact: sized(theirs.ui_compact, 15.0, 20.0),
            small: sized(theirs.small, 13.0, 18.0),
            small_medium: sized(theirs.small_medium, 13.0, 18.0),
            body: sized(theirs.body, 16.0, 22.0),
            body_medium: sized(theirs.body_medium, 16.0, 22.0),
            text_small: sized(theirs.text_small, 15.0, 20.0),
            text_small_medium: sized(theirs.text_small_medium, 15.0, 20.0),
            text_xsmall: sized(theirs.text_xsmall, 14.0, 18.0),
            text_xsmall_medium: sized(theirs.text_xsmall_medium, 14.0, 18.0),
            mono: sized(theirs.mono, 14.0, 20.0),
        }
    }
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
    /// The line at the open tab, and a button that is meant to be pressed. The ring is [`Ringed`].
    pub accent: Color,
    pub link: Color,
    /// Something waits for the user. The color of a state comes from [`Look::state`].
    pub waits: Color,
    /// Lines that were added, and a microphone that hears. No state of a thread or a task has it.
    pub done: Color,
    pub failed: Color,
    /// The line where new messages begin.
    pub news: Color,
    pub tints: [Tint; 8],
    /// The color of each [`Kind`] of file, in their order.
    pub kinds: [Color; Kind::ALL.len()],
    /// How tall a row in a list and a button are: [`size::ROW`], or [`size::TOUCH`] on the phone.
    pub row: f32,
    /// The same for a button with only a picture on it.
    pub icon: f32,
}

impl Look {
    /// The edge of a button. It is seen on every ground, also on a row under the pointer that has the button's color then.
    pub fn edge(&self) -> Color {
        self.selected.mix(Color::WHITE, 0.025)
    }

    /// The look the app has by default.
    pub fn dark() -> Look {
        Look {
            side: Color::srgb(0x121214),
            chat: Color::srgb(0x1a1a1e),
            selected: Color::srgb(0x2c2c30),
            raised: Color::srgb(0x222327),
            line: Color::srgb(0x28282d),
            hover: Color::WHITE.alpha(0.035),
            sunken: Color::srgb(0x131416),
            text: Color::srgb(0xdfe0e3),
            muted: Color::srgb(0x94979f),
            on_fill: Color::WHITE,
            accent: Color::srgb(0x5865a8),
            link: Color::srgb(0x5aa7f0),
            waits: Color::srgb(0xf0b232),
            done: Color::srgb(0x4fb477),
            failed: Color::srgb(0xe55b60),
            news: Color::srgb(0xd8393f),
            // The colors of names keep away from the yellow and the red of a state.
            tints: [
                (0x5b67c7, 0x8d9bf0),
                (0x4c8a5c, 0x6cc386),
                (0xa9557b, 0xe58ec6),
                (0x6f62b8, 0xa89bec),
                (0x3d82ae, 0x6cb8e6),
                (0x96713a, 0xc993ea),
                (0x3f8786, 0x68c4c2),
                (0xa85c48, 0xa5c267),
            ]
            .map(|(fill, name)| Tint { fill: Color::srgb(fill), name: Color::srgb(name) }),
            // Document, slides, design, sheet, data, whiteboard, 3D build.
            kinds: [0x6aa9f4, 0xf0974a, 0xb095f5, 0x62c486, 0xf07f83, 0xe884b5, 0xcfa070].map(Color::srgb),
            row: size::ROW,
            icon: size::BUTTON,
        }
    }

    /// The second set: dark too, but lighter.
    pub fn lighter() -> Look {
        let dark = Look::dark();
        Look {
            side: Color::srgb(0x2c2d31),
            chat: Color::srgb(0x323339),
            selected: Color::srgb(0x414248),
            raised: Color::srgb(0x393a40),
            line: Color::srgb(0x3c3d43),
            sunken: Color::srgb(0x2a2b2f),
            text: Color::srgb(0xe6e7ea),
            muted: Color::srgb(0xaeb1b9),
            link: Color::srgb(0x70b6f6),
            done: Color::srgb(0x5fc487),
            tints: dark.tints.map(|tint| Tint { name: tint.name.mix(Color::WHITE, 0.15), ..tint }),
            kinds: dark.kinds.map(|color| color.mix(Color::WHITE, 0.15)),
            ..dark
        }
    }

    /// The same look for fingers.
    pub fn for_touch(self) -> Look {
        Look { row: size::TOUCH, icon: size::TOUCH, ..self }
    }

    /// The colors for `name`. The same one always gets the same.
    pub fn tint(&self, name: &str) -> Tint {
        let sum = name
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
        self.tints[(sum >> 32) as usize % self.tints.len()]
    }

    pub fn kind(&self, kind: Kind) -> Color {
        self.kinds[kind as usize]
    }

    /// Rune's own parts (text areas, menus, Markdown, diffs) in these colors and corners.
    pub fn kit(&self) -> Arc<Kit> {
        // Its own text is two smaller than what stands beside it here.
        let mut kit = rune_theme_opencode::kit(true).with_text_scale(text::BODY.size / 14.0);
        kit.ty = text::of_kit(kit.ty);
        let c = &mut kit.c;
        (c.page, c.bg_base, c.bg_deep) = (self.chat, self.chat, self.side);
        (c.layer_01, c.layer_02, c.layer_03, c.layer_04) = (self.raised, self.raised, self.selected, self.selected);
        (c.bg_button_neutral, c.bg_accent) = (self.raised, self.accent);
        (c.text_base, c.text_muted, c.text_faint, c.text_accent) = (self.text, self.muted, self.muted, self.link);
        (c.icon_base, c.icon_muted, c.icon_faint, c.icon_accent) = (self.text, self.muted, self.muted, self.link);
        (c.border_base, c.border_muted, c.border_strong) = (self.line, self.line, self.muted);
        (c.border_focus, c.hover) = (self.text, self.hover);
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

/// How Markdown looks with a [`Look::kit`].
pub fn markdown(kit: &Kit) -> MarkdownStyle {
    let style = MarkdownStyle::from_kit(kit).body_font(text::BODY).code_block_font(text::CODE);
    [(1, 22.0, 28.0), (2, 19.0, 26.0), (3, 17.0, 24.0), (4, 16.0, 22.0), (5, 16.0, 22.0), (6, 16.0, 22.0)]
        .into_iter()
        .fold(style, |style, (level, size, line)| style.heading_font(level, TextStyle::new(size, 600.0).lh(line)))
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
    pub(crate) fn contrast(a: Color, b: Color) -> f32 {
        // Rune keeps colors in linear light.
        let light = |c: Color| 0.2126 * c.r + 0.7152 * c.g + 0.0722 * c.b;
        let (a, b) = (light(a), light(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast(Color::WHITE, Color::BLACK) - 21.0).abs() < 0.01);
        assert!((contrast(Color::srgb(0x777777), Color::WHITE) - 4.48).abs() < 0.01);
    }

    #[test]
    fn text_can_be_read_in_both_sets() {
        for look in [Look::dark(), Look::lighter()] {
            for ground in [look.side, look.chat, look.selected, look.raised, look.sunken] {
                let words = [look.text, look.muted, look.link, look.waits, look.done];
                for color in words.into_iter().chain(look.tints.map(|tint| tint.name)) {
                    assert!(contrast(color, ground) >= 4.5, "{color:?} on {ground:?}: {}", contrast(color, ground));
                }
            }
        }
    }

    /// Color asks for attention, so only what asks for the user has one. [`Look::state`] decides it for every view.
    #[test]
    fn only_what_needs_the_user_and_what_failed_has_a_color() {
        for look in [Look::dark(), Look::lighter()] {
            assert_eq!(look.state(Mark::Waits), look.waits);
            assert_eq!(look.state(Mark::Failed), look.failed);
            for quiet in [Mark::Works, Mark::Done, Mark::Quiet] {
                assert_eq!(look.state(quiet), look.muted, "{quiet:?}");
            }
            assert!(look.waits != look.failed && look.waits != look.muted && look.failed != look.muted);
            assert!(![look.waits, look.failed, look.muted].contains(&look.done), "green is for added lines");
        }
    }

    /// The name of an agent stands beside states all the time, and was taken for one when it was orange.
    #[test]
    fn no_name_has_the_color_of_a_state() {
        /// Where a color stands on the wheel, in degrees.
        fn hue(color: Color) -> f32 {
            let [r, g, b] = [color.r, color.g, color.b].map(|part| part.powf(1.0 / 2.2));
            let (most, least) = (r.max(g).max(b), r.min(g).min(b));
            let at = match most {
                most if most == r => (g - b) / (most - least),
                most if most == g => 2.0 + (b - r) / (most - least),
                _ => 4.0 + (r - g) / (most - least),
            };
            (at * 60.0).rem_euclid(360.0)
        }
        let apart = |a: f32, b: f32| (a - b).abs().min(360.0 - (a - b).abs());
        for look in [Look::dark(), Look::lighter()] {
            for (at, tint) in look.tints.iter().enumerate() {
                for state in [look.waits, look.failed] {
                    assert!(apart(hue(tint.name), hue(state)) > 30.0, "{at} looks like {state:?}");
                }
                let others = look.tints.iter().skip(at + 1);
                assert!(others.into_iter().all(|other| other.name != tint.name), "{at} has a color of its own");
            }
        }
    }

    /// A state is never told by its color alone. What has the color of another has a sign that the other one hasn't,
    /// or other words, which `each_state_has_words_of_its_own` in `projects` looks at.
    #[test]
    fn what_ended_well_has_a_sign_of_its_own() {
        assert!(Mark::Done.sign().is_some());
        for mark in Mark::ALL.into_iter().filter(|mark| *mark != Mark::Done) {
            assert!(mark.sign().is_none(), "{mark:?}");
        }
    }

    /// The word of a state with its sign is one text, so whoever draws it says how it breaks: a sentence wraps where it
    /// is asked to, and a short word beside a long name is never cut.
    #[test]
    fn a_state_with_a_sign_breaks_as_its_place_says() {
        const SENTENCE: &str = "Allowed. Its variables are in every command.";
        const NAME: &str = "a-thread-with-a-name-that-is-much-longer-than-its-row";
        fn view(_: &(), _: &mut rune::Cx<()>) -> rune::El {
            let look = Look::dark();
            let wraps = mark(&look, Mark::Done, SENTENCE).wrap().shrink().min_w(0.0);
            let name = rune::text(NAME).font(text::BODY).truncate().grow(1.0).min_w(0.0);
            let beside = rune::row().w_full().child(name).child(mark(&look, Mark::Done, "done"));
            let alone = rune::row().child(mark(&look, Mark::Done, "done"));
            rune::col().w(200.0).child(rune::row().w_full().child(wraps)).child(beside).child(alone)
        }
        let size = (200.0, 400.0);
        let spec = rune::AppSpec { fonts: FONTS, families: FAMILIES, ..rune::AppSpec::new("test", size, || (), view) };
        let mut drawn = spec.with_state(()).headless_runtime(size, rune::Env::new(true, 1.0));
        drawn.frame(0.0);
        let all = drawn.elements();
        let rects = |words: &str| -> Vec<[f32; 4]> {
            all.iter().filter(|one| one.text.as_deref() == Some(words)).map(|one| one.rect).collect()
        };
        let [[_, _, wide, high]] = rects(&format!("\u{2713} {SENTENCE}"))[..] else {
            panic!("the sentence is drawn once")
        };
        assert!(wide <= 200.0 && high >= 2.0 * text::SMALL.line_height, "it wraps: {wide} x {high}");
        let [beside, alone] = rects("\u{2713} done")[..] else { panic!("the word is drawn twice") };
        assert!(
            alone[2] > 30.0 && beside[2] == alone[2],
            "beside a long name it has {}, alone {}",
            beside[2],
            alone[2]
        );
        assert!(beside[0] + beside[2] <= 200.0, "it ends at {}", beside[0] + beside[2]);
    }

    /// What needs the user is found at a glance, and the quiet states can still be read. The red of what failed is the
    /// one of every error, and isn't measured here: on a selected row of the lighter set it has less than 3.
    #[test]
    fn every_state_but_the_red_one_can_be_read_on_every_ground() {
        for look in [Look::dark(), Look::lighter()] {
            for ground in [look.side, look.chat, look.selected, look.raised, look.sunken] {
                for mark in Mark::ALL.into_iter().filter(|mark| *mark != Mark::Failed) {
                    let seen = contrast(look.state(mark), ground);
                    assert!(seen >= 4.5, "{mark:?} on {ground:?}: {seen}");
                }
            }
        }
    }

    /// Letters are sharpest in whole numbers, and smaller ones can't be read from a desk.
    #[test]
    fn no_text_is_smaller_than_twelve() {
        let kit = Look::dark().kit();
        let theirs = [kit.ty.ui, kit.ty.ui_compact, kit.ty.small, kit.ty.body, kit.ty.text_small, kit.ty.text_xsmall];
        let ours =
            [text::BODY, text::PROSE, text::NAME, text::SMALL, text::BADGE, text::HEADING, text::TITLE, text::CODE];
        for style in ours.into_iter().chain(theirs).chain([kit.ty.mono]) {
            assert!(style.size >= 12.0 && style.size.fract() == 0.0 && style.line_height.fract() == 0.0, "{style:?}");
        }
    }

    /// The ring shows where the next key goes, so it has to be seen on whatever lies around it or under it.
    #[test]
    fn the_ring_is_seen_on_every_ground() {
        for (name, look) in [("dark", Look::dark()), ("lighter", Look::lighter())] {
            let plain = [look.side, look.chat, look.selected, look.raised, look.line, look.sunken];
            let fills = look.tints.map(|tint| tint.fill);
            for ground in plain.into_iter().chain([look.accent]).chain(fills) {
                let seen = contrast(look.text, ground);
                assert!(seen >= 3.0, "{name}: {seen:.1} on {ground:?}");
            }
        }
    }

    /// One place decides what the ring looks like. A part that set its own could be the one that nobody sees.
    #[test]
    fn nothing_else_sets_a_ring() {
        let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("it is in crates/");
        let mut folders: Vec<_> =
            std::fs::read_dir(crates).unwrap().map(|one| one.unwrap().path().join("src")).collect();
        folders.retain(|folder| folder.is_dir() && !folder.starts_with(env!("CARGO_MANIFEST_DIR")));
        let mut read = 0;
        while let Some(folder) = folders.pop() {
            for one in std::fs::read_dir(folder).unwrap() {
                let path = one.unwrap().path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|end| end == "rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let at =
                        text.lines().position(|line| line.contains("focus_ring") && !line.contains("no_focus_ring"));
                    let at = at.map(|line| line + 1);
                    assert_eq!(at, None, "{}: use `look::Ringed`", path.display());
                    read += 1;
                }
            }
        }
        assert!(read > 100, "it read only {read} files");
    }
}
