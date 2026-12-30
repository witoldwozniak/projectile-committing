//! Counts what costs time in a long conversation, for the tests that say how much of it one piece of news may do. A count is
//! the same on every computer, and a time isn't. Outside of tests it does nothing. (`crates/projects` has one of its own.)

#[cfg(test)]
thread_local! {
    static DONE: std::cell::RefCell<std::collections::HashMap<&'static str, usize>> = std::cell::RefCell::default();
}

#[cfg(not(test))]
pub fn did(_: &'static str) {}

#[cfg(test)]
pub fn did(what: &'static str) {
    DONE.with_borrow_mut(|done| *done.entry(what).or_default() += 1);
}

/// How often `what` was done since the last call.
#[cfg(test)]
pub fn count(what: &'static str) -> usize {
    DONE.with_borrow_mut(|done| done.remove(what).unwrap_or_default())
}
