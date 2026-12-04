//! A binary min-heap that pops equal items in the same order as `java.util.PriorityQueue`.
//!
//! The matcher's queue orders edges by length alone, so ties are common and their order decides the pairing.
//! `std::collections::BinaryHeap` breaks ties differently; this heap repeats Java's sift rules exactly.

use std::cmp::Ordering;

pub struct JavaHeap<T> {
    items: Vec<T>,
    cmp: fn(&T, &T) -> Ordering,
}

impl<T> JavaHeap<T> {
    /// An empty heap popping the least item by `cmp` first.
    pub fn new(cmp: fn(&T, &T) -> Ordering) -> Self {
        Self {
            items: Vec::new(),
            cmp,
        }
    }

    pub fn peek(&self) -> Option<&T> {
        self.items.first()
    }

    /// Appends `item` and sifts it up while it is strictly less than its parent.
    pub fn push(&mut self, item: T) {
        self.items.push(item);
        let mut at = self.items.len() - 1;
        while at > 0 {
            let parent = (at - 1) / 2;
            if (self.cmp)(&self.items[at], &self.items[parent]) != Ordering::Less {
                break;
            }
            self.items.swap(at, parent);
            at = parent;
        }
    }

    /// Removes the root, moves the last item there and sifts it down. Of two children the right one is taken only when
    /// strictly less than the left, and the item stops as soon as it is not greater than that child.
    pub fn pop(&mut self) -> Option<T> {
        if self.items.is_empty() {
            return None;
        }
        let root = self.items.swap_remove(0);
        let len = self.items.len();
        let mut at = 0;
        loop {
            let left = 2 * at + 1;
            if left >= len {
                break;
            }
            let right = left + 1;
            let child = if right < len
                && (self.cmp)(&self.items[left], &self.items[right]) == Ordering::Greater
            {
                right
            } else {
                left
            };
            if (self.cmp)(&self.items[at], &self.items[child]) != Ordering::Greater {
                break;
            }
            self.items.swap(at, child);
            at = child;
        }
        Some(root)
    }
}

#[cfg_attr(
    not(feature = "stages"),
    expect(dead_code, reason = "only the heap tests read the size")
)]
impl<T> JavaHeap<T> {
    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
