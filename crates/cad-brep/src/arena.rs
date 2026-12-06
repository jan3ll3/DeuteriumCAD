//! Generational arena with typed handles.
//!
//! Topological entities live in arenas so that handles stay valid across
//! edits, memory is contiguous, and ids are small `Copy` values that can be
//! stored in adjacency lists and used as map keys.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// Handle to an entry of an [`Arena<T>`].
pub struct Id<T> {
    idx: u32,
    generation: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Id<T> {
    /// Index of the slot (unique among live entries).
    #[inline]
    pub fn index(&self) -> u32 {
        self.idx
    }
    /// Generation of the slot.
    #[inline]
    pub fn generation(&self) -> u32 {
        self.generation
    }
    /// Packed 64-bit representation.
    #[inline]
    pub fn to_bits(&self) -> u64 {
        ((self.generation as u64) << 32) | self.idx as u64
    }
    /// Rebuilds a handle from its packed representation.
    #[inline]
    pub fn from_bits(bits: u64) -> Self {
        Self {
            idx: bits as u32,
            generation: (bits >> 32) as u32,
            _marker: PhantomData,
        }
    }
}

impl<T> Clone for Id<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Id<T> {}
impl<T> PartialEq for Id<T> {
    fn eq(&self, o: &Self) -> bool {
        self.idx == o.idx && self.generation == o.generation
    }
}
impl<T> Eq for Id<T> {}
impl<T> PartialOrd for Id<T> {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl<T> Ord for Id<T> {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        (self.idx, self.generation).cmp(&(o.idx, o.generation))
    }
}
impl<T> Hash for Id<T> {
    fn hash<H: Hasher>(&self, h: &mut H) {
        self.idx.hash(h);
        self.generation.hash(h);
    }
}
impl<T> fmt::Debug for Id<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}v{}", self.idx, self.generation)
    }
}
impl<T> Serialize for Id<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        (self.idx, self.generation).serialize(s)
    }
}
impl<'de, T> Deserialize<'de> for Id<T> {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let (idx, generation) = <(u32, u32)>::deserialize(d)?;
        Ok(Self {
            idx,
            generation,
            _marker: PhantomData,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
enum Slot<T> {
    Occupied { generation: u32, value: T },
    Free { generation: u32 },
}

/// A generational arena.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Arena<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    len: usize,
}

impl<T> Default for Arena<T> {
    fn default() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }
}

impl<T> Arena<T> {
    /// Empty arena.
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of live entries.
    #[inline]
    pub fn len(&self) -> usize {
        self.len
    }

    /// Is the arena empty?
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Inserts a value and returns its handle.
    pub fn insert(&mut self, value: T) -> Id<T> {
        self.len += 1;
        if let Some(idx) = self.free.pop() {
            let generation = match self.slots[idx as usize] {
                Slot::Free { generation } => generation,
                Slot::Occupied { .. } => unreachable!("free list points at occupied slot"),
            };
            self.slots[idx as usize] = Slot::Occupied { generation, value };
            Id {
                idx,
                generation,
                _marker: PhantomData,
            }
        } else {
            let idx = self.slots.len() as u32;
            self.slots.push(Slot::Occupied {
                generation: 0,
                value,
            });
            Id {
                idx,
                generation: 0,
                _marker: PhantomData,
            }
        }
    }

    /// Inserts a value whose construction needs its own handle.
    pub fn insert_with(&mut self, f: impl FnOnce(Id<T>) -> T) -> Id<T> {
        let id = if let Some(&idx) = self.free.last() {
            let generation = match self.slots[idx as usize] {
                Slot::Free { generation } => generation,
                Slot::Occupied { .. } => unreachable!(),
            };
            Id {
                idx,
                generation,
                _marker: PhantomData,
            }
        } else {
            Id {
                idx: self.slots.len() as u32,
                generation: 0,
                _marker: PhantomData,
            }
        };
        let value = f(id);
        let actual = self.insert(value);
        debug_assert_eq!(actual, id);
        actual
    }

    /// Reference to a live entry.
    #[inline]
    pub fn get(&self, id: Id<T>) -> Option<&T> {
        match self.slots.get(id.idx as usize) {
            Some(Slot::Occupied { generation, value }) if *generation == id.generation => {
                Some(value)
            }
            _ => None,
        }
    }

    /// Mutable reference to a live entry.
    #[inline]
    pub fn get_mut(&mut self, id: Id<T>) -> Option<&mut T> {
        match self.slots.get_mut(id.idx as usize) {
            Some(Slot::Occupied { generation, value }) if *generation == id.generation => {
                Some(value)
            }
            _ => None,
        }
    }

    /// Is the handle live?
    #[inline]
    pub fn contains(&self, id: Id<T>) -> bool {
        self.get(id).is_some()
    }

    /// Removes an entry, returning its value.
    pub fn remove(&mut self, id: Id<T>) -> Option<T> {
        let slot = self.slots.get_mut(id.idx as usize)?;
        match slot {
            Slot::Occupied { generation, .. } if *generation == id.generation => {
                let next = generation.wrapping_add(1);
                let old = std::mem::replace(slot, Slot::Free { generation: next });
                self.free.push(id.idx);
                self.len -= 1;
                match old {
                    Slot::Occupied { value, .. } => Some(value),
                    Slot::Free { .. } => unreachable!(),
                }
            }
            _ => None,
        }
    }

    /// Iterates over live entries.
    pub fn iter(&self) -> impl Iterator<Item = (Id<T>, &T)> {
        self.slots.iter().enumerate().filter_map(|(i, s)| match s {
            Slot::Occupied { generation, value } => Some((
                Id {
                    idx: i as u32,
                    generation: *generation,
                    _marker: PhantomData,
                },
                value,
            )),
            Slot::Free { .. } => None,
        })
    }

    /// Iterates mutably over live entries.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (Id<T>, &mut T)> {
        self.slots
            .iter_mut()
            .enumerate()
            .filter_map(|(i, s)| match s {
                Slot::Occupied { generation, value } => Some((
                    Id {
                        idx: i as u32,
                        generation: *generation,
                        _marker: PhantomData,
                    },
                    value,
                )),
                Slot::Free { .. } => None,
            })
    }

    /// Live handles.
    pub fn ids(&self) -> Vec<Id<T>> {
        self.iter().map(|(id, _)| id).collect()
    }

    /// Removes every entry.
    pub fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.len = 0;
    }
}

impl<T> std::ops::Index<Id<T>> for Arena<T> {
    type Output = T;
    fn index(&self, id: Id<T>) -> &T {
        self.get(id).expect("stale arena handle")
    }
}

impl<T> std::ops::IndexMut<Id<T>> for Arena<T> {
    fn index_mut(&mut self, id: Id<T>) -> &mut T {
        self.get_mut(id).expect("stale arena handle")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_remove_reuse() {
        let mut a: Arena<String> = Arena::new();
        let x = a.insert("x".into());
        let y = a.insert("y".into());
        assert_eq!(a.len(), 2);
        assert_eq!(a[x], "x");
        assert_eq!(a.remove(x), Some("x".into()));
        assert!(!a.contains(x));
        let z = a.insert("z".into());
        assert_eq!(z.index(), x.index());
        assert_ne!(z, x);
        assert!(a.get(x).is_none());
        assert_eq!(a[z], "z");
        assert_eq!(a.iter().count(), 2);
        assert_eq!(Id::<String>::from_bits(y.to_bits()), y);
    }
}
