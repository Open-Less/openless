use openless_values::{BoxFuture, BoxStream, Stream};
use std::{
    future::Future,
    pin::Pin,
    task::{Context, Poll},
};
use tokio::sync::mpsc::{self, Receiver, Sender};

struct Producer<T, E> {
    work: Option<BoxFuture<'static, Result<(), E>>>,
    items: Receiver<T>,
    error: Option<E>,
}

/// Drive the producer only while the consumer polls. One buffered item bounds
/// memory and lets an error follow (never overtake) already accepted output.
pub fn produce<T, E, F>(run: impl FnOnce(Sender<T>) -> F) -> BoxStream<'static, Result<T, E>>
where
    T: Send + 'static,
    E: Send + Unpin + 'static,
    F: Future<Output = Result<(), E>> + Send + 'static,
{
    let (sender, items) = mpsc::channel(1);
    Box::pin(Producer {
        work: Some(Box::pin(run(sender))),
        items,
        error: None,
    })
}
impl<T, E: Unpin> Stream for Producer<T, E> {
    type Item = Result<T, E>;
    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        if let Some(work) = &mut self.work
            && let Poll::Ready(result) = work.as_mut().poll(cx)
        {
            self.work = None;
            self.error = result.err();
        }
        match self.items.poll_recv(cx) {
            Poll::Ready(Some(item)) => Poll::Ready(Some(Ok(item))),
            _ if self.work.is_none() => Poll::Ready(self.error.take().map(Err)),
            _ => Poll::Pending,
        }
    }
}
