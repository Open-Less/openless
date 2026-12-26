//! Confirmed prefix locks, not guessed decoder/LM frontiers. Byte offsets refer to ASCII raw
//! pinyin; native candidate identity/consumption must be verified by the caller before locking.
//! A suffix decoder receives the exact raw suffix (including apostrophes), never normalized raw.
use super::{Error, PinyinSegment};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SegmentLock {
    pub start: usize,
    pub end: usize,
    pub raw: String,
    pub text: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct DecodePlan<'a> {
    pub revision: u64,
    pub start: usize,
    pub suffix: &'a str,
}
#[derive(Default)]
pub struct PartialDecode {
    raw: String,
    revision: u64,
    locks: Vec<SegmentLock>,
}
impl PartialDecode {
    pub fn new(raw: &str) -> Result<Self, Error> {
        validate(raw)?;
        Ok(Self {
            raw: raw.into(),
            ..Self::default()
        })
    }
    pub fn locks(&self) -> &[SegmentLock] {
        &self.locks
    }
    /// Confirmation is contiguous, revision-bound and explicit. Same text with another span
    /// is not interchangeable. This does not authorize a host write or learning event.
    pub fn lock(&mut self, revision: u64, lock: SegmentLock) -> Result<(), Error> {
        let end = self.locks.last().map_or(0, |l| l.end);
        if revision != self.revision
            || lock.start != end
            || lock.end <= end
            || self.raw.get(lock.start..lock.end) != Some(lock.raw.as_str())
            || lock.text.is_empty()
            || lock.text.len() > 4096
            || self.locks.len() >= 128
        {
            return Err(Error::InvalidInput);
        }
        self.locks.push(lock);
        self.revision = self.revision.checked_add(1).ok_or(Error::Limit)?;
        Ok(())
    }
    /// Editing a locked segment revokes it and every later lock. An insertion exactly at
    /// its end preserves that segment. No suffix candidate survives any raw revision.
    pub fn edit(
        &mut self,
        revision: u64,
        range: std::ops::Range<usize>,
        replacement: &str,
    ) -> Result<(), Error> {
        if revision != self.revision
            || range.start > range.end
            || self.raw.get(range.clone()).is_none()
        {
            return Err(Error::InvalidInput);
        }
        let mut raw = self.raw.clone();
        raw.replace_range(range.clone(), replacement);
        validate(&raw)?;
        self.locks.retain(|l| l.end <= range.start);
        self.raw = raw;
        self.revision = self.revision.checked_add(1).ok_or(Error::Limit)?;
        Ok(())
    }
    pub fn plan(&self) -> DecodePlan<'_> {
        let start = self.locks.last().map_or(0, |l| l.end);
        DecodePlan {
            revision: self.revision,
            start,
            suffix: &self.raw[start..],
        }
    }
    /// Stitch only a matching revision's COMPLETE suffix result. Do not invent a consumption
    /// span from Chinese text length. Native adapters may use the same plan with Rime instead.
    pub fn decode<T>(&self, decode: impl FnOnce(&str) -> Result<T, Error>) -> Result<T, Error> {
        decode(self.plan().suffix)
    }
    pub fn stitch(
        &self,
        revision: u64,
        suffix: Vec<PinyinSegment>,
    ) -> Result<Vec<PinyinSegment>, Error> {
        if revision != self.revision {
            return Err(Error::InvalidInput);
        }
        let start = self.plan().start;
        let mut end = 0;
        for s in &suffix {
            if s.start != end
                || s.end <= s.start
                || s.end > self.raw.len() - start
                || s.text.is_empty()
            {
                return Err(Error::InvalidInput);
            }
            end = s.end;
        }
        if end != self.raw.len() - start {
            return Err(Error::InvalidInput);
        }
        let mut out: Vec<_> = self
            .locks
            .iter()
            .map(|l| PinyinSegment {
                start: l.start,
                end: l.end,
                text: l.text.clone(),
            })
            .collect();
        out.extend(suffix.into_iter().map(|s| PinyinSegment {
            start: start + s.start,
            end: start + s.end,
            text: s.text,
        }));
        Ok(out)
    }
}
/// Bounded local segmentation adapter. Only the unlocked suffix consumes search budget;
/// truncation remains raw-only instead of presenting a misleading partial sentence.
pub fn segment_locked(
    policy: crate::ime_transaction::PrivacyPolicy,
    raw: &str,
    locks: Vec<SegmentLock>,
    terms: &[super::PinyinTerm],
    max_edits: u8,
    budget: u32,
) -> Result<super::SentenceSegmentation, Error> {
    super::permitted(policy)?;
    let mut state = PartialDecode::new(raw)?;
    for lock in locks {
        state.lock(state.plan().revision, lock)?;
    }
    let suffix = state.plan().suffix;
    if suffix.is_empty() {
        let segments = state.stitch(state.plan().revision, vec![])?;
        return Ok(super::SentenceSegmentation {
            raw: raw.into(),
            text: Some(segments.iter().map(|s| s.text.as_str()).collect()),
            segments,
            edits: 0,
            edges: 0,
            truncated: false,
        });
    }
    let mut result = state.decode(|s| super::segment(policy, s, terms, max_edits, budget))?;
    result.raw = raw.into();
    if result.text.is_some() {
        result.segments = state.stitch(state.plan().revision, result.segments)?;
        result.text = Some(result.segments.iter().map(|s| s.text.as_str()).collect());
    }
    Ok(result)
}
fn validate(raw: &str) -> Result<(), Error> {
    if raw.len() > 4096 || !raw.bytes().all(|b| b.is_ascii_lowercase() || b == b'\'') {
        Err(Error::InvalidInput)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn lock(start: usize, raw: &str, text: &str) -> SegmentLock {
        SegmentLock {
            start,
            end: start + raw.len(),
            raw: raw.into(),
            text: text.into(),
        }
    }
    #[test]
    fn locked_prefix_suffix_only_and_stale_results() {
        let mut s = PartialDecode::new("nihaoxian").unwrap();
        s.lock(0, lock(0, "nihao", "你好")).unwrap();
        assert_eq!(s.decode(|raw| Ok(raw.to_owned())).unwrap(), "xian");
        s.edit(1, 7..7, "'").unwrap();
        assert_eq!(s.plan().suffix, "xi'an");
        assert!(s.stitch(1, vec![]).is_err());
        let result = s
            .stitch(
                2,
                vec![PinyinSegment {
                    start: 0,
                    end: 5,
                    text: "西安".into(),
                }],
            )
            .unwrap();
        assert_eq!(result[0].text, "你好");
        assert_eq!(result[1].start, 5);
        s.edit(2, 2..3, "e").unwrap();
        assert!(s.locks().is_empty());
    }
    #[test]
    fn local_adapter_matches_full_reference_with_less_search_and_honest_fallback() {
        use super::super::PinyinTerm;
        use crate::ime_transaction::{FieldKind, PrivacyPolicy};
        let policy = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: false,
        };
        let terms = vec![
            PinyinTerm {
                pinyin: "ni".into(),
                text: "你".into(),
                weight: 1,
            },
            PinyinTerm {
                pinyin: "hao".into(),
                text: "好".into(),
                weight: 1,
            },
        ];
        for n in [16, 32] {
            let raw = format!("{}hao", "ni".repeat(n - 1));
            let locks: Vec<_> = (0..n - 1).map(|i| lock(2 * i, "ni", "你")).collect();
            let full = super::super::segment(policy, &raw, &terms, 0, 131072).unwrap();
            let partial = segment_locked(policy, &raw, locks.clone(), &terms, 0, 131072).unwrap();
            assert_eq!(full.text, partial.text);
            assert_eq!(
                full.segments
                    .iter()
                    .map(|s| (s.start, s.end, &s.text))
                    .collect::<Vec<_>>(),
                partial
                    .segments
                    .iter()
                    .map(|s| (s.start, s.end, &s.text))
                    .collect::<Vec<_>>()
            );
            assert!(partial.edges < full.edges);
            let fallback = segment_locked(policy, &raw, locks.clone(), &terms, 0, 1).unwrap();
            assert!(fallback.truncated);
            assert!(fallback.text.is_none());
            assert!(fallback.segments.is_empty());
            assert!(matches!(
                segment_locked(
                    PrivacyPolicy {
                        field: FieldKind::Password,
                        allow_personalization: false
                    },
                    &raw,
                    locks,
                    &terms,
                    0,
                    100
                ),
                Err(Error::PrivacyDenied)
            ));
        }
    }
    #[test]
    fn validation_atomic_failure_and_complete_consumption() {
        let mut s = PartialDecode::new("nihao").unwrap();
        assert!(s.lock(0, lock(1, "ihao", "好")).is_err());
        assert!(s.edit(0, 0..1, "你").is_err());
        assert_eq!(s.plan().suffix, "nihao");
        assert!(s.stitch(0, vec![]).is_err());
        s.lock(0, lock(0, "nihao", "你好")).unwrap();
        assert_eq!(s.stitch(1, vec![]).unwrap().len(), 1);
        s.edit(1, 5..5, "ma").unwrap();
        assert_eq!(s.plan().start, 5);
    }
    #[test]
    fn long_edits_equal_full_reference_with_explicit_prefix() {
        for n in 1..=128 {
            let raw = "ni".repeat(n);
            let mut s = PartialDecode::new(&raw).unwrap();
            for i in 0..n - 1 {
                s.lock(i as u64, lock(i * 2, "ni", "你")).unwrap();
            }
            let revision = s.plan().revision;
            s.edit(revision, raw.len() - 2..raw.len(), "hao").unwrap();
            let suffix = s
                .decode(|r| {
                    assert_eq!(r, "hao");
                    Ok(vec![PinyinSegment {
                        start: 0,
                        end: 3,
                        text: "好".into(),
                    }])
                })
                .unwrap();
            let result = s.stitch(s.plan().revision, suffix).unwrap();
            assert_eq!(
                result.iter().map(|s| s.text.as_str()).collect::<String>(),
                format!("{}好", "你".repeat(n - 1))
            );
        }
    }
}
