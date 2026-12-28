//! Keeps what was used a short time ago.

use std::collections::HashMap;
use std::hash::Hash;

/// Two groups: what was used since the last turn, and what was used in the one before. At every
/// turn, what is in neither is forgotten.
pub struct Recent<K, V> {
    now: HashMap<K, V>,
    before: HashMap<K, V>,
}

impl<K, V> Default for Recent<K, V> {
    fn default() -> Recent<K, V> {
        Recent {
            now: HashMap::new(),
            before: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash, V: Clone> Recent<K, V> {
    pub fn get(&mut self, key: &K) -> Option<V> {
        if let Some(value) = self.now.get(key) {
            return Some(value.clone());
        }
        let (key, value) = self.before.remove_entry(key)?;
        self.now.insert(key, value.clone());
        Some(value)
    }

    pub fn put(&mut self, key: K, value: V) {
        self.now.insert(key, value);
    }

    pub fn turn(&mut self) {
        self.before = std::mem::take(&mut self.now);
    }

    /// How many were used since the last turn.
    pub fn used(&self) -> usize {
        self.now.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_still_used_stays_and_the_rest_goes() {
        let mut texts = Recent::default();
        texts.put("title", 1);
        texts.put("old", 2);
        for _ in 0..3 {
            texts.turn();
            assert_eq!(texts.get(&"title"), Some(1));
        }
        assert_eq!(texts.get(&"old"), None);
        assert_eq!(texts.used(), 1);
    }
}
