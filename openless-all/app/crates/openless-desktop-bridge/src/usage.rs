//! Usage ledger & dictation history analytics decoupled from the egui presentation layer.

use crate::calendar::{date_string, days_in_month, parse_date, shift_date};
use serde_json::Value;
use std::collections::BTreeMap;

const DAY_MS: i64 = 86_400_000;
const MAX_SAFE: u64 = (1 << 53) - 1;

pub const PURPOSES: [&str; 6] = [
    "dictationPostprocess",
    "quickNote",
    "translation",
    "selection",
    "question",
    "other",
];

#[derive(Default)]
pub struct Metric {
    pub count: usize,
    sum: u64,
}

impl Metric {
    fn add(&mut self, value: u64) {
        self.count += 1;
        self.sum = self.sum.saturating_add(value);
    }

    pub fn value(&self) -> Option<u64> {
        (self.count > 0 && self.sum <= MAX_SAFE).then_some(self.sum)
    }
}

#[derive(Default)]
pub struct Reports {
    pub records: usize,
    pub metrics: [Metric; 4],
    pub comparable: Metric,
    cached: Metric,
}

impl Reports {
    fn add(&mut self, row: &Value) {
        self.records += 1;
        let values = [
            "inputTokens",
            "outputTokens",
            "cachedInputTokens",
            "cacheWriteInputTokens",
        ]
        .map(|key| row[key].as_u64().filter(|n| *n <= MAX_SAFE));
        for (metric, value) in self.metrics.iter_mut().zip(values) {
            if let Some(value) = value {
                metric.add(value);
            }
        }
        if !is_model(row) {
            return;
        }
        let [Some(input), _, Some(read), write] = values else {
            return;
        };
        let total = match (row["inputAccounting"].as_str(), write) {
            (Some("inclusive"), _) => input,
            (Some("excludesCache"), Some(write)) => input + read + write,
            _ => return,
        };
        if total > 0 && total <= MAX_SAFE && read <= total {
            self.comparable.add(total);
            self.cached.add(read);
        }
    }

    pub fn rate(&self) -> Option<f64> {
        Some(self.cached.value()? as f64 / self.comparable.value()? as f64)
    }
}

fn is_model(row: &Value) -> bool {
    matches!(row["kind"].as_str(), Some("llm" | "multimodal"))
}

#[derive(Default)]
pub struct Dashboard {
    pub overall: Reports,
    pub purposes: [Reports; 6],
    pub models: Vec<([String; 4], Reports)>,
    pub calls: Vec<((usize, String, String), u64)>,
    pub counts: [u64; 3],
    pub duration: Option<u64>,
    pub daily: BTreeMap<String, u64>,
}

impl Dashboard {
    pub fn build(history: &Value, ledger: &Value, days: i32, today: &str, now: i64) -> Self {
        let mut result = Self::default();
        let cutoff = now - i64::from(days) * DAY_MS;
        let mut models = BTreeMap::<_, Reports>::new();
        for row in ledger["records"].as_array().into_iter().flatten() {
            if !row["occurredAtMs"]
                .as_i64()
                .is_some_and(|time| (cutoff..=now).contains(&time))
            {
                continue;
            }
            result.overall.add(row);
            let key = ["service", "channel", "model", "protocol"]
                .map(|key| row[key].as_str().unwrap_or_default().to_owned());
            models.entry(key).or_default().add(row);
            if is_model(row) {
                let purpose = match row["purpose"].as_str() {
                    Some("dictation") if row["kind"] == "multimodal" => PURPOSES[0],
                    other => other.unwrap_or("other"),
                };
                let index = PURPOSES
                    .iter()
                    .position(|&name| name == purpose)
                    .unwrap_or(PURPOSES.len() - 1);
                result.purposes[index].add(row);
            }
        }
        result.models = models.into_iter().collect();
        result
            .models
            .sort_by_key(|(_, group)| std::cmp::Reverse((group.comparable.count, group.records)));
        let Some(rows) = history.as_array() else {
            return result;
        };
        if let Some((year, month, day)) = parse_date(today) {
            for offset in 1 - days..=0 {
                if let Some(date) = shift_date(year, month, day, offset) {
                    result.daily.insert(date_string(date), 0);
                }
            }
        }
        result.duration = Some(0);
        let mut calls = BTreeMap::new();
        for row in rows {
            if !matches!(row["source"].as_str(), None | Some("" | "voice")) {
                continue;
            }
            let Some(stamp) = row["createdAt"].as_str() else {
                continue;
            };
            if !timestamp_ms(stamp).is_some_and(|time| (cutoff..=now).contains(&time)) {
                continue;
            }
            if let Some(count) = result.daily.get_mut(&stamp[..10]) {
                *count += 1;
            }
            result.duration = result
                .duration
                .zip(row["durationMs"].as_u64())
                .and_then(|(sum, ms)| sum.checked_add(ms));
            let omni = row["pipelineMode"] == "multimodal";
            let processing = if omni {
                2
            } else if row["translationActive"] == true {
                3
            } else {
                1
            };
            for (stage, provider, model) in [
                (0, "asrProvider", "asrModel"),
                (processing, "llmProvider", "llmModel"),
            ] {
                if omni && stage == 0 {
                    continue;
                }
                let Some(provider) = row[provider].as_str().filter(|s| !s.is_empty()) else {
                    continue;
                };
                result.counts[if stage == 3 { 1 } else { stage }] += 1;
                let model = row[model].as_str().unwrap_or_default();
                *calls
                    .entry((stage, provider.to_owned(), model.to_owned()))
                    .or_insert(0) += 1;
            }
        }
        result.calls = calls.into_iter().collect();
        result
            .calls
            .sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        result
    }
}

