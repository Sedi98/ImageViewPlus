//! The edit history of one image: the original, the steps made from it, undo, redo and revert, and
//! which step is on disk. It holds whole snapshots, so it has a byte budget: the oldest steps are
//! forgotten first, never the original and never the step on screen.

#[derive(Debug, Clone)]
struct Step<T> {
    /// Equal ids are equal pictures.
    id: u64,
    value: T,
    bytes: usize,
}

#[derive(Debug)]
pub struct History<T> {
    /// Never empty; the first is the original.
    steps: Vec<Step<T>>,
    at: usize,
    saved: u64,
    next_id: u64,
    budget: usize,
}

impl<T: Clone> History<T> {
    /// `original` is what the disk has.
    pub fn new(original: T, bytes: usize, budget: usize) -> Self {
        Self { steps: vec![Step { id: 0, value: original, bytes }], at: 0, saved: 0, next_id: 1, budget }
    }

    pub fn current(&self) -> &T {
        &self.steps[self.at].value
    }

    pub fn original(&self) -> &T {
        &self.steps[0].value
    }

    /// The picture on screen is the original one.
    pub fn is_original(&self) -> bool {
        self.steps[self.at].id == self.steps[0].id
    }

    /// The picture on screen is not the one that was last saved.
    pub fn is_dirty(&self) -> bool {
        self.steps[self.at].id != self.saved
    }

    pub fn can_undo(&self) -> bool {
        self.at > 0
    }

    pub fn can_redo(&self) -> bool {
        self.at + 1 < self.steps.len()
    }

    /// A new edit of the current picture. What could be redone is gone.
    pub fn push(&mut self, value: T, bytes: usize) {
        let id = self.next_id;
        self.next_id += 1;
        self.add(Step { id, value, bytes });
    }

    /// Back to the original, as a step of its own, so that it can be undone.
    pub fn revert(&mut self) -> bool {
        if self.is_original() {
            return false;
        }
        self.add(self.steps[0].clone());
        true
    }

    pub fn undo(&mut self) -> bool {
        let can = self.can_undo();
        if can {
            self.at -= 1;
        }
        can
    }

    pub fn redo(&mut self) -> bool {
        let can = self.can_redo();
        if can {
            self.at += 1;
        }
        can
    }

    /// The current picture is now on disk.
    pub fn mark_saved(&mut self) {
        self.saved = self.steps[self.at].id;
    }

    /// The disk changed to something that is no step here: every step is unsaved.
    pub fn forget_saved(&mut self) {
        self.saved = u64::MAX;
    }

    fn add(&mut self, step: Step<T>) {
        self.steps.truncate(self.at + 1);
        self.steps.push(step);
        self.at += 1;
        while self.at > 1 && self.steps.iter().map(|s| s.bytes).sum::<usize>() > self.budget {
            self.steps.remove(1);
            self.at -= 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history() -> History<char> {
        History::new('o', 1, 100)
    }

    #[test]
    fn a_new_history_is_clean_with_nothing_to_undo() {
        let h = history();
        assert_eq!(*h.current(), 'o');
        assert!(h.is_original() && !h.is_dirty() && !h.can_undo() && !h.can_redo());
    }

    #[test]
    fn undo_and_redo_walk_the_steps_and_a_new_edit_drops_the_redo() {
        let mut h = history();
        h.push('a', 1);
        h.push('b', 1);
        assert!(h.undo());
        assert_eq!((*h.current(), h.can_redo()), ('a', true));
        assert!(h.redo());
        assert_eq!(*h.current(), 'b');
        h.undo();
        h.push('c', 1);
        assert_eq!((*h.current(), h.can_redo()), ('c', false));
        h.undo();
        h.undo();
        assert!(!h.undo());
        assert_eq!(*h.current(), 'o');
    }

    #[test]
    fn revert_is_clean_again_and_can_be_undone() {
        let mut h = history();
        assert!(!h.revert(), "nothing to revert");
        h.push('a', 1);
        assert!(h.is_dirty());
        assert!(h.revert());
        assert_eq!((*h.current(), h.is_original(), h.is_dirty()), ('o', true, false));
        h.undo();
        assert_eq!(*h.current(), 'a');
        assert!(h.is_dirty());
    }

    #[test]
    fn saving_moves_the_clean_mark() {
        let mut h = history();
        h.push('a', 1);
        h.mark_saved();
        assert!(!h.is_dirty() && !h.is_original());
        h.undo();
        assert!(h.is_dirty(), "the disk has the edit, the screen does not");
        h.forget_saved();
        h.redo();
        assert!(h.is_dirty(), "the disk has something else");
    }

    #[test]
    fn over_budget_the_oldest_steps_go_but_the_original_stays() {
        let mut h = History::new('o', 10, 25);
        for c in ['a', 'b', 'c'] {
            h.push(c, 10);
        }
        assert_eq!(*h.current(), 'c');
        assert_eq!(*h.original(), 'o');
        assert!(h.undo());
        assert_eq!(*h.current(), 'o', "a and b were forgotten");
    }

    #[test]
    fn a_step_larger_than_the_budget_is_still_kept() {
        let mut h = History::new('o', 100, 1);
        h.push('a', 100);
        assert_eq!((*h.current(), h.can_undo()), ('a', true));
    }
}
