//! Undo and redo.

use std::sync::Arc;
use std::time::{Duration, Instant};

use recadra_scenes::SceneCollection;

const MAX_STEPS: usize = 100;

/// Changes of the same thing within this time are one step.
const MERGE_TIME: Duration = Duration::from_millis(1000);

type Scenes = Arc<SceneCollection>;

#[derive(Default)]
pub(crate) struct History {
    past: Vec<Scenes>,
    future: Vec<Scenes>,
    last: Option<(String, Instant)>,
}

impl History {
    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    /// Remembers the state before a change.
    pub fn record(&mut self, before: Scenes, key: Option<String>) {
        let time = Instant::now();
        let same = matches!((&self.last, &key), (Some((last, at)), Some(key))
            if last == key && time - *at < MERGE_TIME);
        if !same || self.past.is_empty() {
            if self.past.len() == MAX_STEPS {
                self.past.remove(0);
            }
            self.past.push(before);
        }
        self.future.clear();
        self.last = key.map(|key| (key, time));
    }

    pub fn undo(&mut self, current: &Scenes) -> Option<Scenes> {
        let previous = self.past.pop()?;
        self.future.push(current.clone());
        self.last = None;
        Some(previous)
    }

    pub fn redo(&mut self, current: &Scenes) -> Option<Scenes> {
        let next = self.future.pop()?;
        self.past.push(current.clone());
        self.last = None;
        Some(next)
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(name: &str) -> Scenes {
        Arc::new(SceneCollection::new(name))
    }

    #[test]
    fn quick_changes_of_one_thing_are_one_step() {
        let mut history = History::default();
        let key = |k: &str| Some(k.to_owned());
        history.record(named("a"), key("x"));
        history.record(named("b"), key("x"));
        history.record(named("c"), key("y"));
        history.record(named("d"), None);
        history.record(named("e"), None);
        let mut current = named("f");
        let mut names = Vec::new();
        while let Some(previous) = history.undo(&current) {
            names.push(previous.name.clone());
            current = previous;
        }
        assert_eq!(names, ["e", "d", "c", "a"]);
        assert_eq!(history.redo(&current).unwrap().name, "c");
        // A new change makes redo impossible.
        history.record(named("z"), None);
        assert!(!history.can_redo() && history.can_undo());
    }

    #[test]
    fn the_number_of_steps_is_limited() {
        let mut history = History::default();
        (0..300).for_each(|n| history.record(named(&n.to_string()), None));
        assert_eq!(history.past.len(), MAX_STEPS);
        assert_eq!(history.undo(&named("")).unwrap().name, "299");
    }
}
