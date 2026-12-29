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
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_scene_has_a_name_of_its_own_after_its_part() {
        let scenes = scenes();
        let names: HashSet<&str> = scenes.iter().map(|scene| scene.name).collect();
        assert_eq!(names.len(), scenes.len());
        for part in ["look", "conversation", "text-box", "approvals", "projects", "display", "pdf", "editors"] {
            assert!(names.iter().any(|name| name.split('/').next() == Some(part)), "{part} has no scene");
        }
    }
}
