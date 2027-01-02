//! What the window did, one line each on stderr, for whoever looks for why a click led nowhere. Only when `TRACE` is in
//! the environment, as `dev/whole.ts` has it: GitHub keeps what that run writes, and shows it to everybody.
//!
//! So a line has only words of this program: the kind of a place, the name of a list. Never what a user or an agent
//! wrote, and no name, folder or id of a project or a conversation.

use std::cell::RefCell;

/// With this in the environment the window writes the lines.
pub const TRACE: &str = "PROJECTILE_COMMITTING_TRACE";

thread_local! {
    static HEARD: RefCell<Option<Vec<String>>> = const { RefCell::new(None) };
}

/// Notes that the window did `what`.
pub fn did(what: &str) {
    HEARD.with_borrow_mut(|heard| heard.iter_mut().for_each(|heard| heard.push(what.to_owned())));
    #[cfg(not(target_arch = "wasm32"))]
    {
        use std::io::Write;
        use std::sync::OnceLock;
        use std::time::{SystemTime, UNIX_EPOCH};
        static ASKED: OnceLock<bool> = OnceLock::new();
        if *ASKED.get_or_init(|| std::env::var_os(TRACE).is_some()) {
            let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis());
            // Whoever listened may be gone, and `eprintln!` would end the program then.
            writeln!(std::io::stderr(), "{}", line(at, what)).ok();
        }
    }
}

/// The line for `what` at `at`, in milliseconds since 1970 as `Date.now()` in `dev/window.ts` counts them, so that the
/// two can be put in one order.
pub fn line(at: u128, what: &str) -> String {
    format!("trace {at} {what}")
}

/// For a test: returns what this thread did since the last time that it asked, and listens from now on.
pub fn heard() -> Vec<String> {
    HEARD.with_borrow_mut(|heard| heard.replace(Vec::new()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_has_the_time_and_what_was_done() {
        assert_eq!(line(1_798_877_997_665, "goes to home"), "trace 1798877997665 goes to home");
    }

    #[test]
    fn what_was_done_is_heard_once() {
        heard();
        did("list tasks opens");
        did("list closes");
        assert_eq!(heard(), ["list tasks opens", "list closes"]);
        assert!(heard().is_empty());
    }
}
