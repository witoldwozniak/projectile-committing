//! Each window has a browser engine of its own. An engine keeps one connection, so a second window would throw out the first,
//! with all that stands in its pages. The windows share only the installed files. An engine keeps its sign-ins in a profile,
//! which no other can use meanwhile, so the first window has the user's, and each further one keeps its own.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::Path;
use std::sync::OnceLock;

use rune::dirs::AppDirs;

/// Where the engine lives. Without it, that would be the folder of OpenCode's own app, with its sign-ins.
const HOME: &str = crate::web::HOME;
/// The variable that names the engine's profile.
const PROFILE: &str = "OPENCODE_BROWSER_PROFILE";

/// The number of this window, from 1, and what keeps others from it. The system lets go of that with the program.
static WINDOW: OnceLock<(u32, File)> = OnceLock::new();

/// Gives this window its number: the first that no other open window has. Without one, it counts as the first.
///
/// # Safety
///
/// No other thread may read or change the variables meanwhile, so it has to be called before any is started.
pub unsafe fn count_window() -> io::Result<()> {
    let Some(home) = AppDirs::new(HOME) else { return Ok(()) };
    let (number, lock) = first_free(&home.state().join("windows"))?;
    if number > 1 && std::env::var_os(PROFILE).is_none() {
        // SAFETY: there is no other thread, as this function asks for.
        unsafe { std::env::set_var(PROFILE, home.state().join(format!("browser-profile-window-{number}"))) };
    }
    assert!(WINDOW.set((number, lock)).is_ok(), "it is counted once");
    Ok(())
}

fn first_free(folder: &Path) -> io::Result<(u32, File)> {
    fs::create_dir_all(folder)?;
    for number in 1.. {
        let file = File::create(folder.join(format!("{number}.lock")))?;
        match file.try_lock() {
            Ok(()) => return Ok((number, file)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(problem)) => return Err(problem),
        }
    }
    unreachable!("there are more numbers than windows")
}

pub fn window() -> u32 {
    WINDOW.get().map_or(1, |(number, _)| *number)
}

/// The engine's folders for this window. Its connection lies in the cache, and what is installed in the state.
pub fn home() -> Option<AppDirs> {
    let home = AppDirs::new(HOME)?;
    let own = match window() {
        1 => return Some(home),
        number => home.cache().join(format!("window-{number}")),
    };
    AppDirs::from_env(
        HOME,
        |name| if name == "XDG_CACHE_HOME" { Some(own.clone().into()) } else { std::env::var_os(name) },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_has_the_first_number_that_is_free() {
        let folder = std::env::temp_dir().join(format!("windows-{}", std::process::id()));
        let number = |one: &(u32, File)| one.0;
        let first = first_free(&folder).unwrap();
        let second = first_free(&folder).unwrap();
        let third = first_free(&folder).unwrap();
        assert_eq!([&first, &second, &third].map(number), [1, 2, 3]);
        drop(second);
        let next = first_free(&folder).unwrap();
        assert_eq!(number(&next), 2);
        drop(first);
        assert_eq!(number(&first_free(&folder).unwrap()), 1);
        fs::remove_dir_all(folder).unwrap();
    }
}
