//! Collections for ArceOS applications.

pub use alloc::collections::*;

use alloc::vec::Vec;
use core::{
    borrow::Borrow,
    hash::{Hash, Hasher},
    mem,
};

struct FnvHasher(u64);

impl Hasher for FnvHasher {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

fn hash<Q: Hash + ?Sized>(key: &Q) -> u64 {
    let mut hasher = FnvHasher(0xcbf2_9ce4_8422_2325);
    key.hash(&mut hasher);
    hasher.finish()
}

fn bucket_index(hash: u64, count: usize) -> usize {
    // Bucket counts are powers of two once the map has allocated storage.
    hash as usize & count.saturating_sub(1)
}

struct Entry<K, V> {
    hash: u64,
    key: K,
    value: V,
}

/// A hash table with dynamically sized buckets and deterministic FNV-1a hashing.
pub struct HashMap<K, V> {
    buckets: Vec<Vec<Entry<K, V>>>,
    len: usize,
}

impl<K, V> HashMap<K, V> {
    /// Creates an empty map.
    pub const fn new() -> Self {
        Self {
            buckets: Vec::new(),
            len: 0,
        }
    }

    /// Returns the number of entries.
    pub fn len(&self) -> usize {
        self.len
    }

    /// Returns whether there are any entries.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Iterates over the keys and values in arbitrary order.
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.buckets
            .iter()
            .flatten()
            .map(|entry| (&entry.key, &entry.value))
    }
}

impl<K, V> Default for HashMap<K, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + Hash, V> HashMap<K, V> {
    /// Inserts a key and value, returning the previous value for an existing key.
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        let hash = hash(&key);
        if let Some((bucket, index)) = self.position(&key, hash) {
            return Some(mem::replace(&mut self.buckets[bucket][index].value, value));
        }
        if self.len == self.buckets.len() {
            self.grow();
        }
        let bucket = bucket_index(hash, self.buckets.len());
        self.buckets[bucket].push(Entry { hash, key, value });
        self.len += 1;
        None
    }

    /// Returns a reference to the value for the given key.
    pub fn get<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        let (bucket, index) = self.position(key, hash(key))?;
        Some(&self.buckets[bucket][index].value)
    }

    /// Returns a mutable reference to the value for the given key.
    pub fn get_mut<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<&mut V>
    where
        K: Borrow<Q>,
    {
        let (bucket, index) = self.position(key, hash(key))?;
        Some(&mut self.buckets[bucket][index].value)
    }

    /// Returns whether the given key is present.
    pub fn contains_key<Q: Hash + Eq + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.get(key).is_some()
    }

    /// Removes the given key and returns its value.
    pub fn remove<Q: Hash + Eq + ?Sized>(&mut self, key: &Q) -> Option<V>
    where
        K: Borrow<Q>,
    {
        let (bucket, index) = self.position(key, hash(key))?;
        let entry = self.buckets[bucket].swap_remove(index);
        self.len -= 1;
        Some(entry.value)
    }

    fn position<Q: Eq + ?Sized>(&self, key: &Q, hash: u64) -> Option<(usize, usize)>
    where
        K: Borrow<Q>,
    {
        let bucket = bucket_index(hash, self.buckets.len());
        let index = self
            .buckets
            .get(bucket)?
            .iter()
            .position(|entry| entry.hash == hash && entry.key.borrow() == key)?;
        Some((bucket, index))
    }

    fn grow(&mut self) {
        let count = (self.buckets.len() * 2).max(8);
        let mut buckets = Vec::with_capacity(count);
        buckets.resize_with(count, Vec::new);
        for entry in self.buckets.drain(..).flatten() {
            buckets[bucket_index(entry.hash, count)].push(entry);
        }
        self.buckets = buckets;
    }
}
