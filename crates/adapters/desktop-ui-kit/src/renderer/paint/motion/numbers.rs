use super::*;
use crate::std::{cmp::Ordering, mem};

#[derive(Clone, Default)]
pub(in crate::renderer::paint) struct Numbers(Rc<RefCell<HashMap<Id, Counter>>>);

struct Counter {
    target: String,
    flight: Option<Flight>,
    visible: bool,
}
struct Flight {
    from: String,
    started: Instant,
    end: Instant,
    direction: i8,
    stagger: bool,
}

// Preserve punctuation and localized units. Comparing significant digits
// avoids overflow and interpretation of a locale's decimal separator.
fn direction(before: &str, after: &str) -> i8 {
    let format = |text: &str| {
        text.chars()
            .filter(|c| !c.is_ascii_digit())
            .collect::<String>()
    };
    let values = |text: &str| {
        text.bytes()
            .filter(u8::is_ascii_digit)
            .skip_while(|c| *c == b'0')
            .collect::<Vec<_>>()
    };
    if format(before) != format(after) {
        return 0;
    }
    let a = values(before);
    let b = values(after);
    let sign = if before.starts_with(['-', '−']) {
        -1
    } else {
        1
    };
    match (b.len(), b).cmp(&(a.len(), a)) {
        Ordering::Less => -sign,
        Ordering::Greater => sign,
        Ordering::Equal => 0,
    }
}

impl Numbers {
    pub(in crate::renderer::paint) fn start_frame(&self) {
        self.0
            .borrow_mut()
            .retain(|_, counter| mem::take(&mut counter.visible));
    }
    pub(in crate::renderer::paint) fn render(
        &self,
        id: Id,
        label: String,
        node: Div,
        style: crate::TextStyle,
        window: &Window,
    ) -> AnyElement {
        let now = Instant::now();
        let mut entries = self.0.borrow_mut();
        let counter = entries.entry(id).or_insert_with(|| Counter {
            target: label.clone(),
            flight: None,
            visible: true,
        });
        counter.visible = true;
        counter.flight.take_if(|f| now >= f.end);
        if counter.target != label {
            let direction = direction(&counter.target, &label);
            let prior = counter.flight.take();
            let duration = if direction == 0 { 200 } else { 300 };
            let end = prior
                .as_ref()
                .map_or(now + Duration::from_millis(duration), |f| f.end);
            let mut from = mem::replace(&mut counter.target, label.clone());
            let stagger = prior.is_none();
            if let Some(previous) = prior
                && now - previous.started < (previous.end - previous.started) / 2
            {
                from = previous.from;
            }
            counter.flight = Some(Flight {
                from,
                started: now,
                end,
                direction,
                stagger,
            });
        }
        let Some(flight) = &counter.flight else {
            return node.child(label).into_any_element();
        };
        window.request_animation_frame();
        let elapsed = (now - flight.started).as_secs_f32();
        let span = (flight.end - flight.started).as_secs_f32();
        let t = (elapsed / span).min(1.);
        if flight.direction == 0 {
            let old = flight.from.clone();
            return node
                .relative()
                .child(div().absolute().inset_0().opacity(1. - t).child(old))
                .child(div().opacity(t).child(label))
                .into_any_element();
        }
        let mut old = flight.from.chars().rev();
        let mut pieces = Vec::new();
        let mut place = 0;
        for ch in label.chars().rev() {
            let previous = old.next();
            let changed = previous != Some(ch) && ch.is_ascii_digit();
            let mut slot = div().relative().flex_shrink_0().whitespace_nowrap();
            if changed {
                let delay = if flight.stagger {
                    (place as f32 * 0.018).min(span * 0.45)
                } else {
                    0.
                };
                let progress = ((elapsed - delay) / (span - delay)).clamp(0., 1.);
                let distance = (1. - progress).powi(3);
                let glyph = |letter: char, dy: f32| {
                    div()
                        .absolute()
                        .left_0()
                        .top(relative(dy * flight.direction as f32))
                        .child(letter.to_string())
                };
                slot = slot.child(div().opacity(0.).child(ch.to_string()));
                if let Some(before) = previous.filter(char::is_ascii_digit) {
                    slot = slot.child(glyph(before, distance - 1.));
                }
                slot = slot.child(glyph(ch, distance));
            } else {
                slot = slot.child(ch.to_string());
            }
            place += usize::from(ch.is_ascii_digit());
            pieces.push(slot);
        }
        let mut output = node.flex().overflow_hidden().whitespace_nowrap();
        output = match style.align {
            crate::TextAlign::Center => output.justify_center(),
            crate::TextAlign::Right => output.justify_end(),
            crate::TextAlign::Left => output.justify_start(),
        };
        output.children(pieces.into_iter().rev()).into_any_element()
    }
}
