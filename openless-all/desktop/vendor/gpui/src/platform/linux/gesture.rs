// One primary contact per seat. Defer pressing until tap vs pan is known:
// GPUI has no mouse-cancel event and a premature press can activate a button.
#[derive(Debug, PartialEq)]
pub(super) enum Action {
    Down,
    Move,
    Up,
    Scroll(f32, f32),
}

pub(super) struct Contact<W, I> {
    pub window: W,
    id: I,
    start: u32,
    pub at: (f32, f32),
    scrolling: bool,
    dragging: bool,
}

impl<W, I: PartialEq> Contact<W, I> {
    pub fn new(window: W, id: I, start: u32, at: (f32, f32)) -> Self {
        Self {
            window,
            id,
            start,
            at,
            scrolling: false,
            dragging: false,
        }
    }

    pub fn matches(&self, id: I) -> bool {
        self.id == id
    }

    pub fn motion(&mut self, time: u32, at: (f32, f32)) -> Vec<(Action, (f32, f32))> {
        let (dx, dy) = (at.0 - self.at.0, at.1 - self.at.1);
        let mut events = Vec::new();
        if !self.scrolling && !self.dragging {
            if dx * dx + dy * dy < 64. {
                return events;
            }
            if time.wrapping_sub(self.start) >= 350 {
                self.dragging = true;
                events.push((Action::Down, self.at));
            } else {
                self.scrolling = true;
            }
        }
        self.at = at;
        events.push((
            if self.dragging {
                Action::Move
            } else {
                Action::Scroll(dx, dy)
            },
            at,
        ));
        events
    }

    pub fn finish(self, cancel: bool) -> Vec<(Action, (f32, f32))> {
        if self.scrolling {
            return vec![];
        }
        if self.dragging {
            // Release outside all hitboxes on compositor cancellation.
            return vec![(Action::Up, if cancel { (-1., -1.) } else { self.at })];
        }
        if cancel {
            vec![]
        } else {
            vec![(Action::Down, self.at), (Action::Up, self.at)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Action::*, Contact};
    #[test]
    fn tap_ignores_jitter_and_secondary_contacts() {
        let mut c = Contact::new(1, 42, 0, (10., 20.));
        assert!(!c.matches(43));
        assert!(c.motion(50, (12., 19.)).is_empty());
        assert_eq!(c.finish(false), [(Down, (10., 20.)), (Up, (10., 20.))]);
    }
    #[test]
    fn pan_never_clicks_or_turns_into_drag() {
        let mut c = Contact::new(1, 1, 0, (0., 0.));
        assert_eq!(c.motion(50, (0., 10.))[0].0, Scroll(0., 10.));
        assert_eq!(c.motion(500, (0., 12.))[0].0, Scroll(0., 2.));
        assert!(c.finish(false).is_empty());
    }
    #[test]
    fn cancel_and_hold_drag_across_timestamp_wrap() {
        assert!(Contact::new(1, 1, 0, (0., 0.)).finish(true).is_empty());
        let mut c = Contact::new(1, 1, u32::MAX - 200, (0., 0.));
        assert_eq!(
            c.motion(200, (20., 0.)),
            [(Down, (0., 0.)), (Move, (20., 0.))]
        );
        assert_eq!(c.finish(true), [(Up, (-1., -1.))]);
    }
}
