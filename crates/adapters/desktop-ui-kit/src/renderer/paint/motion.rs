//! State belongs to a single rendered window. Each key expires as soon as
//! the corresponding control has been absent for one frame.
use super::*;
mod entrance;
mod icons;
mod numbers;
use crate::std::time::Instant;
pub(super) use numbers::Numbers;

#[derive(Default)]
pub(in crate::renderer) struct Motion {
    folds: RefCell<HashMap<Id, Fold>>,
    icons: RefCell<icons::Pulses>,
    pub(super) numbers: Numbers,
}
struct Fold {
    from: f32,
    open: bool,
    start: Instant,
    present: bool,
}
impl Fold {
    fn position(&self, now: Instant) -> f32 {
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32() * 1000.;
        if self.open {
            let t = ((elapsed - 20.) / 200.).clamp(0., 1.);
            1. - (1. - self.from) * (1. - t).powi(4)
        } else {
            self.from * (1. - (elapsed / 140.).min(1.).powi(2))
        }
    }
}
impl Motion {
    pub(super) fn start_frame(&self) {
        self.numbers.start_frame();
        self.icons.borrow_mut().start_frame();
        self.folds
            .borrow_mut()
            .retain(|_, f| crate::std::mem::take(&mut f.present));
    }
    pub(super) fn disclosure(&self, id: Id, open: bool, animated: bool, w: &Window) -> f32 {
        let now = Instant::now();
        let goal = if open { 1. } else { 0. };
        let mut folds = self.folds.borrow_mut();
        let entry = folds.entry(id).or_insert(Fold {
            from: goal,
            open,
            start: now,
            present: true,
        });
        entry.present = true;
        if entry.open != open || !animated {
            entry.from = if animated { entry.position(now) } else { goal };
            entry.start = now;
            entry.open = open;
        }
        let amount = entry.position(now);
        if amount != goal {
            w.request_animation_frame()
        }
        amount
    }
}
