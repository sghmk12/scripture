//! Browser-style history of visited entities (`scripture/desktop/navigator.md`).

use scripture_core::EntityId;

/// The maximum number of history entries kept; the oldest are dropped first.
pub const HISTORY_CAP: usize = 200;

/// A place in the workspace: an entity and, optionally, a heading anchor in it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Location {
    pub id: EntityId,
    pub anchor: Option<String>,
}

impl Location {
    pub fn new(id: impl Into<EntityId>, anchor: Option<String>) -> Self {
        Location {
            id: id.into(),
            anchor,
        }
    }

    pub fn entity(id: impl Into<EntityId>) -> Self {
        Location {
            id: id.into(),
            anchor: None,
        }
    }
}

/// Back/forward history. Never empty: there is always a current location.
#[derive(Debug, Clone)]
pub struct Navigator {
    entries: Vec<Location>,
    cursor: usize,
}

impl Navigator {
    pub fn new(start: Location) -> Self {
        Navigator {
            entries: vec![start],
            cursor: 0,
        }
    }

    pub fn current(&self) -> &Location {
        &self.entries[self.cursor]
    }

    /// Visits `to`. A no-op when `to` equals the current location; otherwise the
    /// forward history is truncated and `to` becomes current.
    pub fn go(&mut self, to: Location) {
        if *self.current() == to {
            return;
        }
        self.entries.truncate(self.cursor + 1);
        self.entries.push(to);
        if self.entries.len() > HISTORY_CAP {
            let excess = self.entries.len() - HISTORY_CAP;
            self.entries.drain(..excess);
        }
        self.cursor = self.entries.len() - 1;
    }

    /// Steps back. Returns false (and does nothing) at the start of history.
    pub fn back(&mut self) -> bool {
        if self.can_back() {
            self.cursor -= 1;
            true
        } else {
            false
        }
    }

    /// Steps forward. Returns false (and does nothing) at the end of history.
    pub fn forward(&mut self) -> bool {
        if self.can_forward() {
            self.cursor += 1;
            true
        } else {
            false
        }
    }

    pub fn can_back(&self) -> bool {
        self.cursor > 0
    }

    pub fn can_forward(&self) -> bool {
        self.cursor + 1 < self.entries.len()
    }

    /// Replaces the current location's anchor without creating a history entry.
    pub fn set_current_anchor(&mut self, anchor: Option<String>) {
        self.entries[self.cursor].anchor = anchor;
    }

    /// Drops entries whose entity no longer exists (after a reload) and collapses the
    /// adjacent duplicates that this can create. The cursor stays on the same entry
    /// when it survives, else on the nearest surviving entry before it.
    ///
    /// If nothing survives, the current entry is kept so the navigator is never
    /// empty; callers should navigate somewhere valid first (see
    /// [`crate::state::AppState::apply_snapshot`]).
    pub fn retain(&mut self, exists: impl Fn(&EntityId) -> bool) {
        let mut kept: Vec<Location> = Vec::with_capacity(self.entries.len());
        let mut new_cursor: Option<usize> = None;
        for (i, loc) in self.entries.iter().enumerate() {
            let survives = exists(&loc.id);
            if survives && kept.last() != Some(loc) {
                kept.push(loc.clone());
            }
            if i == self.cursor {
                // The current entry maps to whatever was last kept (itself if it
                // survived, or the duplicate/previous entry otherwise).
                new_cursor = kept.len().checked_sub(1);
            }
        }
        if kept.is_empty() {
            let current = self.current().clone();
            self.entries = vec![current];
            self.cursor = 0;
            return;
        }
        self.cursor = new_cursor.unwrap_or(0);
        self.entries = kept;
    }

    /// Number of entries (for tests and diagnostics).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Always false: a navigator has at least one entry.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn entries(&self) -> &[Location] {
        &self.entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loc(id: &str) -> Location {
        Location::entity(id)
    }

    #[test]
    fn go_back_forward_round_trips() {
        let mut n = Navigator::new(loc("root"));
        assert!(!n.can_back());
        assert!(!n.can_forward());
        n.go(loc("a"));
        assert_eq!(n.current().id.as_str(), "a");
        assert!(n.back());
        assert_eq!(n.current().id.as_str(), "root");
        assert!(!n.back());
        assert!(n.forward());
        assert_eq!(n.current().id.as_str(), "a");
        assert!(!n.forward());
    }

    #[test]
    fn go_to_current_is_a_no_op() {
        let mut n = Navigator::new(loc("root"));
        n.go(loc("root"));
        assert_eq!(n.len(), 1);
        // A different anchor is a different location.
        n.go(Location::new("root", Some("purpose".into())));
        assert_eq!(n.len(), 2);
    }

    #[test]
    fn go_truncates_forward_history() {
        let mut n = Navigator::new(loc("root"));
        n.go(loc("a"));
        n.go(loc("b"));
        n.back();
        n.back();
        n.go(loc("c"));
        assert!(!n.can_forward());
        let ids: Vec<&str> = n.entries().iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["root", "c"]);
    }

    #[test]
    fn history_is_capped() {
        let mut n = Navigator::new(loc("e0"));
        for i in 1..=250 {
            n.go(loc(&format!("e{i}")));
        }
        assert_eq!(n.len(), HISTORY_CAP);
        assert_eq!(n.current().id.as_str(), "e250");
        assert_eq!(n.entries()[0].id.as_str(), "e51");
        let mut steps = 0;
        while n.back() {
            steps += 1;
        }
        assert_eq!(steps, HISTORY_CAP - 1);
    }

    #[test]
    fn retain_drops_vanished_and_collapses_duplicates() {
        let mut n = Navigator::new(loc("a"));
        n.go(loc("b"));
        n.go(loc("a"));
        n.go(loc("c"));
        n.go(loc("d"));
        // Current is "d"; drop "b" → [a, a, c, d] collapses to [a, c, d].
        n.retain(|id| id.as_str() != "b");
        let ids: Vec<&str> = n.entries().iter().map(|l| l.id.as_str()).collect();
        assert_eq!(ids, ["a", "c", "d"]);
        assert_eq!(n.current().id.as_str(), "d");
        assert!(n.back());
        assert_eq!(n.current().id.as_str(), "c");
    }

    #[test]
    fn retain_moves_cursor_to_previous_survivor() {
        let mut n = Navigator::new(loc("a"));
        n.go(loc("b"));
        n.go(loc("c"));
        n.back(); // current: b
        n.retain(|id| id.as_str() != "b");
        assert_eq!(n.current().id.as_str(), "a");
        assert!(n.can_forward());
        n.forward();
        assert_eq!(n.current().id.as_str(), "c");
    }

    #[test]
    fn retain_keeps_cursor_on_collapsed_duplicate() {
        let mut n = Navigator::new(loc("a"));
        n.go(loc("x"));
        n.go(loc("a")); // current
        n.retain(|id| id.as_str() != "x");
        assert_eq!(n.len(), 1);
        assert_eq!(n.current().id.as_str(), "a");
    }

    #[test]
    fn retain_never_empties() {
        let mut n = Navigator::new(loc("a"));
        n.go(loc("b"));
        n.retain(|_| false);
        assert_eq!(n.len(), 1);
        assert_eq!(n.current().id.as_str(), "b");
    }
}
