use super::*;
use openless_history_contract::*;
use openless_values::*;
use std::{
    io::Cursor,
    num::{NonZeroU16, NonZeroU32},
    pin::Pin,
    task::{Context, Poll},
};

fn encode(frame: &AudioFrame) -> Db<(String, Vec<u8>)> {
    if frame.samples.is_empty()
        || !frame
            .samples
            .len()
            .is_multiple_of(frame.channels.get().into())
        || frame.samples.iter().any(|s| !s.is_finite())
    {
        return Err(Failure::Invalid);
    }
    let bytes = frame.samples.iter().flat_map(|x| x.to_le_bytes()).collect();
    let format = serde_json::to_string(&(
        frame.sequence.0,
        frame.timestamp.0,
        frame.sample_rate,
        frame.channels,
        frame.discontinuity,
    ))?;
    Ok((format, bytes))
}

fn reserve(db: &Connection, id: RecordingId, count: usize) -> Db<String> {
    if count == 0 {
        return Err(Failure::Invalid);
    }
    let key = id.0.to_string();
    if db.execute(
        "INSERT OR IGNORE INTO audio(id,frames) VALUES(?,?)",
        params![key, count],
    )? == 0
    {
        return Err(Failure::Conflict(0));
    }
    Ok(key)
}

pub(super) fn publish(db: &Connection, id: RecordingId, frames: &[AudioFrame]) -> Db<()> {
    let key = reserve(db, id, frames.len())?;
    let mut insert = db.prepare("INSERT INTO frame VALUES(?,?,?,?)")?;
    for (index, frame) in frames.iter().enumerate() {
        let (format, bytes) = encode(frame)?;
        insert.execute(params![key, index, format, bytes])?;
    }
    Ok(())
}

