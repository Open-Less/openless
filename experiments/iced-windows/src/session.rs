//! Mock pipeline contract; no Tauri or production state is linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Recording,
    Transcribing,
    Polishing,
}

#[derive(Debug)]
pub struct Session {
    pub generation: u64,
    pub phase: Phase,
    pub target: usize,
    pub text: String,
}

impl Default for Session {
    fn default() -> Self {
        Self {
            generation: 0,
            phase: Phase::Idle,
            target: 0,
            text: String::new(),
        }
    }
}

impl Session {
    pub fn start(&mut self, target: usize, text: String) -> u64 {
        self.generation += 1;
        self.phase = Phase::Recording;
        self.target = target;
        self.text = text;
        self.generation
    }
    pub fn cancel(&mut self) {
        self.generation += 1;
        self.phase = Phase::Idle;
        self.target = 0;
    }
    pub fn advance(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        self.phase = match self.phase {
            Phase::Recording => Phase::Transcribing,
            Phase::Transcribing => Phase::Polishing,
            Phase::Polishing => Phase::Idle,
            Phase::Idle => return false,
        };
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cancellation_invalidates_pending_result() {
        let mut s = Session::default();
        let old = s.start(1, "old".into());
        s.cancel();
        let current = s.start(2, "new".into());
        assert!(!s.advance(old));
        assert_eq!(s.target, 2);
        assert_eq!(s.text, "new");
        assert!(s.advance(current));
    }
    #[test]
    fn completes_once_after_all_pipeline_stages() {
        let mut s = Session::default();
        let g = s.start(7, "你好 Iced 🦀".into());
        assert!(s.advance(g));
        assert_eq!(s.phase, Phase::Transcribing);
        assert!(s.advance(g));
        assert_eq!(s.phase, Phase::Polishing);
        assert!(s.advance(g));
        assert_eq!(s.phase, Phase::Idle);
        assert!(!s.advance(g));
    }
}
