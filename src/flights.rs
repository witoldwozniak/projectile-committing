//! Questions on their way to the server. The client asks one after the other, so asking twice for the same thing would
//! only make a slow server slower.

use std::collections::HashMap;
use std::hash::Hash;

/// What was asked for and hasn't been answered, and whether it may have changed since.
#[derive(Debug)]
pub struct Flights<K>(HashMap<K, bool>);

impl<K> Default for Flights<K> {
    fn default() -> Flights<K> {
        Flights(HashMap::new())
    }
}

impl<K: Eq + Hash> Flights<K> {
    /// `what` has to be read as it is from now on. Returns whether to ask at once. If not, [`Self::land`] says when.
    pub fn leave(&mut self, what: K) -> bool {
        let already = self.0.contains_key(&what);
        self.0.insert(what, already);
        !already
    }

    pub fn flying(&self, what: &K) -> bool {
        self.0.contains_key(what)
    }

    /// `what` was answered, or won't be. Returns whether it has to be asked for once more.
    pub fn land(&mut self, what: &K) -> bool {
        self.0.remove(what).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_changes_while_it_is_asked_for_is_asked_for_once_more() {
        let mut flights = Flights::default();
        assert!(flights.leave("list"));
        assert!(!flights.leave("list"));
        assert!(!flights.leave("list"));
        assert!(flights.leave("another"));
        assert!(flights.land(&"list"));
        assert!(!flights.flying(&"list"));
        assert!(flights.leave("list"));
        assert!(!flights.land(&"list"));
    }
}
