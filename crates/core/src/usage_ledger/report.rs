//! The all-purpose report includes local voice history even after the ledger is cleared.

use super::{
    aggregate_usage, usage_model_key, ServiceKind, ServicePurpose, UsageFilter, UsageMetrics,
    UsageRecord, UsageSummary,
};
use crate::{
    history::report::ReportPeriod, timestamps, BackendError, BackendErrorCode, DictationSession,
    HistorySource,
};
use jiff::{civil::Date, Span, Timestamp, ZonedDateTime};
use std::collections::BTreeMap;

#[derive(Default)]
pub struct UsageReport {
    pub missed: u64,
    pub all: UsageSlice,
    by_purpose: BTreeMap<ServicePurpose, UsageSlice>,
    empty: UsageSlice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UsageStage {
    Postprocess,
    Tts,
    Translation,
    Asr,
    Llm,
    Multimodal,
}

#[derive(Default)]
pub struct UsageSlice {
    pub summary: UsageSummary,
    pub recognition_calls: usize,
    pub text_calls: usize,
    pub multimodal_calls: usize,
    pub duration_ms: Option<u64>,
    pub days: Vec<(Date, usize)>,
    calls: BTreeMap<(UsageStage, String), usize>,
}

fn build_usage_days(today: Date, period: usize) -> Vec<(Date, usize)> {
    (0..period)
        .rev()
        .filter_map(|i| {
            today
                .checked_sub(Span::new().days(i64::try_from(i).ok()?))
                .ok()
        })
        .map(|day| (day, 0))
        .collect()
}

fn usage_day_index(today: Date, entry_day: Date, period: usize) -> Option<usize> {
    let days_ago = usize::try_from(today.since(entry_day).ok()?.get_days()).ok()?;
    period.checked_sub(1)?.checked_sub(days_ago)
}

fn first_day_ms(now: &ZonedDateTime, period: usize) -> Result<i64, BackendError> {
    let offset = period.saturating_sub(1) as i64;
    now.date()
        .checked_sub(Span::new().days(offset))
        .and_then(|date| date.to_zoned_datetime(now.time_zone().clone()))
        .map(|start| start.timestamp().as_millisecond())
        .map_err(|error| BackendError::new(BackendErrorCode::InvalidArgument, error.to_string()))
}

impl UsageSlice {
    fn stage(&mut self, stage: UsageStage, service: String) {
        match stage {
            UsageStage::Asr => self.recognition_calls += 1,
            UsageStage::Llm | UsageStage::Translation | UsageStage::Postprocess => {
                self.text_calls += 1
            }
            UsageStage::Multimodal => self.multimodal_calls += 1,
            UsageStage::Tts => {}
        }
        *self.calls.entry((stage, service)).or_default() += 1;
    }

    fn add_day(&mut self, today: Date, date: Date) {
        if let Some(slot) = usage_day_index(today, date, self.days.len()) {
            self.days[slot].1 += 1;
        }
    }

    fn add_voice(&mut self, entry: DictationSession) {
        self.duration_ms = self
            .duration_ms
            .zip(entry.duration_ms)
            .map(|(a, b)| a.saturating_add(b));
        let mut stage = |kind, provider: Option<String>, model: Option<String>| {
            if let Some(service) = provider.filter(|s| !s.is_empty()) {
                let key = if let Some(model) = model {
                    format!("{service} · {model}")
                } else {
                    service
                };
                self.stage(kind, key);
            }
        };
        if entry.pipeline_mode.as_deref() == Some("multimodal") {
            stage(UsageStage::Multimodal, entry.llm_provider, entry.llm_model);
        } else {
            stage(UsageStage::Asr, entry.asr_provider, entry.asr_model);
            let step = if entry.translation_active {
                UsageStage::Translation
            } else {
                UsageStage::Postprocess
            };
            stage(step, entry.llm_provider, entry.llm_model);
        }
    }

    pub fn daily_counts(&self) -> (usize, usize, f64) {
        let total: usize = self.days.iter().map(|(_, n)| n).sum();
        let peak = self.days.iter().map(|(_, n)| *n).max().unwrap_or_default();
        (total, peak, total as f64 / self.days.len().max(1) as f64)
    }

    pub fn models_by_coverage(&self) -> Vec<(&String, &UsageMetrics)> {
        let mut models: Vec<_> = self.summary.by_model.iter().collect();
        models.sort_by_key(|(_, t)| {
            std::cmp::Reverse((t.comparable_calls, t.eligible_calls, t.calls))
        });
        models
    }

    pub fn calls_by_frequency(&self) -> Vec<(&(UsageStage, String), &usize)> {
        let mut calls: Vec<_> = self.calls.iter().collect();
        calls.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
        calls
    }

