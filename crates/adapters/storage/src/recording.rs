use super::*;
use openless_history_contract::*;
use openless_values::*;
use std::{
    io::Cursor,
    num::{NonZeroU16, NonZeroU32},
    pin::Pin,
    task::{Context, Poll},
};

pub(super) fn publish(db: &Connection, id: RecordingId, frames: &[AudioFrame]) -> Db<()> {
    if frames.is_empty() {
        return Err(Failure::Invalid);
    }
    let key = id.0.to_string();
    if db.execute(
        "INSERT OR IGNORE INTO audio(id,frames) VALUES(?,?)",
        params![key, frames.len()],
    )? == 0
    {
        return Err(Failure::Conflict(0));
    }
    let mut insert = db.prepare("INSERT INTO frame VALUES(?,?,?,?)")?;
    for (i, f) in frames.iter().enumerate() {
        if f.samples.is_empty()
            || !f.samples.len().is_multiple_of(f.channels.get().into())
            || f.samples.iter().any(|s| !s.is_finite())
        {
            return Err(Failure::Invalid);
        }
        let bytes = f
            .samples
            .iter()
            .flat_map(|x| x.to_le_bytes())
            .collect::<Vec<_>>();
        let format = serde_json::to_string(&(
            f.sequence.0,
            f.timestamp.0,
            f.sample_rate,
            f.channels,
            f.discontinuity,
        ))?;
        insert.execute(params![key, i, format, bytes])?;
    }
    Ok(())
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
            let mut frames = vec![];
            while let Some(frame) =
                std::future::poll_fn(|cx| recording.audio.as_mut().poll_next(cx)).await
            {
                frames.push(frame?)
            }
            self.write_db(|db| publish(db, recording.id, &frames))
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
