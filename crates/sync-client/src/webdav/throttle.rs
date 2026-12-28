//! Retry only explicit throttling. A clone shares its directory's cooldown.
//! An ambiguous network failure is handled by the engine's frozen journal.
use super::*;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const MAX_WAIT: Duration = Duration::from_secs(30);
const RETRIES: u32 = 2;

impl HttpWebDavDirectory {
    async fn await_capacity(&self) -> Result<()> {
        loop {
            let deadline = *self.cooldown.lock().map_err(|_| Fault::State)?;
            let Some(remaining) = deadline.and_then(|d| d.checked_duration_since(Instant::now()))
            else {
                return Ok(());
            };
            if remaining > MAX_WAIT {
                return Err(Fault::Status(429));
            }
            tokio::time::sleep(remaining).await;
        }
    }

    pub(super) async fn send(&self, request: RequestBuilder) -> Result<Response> {
        for attempt in 0..=RETRIES {
            self.await_capacity().await?;
            let response = request
                .try_clone()
                .ok_or(Fault::State)?
                .send()
                .await
                .map_err(|_| Fault::Offline)?;
            if response.status().as_u16() != 429 {
                return Ok(response);
            }
            let after = response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| retry_after(s, SystemTime::now()))
                .unwrap_or_default();
            let jitter = u64::from(protocol_random()?);
            let delay = after.max(Duration::from_millis((200 + jitter) << attempt));
            let now = Instant::now();
            // A delay beyond the interactive budget is returned to the caller, while
            // the shared deadline prevents an immediate manual retry on this instance.
            let until = now
                .checked_add(delay)
                .unwrap_or(now + Duration::from_secs(86400));
            let mut cooldown = self.cooldown.lock().map_err(|_| Fault::State)?;
            *cooldown = (*cooldown).max(Some(until));
        }
        Err(Fault::Status(429))
    }
}

fn protocol_random() -> Result<u8> {
    Ok(openless_sync_protocol::vault::random::<1>()?[0])
}

fn retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    if value.bytes().all(|c| c.is_ascii_digit()) {
        return Some(Duration::from_secs(value.parse().ok()?));
    }
    let target = UNIX_EPOCH.checked_add(Duration::from_secs(http_seconds(value)?))?;
    Some(target.duration_since(now).unwrap_or_default())
}

// IMF-fixdate, the HTTP sender format. Convert UTC calendar fields without a local timezone.
fn http_seconds(s: &str) -> Option<u64> {
    let fields: Vec<_> = s.split_ascii_whitespace().collect();
    let [weekday, day, month, year, time, "GMT"] = fields.as_slice() else {
        return None;
    };
    if !weekday.ends_with(',') || year.len() != 4 || day.len() != 2 || time.len() != 8 {
        return None;
    }
    let year: u64 = year.parse().ok()?;
    let day: u64 = day.parse().ok()?;
    let mut clock = time.split(':');
    let hour: u64 = clock.next()?.parse().ok()?;
    let minute: u64 = clock.next()?.parse().ok()?;
    let second: u64 = clock.next()?.parse().ok()?;
    if year < 1970 || hour > 23 || minute > 59 || second > 59 || clock.next().is_some() {
        return None;
    }
    let month = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ]
    .iter()
    .position(|m| m == month)?;
    let leaps = |y: u64| y / 4 - y / 100 + y / 400;
    let lengths = [
        31,
        28 + leaps(year) - leaps(year - 1),
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    if !(1..=lengths[month]).contains(&day) {
        return None;
    }
    let days = (year - 1970) * 365 + leaps(year - 1) - leaps(1969)
        + lengths[..month].iter().sum::<u64>()
        + day
        - 1;
    Some(days * 86400 + hour * 3600 + minute * 60 + second)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_delay_seconds_and_http_dates() {
        let now = UNIX_EPOCH + Duration::from_secs(784111775);
        assert_eq!(retry_after("17", now), Some(Duration::from_secs(17)));
        assert_eq!(
            retry_after("Sun, 06 Nov 1994 08:49:37 GMT", now),
            Some(Duration::from_secs(2))
        );
        assert_eq!(
            retry_after("Sun, 06 Nov 1994 08:49:30 GMT", now),
            Some(Duration::ZERO)
        );
        assert_eq!(retry_after("Wed, 29 Feb 2023 12:03:04 GMT", now), None);
        assert_eq!(retry_after("bad", now), None);
    }
}