    pub fn total_calls(&self) -> usize {
        self.calls.values().sum()
    }
}

impl UsageReport {
    pub fn slice(&self, purpose: Option<ServicePurpose>) -> &UsageSlice {
        match purpose {
            None => &self.all,
            Some(purpose) => self.by_purpose.get(&purpose).unwrap_or(&self.empty),
        }
    }

    pub fn from_records(
        now: &ZonedDateTime,
        period: ReportPeriod,
        history: Vec<DictationSession>,
        mut ledger: Vec<UsageRecord>,
        missed: u64,
    ) -> Result<Self, BackendError> {
        let window = first_day_ms(now, period.days())?..=now.timestamp().as_millisecond();
        let days = build_usage_days(now.date(), period.days());
        let mut data = Self {
            missed,
            all: UsageSlice {
                days: days.clone(),
                duration_ms: Some(0),
                ..Default::default()
            },
            empty: UsageSlice {
                days,
                ..Default::default()
            },
            ..Default::default()
        };
        for entry in history
            .into_iter()
            .filter(|item| item.source == HistorySource::Voice)
        {
            let Some(time) = timestamps::parse_timestamp(&entry.created_at)
                .filter(|t| window.contains(&t.as_millisecond()))
            else {
                continue;
            };
            data.all.add_day(
                now.date(),
                time.to_zoned_datetime(now.time_zone().clone()).date(),
            );
            data.all.add_voice(entry);
        }
        ledger.retain(|record| window.contains(&record.occurred_at_ms));
        data.all.summary = aggregate_usage(&ledger, &UsageFilter::default());
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for record in ledger {
            groups.entry(record.purpose).or_default().push(record);
        }
        // Only ledger records carry a service purpose. Missing audio durations stay unknown.
        for (purpose, records) in groups {
            let mut slice = UsageSlice {
                summary: aggregate_usage(&records, &UsageFilter::default()),
                days: data.empty.days.clone(),
                ..Default::default()
            };
            let mut audio = records
                .iter()
                .filter(|r| matches!(r.kind, ServiceKind::Asr | ServiceKind::Multimodal))
                .peekable();
            if audio.peek().is_some() {
                slice.duration_ms =
                    audio.try_fold(0u64, |sum, r| Some(sum.saturating_add(r.audio_ms?)));
            }
            for record in &records {
                if let Ok(timestamp) = Timestamp::from_millisecond(record.occurred_at_ms) {
                    slice.add_day(
                        now.date(),
                        timestamp.to_zoned_datetime(now.time_zone().clone()).date(),
                    );
                }
                let stage = match record.kind {
                    ServiceKind::Asr => UsageStage::Asr,
                    ServiceKind::Llm => UsageStage::Llm,
                    ServiceKind::Multimodal => UsageStage::Multimodal,
                    ServiceKind::Tts => UsageStage::Tts,
                };
                slice.stage(stage, usage_model_key(record));
            }
            data.by_purpose.insert(purpose, slice);
        }
        Ok(data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_days_cross_leap_day_and_index_safely_across_boundaries() {
        let today = Date::new(2024, 3, 3).unwrap();
        let days = build_usage_days(today, 7);
        assert_eq!(days.len(), 7);
        assert_eq!(days.first().unwrap().0, Date::new(2024, 2, 26).unwrap());
        assert_eq!(days.last().unwrap().0, today);
        assert!(days
            .iter()
            .any(|(d, _)| *d == Date::new(2024, 2, 29).unwrap()));

        assert_eq!(usage_day_index(today, today, 0), None);
        assert_eq!(usage_day_index(today, today, 7), Some(6));
        assert_eq!(
            usage_day_index(today, Date::new(2024, 2, 29).unwrap(), 7),
            Some(3)
        );
        assert_eq!(
            usage_day_index(today, Date::new(2024, 2, 26).unwrap(), 7),
            Some(0)
        );
        assert_eq!(
            usage_day_index(today, Date::new(2024, 2, 25).unwrap(), 7),
            None
        );
        assert_eq!(
            usage_day_index(today, Date::new(2024, 3, 4).unwrap(), 7),
            None
        );

        let dst_next = Date::new(2024, 3, 11).unwrap();
        let dst_day = Date::new(2024, 3, 10).unwrap();
        assert_eq!(usage_day_index(dst_next, dst_day, 7), Some(5));
    }

    #[test]
    fn ledger_and_history_use_the_same_local_dates_across_dst() {
        let zone = jiff::tz::TimeZone::get("America/New_York").unwrap();
        let now = "2024-03-12T19:00:00Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .to_zoned_datetime(zone);
        assert_eq!(
            first_day_ms(&now, 7).unwrap(),
            "2024-03-06T05:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        );
        assert_eq!(
            first_day_ms(&now, 1).unwrap(),
            "2024-03-12T04:00:00Z"
                .parse::<jiff::Timestamp>()
                .unwrap()
                .as_millisecond()
        );
    }
}