/// A private temporary SQLite database spills to disk instead of growing a
/// session-sized PCM buffer. No profile write lock is held while awaiting input.
/// SQLite deletes the private database on close, including future cancellation.
struct PendingAudio {
    frames: Connection,
    count: usize,
}
impl PendingAudio {
    fn new() -> Db<Self> {
        let frames = Connection::open("")?;
        frames.execute_batch("PRAGMA cache_size=-1024; CREATE TABLE chunk(ordinal INTEGER PRIMARY KEY, format TEXT NOT NULL, samples BLOB NOT NULL);")?;
        Ok(Self { frames, count: 0 })
    }
    fn append(&mut self, frame: AudioFrame) -> Db<()> {
        let (format, bytes) = encode(&frame)?;
        self.frames.execute(
            "INSERT INTO chunk VALUES(?,?,?)",
            params![self.count, format, bytes],
        )?;
        self.count += 1;
        Ok(())
    }
    fn publish(self, db: &Connection, id: RecordingId) -> Db<()> {
        let key = reserve(db, id, self.count)?;
        let mut select = self
            .frames
            .prepare("SELECT ordinal,format,samples FROM chunk ORDER BY ordinal")?;
        let mut rows = select.query([])?;
        let mut insert = db.prepare("INSERT INTO frame VALUES(?,?,?,?)")?;
        while let Some(row) = rows.next()? {
            insert.execute(params![
                key,
                row.get::<_, usize>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Vec<u8>>(2)?
            ])?;
        }
        Ok(())
    }
}
pub(super) fn wav(bytes: &[u8]) -> Option<Vec<AudioFrame>> {
    let mut reader = hound::WavReader::new(Cursor::new(bytes)).ok()?;
    let spec = reader.spec();
    let sample_rate = NonZeroU32::new(spec.sample_rate)?;
    let channels = NonZeroU16::new(spec.channels)?;
    let samples = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .ok()?,
        hound::SampleFormat::Int => {
            let scale = 2_f32.powi(i32::from(spec.bits_per_sample) - 1);
            reader
                .samples::<i32>()
                .map(|x| x.map(|n| n as f32 / scale))
                .collect::<Result<Vec<_>, _>>()
                .ok()?
        }
    };
    if samples.is_empty()
        || samples.iter().any(|n| !n.is_finite())
        || !samples.len().is_multiple_of(channels.get().into())
    {
        return None;
    }
    Some(
        samples
            .chunks(4096 * channels.get() as usize)
            .enumerate()
            .map(|(i, s)| AudioFrame {
                sequence: SequenceNo(i as u64),
                timestamp: MonotonicTick(
                    i as u64 * 4096 * 1_000_000_000 / u64::from(sample_rate.get()),
                ),
                sample_rate,
                channels,
                samples: s.to_vec(),
                discontinuity: false,
            })
            .collect(),
    )
}
struct Playback {
    db: Arc<Mutex<Connection>>,
    instance: i64,
    ordinal: usize,
    frames: usize,
}
impl Playback {
    fn frame(&self) -> Result<AudioFrame, RecordingError> {
        let (format, bytes): (String, Vec<u8>) = {
            let db = self.db.lock().map_err(|_| RecordingError::Unavailable)?;
            db.query_row(
                "SELECT f.format,f.samples FROM audio AS a JOIN frame AS f ON f.recording=a.id
                 WHERE a.instance=? AND f.ordinal=?",
                params![self.instance, self.ordinal],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|_| RecordingError::Unavailable)?
            .ok_or(RecordingError::Interrupted)?
        };
        let (seq, time, sample_rate, channels, discontinuity): (_, _, NonZeroU32, NonZeroU16, _) =
            serde_json::from_str(&format).map_err(|_| RecordingError::UnsupportedFormat)?;
        let (words, remainder) = bytes.as_chunks::<4>();
        if !remainder.is_empty()
            || words.is_empty()
            || !words.len().is_multiple_of(usize::from(channels.get()))
        {
            return Err(RecordingError::UnsupportedFormat);
        }
        let samples = words
            .iter()
            .copied()
            .map(f32::from_le_bytes)
            .collect::<Vec<_>>();
        if samples.iter().any(|x| !x.is_finite()) {
            return Err(RecordingError::UnsupportedFormat);
        }
        Ok(AudioFrame {
            sequence: SequenceNo(seq),
            timestamp: MonotonicTick(time),
            sample_rate,
            channels,
            discontinuity,
            samples,
        })
    }
}
impl Stream for Playback {
    type Item = Result<AudioFrame, RecordingError>;
    fn poll_next(mut self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if self.ordinal == self.frames {
            return Poll::Ready(None);
        }
        let frame = self.frame();
        self.ordinal = if frame.is_err() {
            self.frames
        } else {
            self.ordinal + 1
        };
        Poll::Ready(Some(frame))
    }
}
fn error(e: Failure) -> RecordingError {
    match e {
        Failure::Invalid => RecordingError::UnsupportedFormat,
        Failure::Missing => RecordingError::NotFound,
        Failure::Conflict(_) => RecordingError::Conflict,
        _ => RecordingError::Unavailable,
    }
}
impl RecordingStore for Storage {
    fn write(&self, mut recording: RecordingWrite) -> BoxFuture<'_, Result<(), RecordingError>> {
        Box::pin(async move {
            let mut pending = PendingAudio::new().map_err(error)?;
            while let Some(frame) =
                std::future::poll_fn(|cx| recording.audio.as_mut().poll_next(cx)).await
            {
                pending.append(frame?).map_err(error)?;
            }
            self.write_db(|db| pending.publish(db, recording.id))
                .map_err(error)
        })
    }
    fn read(
        &self,
        id: RecordingId,
    ) -> BoxFuture<'_, Result<BoxStream<'static, Result<AudioFrame, RecordingError>>, RecordingError>>
    {
        Box::pin(async move {
            self.read_db(|db| {
                let (instance, frames): (i64, usize) = db
                    .query_row(
                        "SELECT instance,frames FROM audio WHERE id=?",
                        [id.0.to_string()],
                        |row| Ok((row.get(0)?, row.get(1)?)),
                    )
                    .optional()?
                    .ok_or(Failure::Missing)?;
                Ok(Box::pin(Playback {
                    db: self.db.clone(),
                    instance,
                    frames,
                    ordinal: 0,
                }) as BoxStream<'static, _>)
            })
            .map_err(error)
        })
    }
    fn remove(&self, id: RecordingId) -> BoxFuture<'_, Result<(), RecordingError>> {
        Box::pin(async move {
            self.write_db(|db| {
                db.execute("DELETE FROM audio WHERE id=?", [id.0.to_string()])?;
                Ok(())
            })
            .map_err(error)
        })
    }
}
