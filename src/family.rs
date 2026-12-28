//! Which session started which. OpenCode gives every subagent a session of its own, and a request one of them makes has
//! to show in the conversation the person is reading.

use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct Family {
    /// Every session heard of so far: its parent, or `None` for one that nothing started.
    parents: HashMap<String, Option<String>>,
}

impl Family {
    pub fn learn(&mut self, session: &str, parent: Option<&str>) {
        self.parents.insert(session.to_owned(), parent.map(str::to_owned));
    }

    pub fn parent(&self, session: &str) -> Option<&str> {
        self.parents.get(session)?.as_deref()
    }

    /// Whether `session` is `elder`, or was started by it, directly or through others.
    pub fn descends(&self, session: &str, elder: &str) -> bool {
        self.line(session).any(|s| s == elder)
    }

    /// The conversation `session` belongs to: the first of its line, which nothing started. `None` while that isn't
    /// known.
    pub fn root<'a>(&'a self, session: &'a str) -> Option<&'a str> {
        self.line(session).find(|s| matches!(self.parents.get(*s), Some(None)))
    }

    /// The nearest session from `session` upward that nothing is known about yet.
    pub fn unknown<'a>(&'a self, session: &'a str) -> Option<&'a str> {
        self.line(session).find(|s| !self.parents.contains_key(*s))
    }

    /// `session`, its parent, and so on. Never longer than what is known, so a loop in the server's answers ends.
    fn line<'a>(&'a self, session: &'a str) -> impl Iterator<Item = &'a str> {
        std::iter::successors(Some(session), |s| self.parent(s)).take(self.parents.len() + 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_subagents_subagent_belongs() {
        let mut family = Family::default();
        family.learn("root", None);
        family.learn("grandchild", Some("child"));
        assert_eq!(family.unknown("grandchild"), Some("child"));
        assert!(!family.descends("grandchild", "root"));
        assert_eq!(family.root("grandchild"), None);
        family.learn("child", Some("root"));
        assert_eq!(family.unknown("grandchild"), None);
        assert!(family.descends("grandchild", "root") && family.descends("grandchild", "child"));
        assert_eq!(family.root("grandchild"), Some("root"));
    }

    #[test]
    fn a_parent_does_not_belong_to_its_child() {
        let mut family = Family::default();
        family.learn("root", None);
        family.learn("child", Some("root"));
        assert!(!family.descends("root", "child"));
        assert!(family.descends("root", "root"));
    }

    #[test]
    fn another_conversation_does_not_belong() {
        let mut family = Family::default();
        family.learn("root", None);
        assert_eq!(family.unknown("other"), Some("other"));
        family.learn("other", None);
        assert_eq!(family.unknown("other"), None);
        assert!(!family.descends("other", "root"));
    }

    #[test]
    fn a_loop_ends() {
        let mut family = Family::default();
        family.learn("a", Some("b"));
        family.learn("b", Some("a"));
        assert!(!family.descends("a", "root"));
        assert_eq!(family.unknown("a"), None);
        assert_eq!(family.root("a"), None);
    }
}
