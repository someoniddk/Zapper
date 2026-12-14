//! Undo, redo and unsaved-change tracking.
//!
//! Projects are small, so each step is simply a snapshot of the whole project.
//! That keeps every edit undoable without each editing tool knowing about it.

use zapper_core::Project;

const MAX_STEPS: usize = 100;

#[derive(Default)]
pub struct History {
    undo: Vec<String>,
    redo: Vec<String>,
    current: String,
    saved: String,
}

fn snapshot(project: &Project) -> String {
    serde_json::to_string(project).unwrap_or_default()
}

impl History {
    /// Forget everything and start from `project`, treating it as saved.
    pub fn reset(&mut self, project: &Project) {
        self.undo.clear();
        self.redo.clear();
        self.current = snapshot(project);
        self.saved = self.current.clone();
    }

    /// Like [`Self::reset`], but the project still has to be saved.
    pub fn reset_unsaved(&mut self, project: &Project) {
        self.reset(project);
        self.saved.clear();
    }

    /// Record a step if the project changed since the last one.
    pub fn commit(&mut self, project: &Project) {
        let now = snapshot(project);
        if now != self.current {
            self.undo.push(std::mem::replace(&mut self.current, now));
            self.redo.clear();
            if self.undo.len() > MAX_STEPS {
                self.undo.remove(0);
            }
        }
    }

    /// Whether there is anything to undo and to redo.
    pub fn steps(&self) -> (bool, bool) {
        (!self.undo.is_empty(), !self.redo.is_empty())
    }

    pub fn mark_saved(&mut self, project: &Project) {
        self.commit(project);
        self.saved = self.current.clone();
    }

    pub fn is_unsaved(&self, project: &Project) -> bool {
        snapshot(project) != self.saved
    }

    pub fn undo(&mut self, project: &Project) -> Option<Project> {
        self.commit(project);
        let previous = self.undo.pop()?;
        self.redo
            .push(std::mem::replace(&mut self.current, previous));
        serde_json::from_str(&self.current).ok()
    }

    pub fn redo(&mut self, project: &Project) -> Option<Project> {
        self.commit(project);
        let next = self.redo.pop()?;
        self.undo.push(std::mem::replace(&mut self.current, next));
        serde_json::from_str(&self.current).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_redo_and_unsaved_state() {
        let mut p = Project::default();
        let mut h = History::default();
        h.reset(&p);
        assert!(!h.is_unsaved(&p));
        p.title = "One".into();
        h.commit(&p);
        p.title = "Two".into();
        assert!(h.is_unsaved(&p));

        // The uncommitted edit becomes its own step.
        p = h.undo(&p).unwrap();
        assert_eq!(p.title, "One");
        p = h.undo(&p).unwrap();
        assert!(!h.is_unsaved(&p));
        assert!(h.undo(&p).is_none());
        p = h.redo(&p).unwrap();
        p = h.redo(&p).unwrap();
        assert_eq!(p.title, "Two");

        // A new edit drops the redo branch.
        p = h.undo(&p).unwrap();
        p.title = "Three".into();
        h.commit(&p);
        assert!(h.redo(&p).is_none());
    }
}
