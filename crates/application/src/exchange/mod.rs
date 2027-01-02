mod marketplace;
mod schedule;
mod setup;
mod sync;
use tokio::sync::Mutex;

#[derive(Default)]
pub(super) struct Exchange {
    schedule: schedule::Schedule,
    sync: Mutex<setup::Setup>,
    running: setup::Running,
    login: Mutex<()>,
}
