//! Which windows are open, so that none takes the drafts of another. A window is named by what its process can't share with
//! any other, also not with a later one: when the computer started, the process id, and when the process started.
//!
//! Only Linux tells that. Elsewhere every other window counts as closed.

/// The name of this window.
#[cfg(target_os = "linux")]
pub(crate) fn this() -> String {
    let process = std::process::id();
    let started = started(process).expect("this process runs");
    format!("{}:{process}:{started}", boot())
}

#[cfg(not(any(target_os = "linux", target_arch = "wasm32")))]
pub(crate) fn this() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("{}:{}", std::process::id(), now.as_millis())
}

/// The page has to name itself ([`crate::State::in_window`]). Drafts under this name are taken for its own, so it would
/// never read them again.
#[cfg(target_arch = "wasm32")]
pub(crate) fn this() -> String {
    "browser".into()
}

/// Whether the window `name` is open.
#[cfg(target_os = "linux")]
pub(crate) fn is_open(name: &str) -> bool {
    let mut parts = name.split(':');
    let (Some(boot), Some(process), Some(start)) = (parts.next(), parts.next(), parts.next()) else { return false };
    let process = process.parse().ok();
    boot == self::boot() && process.and_then(started).is_some_and(|started| started == start)
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn is_open(_: &str) -> bool {
    false
}

#[cfg(target_os = "linux")]
fn boot() -> String {
    std::fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default().trim().to_owned()
}

/// When the process started, as the system counts. `None` when it doesn't run.
#[cfg(target_os = "linux")]
fn started(process: u32) -> Option<String> {
    let all = std::fs::read_to_string(format!("/proc/{process}/stat")).ok()?;
    // The name of the program is in parentheses, and anything can be in it.
    let mut rest = all[all.rfind(')')? + 1..].split_whitespace();
    // One that ended stays there until whoever started it has noticed.
    let ended = matches!(rest.next()?, "Z" | "X");
    rest.nth(18).filter(|_| !ended).map(str::to_owned)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn a_window_is_open_until_its_process_ends() {
        assert!(is_open(&this()));
        let mut other = std::process::Command::new("sleep").arg("60").spawn().unwrap();
        let name = format!("{}:{}:{}", boot(), other.id(), started(other.id()).unwrap());
        assert!(is_open(&name));
        other.kill().unwrap();
        // Killed, but nobody took notice yet.
        let ended = (0..200).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(5));
            !is_open(&name)
        });
        assert!(ended);
        other.wait().unwrap();
        assert!(!is_open(&name));
        // The same id for another process, or after a restart.
        let mine = std::process::id();
        for other in [format!("{}:{mine}:1", boot()), this().replacen(&boot(), "other", 1), "?".into(), "".into()] {
            assert!(!is_open(&other), "{other}");
        }
    }
}
