use super::*;
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub struct Usage {
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub input_audio: Duration,
    pub output_audio: Duration,
}
pub struct Report {
    pub activity: ActivityBucket,
    pub applications: BTreeMap<String, ActivityBucket>,
    pub providers: BTreeMap<String, Usage>,
}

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
            activity: buckets.pop().ok_or(HistoryError::Unavailable)?,
            applications: BTreeMap::new(),
            providers: BTreeMap::new(),
        };
        let mut records = HistoryQuery {
            text: None,
            channel: None,
            time: Some(time.clone()),
            page: first_page(),
        };
        loop {
            let page = self.store.search(records.clone()).await?;
            for record in page.items {
                if included(record.captured_at)
                    && let Some(app) = application(record.id)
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
                let group = totals.providers.entry(u.service).or_default();
                group.requests += 1;
                group.input_tokens = group
                    .input_tokens
                    .saturating_add(u.input_tokens.unwrap_or_default());
                group.output_tokens = group
                    .output_tokens
                    .saturating_add(u.output_tokens.unwrap_or_default());
                group.input_audio = group
                    .input_audio
                    .saturating_add(u.input_audio.unwrap_or_default());
                group.output_audio = group
                    .output_audio
                    .saturating_add(u.output_audio.unwrap_or_default());
            }
            if page.next.is_none() {
                return Ok(totals);
            }
            query.page.after = page.next;
        }
    }
}
