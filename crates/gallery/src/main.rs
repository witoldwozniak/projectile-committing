//! Every scene of every part, each a picture of it drawn from recorded data.
//!
//! ```sh
//! cargo run -p gallery                                       # lists the scenes
//! cargo run -p gallery -- projects/window                    # opens one
//! cargo run -p gallery -- projects/window --snap window.png  # draws it to a file, without a screen
//! cargo run -p gallery -- projects/window --lighter          # in the lighter set of colors
//! cargo run -p gallery -- --all pictures/                    # draws all of them
//! ```
//!
//! A part adds its scenes in its own `scenes()`, so nothing here changes with them.

mod moves;
mod sheet;
#[cfg(test)]
mod words;

use std::path::Path;
use std::process::{Command, ExitCode};

use host::Scene;
use look::Look;

const LIGHTER: &str = "--lighter";

fn scenes() -> Vec<Scene> {
    let parts = [
        sheet::scenes(),
        moves::scenes(),
        conversation::scenes(),
        text_box::scenes(),
        approvals::scenes(),
        projects::scenes(),
        overview::scenes(),
        display::scenes(),
        pointing::scenes(),
        pdf::scenes(),
        editors::scenes(),
        tools::scenes(),
        setup::scenes(),
        updates::scenes(),
        duel::scenes(),
        voice_view::scenes(),
        phone::scenes(),
    ];
    parts.into_iter().flatten().collect()
}

fn main() -> ExitCode {
    // This program is also the process that reads a PDF, and then it does nothing else.
    if pdf::is_reader() {
        return pdf::read_for_the_window();
    }
    let args = rune::extra_args();
    let lighter = args.iter().any(|arg| arg == LIGHTER);
    let words: Vec<&str> = args.iter().map(String::as_str).filter(|arg| *arg != LIGHTER).collect();
    match words[..] {
        [] => {
            scenes().iter().for_each(|scene| println!("{:<28} {}", scene.name, scene.about));
            ExitCode::SUCCESS
        }
        ["--all", folder] => draw_all(Path::new(folder), lighter),
        [name] => match scenes().iter().find(|scene| scene.name == name) {
            Some(scene) => {
                scene.run(if lighter { Look::lighter() } else { Look::dark() });
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("There is no scene {name}. Without a name, this lists all of them.");
                ExitCode::FAILURE
            }
        },
        _ => {
            eprintln!("One scene at a time, or --all and a folder.");
            ExitCode::FAILURE
        }
    }
}

/// Draws each scene in a process of its own, because Rune runs one window in each.
fn draw_all(folder: &Path, lighter: bool) -> ExitCode {
    if let Err(problem) = std::fs::create_dir_all(folder) {
        eprintln!("{}: {problem}", folder.display());
        return ExitCode::FAILURE;
    }
    let program = std::env::current_exe().expect("this program has a path");
    let mut failed = false;
    for scene in scenes() {
        let picture = folder.join(format!("{}.png", scene.name.replace('/', "-")));
        // One from an earlier run must not pass for this one.
        std::fs::remove_file(&picture).ok();
        let mut draw = Command::new(&program);
        draw.arg(scene.name).args(lighter.then_some(LIGHTER)).arg("--snap").arg(&picture);
        let drawn = draw.output().expect("this program runs again");
        if drawn.status.success() && picture.exists() {
            println!("{}", picture.display());
        } else {
            failed = true;
            eprintln!("{} failed:\n{}", scene.name, String::from_utf8_lossy(&drawn.stderr));
        }
    }
    if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use host::random::{Dice, Log, apart, numbers, side_by_side};
    use rune::{Key, KeyEvent, Mods};

    use super::*;

    /// How often each scene is tried out when nobody sets the time, and for how many frames each time.
    const ROUNDS: u64 = 6;
    const FRAMES: usize = 12;

    #[test]
    fn every_scene_has_a_name_of_its_own_after_its_part() {
        let scenes = scenes();
        let names: HashSet<&str> = scenes.iter().map(|scene| scene.name).collect();
        assert_eq!(names.len(), scenes.len());
        for part in ["look", "conversation", "text-box", "approvals", "projects", "display", "pdf", "editors"] {
            assert!(names.iter().any(|name| name.split('/').next() == Some(part)), "{part} has no scene");
        }
    }

    /// Uses the scene `scene` for a while, the `round`th time. What it does depends on these two only, so that another scene
    /// that is added changes nothing about it. Several clicks and keys come before a frame, so that one can take away what the
    /// next one is meant for.
    fn try_out(scene: &Scene, round: u64) {
        let of_name = scene.name.bytes().fold(0u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(byte.into()));
        let seed = of_name.wrapping_add(round);
        let named = [Key::Escape, Key::Escape, Key::Enter, Key::Enter, Key::Tab, Key::Backspace, Key::Delete];
        let arrows = [Key::Up, Key::Down, Key::Left, Key::Right];
        let letters = ["x", "q", " ", "/", "@"].map(|letter| Key::Text(letter.into()));
        let keys: Vec<Key> = named.into_iter().chain(arrows).chain(letters).collect();
        let (mut dice, log) = (Dice::new(seed), Log::new(format!("{} in round {round}", scene.name)));
        let mut drawn = scene.draw(Look::dark());
        drawn.frame(1.0);
        for _ in 0..FRAMES {
            let mut places = drawn.places();
            places.retain(|(x, y, _)| (0.0..scene.size.0).contains(x) && (0.0..scene.size.1).contains(y));
            for _ in 0..1 + dice.upto(4) {
                if !places.is_empty() && dice.one_in(2) {
                    let (x, y, what) = dice.of(&places);
                    log.say(format!("clicks on {what}"));
                    drawn.press(x, y);
                } else {
                    let key = dice.of(&keys);
                    log.say(format!("presses {key:?}"));
                    drawn.key(KeyEvent { key, mods: Mods::NONE });
                }
            }
            log.say("draws".into());
            drawn.frame(if dice.one_in(4) { 0.5 } else { 1.0 / 60.0 });
        }
    }

    #[test]
    fn no_scene_ends_whatever_is_pressed_before_a_frame() {
        if !apart("tests::no_scene_ends_whatever_is_pressed_before_a_frame") {
            return;
        }
        let work = |nth| {
            let mut scenes = scenes();
            // The gallery itself is the program that reads a PDF for them, and this is a test and not the gallery.
            scenes.retain(|scene| !scene.name.starts_with("pdf/"));
            let count = scenes.len() as u64;
            let tried = numbers(ROUNDS * count, nth, side_by_side());
            println!(
                "{} tries",
                tried.map(|number| try_out(&scenes[(number % count) as usize], number / count)).count()
            );
        };
        std::thread::scope(|threads| (0..side_by_side()).for_each(|nth| _ = threads.spawn(move || work(nth))));
    }
}
