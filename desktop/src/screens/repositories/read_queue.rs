//! L'ordre des lectures, et leur plafond.

use std::collections::VecDeque;

/// Comme le site (`MAX_PARALLEL_LOADS`, `app/services/api-client.ts`) : chaque lecture coûte des requêtes
/// GitHub, sur un quota que la personne partage avec tous ses autres outils.
const AT_ONCE: usize = 4;

/// `R` : la lecture en cours. La retirer d'ici l'abandonne.
pub struct ReadQueue<K, R> {
    waiting: VecDeque<K>,
    running: Vec<(K, R)>,
}

impl<K, R> Default for ReadQueue<K, R> {
    fn default() -> Self {
        Self {
            waiting: VecDeque::new(),
            running: Vec::new(),
        }
    }
}

impl<K: PartialEq, R> ReadQueue<K, R> {
    /// Ce qui attendait encore est oublié ; ce qui est en cours va à son terme.
    pub fn want(&mut self, keys: impl IntoIterator<Item = K>) {
        self.waiting.clear();
        for key in keys {
            if !self.waiting.contains(&key) && !self.is_running(&key) {
                self.waiting.push_back(key);
            }
        }
    }

    /// La prochaine à lancer, s'il reste une place.
    pub fn take_next(&mut self) -> Option<K> {
        if self.running.len() < AT_ONCE {
            self.waiting.pop_front()
        } else {
            None
        }
    }

    pub fn start(&mut self, key: K, reading: R) {
        self.running.push((key, reading));
    }

    /// Finie, ou à abandonner.
    pub fn finish(&mut self, key: &K) {
        self.running.retain(|(running, _)| running != key);
    }

    /// Oublie tout, et rend ce qui était en cours.
    pub fn abandon(&mut self) -> impl Iterator<Item = K> {
        self.waiting.clear();
        self.running.drain(..).map(|(key, _)| key)
    }

    pub fn is_running(&self, key: &K) -> bool {
        self.running.iter().any(|(running, _)| running == key)
    }

    pub fn is_idle(&self) -> bool {
        self.waiting.is_empty() && self.running.is_empty()
    }
}
