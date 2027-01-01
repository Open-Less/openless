use openless_application::playback::Transport;
use std::sync::{Arc, atomic::Ordering};

pub struct Clip {
    pub id: String,
    pub controls: Arc<Transport>,
}
impl Drop for Clip {
    fn drop(&mut self) {
        self.controls.stop();
    }
}
impl Clip {
    pub fn seek(&self, ratio: f32) {
        self.controls.seek_ratio(ratio);
    }
    pub fn toggle(&self) {
        self.controls
            .pause(!self.controls.paused.load(Ordering::Acquire));
    }
}
