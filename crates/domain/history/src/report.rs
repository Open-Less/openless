use super::*;
use std::collections::BTreeMap;

fn add(bucket: &mut ActivityBucket, record: &DictationRecord) {
    bucket.dictation_count += 1;
    bucket.duration = bucket.duration.saturating_add(record.duration);
    bucket.word_count = bucket.word_count.saturating_add(record.word_count);
}

impl History<'_> {
    /// Local day boundaries and app attribution come from the caller, including DST and unknown apps.
    pub async fn report(
        &self,
        time: TimeRange,
        application: impl Fn(RecordId) -> Option<String>,
    ) -> Result<Report, Error> {
        self.usage_report(time, None, application).await
    }

    /// Activity is always for the requested interval. A purpose filter narrows
    /// every usage breakdown consistently, including the per-service bars.
    pub async fn usage_report(
        &self,
        time: TimeRange,
        purpose: Option<UsagePurpose>,
        application: impl Fn(RecordId) -> Option<String>,
    ) -> Result<Report, Error> {
        if time.start_inclusive >= time.end_exclusive {
            return Err(HistoryError::InvalidChange.into());
        }
        let included = |at| time.start_inclusive <= at && at < time.end_exclusive;
        let empty = || ActivityBucket {
            time: time.clone(),
            dictation_count: 0,
            word_count: 0,
            duration: Duration::ZERO,
        };
        // Imported daily totals can include sessions whose content has already expired.
        let mut buckets = self.store.activity(vec![time.clone()]).await?;
        let mut totals = Report {
            by_model: Default::default(),
            by_role: Default::default(),
            by_purpose: Default::default(),
            service_roles: Default::default(),
            activity: buckets.pop().ok_or(HistoryError::Unavailable)?,
            applications: BTreeMap::new(),
            providers: BTreeMap::new(),
        };
        if let Some(buckets) = self.store.application_activity(time.clone()).await? {
            totals.applications = buckets;
        } else {
            let mut records = HistoryQuery {
                source: None,
                text: None,
                channel: None,
                time: Some(time.clone()),
                page: first_page(),
            };
            loop {
                let page = self.store.search(records.clone()).await?;
                for record in page.items {
                    if included(record.captured_at)
                        && let Some(app) = record
                            .application
                            .clone()
                            .or_else(|| application(record.id))
                    {
                        add(
                            totals.applications.entry(app).or_insert_with(empty),
                            &record,
                        );
                    }
                }
                if page.next.is_none() {
                    break;
                }
                records.page.after = page.next;
            }
        }
        let mut models = ModelRows::default();
        let mut query = UsageQuery {
            time: Some(time.clone()),
            channel: None,
            page: first_page(),
        };
        loop {
            let page = self.store.usage(query.clone()).await?;
            for u in page.items {
                if !included(u.occurred_at) {
                    continue;
                }
                if purpose.is_some_and(|p| p != u.purpose) {
                    continue;
                }
                let service = UsageProvenance::identifier(&u.service).unwrap_or_default();
                models.add(&service, &u);
                // The existing provider ledger also reports raw transfer
                // counters for calls outside the cache panel's eligibility.
                accumulate(
                    totals.providers.entry(service.clone()).or_default(),
                    &u,
                    View::Ledger,
                );
                accumulate(
                    totals.by_purpose.entry(u.purpose).or_default(),
                    &u,
                    View::Usage,
                );
                if let Some(role) = u.role {
                    accumulate(totals.by_role.entry(role).or_default(), &u, View::Usage);
                    accumulate(
                        totals
                            .service_roles
                            .entry(service)
                            .or_default()
                            .entry(role)
                            .or_default(),
                        &u,
                        View::Usage,
                    );
                }
            }
            if page.next.is_none() {
                totals.by_model = models.finish();
                return Ok(totals);
            }
            query.page.after = page.next;
        }
    }
}

// Group by field identity before formatting. Escaped separators preserve a
// display name containing the join character. Omitted components are expanded
// only if two otherwise different groups would have identical labels.
#[derive(Default)]
struct ModelRows(BTreeMap<String, BTreeMap<[String; 4], Usage>>);

impl ModelRows {
    fn add(&mut self, service: &str, u: &UsageEntry) {
        let clean = |s: Option<&str>| s.and_then(UsageProvenance::identifier).unwrap_or_default();
        let fields = [
            service.to_owned(),
            clean(u.provenance.channel.as_deref()),
            clean(u.model.as_deref()),
            clean(u.provenance.protocol.as_deref()),
        ]
        .map(|s| s.replace('·', r"\·"));
        let label = fields
            .iter()
            .filter(|s| !s.is_empty())
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ");
        let bucket = self.0.entry(label).or_default().entry(fields).or_default();
        accumulate(bucket, u, View::Usage);
    }
    fn finish(self) -> BTreeMap<String, Usage> {
        let mut rows = BTreeMap::new();
        for (label, group) in self.0 {
            let disambiguate = group.len() > 1;
            for (fields, value) in group {
                let key = if disambiguate {
                    fields
                        .map(|s| if s.is_empty() { "—".to_owned() } else { s })
                        .join(" · ")
                } else {
                    label.clone()
                };
                rows.insert(key, value);
            }
        }
        rows
    }
}

enum View {
    Usage,
    Ledger,
}
fn full_input(u: &UsageEntry) -> Option<u64> {
    let input = u.input_tokens?;
    match u.provenance.input_accounting? {
        CacheInputAccounting::Inclusive => Some(input),
        CacheInputAccounting::ExcludesCache => input
            .checked_add(u.cached_input_tokens?)?
            .checked_add(u.cache_write_tokens?),
    }
}
fn add_metric(total: &mut Option<u64>, value: Option<u64>) {
    if let Some(n) = value {
        *total = Some(total.unwrap_or_default().saturating_add(n))
    }
}
fn accumulate(group: &mut Usage, u: &UsageEntry, view: View) {
    group.requests += 1;
    group.input_reported_calls += u64::from(u.input_tokens.is_some());
    group.output_reported_calls += u64::from(u.output_tokens.is_some());
    let full = full_input(u);
    group.input_tokens = group
        .input_tokens
        .saturating_add(full.or(u.input_tokens).unwrap_or_default());
    group.output_tokens = group
        .output_tokens
        .saturating_add(u.output_tokens.unwrap_or_default());
    group.input_audio = group
        .input_audio
        .saturating_add(u.input_audio.unwrap_or_default());
    group.output_audio = group
        .output_audio
        .saturating_add(u.output_audio.unwrap_or_default());
    add_metric(&mut group.speech_chars, u.speech_chars);
    let eligible = matches!(u.role, Some(UsageRole::LanguageModel | UsageRole::Omni));
    if eligible {
        group.cache_eligible_calls += 1;
        group.cache_read_calls += u64::from(u.cached_input_tokens.is_some());
        group.cache_write_calls += u64::from(u.cache_write_tokens.is_some());
    } else if matches!(view, View::Usage) {
        return;
    }
    add_metric(&mut group.cached_input_tokens, u.cached_input_tokens);
    add_metric(&mut group.cache_write_tokens, u.cache_write_tokens);
    if let (Some(read), Some(input)) = (u.cached_input_tokens, full)
        && input > 0
        && read <= input
        && u.cache_write_tokens.unwrap_or_default() <= input - read
    {
        group.cache_sample_calls += u64::from(eligible);
        group.cache_sample_input = group.cache_sample_input.saturating_add(input);
        group.cache_sample_hits = group.cache_sample_hits.saturating_add(read);
    }
}
