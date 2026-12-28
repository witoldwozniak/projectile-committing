//! A capture of this app's window, with a place for each mark, and one of the whole screen, without. Both are packages as
//! Hex writes them, in `captures/`, with invented content (`README.md` says how they were made).

use host::Scene;

#[cfg(target_arch = "wasm32")]
pub fn scenes() -> Vec<Scene> {
    // A browser has no captures.
    Vec::new()
}

#[cfg(not(target_arch = "wasm32"))]
pub fn scenes() -> Vec<Scene> {
    here::scenes()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod here {
    use std::path::Path;

    use host::{Host as _, Place as At, Scene, Stage};
    use look::Look;
    use rune::{Cx, El, Tx, Waker};
    use types::recordings::{self, LIGHTHOUSE_COORDINATOR as ROOT};
    use types::{Draft, Time};

    use crate::shown::{Record, Row, Shown, View, What};
    use crate::windows::Windows;
    use crate::{Offer, PointingHost, State, folder, settle, take_in};

    /// The state, and what the display would have written down.
    #[derive(Default)]
    pub struct Part {
        pub state: State,
        pub record: Record,
    }

    pub type Window = Stage<Part>;

    impl PointingHost for Window {
        fn pointing(&self) -> &State {
            &self.part.state
        }
        fn pointing_mut(&mut self) -> &mut State {
            &mut self.part.state
        }
        fn waker(&self) -> Waker {
            std::sync::Arc::new(|| {})
        }
        fn shown(&self) -> &Record {
            &self.part.record
        }
    }

    /// The captures, by the names of their folders.
    const WINDOW: &str = "1790000000000-5e1f0c7ab2d94c3e8a6b0d1f2c3e4a5b.hexannotation";
    const SCREEN: &str = "1790000060000-0b9d8c7e6f5a4b3c2d1e0f9a8b7c6d5e.hexannotation";
    const START: Time = 1_790_000_000_000;

    /// What the display showed in the picture of the first capture: `docs/guide.md` on the left and `src/lamp.rs` on the
    /// right.
    pub fn split(at: Time) -> Shown {
        let row = |line: u32| {
            let top = 83.5 + (line - 1) as f32 * 19.0;
            Row { top, bottom: top + 19.0, line }
        };
        let text = include_str!("../captures/lamp.rs.txt").into();
        let code = What::Lines { path: "src/lamp.rs".into(), text, rows: (1..=26).map(row).collect() };
        Shown {
            at,
            window: [1240.0, 760.0],
            directory: "/work/lighthouse".into(),
            views: vec![
                View { rect: [0.0, 74.0, 619.0, 686.0], what: What::File { path: "docs/guide.md".into() } },
                View { rect: [621.0, 74.0, 619.0, 686.0], what: code },
            ],
        }
    }

    pub fn captured(name: &str) -> crate::Pointed {
        let lock = std::env::temp_dir().join(format!("pointing-scene-{}", std::process::id()));
        let mut windows = Windows::at(&lock);
        windows.look();
        windows.alone_from(0);
        let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("captures").join(name);
        let read = folder::read(&package, name, "Projectile Committing", &windows);
        // It is this scene's own, and empty.
        std::fs::remove_file(lock).expect("it was made above");
        read.unwrap_or_else(|why| panic!("{name}: {why}"))
    }

    fn scene(look: Look, name: &str) -> Window {
        let mut stage =
            Stage::new(Part::default(), look, &recordings::lighthouse(), At::Session(ROOT.into()));
        let directory = "/work/lighthouse".to_owned();
        stage.drafts = vec![Draft { session: ROOT.into(), directory, words: None, unsent: false }];
        stage.part.record.note(split(START - 5000));
        take_in(&mut stage, captured(name));
        settle(&mut stage, &mut Tx::default());
        stage
    }

    pub fn window(look: Look) -> Window {
        scene(look, WINDOW)
    }

    pub fn screen(look: Look) -> Window {
        scene(look, SCREEN)
    }

    fn deleted(look: Look) -> Window {
        let mut stage = scene(look, WINDOW);
        let gone: &mut Offer = &mut stage.part.state.offers[0];
        (gone.session, gone.deleted) = (None, true);
        stage.part.state.large = Some(0);
        stage
    }

    fn draw(s: &Window, _: &mut Cx<Window>) -> El {
        let chat = rune::col().w_full().grow(1.0).min_h(0.0);
        let card = crate::view(s, ROOT);
        rune::col().w_full().h_full().fill(s.look().chat).child(chat).children(card)
    }

    pub fn scenes() -> Vec<Scene> {
        const SIZE: (f32, f32) = (700.0, 560.0);
        vec![
            Scene::new("pointing/window", "A capture of this window, with the place of each mark", SIZE, window, draw),
            Scene::new("pointing/screen", "One of the whole screen, without places, and why", SIZE, screen, draw),
            Scene::new(
                "pointing/deleted",
                "The conversation it was made in was deleted, and its picture is large",
                (700.0, 860.0),
                deleted,
                draw,
            ),
        ]
    }
}
