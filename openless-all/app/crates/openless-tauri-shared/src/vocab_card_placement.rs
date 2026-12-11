//! Pure vocabulary-card geometry and observation ownership; no native handles are dereferenced here.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn valid(self) -> bool {
        self.right >= self.left
            && self.bottom > self.top
            && self.right.checked_sub(self.left).is_some()
            && self.bottom.checked_sub(self.top).is_some()
    }

    pub fn from_xywh(x: f64, y: f64, width: f64, height: f64) -> Option<Self> {
        let values = [x, y, x + width, y + height];
        if width < 0.0
            || height <= 0.0
            || !values
                .iter()
                .all(|v| v.is_finite() && *v > i32::MIN as f64 && *v < i32::MAX as f64)
        {
            return None;
        }
        let rect = Self {
            left: x.floor() as i32,
            top: y.floor() as i32,
            right: (x + width).ceil() as i32,
            bottom: (y + height).ceil() as i32,
        };
        rect.valid().then_some(rect)
    }

    fn intersects(self, other: Self) -> bool {
        self.left < other.right
            && self.right >= other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

#[derive(Debug, Clone)]
pub struct AnchorSnapshot {
    pub window: usize,
    pub process_id: u32,
    pub window_rect: Rect,
    pub anchor: Option<Rect>,
    pub screen_rect: Option<Rect>,
    pub captured_at: Instant,
}

#[derive(Default)]
pub struct AnchorRegistry {
    active: Option<u64>,
    entries: Vec<(u64, AnchorSnapshot)>,
}

impl AnchorRegistry {
    pub fn begin(&mut self, id: u64) {
        self.active = Some(id);
    }

    pub fn update(&mut self, id: u64, snapshot: AnchorSnapshot) -> bool {
        if self.active != Some(id) {
            return false;
        }
        self.entries.retain(|(key, _)| *key != id);
        self.entries.push((id, snapshot));
        if self.entries.len() > 8 {
            self.entries.remove(0);
        }
        true
    }

    pub fn invalidate(&mut self, id: u64) {
        if let Some((_, entry)) = self.entries.iter_mut().find(|(key, _)| *key == id) {
            entry.anchor = None;
        }
    }

    pub fn stop(&mut self) {
        self.active = None;
        for (_, entry) in &mut self.entries {
            entry.anchor = None;
        }
    }

    pub fn retain(&mut self, ids: &[u64]) {
        let active = self.active;
        self.entries.retain(|(id, entry)| {
            (active == Some(*id) || ids.contains(id))
                && entry.captured_at.elapsed() <= Duration::from_secs(120)
        });
    }

    pub fn get(&self, id: u64) -> Option<AnchorSnapshot> {
        self.entries
            .iter()
            .find(|(key, entry)| {
                *key == id && entry.captured_at.elapsed() <= Duration::from_secs(120)
            })
            .map(|(_, entry)| {
                let mut snapshot = entry.clone();
                if snapshot.captured_at.elapsed() > Duration::from_secs(5) {
                    snapshot.anchor = None;
                }
                snapshot
            })
    }
}

/// Capacity-bounded handoff, deliberately independent of recording/inference duration.
pub struct TargetHandoff<K, T>(Vec<(K, T)>);

impl<K, T> Default for TargetHandoff<K, T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: PartialEq, T> TargetHandoff<K, T> {
    pub fn remember(&mut self, key: K, target: T) {
        self.0.retain(|(id, _)| *id != key);
        self.0.push((key, target));
        if self.0.len() > 4 {
            self.0.remove(0);
        }
    }

    pub fn take(&mut self, key: K) -> Option<T> {
        let index = self.0.iter().position(|(id, _)| *id == key)?;
        Some(self.0.remove(index).1)
    }
}

/// Only vocabulary-card work uses this epoch; ordinary capsule events keep their own ownership.
#[derive(Default)]
pub struct PresentationEpoch(AtomicU64);

impl PresentationEpoch {
    pub fn next(&self) -> u64 {
        self.0.fetch_add(1, Ordering::SeqCst).wrapping_add(1)
    }

    pub fn request_hide(&self, visible: &AtomicBool) -> Option<u64> {
        let epoch = self.next();
        // Keep ownership until the main-thread cleanup actually runs. A second
        // hide must replace an obsolete cleanup, not cancel it and return early.
        visible.load(Ordering::SeqCst).then_some(epoch)
    }

    pub fn is_current(&self, epoch: u64) -> bool {
        self.0.load(Ordering::SeqCst) == epoch
    }
}

#[derive(Clone, Copy)]
pub struct Screen {
    pub bounds: Rect,
    pub work: Rect,
    pub scale: f64,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Placement {
    pub width: u32,
    pub height: u32,
    pub x: i32,
    pub y: i32,
}

pub fn place_card(
    screen: Screen,
    anchor: Option<Rect>,
    logical_width: f64,
    logical_height: f64,
    logical_margin: f64,
) -> Option<Placement> {
    if !screen.bounds.valid() || screen.bounds.right == screen.bounds.left {
        return None;
    }
    let work = if screen.work.valid() && screen.work.right > screen.work.left {
        screen.work
    } else {
        screen.bounds
    };
    if !screen.scale.is_finite() || screen.scale <= 0.0 || screen.scale > 16.0 {
        return None;
    }
    let width = (logical_width * screen.scale).round();
    let height = (logical_height * screen.scale).round();
    if !width.is_finite() || !height.is_finite() || width < 1.0 || height < 1.0 {
        return None;
    }
    let w = (width.min((work.right - work.left) as f64)) as i32;
    let h = (height.min((work.bottom - work.top) as f64)) as i32;
    let margin = (logical_margin.max(0.0) * screen.scale).round() as i32;
    let gap = (12.0 * screen.scale).round() as i32;
    let corner = (
        work.right.saturating_sub(w).saturating_sub(margin),
        work.bottom.saturating_sub(h).saturating_sub(margin),
    );
    let (x, y) = match anchor.filter(|rect| rect.valid() && screen.bounds.intersects(*rect)) {
        Some(rect) if rect.bottom.saturating_add(gap).saturating_add(h) <= work.bottom => {
            (rect.left, rect.bottom.saturating_add(gap))
        }
        Some(rect) if rect.top.saturating_sub(gap).saturating_sub(h) >= work.top => {
            (rect.left, rect.top.saturating_sub(gap).saturating_sub(h))
        }
        _ => corner,
    };
    Some(Placement {
        width: w as u32,
        height: h as u32,
        x: x.clamp(work.left, work.right.saturating_sub(w).max(work.left)),
        y: y.clamp(work.top, work.bottom.saturating_sub(h).max(work.top)),
    })
}
