//! Shared primitives for independently compiled feature contracts.
//!
//! ```
//! use openless_values::{ChannelId, SessionId};
//! fn resume(_: SessionId) {}
//! resume(SessionId(4));
//! ```
//!
//! ```compile_fail,E0308
//! use openless_values::{ChannelId, SessionId};
//! fn resume(_: SessionId) {}
//! resume(ChannelId(4));
//! ```

use std::{
    future::Future,
    num::{NonZeroU16, NonZeroU32},
    pin::Pin,
    task::{Context, Poll},
};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub type BoxStream<'a, T> = Pin<Box<dyn Stream<Item = T> + Send + 'a>>;

/// Pull one item with backpressure. Pending producers register the caller's waker.
/// None ends the stream. Dropping a subscription detaches its consumer.
pub trait Stream {
    type Item;
    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>>;
}

macro_rules! identifiers {
    ($($name:ident),+ $(,)?) => {$(
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
        pub struct $name(pub u64);
    )+};
}

identifiers!(
    SessionId,
    OperationId,
    ChannelId,
    StyleId,
    RecordId,
    DeviceId,
    RecordingId,
    Revision,
    Generation,
    SequenceNo,
    LocationId,
);

/// Nanoseconds since a monotonic origin, valid only within one clock lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MonotonicTick(pub u64);

/// Milliseconds relative to the Unix epoch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct WallTimestamp(pub i64);

#[derive(Clone, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LanguageTag(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageCursor(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageRequest {
    pub after: Option<PageCursor>,
    pub limit: NonZeroU16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub next: Option<PageCursor>,
}

/// Interleaved samples in the capture format. Discontinuity precedes the first sample.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioFrame {
    pub sequence: SequenceNo,
    pub timestamp: MonotonicTick,
    pub sample_rate: NonZeroU32,
    pub channels: NonZeroU16,
    pub samples: Vec<f32>,
    pub discontinuity: bool,
}

/// Signed 16-bit mono samples at 16 kHz.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NormalizedPcm(pub Vec<i16>);
