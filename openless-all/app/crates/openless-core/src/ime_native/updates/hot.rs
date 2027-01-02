use super::*;
use std::{
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

#[derive(Default, Serialize, Deserialize)]
struct Snapshot {
    last_success: Option<u64>,
    rows: Vec<Entry>,
}

/// Incremental feed: omitted keys survive, new weights replace older weights.
/// Snapshots are isolated by source URL; the URL itself is never stored on disk.
pub struct Hotwords {
    path: PathBuf,
    source: url::Url,
    interval_secs: u64,
    client: reqwest::Client,
    state: Snapshot,
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl Hotwords {
    /// Restore the cache immediately, even offline. Policy is supplied by the
    /// caller at startup; timestamps are Unix seconds of the last valid fetch.
    pub fn open(
        root: &Path,
        source: &str,
        interval_secs: u64,
        engine: &mut NativeImeEngine,
    ) -> Result<Self> {
        ensure!(interval_secs > 0, "zero refresh interval");
        let source = url::Url::parse(source)?;
        ensure!(
            matches!(source.scheme(), "http" | "https") && source.has_host(),
            "invalid hotword URL"
        );
        let key = hex::encode(Sha256::digest(source.as_str()));
        let path = root.join(format!("hot-{key}.json"));
        let state: Snapshot = if path.try_exists()? {
            serde_json::from_str(&read_limited(&path, STORE_LIMIT)?)?
        } else {
            Snapshot::default()
        };
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(20))
            .build()?;
        let pack = (!state.rows.is_empty())
            .then(|| compile(&state.rows, Kind::Hot))
            .transpose()?;
        engine.mount("hot", pack).expect("hot slot and kind");
        Ok(Self {
            path,
            source,
            interval_secs,
            client,
            state,
        })
    }
    pub fn last_success(&self) -> Option<u64> {
        self.state.last_success
    }
    fn remaining(&self, time: u64) -> u64 {
        match self.last_success() {
            Some(last) if time >= last => self.interval_secs.saturating_sub(time - last),
            _ => 0,
        }
    }
    async fn download(&self) -> Result<String> {
        let mut response = self
            .client
            .get(self.source.clone())
            .send()
            .await
            .map_err(reqwest::Error::without_url)?;
        ensure!(
            response.status() == reqwest::StatusCode::OK,
            "hotword HTTP {}",
            response.status()
        );
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(reqwest::Error::without_url)?
        {
            ensure!(
                chunk.len() <= INPUT_LIMIT - bytes.len(),
                "hotword feed too large"
            );
            bytes.extend_from_slice(&chunk);
        }
        Ok(String::from_utf8(bytes)?)
    }
    /// Returns true only for a changed pack. No engine lock across network,
    /// parsing or storage. Run on a background runtime, not the keyboard actor.
    pub async fn refresh_due(&mut self, engine: &Mutex<NativeImeEngine>) -> Result<bool> {
        if self.remaining(now()) != 0 {
            return Ok(false);
        }
        let text = self.download().await?;
        self.apply(&text, now(), engine)
    }
    fn apply(&mut self, text: &str, time: u64, engine: &Mutex<NativeImeEngine>) -> Result<bool> {
        let delta_rows = crate::ime_native::hotwords::parse_hotwords(text)?;
        let delta: Rows = delta_rows
            .into_iter()
            .map(|e| ((e.pinyin, e.word), e.weight))
            .collect();
        let mut rows: Rows = self
            .state
            .rows
            .iter()
            .map(|e| ((e.pinyin.clone(), e.word.clone()), e.weight))
            .collect();
        rows.extend(delta);
        let next = Snapshot {
            last_success: Some(time),
            rows: entries(rows),
        };
        let changed = next.rows != self.state.rows;
        let pack = changed
            .then(|| compile(&next.rows, Kind::Hot))
            .transpose()?;
        save(&self.path, &next)?;
        if let Some(pack) = pack {
            engine
                .lock()
                .map_err(|_| anyhow::anyhow!("engine poisoned"))?
                .mount("hot", Some(pack))
                .expect("hot slot and kind");
        }
        self.state = next;
        Ok(changed)
    }
    /// Drop the future to stop. Errors leave the old pack live; retry after
    /// the smaller of five minutes and one interval, without a tight loop.
    pub async fn run(
        &mut self,
        engine: &Mutex<NativeImeEngine>,
        mut on_error: impl FnMut(anyhow::Error),
    ) {
        loop {
            let delay = self.remaining(now());
            if delay > 0 {
                tokio::time::sleep(Duration::from_secs(delay.min(3600))).await;
                continue;
            }
            if let Err(error) = self.refresh_due(engine).await {
                on_error(error);
                tokio::time::sleep(Duration::from_secs(self.interval_secs.min(300))).await;
            }
        }
    }
}

#[test]
fn incremental_upsert_and_interval_boundaries() {
    use crate::ime_native::Mode;
    let root = std::env::temp_dir().join(Uuid::new_v4().to_string());
    let mut engine = NativeImeEngine::new(Mode::Nine, vec![]).unwrap();
    let mut hot = Hotwords::open(&root, "https://example.invalid/feed", 60, &mut engine).unwrap();
    let engine = Mutex::new(engine);
    assert!(hot
        .apply("拟\tni\t6\n拟\tNI\t4\n逆\tni\t8", 100, &engine)
        .unwrap());
    assert_eq!(hot.state.rows.len(), 2);
    assert_eq!(hot.state.rows[0].weight, 6);
    assert_eq!(hot.remaining(159), 1);
    assert_eq!(hot.remaining(160), 0);
    assert_eq!(hot.remaining(99), 0);
    assert!(hot.apply("拟\tni\t2\n词\tci", 160, &engine).unwrap());
    assert_eq!(hot.state.rows.len(), 3);
    assert_eq!(hot.state.rows[1].weight, 2);
    assert_eq!(hot.state.rows[2].word, "逆");
    for bad in ["[]", "[{", "坏\tni\t0", "坏\tn1", "拟\tni\t1\textra"] {
        assert!(hot.apply(bad, 220, &engine).is_err());
        assert_eq!(hot.last_success(), Some(160));
    }
    fs::remove_dir_all(root).unwrap();
}
