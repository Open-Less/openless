//! Byte-budgeted disposable caches, never user learning data or recoverable speech drafts.
//! Integrators store serialized/index scratch here rather than unbounded per-model maps.
use super::MemorySignal;
use std::collections::VecDeque;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CacheClass {
    LmContext,
    UserHotIndex,
    CandidateSnapshot,
    Glyph,
}
impl CacheClass {
    fn cap(self) -> usize {
        match self {
            Self::LmContext | Self::Glyph => 1024 * 1024,
            Self::UserHotIndex => 2 * 1024 * 1024,
            Self::CandidateSnapshot => 256 * 1024,
        }
    }
    fn items(self) -> usize {
        match self {
            Self::LmContext => 1024,
            Self::CandidateSnapshot => 3,
            _ => 4096,
        }
    }
}
pub struct BoundedCache {
    class: CacheClass,
    entries: VecDeque<(u64, Vec<u8>)>,
    bytes: usize,
    byte_limit: usize,
    item_limit: usize,
}
impl BoundedCache {
    pub fn new(class: CacheClass) -> Self {
        Self {
            class,
            entries: VecDeque::new(),
            bytes: 0,
            byte_limit: class.cap(),
            item_limit: class.items(),
        }
    }
    pub fn bytes(&self) -> usize {
        self.bytes
    }
    pub fn get(&self, key: u64) -> Option<&[u8]> {
        self.entries
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_slice())
    }
    pub fn insert(&mut self, key: u64, value: Vec<u8>) -> bool {
        // Account allocated capacity, not just logical length. No hidden reserved-capacity peak.
        if value.capacity() > self.byte_limit || self.item_limit == 0 {
            return false;
        }
        if let Some(i) = self.entries.iter().position(|(k, _)| *k == key) {
            self.bytes -= self.entries.remove(i).unwrap().1.capacity();
        }
        self.bytes += value.capacity();
        self.entries.push_back((key, value));
        self.enforce();
        true
    }
    fn enforce(&mut self) {
        while self.bytes > self.byte_limit || self.entries.len() > self.item_limit {
            if let Some((_, value)) = self.entries.pop_front() {
                self.bytes -= value.capacity();
            } else {
                break;
            }
        }
    }
    /// Invoke at the owning actor's task boundary. Returns allocator bytes dropped, NOT PSS.
    pub fn trim(&mut self, signal: MemorySignal) -> usize {
        let before = self.bytes;
        (self.byte_limit, self.item_limit) = match signal {
            MemorySignal::VisibleIdle => (self.class.cap(), self.class.items()),
            MemorySignal::Moderate | MemorySignal::Hidden => match self.class {
                CacheClass::LmContext => (128 * 1024, 128),
                CacheClass::UserHotIndex => (256 * 1024, 128),
                _ => (0, 0),
            },
            _ => (0, 0),
        };
        self.enforce();
        before - self.bytes
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_capacity_items_and_pressure_are_bounded() {
        let mut c = BoundedCache::new(CacheClass::CandidateSnapshot);
        for i in 0..4 {
            assert!(c.insert(i, vec![0; 100]));
        }
        assert!(c.get(0).is_none());
        assert_eq!(c.bytes(), 300);
        assert_eq!(c.trim(MemorySignal::Hidden), 300);
        assert!(!c.insert(5, vec![1]));
        c.trim(MemorySignal::VisibleIdle);
        assert!(c.insert(5, vec![1]));
        let mut reserved = Vec::with_capacity(300_000);
        reserved.push(1);
        assert!(!c.insert(6, reserved));
        let mut lm = BoundedCache::new(CacheClass::LmContext);
        for i in 0..1025 {
            lm.insert(i, vec![0; 1024]);
        }
        assert_eq!(lm.bytes(), 1024 * 1024);
        assert_eq!(lm.trim(MemorySignal::Moderate), 896 * 1024);
        assert_eq!(lm.bytes(), 128 * 1024);
        assert_eq!(lm.trim(MemorySignal::Critical), 128 * 1024);
        assert_eq!(lm.bytes(), 0);
    }
}
