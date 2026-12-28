//! Short-lived, local-only recovery for a failed or unconfirmed insertion whose archive also failed.
//! These values never participate in snapshots, events, backups or sync.
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

use crate::SessionId;
use zeroize::Zeroizing;

pub(crate) const LIFETIME: Duration = Duration::from_secs(10 * 60);
const LIMIT: usize = 4;
const MAX_ENTRY_BYTES: usize = 2 * 1024 * 1024;

struct Entry {
    id: SessionId,
    expires: Instant,
    original: Zeroizing<String>,
    output: Zeroizing<String>,
}

#[derive(Default)]
pub(crate) struct Recovery(Mutex<VecDeque<Entry>>);

impl Recovery {
    pub(crate) fn keep(&self, id: SessionId, original: String, output: String) -> bool {
        let original = Zeroizing::new(original);
        let output = Zeroizing::new(output);
        if original.len().saturating_add(output.len()) > MAX_ENTRY_BYTES
            || (original.trim().is_empty() && output.trim().is_empty())
        {
            return false;
        }
        let mut items = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        items.retain(|item| item.expires > now && item.id != id);
        if items.len() == LIMIT {
            items.pop_front();
        }
        items.push_back(Entry {
            id,
            expires: now + LIFETIME,
            original,
            output,
        });
        true
    }

    pub(crate) fn sessions(&self) -> Vec<(SessionId, Duration)> {
        let mut items = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        items.retain(|item| item.expires > now);
        items
            .iter()
            .map(|entry| (entry.id, entry.expires.saturating_duration_since(now)))
            .collect()
    }

    pub(crate) fn remaining(&self, id: SessionId) -> Option<Duration> {
        let mut items = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        items.retain(|item| item.expires > now);
        let entry = items.iter().find(|item| item.id == id)?;
        Some(entry.expires.saturating_duration_since(now))
    }

    pub(crate) fn read(&self, id: SessionId, original: bool) -> Option<String> {
        let mut items = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        items.retain(|item| item.expires > now);
        let item = items.iter().find(|item| item.id == id)?;
        let value = if original || item.output.trim().is_empty() {
            &item.original
        } else {
            &item.output
        };
        (!value.trim().is_empty()).then(|| value.to_string())
    }

    // Snapshot identities only. A later replacement of the same session has
    // its own expiry and must survive a slow SQLite commit.
    pub(crate) fn snapshot(&self) -> Vec<(SessionId, Instant)> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .map(|entry| (entry.id, entry.expires))
            .collect()
    }

    pub(crate) fn discard_snapshot(&self, snapshot: &[(SessionId, Instant)]) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|entry| !snapshot.contains(&(entry.id, entry.expires)));
    }

    pub(crate) fn discard(&self, id: Option<SessionId>) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|entry| id.is_some_and(|id| entry.id != id));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_is_bounded_expires_and_never_returns_another_session() {
        let recent = Recovery::default();
        let ids = (0..=LIMIT).map(|_| SessionId::new()).collect::<Vec<_>>();
        for (index, id) in ids.iter().enumerate() {
            assert!(recent.keep(*id, format!("raw {index}"), format!("output {index}")));
        }
        assert_eq!(recent.remaining(ids[0]), None);
        assert_eq!(
            recent
                .sessions()
                .into_iter()
                .map(|(id, _)| id)
                .collect::<Vec<_>>(),
            ids[1..]
        );
        assert!(recent.read(ids[0], false).is_none());
        let remaining = recent.remaining(ids[1]).unwrap();
        assert!(!remaining.is_zero() && remaining <= LIFETIME);
        assert_eq!(recent.read(ids[1], true).as_deref(), Some("raw 1"));
        assert_eq!(recent.read(ids[1], false).as_deref(), Some("output 1"));
        recent.0.lock().unwrap().front_mut().unwrap().expires = Instant::now();
        let remaining = recent.sessions();
        assert_eq!(remaining.len(), LIMIT - 1);
        assert!(remaining
            .iter()
            .all(|(id, ttl)| *id != ids[1] && !ttl.is_zero() && *ttl <= LIFETIME));
        assert_eq!(recent.remaining(ids[1]), None);
        assert!(recent.read(ids[1], true).is_none());
        recent.discard(Some(ids[2]));
        assert_eq!(recent.remaining(ids[2]), None);
        assert!(recent.read(ids[2], false).is_none());
        assert!(recent.read(ids[3], false).is_some());
        recent.discard(None);
        assert!(recent.sessions().is_empty());
        assert_eq!(recent.remaining(ids[3]), None);
        assert!(recent.read(ids[3], false).is_none());
        assert!(!recent.keep(ids[1], String::new(), " ".into()));
        assert!(!recent.keep(ids[1], "x".repeat(MAX_ENTRY_BYTES + 1), String::new()));
    }
}
