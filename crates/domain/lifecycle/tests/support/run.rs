use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

pub fn run<T>(future: impl Future<Output = T>) -> T {
    match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("in-memory port did not complete"),
    }
}
