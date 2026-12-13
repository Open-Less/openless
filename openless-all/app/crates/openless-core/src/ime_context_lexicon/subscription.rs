//! Opt-in, host-fetched vocabulary. No network or filesystem access in the hub.
use super::*;

pub const MAX_SUBSCRIPTION_BYTES: usize = 1024 * 1024;
pub const MAX_SUBSCRIPTION_TTL: u64 = 7 * 86_400;

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HotwordSubscriptionCache {
    pub(super) expires_at: u64,
    terms: Vec<ContextTerm>,
}

impl LexiconHub {
    /// Replace the optional slot atomically. JSON is an array of ContextTerm;
    /// TSV is text followed by an optional apostrophe-separated pinyin reading.
    /// The host must obtain user consent and verify the feed's open license.
    pub fn update_hotword_subscription(
        &mut self,
        payload: &str,
        json: bool,
        now: u64,
        ttl: u64,
    ) -> Result<(), Error> {
        if payload.len() > MAX_SUBSCRIPTION_BYTES || ttl == 0 || ttl > MAX_SUBSCRIPTION_TTL {
            return Err(Error::Limit);
        }
        let terms: Vec<ContextTerm> = if json {
            serde_json::from_str(payload).map_err(|_| Error::InvalidTerm)?
        } else {
            payload
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| {
                    let mut columns = line.split('\t');
                    let text = columns.next().unwrap_or_default().to_owned();
                    let readings = columns
                        .next()
                        .filter(|s| !s.is_empty())
                        .map(|s| vec![s.to_owned()])
                        .unwrap_or_default();
                    if columns.next().is_some() {
                        return Err(Error::InvalidTerm);
                    }
                    Ok(ContextTerm { text, readings })
                })
                .collect::<Result<_, _>>()?
        };
        self.restore_hotword_subscription(
            HotwordSubscriptionCache {
                expires_at: now.checked_add(ttl).ok_or(Error::Limit)?,
                terms,
            },
            now,
        )
    }

    /// Serializable local TTL cache; the host may persist it as JSON locally.
    pub fn hotword_subscription_cache(&self) -> &HotwordSubscriptionCache {
        &self.subscription_cache
    }

    pub fn restore_hotword_subscription(
        &mut self,
        cache: HotwordSubscriptionCache,
        now: u64,
    ) -> Result<(), Error> {
        if cache.terms.len() > MAX_ROWS
            || cache.expires_at.saturating_sub(now) > MAX_SUBSCRIPTION_TTL
        {
            return Err(Error::Limit);
        }
        if cache.expires_at <= now {
            self.clear_hotword_subscription();
            return Ok(());
        }
        let mut layer = Layer::default();
        for term in &cache.terms {
            layer.insert(term.clone(), 1, None)?;
        }
        self.subscription = layer;
        self.subscription_cache = cache;
        Ok(())
    }

    pub fn clear_hotword_subscription(&mut self) {
        self.subscription = Layer::default();
        self.subscription_cache = HotwordSubscriptionCache::default();
    }

    pub fn expire_hotword_subscription(&mut self, now: u64) -> bool {
        if self.subscription_cache.expires_at != 0 && now >= self.subscription_cache.expires_at {
            self.clear_hotword_subscription();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subscription_never_displaces_personal_terms_and_fails_closed() {
        use crate::ime_transaction::FieldKind;
        let policy = PrivacyPolicy {
            field: FieldKind::Normal,
            allow_personalization: true,
        };
        let mut hub = LexiconHub::default();
        hub.update_hotword_subscription("Alpha\nBeta\nGamma", false, 100, 10)
            .unwrap();
        hub.update_dictionary(
            vec![DictionaryEntry {
                id: "a".into(),
                phrase: "Alpha".into(),
                note: None,
                enabled: true,
                hits: 0,
                created_at: String::new(),
            }],
            BTreeMap::new(),
        )
        .unwrap();
        let mut learned = LearnedTerms::default();
        learned.add("Beta", 1);
        let budget = VoiceBudget {
            max_words: 2,
            max_bytes: 100,
        };
        let hits = hub.export_voice_hotwords(policy, &learned, 100, budget);
        assert_eq!(
            hits.iter().map(|h| h.source).collect::<Vec<_>>(),
            vec![Source::Dictionary, Source::Learned]
        );
        assert_eq!(
            hits[0].sources,
            vec![Source::Dictionary, Source::Subscription]
        );
        assert!(hub
            .export_voice_hotwords(
                policy,
                &LearnedTerms::default(),
                110,
                VoiceBudget {
                    max_words: 10,
                    max_bytes: 100
                }
            )
            .iter()
            .all(|h| h.source != Source::Subscription));
        let sensitive = PrivacyPolicy {
            field: FieldKind::Password,
            ..policy
        };
        assert!(hub
            .export_voice_hotwords(sensitive, &learned, 100, budget)
            .is_empty());
        hub.clear_external_context(ExternalContext::All);
        assert!(hub.subscription.terms.is_empty());
    }

    #[test]
    fn subscription_is_atomic_bounded_and_expires() {
        let mut hub = LexiconHub::default();
        hub.update_hotword_subscription("OpenLess\topen'less", false, 100, 10)
            .unwrap();
        assert_eq!(hub.subscription.terms.len(), 1);
        assert!(hub
            .update_hotword_subscription("bad\tUPPER", false, 100, 10)
            .is_err());
        assert_eq!(hub.subscription.terms.len(), 1);
        let json = serde_json::to_string(hub.hotword_subscription_cache()).unwrap();
        let mut restored = LexiconHub::default();
        restored
            .restore_hotword_subscription(serde_json::from_str(&json).unwrap(), 105)
            .unwrap();
        assert!(!restored.expire_hotword_subscription(109));
        assert!(restored.expire_hotword_subscription(110));
        assert!(restored.subscription.index.is_empty());
        assert!(hub.update_hotword_subscription("[]", true, 100, 0).is_err());
        hub.update_hotword_subscription(r#"[{"text":"Rust","readings":[]}]"#, true, 100, 10)
            .unwrap();
        assert!(hub.subscription.terms.contains_key("rust"));
    }
}