// The bridge emits local RFC 3339. Compare instants for the rolling window,
// but keep the original calendar date for daily buckets across DST changes.
pub fn timestamp_ms(stamp: &str) -> Option<i64> {
    let (year, month, day) = parse_date(stamp.get(..10)?)?;
    if !(1..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=days_in_month(year, month)).contains(&day)
    {
        return None;
    }
    let prior = i64::from(year - 1);
    let days = prior * 365 + prior / 4 - prior / 100 + prior / 400 - 719162
        + (1..month)
            .map(|m| i64::from(days_in_month(year, m)))
            .sum::<i64>()
        + i64::from(day)
        - 1;
    let digits = |offset: usize| stamp.get(offset..offset + 2)?.parse::<i64>().ok();
    let seconds = digits(11)? * 3600 + digits(14)? * 60 + digits(17)?;
    let tail = stamp.get(19..)?;
    let zone = tail.find(['+', '-', 'Z'])?;
    let offset = if tail[zone..].starts_with('Z') {
        0
    } else {
        let sign = if tail[zone..].starts_with('-') { -1 } else { 1 };
        sign * (digits(20 + zone)? * 3600 + digits(23 + zone)? * 60)
    };
    let mut ms = 0;
    for (digit, factor) in tail[..zone]
        .trim_start_matches('.')
        .chars()
        .zip([100, 10, 1])
    {
        ms += i64::from(digit.to_digit(10)?) * factor;
    }
    Some(days * DAY_MS + (seconds - offset) * 1000 + ms)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_cache_rate_and_daily_buckets() {
        let now = timestamp_ms("2026-12-14T12:00:00Z").unwrap();
        let ledger = json!({
            "records": [{
                "occurredAtMs": now - 1000,
                "kind": "llm",
                "purpose": "dictationPostprocess",
                "service": "openai",
                "channel": "ch1",
                "model": "gpt-4o",
                "protocol": "chat",
                "inputTokens": 100,
                "outputTokens": 20,
                "cachedInputTokens": 40,
                "inputAccounting": "inclusive"
            }]
        });
        let history = json!([{
            "source": "voice",
            "createdAt": "2026-12-14T11:30:00Z",
            "durationMs": 2500,
            "asrProvider": "volcengine",
            "asrModel": "bigmodel",
            "llmProvider": "openai",
            "llmModel": "gpt-4o"
        }]);
        let dash = Dashboard::build(&history, &ledger, 7, "2026-12-14", now);
        assert_eq!(dash.overall.records, 1);
        assert!((dash.overall.rate().unwrap() - 0.4).abs() < 1e-6);
        assert_eq!(dash.daily.get("2026-12-14"), Some(&1));
        assert_eq!(dash.duration, Some(2500));
    }
}
