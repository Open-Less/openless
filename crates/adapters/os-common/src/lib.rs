//! Target-independent bookkeeping shared by desktop adapters.
mod attachments;
pub use attachments::Attachments;
pub mod audio;
mod capture;
pub use capture::{Capture, CaptureControls};
mod document;
mod input;
mod services;
pub use document::*;
pub use input::*;
pub use services::*;
use std::{
    pin::Pin,
    task::{Context, Poll},
};

struct Events<S>(S);
impl<T, S: futures::Stream<Item = T> + Unpin> openless_values::Stream for Events<S> {
    type Item = T;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<T>> {
        Pin::new(&mut self.0).poll_next(cx)
    }
}
mod instance;
mod shell;
pub use instance::Instance;
pub use shell::*;
