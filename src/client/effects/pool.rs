//! Fixed-capacity storage for short-lived effects.
//!
//! Every effect list is allocated once at its cap and never grows: a
//! firefight that wants more than the cap overwrites the oldest-inserted
//! slots instead of allocating, so the frame time does not depend on how
//! much is going on.

/// Something that runs out.
pub trait Aging {
    /// Advance by `dt`; false once finished.
    fn advance(&mut self, dt: f32) -> bool;
}

pub struct Capped<T> {
    items: Vec<T>,
    cap: usize,
    /// Next slot to overwrite once full. Wraps, so a sustained overflow
    /// cycles through every slot rather than hammering one.
    cursor: usize,
}

impl<T> Capped<T> {
    pub fn new(cap: usize) -> Capped<T> {
        Capped {
            items: Vec::with_capacity(cap),
            cap: cap.max(1),
            cursor: 0,
        }
    }

    pub fn push(&mut self, item: T) {
        if self.items.len() < self.cap {
            self.items.push(item);
        } else {
            let slot = self.cursor % self.cap;
            self.items[slot] = item;
            self.cursor = (slot + 1) % self.cap;
        }
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.items.capacity()
    }

    pub fn cap(&self) -> usize {
        self.cap
    }

    /// Room left before pushes start overwriting.
    pub fn free(&self) -> usize {
        self.cap - self.items.len()
    }

    pub fn as_slice(&self) -> &[T] {
        &self.items
    }

    pub fn iter(&self) -> std::slice::Iter<'_, T> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.items.iter_mut()
    }

    pub fn clear(&mut self) {
        self.items.clear();
        self.cursor = 0;
    }

    /// Keep what `keep` accepts. In place, so nothing is reallocated.
    pub fn retain(&mut self, keep: impl FnMut(&mut T) -> bool) {
        self.items.retain_mut(keep);
        if self.cursor >= self.items.len() {
            self.cursor = 0;
        }
    }
}

impl<T: Aging> Capped<T> {
    pub fn advance(&mut self, dt: f32) {
        self.retain(|item| item.advance(dt));
    }
}

/// A ring buffer: when full, a push recycles the oldest entry. Kept in age
/// order, so expiry only ever has to look at the front. For things that all
/// live the same time, like decals.
pub struct Ring<T> {
    items: std::collections::VecDeque<T>,
    cap: usize,
}

impl<T> Ring<T> {
    pub fn new(cap: usize) -> Ring<T> {
        let cap = cap.max(1);
        Ring {
            items: std::collections::VecDeque::with_capacity(cap),
            cap,
        }
    }

    pub fn push(&mut self, item: T) {
        if self.items.len() == self.cap {
            self.items.pop_front();
        }
        self.items.push_back(item);
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn capacity(&self) -> usize {
        self.items.capacity()
    }

    /// Oldest first.
    pub fn iter(&self) -> std::collections::vec_deque::Iter<'_, T> {
        self.items.iter()
    }

    pub fn iter_mut(&mut self) -> std::collections::vec_deque::IterMut<'_, T> {
        self.items.iter_mut()
    }

    /// Drop entries from the old end while `done` says they are finished.
    pub fn expire(&mut self, mut done: impl FnMut(&T) -> bool) {
        while self.items.front().is_some_and(&mut done) {
            self.items.pop_front();
        }
    }
}

impl<'a, T> IntoIterator for &'a Ring<T> {
    type Item = &'a T;
    type IntoIter = std::collections::vec_deque::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

impl<'a, T> IntoIterator for &'a Capped<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    fn into_iter(self) -> Self::IntoIter {
        self.items.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Timer(f32);

    impl Aging for Timer {
        fn advance(&mut self, dt: f32) -> bool {
            self.0 -= dt;
            self.0 > 0.0
        }
    }

    #[test]
    fn the_pool_caps_and_reuses_its_buffer() {
        let mut pool = Capped::new(600);
        let capacity = pool.capacity();
        for i in 0..2000 {
            pool.push(Timer(1.0 + i as f32));
        }
        assert_eq!(pool.len(), 600, "the cap holds");
        assert_eq!(pool.capacity(), capacity, "the buffer never grew");
        // The newest pushes are the ones kept: every survivor was written in
        // the last lap over the slots.
        assert!(pool.iter().all(|t| t.0 >= 1.0 + 1400.0 - 1.0));

        // Expiry frees slots in place, and they fill again without growing.
        for (i, timer) in pool.iter_mut().enumerate() {
            timer.0 = if i % 2 == 0 { 0.05 } else { 5.0 };
        }
        pool.advance(0.1);
        assert_eq!(pool.len(), 300);
        assert_eq!(pool.free(), 300);
        for _ in 0..300 {
            pool.push(Timer(1.0));
        }
        assert_eq!(pool.len(), 600);
        assert_eq!(pool.capacity(), capacity);
    }

    #[test]
    fn the_ring_recycles_the_oldest_first_without_growing() {
        let mut ring = Ring::new(400);
        let capacity = ring.capacity();
        for i in 0..1000u32 {
            ring.push(i);
        }
        assert_eq!(ring.len(), 400);
        assert_eq!(ring.capacity(), capacity, "the buffer never grew");
        // The 400 newest survive, oldest first.
        let kept: Vec<u32> = ring.iter().copied().collect();
        assert_eq!(kept.first(), Some(&600));
        assert_eq!(kept.last(), Some(&999));
        assert!(kept.windows(2).all(|w| w[0] < w[1]));
        // Expiry takes from the old end only, and stops at the first keeper.
        ring.expire(|&i| i < 700);
        assert_eq!(ring.len(), 300);
        assert_eq!(ring.iter().next(), Some(&700));
        ring.push(5000);
        assert_eq!(ring.iter().last(), Some(&5000));
    }

    #[test]
    fn a_zero_cap_is_treated_as_one() {
        let mut pool = Capped::new(0);
        pool.push(Timer(1.0));
        pool.push(Timer(2.0));
        assert_eq!(pool.len(), 1);
        assert_eq!(pool.iter().next().unwrap().0, 2.0);
    }
}
