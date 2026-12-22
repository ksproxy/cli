//! What was worked out for the last texts asked for: the oldest is let go first. Rules are few and asked again for every
//! call.

use std::borrow::Borrow;
use std::collections::{HashMap, VecDeque};
use std::hash::Hash;

pub(super) struct Kept<K, V> {
    values: HashMap<K, V>,
    /// The keys with their sizes, the oldest first.
    order: VecDeque<(K, usize)>,
    size: usize,
    most: usize,
    most_size: usize,
}

impl<K: Clone + Eq + Hash, V: Clone> Kept<K, V> {
    /// At most so many values, of at most so much size together. The last one is always kept.
    pub fn new(most: usize, most_size: usize) -> Self {
        Kept {
            values: HashMap::new(),
            order: VecDeque::new(),
            size: 0,
            most,
            most_size,
        }
    }

    pub fn get<Q>(&self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        self.values.get(key).cloned()
    }

    pub fn keep(&mut self, key: K, size: usize, value: V) {
        while self.order.len() >= self.most || self.size + size > self.most_size {
            let Some((oldest, size)) = self.order.pop_front() else {
                break;
            };
            self.values.remove(&oldest);
            self.size -= size;
        }
        self.values.insert(key.clone(), value);
        self.order.push_back((key, size));
        self.size += size;
    }
}
