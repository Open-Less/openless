use crate::widgets::{Palette, dp, paragraph};
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    hash::{DefaultHasher, Hash, Hasher},
    rc::Rc,
    time::{Duration, Instant},
};

pub const LABEL_OPEN_DELAY: Duration = Duration::from_millis(500);
pub const LABEL_COOLDOWN: Duration = Duration::from_millis(400);
pub const LABEL_ENTER_MS: f32 = crate::motion::TOOLTIP_DURATION_MS;
pub const LABEL_EXIT_MS: f32 = crate::motion::TOOLTIP_EXIT_MS;

#[allow(dead_code)]
pub const CARD_OPEN_DELAY: Duration = Duration::from_millis(700);
#[allow(dead_code)]
pub const CARD_CLOSE_DELAY: Duration = Duration::from_millis(300);
#[allow(dead_code)]
pub const CARD_SWAP_SLOW: Duration = Duration::from_millis(60);

#[allow(dead_code)]
pub const PREVIEW_OPEN_DELAY: Duration = Duration::from_millis(900);
#[allow(dead_code)]
pub const PREVIEW_CLOSE_DELAY: Duration = Duration::from_millis(400);
#[allow(dead_code)]
pub const PREVIEW_SWAP_SLOW: Duration = Duration::from_millis(60);

pub const VELOCITY_WINDOW: Duration = Duration::from_millis(90);
pub const FAST_SPEED_PX_PER_MS: f32 = 0.1;
pub const VELOCITY_RECHECK: Duration = Duration::from_millis(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Placement {
    #[default]
    Top,
    Bottom,
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct LabelSpec {
    pub id: SharedString,
    pub group: Option<SharedString>,
    pub text: SharedString,
    pub anchor: Bounds<Pixels>,
    pub placement: Placement,
    pub wrap: bool,
}

#[derive(Clone, Copy, Debug)]
struct PointerSample {
    x: f32,
    y: f32,
    at: Instant,
}

/// Tracks pointer speed over a rolling 90ms window (~0.1px/ms = 10px in 100ms).
#[derive(Default)]
pub struct PointerSpeedTracker {
    samples: VecDeque<PointerSample>,
}

impl PointerSpeedTracker {
    pub fn record(&mut self, x: f32, y: f32, now: Instant) {
        self.samples.push_back(PointerSample { x, y, at: now });
        self.prune(now);
    }

    pub fn speed(&mut self, now: Instant) -> f32 {
        self.prune(now);
        if self.samples.len() < 2 {
            return 0.0;
        }
        let mut dist = 0.0f32;
        for idx in 1..self.samples.len() {
            let a = self.samples[idx - 1];
            let b = self.samples[idx];
            dist += (b.x - a.x).hypot(b.y - a.y);
        }
        let oldest = self.samples.front().unwrap();
        let span_ms = now
            .saturating_duration_since(oldest.at)
            .as_secs_f32()
            * 1000.0;
        let window_ms = VELOCITY_WINDOW.as_secs_f32() * 1000.0;
        dist / span_ms.max(window_ms)
    }

    pub fn is_fast(&mut self, now: Instant) -> bool {
        self.speed(now) > FAST_SPEED_PX_PER_MS
    }

    pub fn reset(&mut self) {
        self.samples.clear();
    }

    fn prune(&mut self, now: Instant) {
        while let Some(front) = self.samples.front()
            && now.saturating_duration_since(front.at) > VELOCITY_WINDOW
        {
            self.samples.pop_front();
        }
    }
}

/// Safe-triangle geometry helper for angled travel from a trigger to a side panel.
#[allow(dead_code)]
pub fn is_point_in_triangle(p: (f32, f32), a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> bool {
    let sign = |p1: (f32, f32), p2: (f32, f32), p3: (f32, f32)| {
        (p1.0 - p3.0) * (p2.1 - p3.1) - (p2.0 - p3.0) * (p1.1 - p3.1)
    };
    let d1 = sign(p, a, b);
    let d2 = sign(p, b, c);
    let d3 = sign(p, c, a);
    let has_neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let has_pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(has_neg && has_pos)
}

#[derive(Clone, Debug)]
struct ActiveLabel {
    spec: LabelSpec,
    opened_at: Instant,
    instant: bool,
    pinned: bool,
    via_focus: bool,
}

#[derive(Clone, Debug)]
struct ExitingLabel {
    spec: LabelSpec,
    closed_at: Instant,
    from_opacity: f32,
}

#[derive(Clone, Debug)]
struct PendingLabel {
    spec: LabelSpec,
    generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TimerCommand {
    None,
    Schedule(u64, Duration),
}

/// Pure single-clock state machine for hover labels (tooltips).
#[derive(Default)]
struct HoverLabelState {
    active: Option<ActiveLabel>,
    exiting: Option<ExitingLabel>,
    pending: Option<PendingLabel>,
    cooldown_group: Option<SharedString>,
    closed_at: Option<Instant>,
    suppressed_id: Option<SharedString>,
    speed: PointerSpeedTracker,
    generation: u64,
}

impl HoverLabelState {
    fn next_generation(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.generation
    }

    fn current_opacity(&self, active: &ActiveLabel, now: Instant) -> f32 {
        if active.instant || crate::capsule::transitions_disabled() {
            return 1.0;
        }
        let dur = crate::motion::config().scale_ms(if crate::capsule::reduced_motion() {
            crate::motion::REDUCED
        } else {
            LABEL_ENTER_MS
        });
        let ms = now.saturating_duration_since(active.opened_at).as_secs_f32() * 1000.0;
        let t = (ms / dur.max(1.0)).clamp(0.0, 1.0);
        crate::motion::EASE_OUT.at(t)
    }

    fn begin_exit(&mut self, active: ActiveLabel, now: Instant) {
        if crate::capsule::transitions_disabled() {
            self.exiting = None;
            return;
        }
        let from_opacity = self.current_opacity(&active, now);
        if from_opacity <= 0.01 {
            self.exiting = None;
            return;
        }
        self.exiting = Some(ExitingLabel {
            spec: active.spec,
            closed_at: now,
            from_opacity,
        });
    }

    fn record_pointer(&mut self, x: f32, y: f32, now: Instant) {
        self.speed.record(x, y, now);
    }

    fn enter_trigger(
        &mut self,
        spec: LabelSpec,
        pointer: Option<(f32, f32)>,
        now: Instant,
    ) -> (bool, TimerCommand) {
        if let Some((x, y)) = pointer {
            self.speed.record(x, y, now);
        }
        if self.suppressed_id.as_ref() == Some(&spec.id) {
            return (false, TimerCommand::None);
        }
        // A click-pinned help popover (the `?` triggers) stays open until it
        // is clicked again, Escape, or the pointer leaves its trigger.
        // Only swallow enters for *other* triggers: the pinned trigger
        // itself/reporting its group must remain eligible so leave_group can
        // dismiss it when the pointer moves away to the right.
        if self
            .active
            .as_ref()
            .is_some_and(|a| a.pinned && a.spec.id != spec.id)
        {
            return (false, TimerCommand::None);
        }

        let same_group_open = self.active.as_ref().is_some_and(|active| {
            spec.group.is_some() && active.spec.group == spec.group
        });
        if same_group_open {
            self.pending = None;
            self.next_generation();
            self.exiting = None;
            self.active = Some(ActiveLabel {
                spec,
                opened_at: now,
                instant: true,
                pinned: false,
                via_focus: false,
            });
            return (true, TimerCommand::None);
        }

        let warm_group = spec.group.is_some()
            && self.cooldown_group == spec.group
            && self
                .closed_at
                .is_some_and(|t| now.saturating_duration_since(t) <= LABEL_COOLDOWN);
        if warm_group {
            self.pending = None;
            self.next_generation();
            self.exiting = None;
            self.active = Some(ActiveLabel {
                spec,
                opened_at: now,
                instant: false,
                pinned: false,
                via_focus: false,
            });
            return (true, TimerCommand::None);
        }

        // Entering a new trigger outside an active group hides any old non-pinned label
        // and restarts the 500ms open wait so fast sweeps across triggers open nothing.
        let mut changed = false;
        if let Some(old) = self.active.take() {
            self.begin_exit(old, now);
            changed = true;
        }
        let generation = self.next_generation();
        self.pending = Some(PendingLabel {
            spec,
            generation,
        });
        (changed, TimerCommand::Schedule(generation, LABEL_OPEN_DELAY))
    }

    fn update_active_anchor(&mut self, id: &SharedString, anchor: Bounds<Pixels>, text: &SharedString) -> bool {
        if let Some(pending) = &mut self.pending
            && &pending.spec.id == id
        {
            pending.spec.anchor = anchor;
            pending.spec.text = text.clone();
        }
        if let Some(active) = &mut self.active
            && &active.spec.id == id
        {
            let changed = active.spec.anchor != anchor || &active.spec.text != text;
            active.spec.anchor = anchor;
            active.spec.text = text.clone();
            return changed;
        }
        false
    }

    fn timer_fired(&mut self, generation: u64, now: Instant) -> (bool, TimerCommand) {
        if generation != self.generation {
            return (false, TimerCommand::None);
        }
        let Some(pending) = self.pending.as_ref() else {
            return (false, TimerCommand::None);
        };
        if pending.generation != generation {
            return (false, TimerCommand::None);
        }
        if self.speed.is_fast(now) {
            let generation = self.next_generation();
            if let Some(p) = &mut self.pending {
                p.generation = generation;
            }
            return (false, TimerCommand::Schedule(generation, VELOCITY_RECHECK));
        }
        let pending = self.pending.take().unwrap();
        self.exiting = None;
        self.active = Some(ActiveLabel {
            spec: pending.spec,
            opened_at: now,
            instant: false,
            pinned: false,
            via_focus: false,
        });
        (true, TimerCommand::None)
    }

    fn leave_trigger(&mut self, id: &SharedString, now: Instant) -> bool {
        if self.suppressed_id.as_ref() == Some(id) {
            self.suppressed_id = None;
        }
        if self.pending.as_ref().is_some_and(|p| &p.spec.id == id) {
            self.pending = None;
            self.next_generation();
        }
        if let Some(active) = &self.active
            && &active.spec.id == id
            && !active.pinned
            && !active.via_focus
            && active.spec.group.is_none()
        {
            let old = self.active.take().unwrap();
            self.begin_exit(old, now);
            return true;
        }
        false
    }

    fn leave_group(&mut self, group: &SharedString, now: Instant) -> bool {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.spec.group.as_ref() == Some(group))
        {
            self.pending = None;
            self.next_generation();
        }
        self.speed.reset();
        if let Some(active) = &self.active
            && active.spec.group.as_ref() == Some(group)
            && !active.via_focus
        {
            // Pinned `?` help labels close as soon as the pointer leaves
            // the group (e.g. sliding right off the question mark).
            // Hover-only group labels keep the 400ms warm-cooldown.
            let was_pinned = active.pinned;
            let old = self.active.take().unwrap();
            if !was_pinned {
                self.cooldown_group = Some(group.clone());
                self.closed_at = Some(now);
            }
            self.begin_exit(old, now);
            return true;
        }
        false
    }

    fn press_trigger(&mut self, id: &SharedString, now: Instant) -> bool {
        self.suppressed_id = Some(id.clone());
        self.pending = None;
        self.next_generation();
        if let Some(active) = &self.active
            && &active.spec.id == id
            && !active.pinned
        {
            let old = self.active.take().unwrap();
            self.begin_exit(old, now);
            return true;
        }
        false
    }

    /// Geometric dismissal for the pinned `?` help popover: it must close
    /// as soon as the pointer is outside BOTH its trigger anchor and the
    /// floating bubble itself. This covers sliding right onto the bubble
    /// (kept alive by the bubble's own hitbox / `frame_popup`) and then
    /// sliding right off it: at that moment neither the trigger nor the
    /// bubble reports hover, and this closes it even though the group
    /// sensor / focus fallback could otherwise keep it resident.
    fn dismiss_if_pointer_outside(
        &mut self,
        x: f32,
        y: f32,
        popup: Option<Bounds<Pixels>>,
        now: Instant,
    ) -> bool {
        let Some(active) = &self.active else {
            return false;
        };
        if !active.pinned && !active.via_focus {
            return false;
        }
        let point = point(px(x), px(y));
        if active.spec.anchor.contains(&point) {
            return false;
        }
        if popup.is_some_and(|b| b.contains(&point)) {
            return false;
        }
        let old = self.active.take().unwrap();
        self.begin_exit(old, now);
        true
    }

    fn focus_trigger(&mut self, spec: LabelSpec, now: Instant) -> bool {
        self.pending = None;
        self.next_generation();
        self.exiting = None;
        let same = self.active.as_ref().is_some_and(|a| {
            a.spec.id == spec.id && a.spec.text == spec.text && a.spec.anchor == spec.anchor
        });
        if same {
            return false;
        }
        // A click-pinned `?` popover repainted while its trigger keeps
        // keyboard focus must stay pinned; downgrading it to a plain
        // focus label would let it linger after the pointer leaves.
        let was_pinned = self.active.as_ref().is_some_and(|a| a.pinned && a.spec.id == spec.id);
        self.active = Some(ActiveLabel {
            spec,
            opened_at: now,
            instant: was_pinned,
            pinned: was_pinned,
            via_focus: true,
        });
        true
    }

    fn blur_trigger(&mut self, id: &SharedString, now: Instant) -> bool {
        if let Some(active) = &self.active
            && &active.spec.id == id
            && active.via_focus
            && !active.pinned
        {
            let old = self.active.take().unwrap();
            self.begin_exit(old, now);
            return true;
        }
        false
    }

    fn toggle_pin(&mut self, spec: LabelSpec, now: Instant) -> bool {
        self.pending = None;
        self.next_generation();
        if let Some(active) = &self.active
            && active.pinned
            && active.spec.id == spec.id
        {
            let old = self.active.take().unwrap();
            self.begin_exit(old, now);
            return true;
        }
        self.exiting = None;
        self.active = Some(ActiveLabel {
            spec,
            opened_at: now,
            instant: false,
            pinned: true,
            via_focus: false,
        });
        true
    }

    fn dismiss(&mut self, now: Instant) -> bool {
        self.pending = None;
        self.next_generation();
        if let Some(old) = self.active.take() {
            self.begin_exit(old, now);
            return true;
        }
        false
    }

    fn leave_window(&mut self, now: Instant) -> bool {
        self.pending = None;
        self.next_generation();
        self.suppressed_id = None;
        self.speed.reset();
        if let Some(active) = &self.active
            && !active.pinned
            && !active.via_focus
        {
            let old = self.active.take().unwrap();
            if let Some(group) = old.spec.group.clone() {
                self.cooldown_group = Some(group);
                self.closed_at = Some(now);
            }
            self.begin_exit(old, now);
            return true;
        }
        // Pointer left the window entirely: even a pinned `?` popover
        // cannot stay open (it would otherwise survive until the next
        // click elsewhere).
        if self.active.is_some() {
            let old = self.active.take().unwrap();
            self.begin_exit(old, now);
            return true;
        }
        false
    }

    fn has_pinned(&self) -> bool {
        self.active.as_ref().is_some_and(|a| a.pinned)
    }

    fn has_visible(&self) -> bool {
        self.active.is_some()
    }
}

#[derive(Default)]
struct HoverHost {
    state: HoverLabelState,
    timer: Option<Task<()>>,
    overlay: Option<WeakEntity<HoverOverlay>>,
    hovered_trigger: Option<SharedString>,
    hovered_groups: HashSet<SharedString>,
    frame_trigger: Option<LabelSpec>,
    frame_groups: HashSet<SharedString>,
    frame_popup: bool,
    popup_bounds: Option<Bounds<Pixels>>,
    focus_handles: HashMap<SharedString, FocusHandle>,
    focused_id: Option<SharedString>,
    focus_dismissed_id: Option<SharedString>,
    cell_active: bool,
    cell_group: Option<SharedString>,
    frame_cell: bool,
    last_scope: Option<u64>,
    measured_multiline: Option<(SharedString, u32, u32, &'static str, bool)>,
}

/// Isolated floating overlay entity for hover labels & pinned help popovers.
/// Notifying this view never invalidates the cached Workspace scene beneath it.
pub struct HoverOverlay {
    palette: Palette,
}

impl HoverOverlay {
    pub fn new(palette: Palette) -> Self {
        Self { palette }
    }
}

impl Render for HoverOverlay {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = layer(self.palette, window, cx);
        div().absolute().inset_0().children(content)
    }
}

pub fn attach_overlay(overlay: &Entity<HoverOverlay>, window: &Window, cx: &mut App) {
    let host = host_for(window, cx);
    host.borrow_mut().overlay = Some(overlay.downgrade());
}

pub fn sync_palette(p: Palette, window: &mut Window, cx: &mut App) {
    let overlay = host_for(window, cx)
        .borrow()
        .overlay
        .as_ref()
        .and_then(|w| w.upgrade());
    if let Some(overlay) = overlay {
        let same = {
            let current = overlay.read(cx).palette;
            current.dark == p.dark && current.fonts.ui == p.fonts.ui
        };
        if !same {
            overlay.update(cx, |o, cx| {
                o.palette = p;
                cx.notify();
            });
            window.mark_view_dirty_now(overlay.entity_id());
        }
    }
}

fn notify_overlay(host: &Rc<RefCell<HoverHost>>, window: &mut Window, cx: &mut App) {
    let overlay = host.borrow().overlay.as_ref().and_then(|w| w.upgrade());
    if let Some(overlay) = overlay {
        let id = overlay.entity_id();
        window.mark_view_dirty_now(id);
        cx.notify(id);
    } else {
        window.refresh();
    }
}

#[derive(Default)]
struct HoverHosts {
    windows: HashMap<AnyWindowHandle, Rc<RefCell<HoverHost>>>,
}

impl Global for HoverHosts {}

fn host_for(window: &Window, cx: &mut App) -> Rc<RefCell<HoverHost>> {
    let handle = window.window_handle();
    if let Some(host) = cx
        .try_global::<HoverHosts>()
        .and_then(|hosts| hosts.windows.get(&handle))
        .cloned()
    {
        return host;
    }
    let host = Rc::new(RefCell::new(HoverHost::default()));
    cx.default_global::<HoverHosts>()
        .windows
        .insert(handle, host.clone());
    cx.on_window_closed(move |cx| {
        if !cx.windows().contains(&handle) && cx.has_global::<HoverHosts>() {
            cx.global_mut::<HoverHosts>().windows.remove(&handle);
        }
    })
    .detach();
    host
}

fn schedule(host: &Rc<RefCell<HoverHost>>, cmd: TimerCommand, window: &mut Window, cx: &mut App) {
    let TimerCommand::Schedule(generation, delay) = cmd else {
        return;
    };
    let weak_host = Rc::downgrade(host);
    let task = window.spawn(cx, async move |cx| {
        cx.background_executor().timer(delay).await;
        let Some(host) = weak_host.upgrade() else {
            return;
        };
        let _ = cx.update(|window, cx| {
            let (changed, next_cmd) = host.borrow_mut().state.timer_fired(generation, Instant::now());
            if next_cmd != TimerCommand::None {
                schedule(&host, next_cmd, window, cx);
            }
            if changed {
                notify_overlay(&host, window, cx);
            }
        });
    });
    host.borrow_mut().timer = Some(task);
}

pub fn begin_mouse_move(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let host = host_for(window, cx);
    let mut h = host.borrow_mut();
    h.state
        .record_pointer(f32::from(position.x), f32::from(position.y), Instant::now());
    h.frame_trigger = None;
    h.frame_groups.clear();
    h.frame_popup = false;
    h.frame_cell = false;
}

pub fn finish_mouse_move(window: &mut Window, position: Point<Pixels>, cx: &mut App) {
    let host = host_for(window, cx);
    let now = Instant::now();
    let (changed, cmd) = {
        let mut h = host.borrow_mut();
        if h.frame_cell {
            return;
        }
        let mut changed = false;
        let mut cmd = TimerCommand::None;

        // Pinned `?` popover: close the moment the pointer is on neither
        // the trigger nor the floating bubble (e.g. slid right off the
        // bubble). The bubble's own hitbox sets `frame_popup` while the
        // pointer is over it, keeping it alive.
        if !h.frame_popup && h.popup_bounds.is_some() {
            let popup = h.popup_bounds;
            changed |= h.state.dismiss_if_pointer_outside(
                f32::from(position.x),
                f32::from(position.y),
                popup,
                now,
            );
        }

        if h.cell_active {
            h.cell_active = false;
            if let Some(old_id) = h.hovered_trigger.take() {
                changed |= h.state.leave_trigger(&old_id, now);
            }
            if let Some(group) = h.cell_group.take() {
                h.hovered_groups.remove(&group);
                changed |= h.state.leave_group(&group, now);
            }
        }

        let next_trigger = h.frame_trigger.take();
        let next_groups = std::mem::take(&mut h.frame_groups);

        let prev_trigger = h.hovered_trigger.clone();
        let next_id = next_trigger.as_ref().map(|t| t.id.clone());
        if prev_trigger != next_id
            && let Some(old_id) = prev_trigger
        {
            changed |= h.state.leave_trigger(&old_id, now);
        }

        let left_groups: Vec<SharedString> = h
            .hovered_groups
            .difference(&next_groups)
            .cloned()
            .collect();
        for group in left_groups {
            changed |= h.state.leave_group(&group, now);
        }

        if let Some(spec) = next_trigger {
            if h.hovered_trigger.as_ref() == Some(&spec.id) {
                changed |= h.state.update_active_anchor(&spec.id, spec.anchor, &spec.text);
            } else {
                let (c, next_cmd) = h.state.enter_trigger(
                    spec,
                    Some((f32::from(position.x), f32::from(position.y))),
                    now,
                );
                changed |= c;
                if next_cmd != TimerCommand::None {
                    cmd = next_cmd;
                }
            }
        }

        h.hovered_trigger = next_id;
        h.hovered_groups = next_groups;
        (changed, cmd)
    };
    if cmd != TimerCommand::None {
        schedule(&host, cmd, window, cx);
    }
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn sync_scope(scope: impl Hash, window: &mut Window, cx: &mut App) {
    let mut hasher = DefaultHasher::new();
    scope.hash(&mut hasher);
    let key = hasher.finish();
    let host = host_for(window, cx);
    let changed = {
        let mut h = host.borrow_mut();
        if h.last_scope == Some(key) {
            false
        } else {
            h.last_scope = Some(key);
            h.hovered_trigger = None;
            h.hovered_groups.clear();
            h.focus_handles.clear();
            h.focused_id = None;
            h.focus_dismissed_id = None;
            h.cell_active = false;
            h.cell_group = None;
            h.frame_cell = false;
            h.state.dismiss(Instant::now())
        }
    };
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn leave_window(window: &mut Window, cx: &mut App) {
    let host = host_for(window, cx);
    let changed = {
        let mut h = host.borrow_mut();
        h.hovered_trigger = None;
        h.hovered_groups.clear();
        h.cell_active = false;
        h.cell_group = None;
        h.frame_cell = false;
        h.state.leave_window(Instant::now())
    };
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn dismiss(window: &mut Window, cx: &mut App) -> bool {
    let host = host_for(window, cx);
    let changed = {
        let mut h = host.borrow_mut();
        h.cell_active = false;
        h.cell_group = None;
        h.frame_cell = false;
        if h.focused_id.is_some() {
            h.focus_dismissed_id = h.focused_id.clone();
        }
        h.state.dismiss(Instant::now())
    };
    if changed {
        notify_overlay(&host, window, cx);
    }
    changed
}

pub fn handle_key(key: &str, window: &mut Window, cx: &mut App) -> bool {
    if key != "escape" {
        return false;
    }
    let host = host_for(window, cx);
    let was_visible = host.borrow().state.has_visible();
    if !was_visible {
        return false;
    }
    let changed = {
        let mut h = host.borrow_mut();
        if h.focused_id.is_some() {
            h.focus_dismissed_id = h.focused_id.clone();
        }
        h.state.dismiss(Instant::now())
    };
    if changed {
        notify_overlay(&host, window, cx);
    }
    true
}

pub fn on_mouse_down(position: Point<Pixels>, window: &mut Window, cx: &mut App) {
    let host = host_for(window, cx);
    let should_dismiss = {
        let h = host.borrow();
        if !h.state.has_pinned() {
            false
        } else {
            let inside_popup = h.popup_bounds.is_some_and(|b| b.contains(&position));
            let inside_trigger = h
                .state
                .active
                .as_ref()
                .is_some_and(|a| a.spec.anchor.contains(&position));
            !inside_popup && !inside_trigger
        }
    };
    if should_dismiss && host.borrow_mut().state.dismiss(Instant::now()) {
        notify_overlay(&host, window, cx);
    }
}

fn on_mouse_down_bubble(button: MouseButton, window: &mut Window, cx: &mut App) {
    if button != MouseButton::Left {
        return;
    }
    let host = host_for(window, cx);
    let changed = {
        let mut h = host.borrow_mut();
        if let Some(id) = h.hovered_trigger.clone() {
            h.state.press_trigger(&id, Instant::now())
        } else {
            false
        }
    };
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn enter_cell(
    window: &mut Window,
    cx: &mut App,
    group: impl Into<SharedString>,
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    anchor: Bounds<Pixels>,
    placement: Placement,
    pointer: Point<Pixels>,
) {
    let host = host_for(window, cx);
    let now = Instant::now();
    let group: SharedString = group.into();
    let id: SharedString = id.into();
    let text: SharedString = text.into();
    let (changed, cmd) = {
        let mut h = host.borrow_mut();
        h.frame_cell = true;
        h.cell_active = true;
        h.cell_group = Some(group.clone());
        if h.hovered_trigger.as_ref() == Some(&id) {
            let c = h.state.update_active_anchor(&id, anchor, &text);
            (c, TimerCommand::None)
        } else {
            if let Some(old) = h.hovered_trigger.take() {
                h.state.leave_trigger(&old, now);
            }
            h.hovered_trigger = Some(id.clone());
            h.hovered_groups.insert(group.clone());
            h.state.enter_trigger(
                LabelSpec {
                    id,
                    group: Some(group),
                    text,
                    anchor,
                    placement,
                    wrap: false,
                },
                Some((f32::from(pointer.x), f32::from(pointer.y))),
                now,
            )
        }
    };
    if cmd != TimerCommand::None {
        schedule(&host, cmd, window, cx);
    }
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn focus_cell(
    window: &mut Window,
    cx: &mut App,
    group: impl Into<SharedString>,
    id: impl Into<SharedString>,
    text: impl Into<SharedString>,
    anchor: Bounds<Pixels>,
    placement: Placement,
) {
    let host = host_for(window, cx);
    let changed = host.borrow_mut().state.focus_trigger(
        LabelSpec {
            id: id.into(),
            group: Some(group.into()),
            text: text.into(),
            anchor,
            placement,
            wrap: false,
        },
        Instant::now(),
    );
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn leave_group_direct(window: &mut Window, cx: &mut App, group: impl Into<SharedString>) {
    let host = host_for(window, cx);
    let group: SharedString = group.into();
    let changed = {
        let mut h = host.borrow_mut();
        h.frame_cell = false;
        h.cell_active = false;
        h.cell_group = None;
        h.hovered_trigger = None;
        h.hovered_groups.remove(&group);
        h.state.leave_group(&group, Instant::now())
    };
    if changed {
        notify_overlay(&host, window, cx);
    }
}

pub fn blur_cell(window: &mut Window, cx: &mut App, id: &str) {
    let host = host_for(window, cx);
    let key: SharedString = id.to_owned().into();
    if host.borrow_mut().state.blur_trigger(&key, Instant::now()) {
        notify_overlay(&host, window, cx);
    }
}

pub fn focus_handle(window: &Window, cx: &mut App, key: impl Into<SharedString>) -> FocusHandle {
    let host = host_for(window, cx);
    let key = key.into();
    let mut h = host.borrow_mut();
    h.focus_handles
        .entry(key)
        .or_insert_with(|| cx.focus_handle())
        .clone()
}

/// Zero-layout hitbox sensor for a hover-label group container (covers sibling gaps).
struct GroupSensor {
    group: SharedString,
}

impl IntoElement for GroupSensor {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for GroupSensor {
    type RequestLayoutState = ();
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset = Edges::all(px(0.).into());
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) -> Hitbox {
        let visible = bounds.intersect(&window.content_mask().bounds);
        window.insert_hitbox(visible, HitboxBehavior::Normal)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        hitbox: &mut Hitbox,
        window: &mut Window,
        _: &mut App,
    ) {
        let hitbox = hitbox.clone();
        let group = self.group.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && hitbox.is_hovered(window) {
                let host = host_for(window, cx);
                host.borrow_mut().frame_groups.insert(group.clone());
            }
        });
    }
}

/// Measurement parameters for conditional truncation tooltips (`scrollWidth > clientWidth`).
#[derive(Clone, Copy)]
struct TruncateCheck {
    palette: Palette,
    font_size: f32,
    weight: FontWeight,
    inset_x_dp: f32,
}

/// Zero-layout hitbox sensor for an individual hover-label trigger.
struct TriggerSensor {
    id: SharedString,
    group: Option<SharedString>,
    text: SharedString,
    placement: Placement,
    wrap: bool,
    pin_on_click: bool,
    focus: Option<FocusHandle>,
    only_when_truncated: Option<TruncateCheck>,
}

impl IntoElement for TriggerSensor {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for TriggerSensor {
    type RequestLayoutState = ();
    type PrepaintState = (Hitbox, Bounds<Pixels>, bool);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset = Edges::all(px(0.).into());
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Hitbox, Bounds<Pixels>, bool) {
        let visible = bounds.intersect(&window.content_mask().bounds);
        let visual = window.visual_bounds(visible);
        let active = match self.only_when_truncated {
            Some(check) => {
                let full_w = check.palette.text_width(
                    window,
                    self.text.clone(),
                    check.font_size,
                    check.weight,
                );
                let avail_w = f32::from(bounds.size.width) * 16. / f32::from(window.rem_size())
                    - check.inset_x_dp;
                full_w > avail_w + 1.0
            }
            None => true,
        };
        if active && let Some(focus) = &self.focus {
            let is_focused = focus.is_focused(window);
            let host = host_for(window, cx);
            let changed = {
                let mut h = host.borrow_mut();
                if is_focused {
                    h.focused_id = Some(self.id.clone());
                    if h.focus_dismissed_id.as_ref() != Some(&self.id) {
                        let spec = LabelSpec {
                            id: self.id.clone(),
                            group: self.group.clone(),
                            text: self.text.clone(),
                            anchor: visual,
                            placement: self.placement,
                            wrap: self.wrap,
                        };
                        h.state.focus_trigger(spec, Instant::now())
                    } else {
                        false
                    }
                } else if h.focused_id.as_ref() == Some(&self.id) {
                    h.focused_id = None;
                    if h.focus_dismissed_id.as_ref() == Some(&self.id) {
                        h.focus_dismissed_id = None;
                    }
                    h.state.blur_trigger(&self.id, Instant::now())
                } else {
                    false
                }
            };
            if changed {
                notify_overlay(&host, window, cx);
            }
        }
        (
            window.insert_hitbox(visible, HitboxBehavior::Normal),
            visual,
            active,
        )
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        state: &mut (Hitbox, Bounds<Pixels>, bool),
        window: &mut Window,
        _: &mut App,
    ) {
        let (hitbox, visual, active) = state.clone();
        if !active {
            return;
        }
        let spec = LabelSpec {
            id: self.id.clone(),
            group: self.group.clone(),
            text: self.text.clone(),
            anchor: visual,
            placement: self.placement,
            wrap: self.wrap,
        };
        let pin_on_click = self.pin_on_click;
        let (move_hitbox, pin_data) = if pin_on_click {
            (hitbox.clone(), Some((hitbox, spec.clone())))
        } else {
            (hitbox, None)
        };
        let move_spec = spec;
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && move_hitbox.is_hovered(window) {
                let host = host_for(window, cx);
                let mut h = host.borrow_mut();
                if h.frame_trigger.is_none() {
                    h.frame_trigger = Some(move_spec.clone());
                }
                if let Some(group) = &move_spec.group {
                    h.frame_groups.insert(group.clone());
                }
            }
        });
        if let Some((down_hitbox, pin_spec)) = pin_data {
            let down_spec = pin_spec.clone();
            window.on_mouse_event(move |ev: &MouseDownEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && ev.button == MouseButton::Left
                    && down_hitbox.is_hovered(window)
                {
                    let host = host_for(window, cx);
                    let changed = {
                        let mut h = host.borrow_mut();
                        h.focus_dismissed_id = None;
                        h.state.toggle_pin(down_spec.clone(), Instant::now())
                    };
                    if changed {
                        notify_overlay(&host, window, cx);
                    }
                }
            });
            if let Some(focus) = self.focus.clone() {
                window.on_key_event(move |ev: &KeyDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && focus.is_focused(window)
                        && !ev.keystroke.modifiers.modified()
                        && matches!(ev.keystroke.key.as_str(), "enter" | "space")
                    {
                        let host = host_for(window, cx);
                        let changed = {
                            let mut h = host.borrow_mut();
                            h.focus_dismissed_id = None;
                            h.state.toggle_pin(pin_spec.clone(), Instant::now())
                        };
                        if changed {
                            notify_overlay(&host, window, cx);
                        }
                        cx.stop_propagation();
                    }
                });
            }
        }
    }
}

/// Extension trait to attach a hover label or hover group to GPUI elements.
pub trait HoverExt: Sized {
    fn hover_group(self, group: impl Into<SharedString>) -> Self;
    fn hover_label(self, text: impl Into<SharedString>) -> Self;
    fn hover_label_side(self, placement: Placement, text: impl Into<SharedString>) -> Self;
    fn hover_label_in(
        self,
        group: impl Into<SharedString>,
        placement: Placement,
        text: impl Into<SharedString>,
    ) -> Self;
    fn hover_help(
        self,
        group: impl Into<SharedString>,
        text: impl Into<SharedString>,
        focus: FocusHandle,
    ) -> Self;
    fn hover_if_truncated(
        self,
        palette: Palette,
        font_size: f32,
        weight: FontWeight,
        text: impl Into<SharedString>,
    ) -> Self;
    fn hover_if_truncated_inset(
        self,
        palette: Palette,
        font_size: f32,
        weight: FontWeight,
        inset_x_dp: f32,
        text: impl Into<SharedString>,
    ) -> Self;
}

fn stable_trigger_id(el_id: Option<ElementId>, group: Option<&SharedString>, text: &SharedString) -> SharedString {
    match (el_id, group) {
        (Some(id), Some(g)) => format!("{g}:{id:?}").into(),
        (Some(id), None) => format!("{id:?}").into(),
        (None, Some(g)) => format!("{g}:{text}").into(),
        (None, None) => text.clone(),
    }
}

impl HoverExt for Stateful<Div> {
    fn hover_group(self, group: impl Into<SharedString>) -> Self {
        self.child(GroupSensor {
            group: group.into(),
        })
    }

    fn hover_label(self, text: impl Into<SharedString>) -> Self {
        self.hover_label_side(Placement::Top, text)
    }

    fn hover_label_side(self, placement: Placement, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let id = stable_trigger_id(Element::id(&self), None, &text);
        let desc = text.clone();
        crate::access::Accessible::described(self, desc).child(TriggerSensor {
            id,
            group: None,
            text,
            placement,
            wrap: false,
            pin_on_click: false,
            focus: None,
            only_when_truncated: None,
        })
    }

    fn hover_label_in(
        self,
        group: impl Into<SharedString>,
        placement: Placement,
        text: impl Into<SharedString>,
    ) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let group = group.into();
        let id = stable_trigger_id(Element::id(&self), Some(&group), &text);
        let desc = text.clone();
        crate::access::Accessible::described(self, desc).child(TriggerSensor {
            id,
            group: Some(group),
            text,
            placement,
            wrap: false,
            pin_on_click: false,
            focus: None,
            only_when_truncated: None,
        })
    }

    fn hover_help(
        self,
        group: impl Into<SharedString>,
        text: impl Into<SharedString>,
        focus: FocusHandle,
    ) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let group = group.into();
        let id = stable_trigger_id(Element::id(&self), Some(&group), &text);
        let desc = text.clone();
        crate::access::Accessible::described(self, desc)
            .track_focus(&focus)
            .child(TriggerSensor {
                id,
                group: Some(group),
                text,
                placement: Placement::Right,
                wrap: true,
                pin_on_click: true,
                focus: Some(focus),
                only_when_truncated: None,
            })
    }

    fn hover_if_truncated(
        self,
        palette: Palette,
        font_size: f32,
        weight: FontWeight,
        text: impl Into<SharedString>,
    ) -> Self {
        self.hover_if_truncated_inset(palette, font_size, weight, 0., text)
    }

    fn hover_if_truncated_inset(
        self,
        palette: Palette,
        font_size: f32,
        weight: FontWeight,
        inset_x_dp: f32,
        text: impl Into<SharedString>,
    ) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let id = stable_trigger_id(Element::id(&self), None, &text);
        self.child(TriggerSensor {
            id,
            group: None,
            text,
            placement: Placement::Top,
            wrap: true,
            pin_on_click: false,
            focus: None,
            only_when_truncated: Some(TruncateCheck {
                palette,
                font_size,
                weight,
                inset_x_dp,
            }),
        })
    }
}

impl HoverExt for Div {
    fn hover_group(self, group: impl Into<SharedString>) -> Self {
        self.child(GroupSensor {
            group: group.into(),
        })
    }

    fn hover_label(self, text: impl Into<SharedString>) -> Self {
        self.hover_label_side(Placement::Top, text)
    }

    fn hover_label_side(self, placement: Placement, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let id = stable_trigger_id(None, None, &text);
        self.child(TriggerSensor {
            id,
            group: None,
            text,
            placement,
            wrap: false,
            pin_on_click: false,
            focus: None,
            only_when_truncated: None,
        })
    }

    fn hover_label_in(
        self,
        group: impl Into<SharedString>,
        placement: Placement,
        text: impl Into<SharedString>,
    ) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let group = group.into();
        let id = stable_trigger_id(None, Some(&group), &text);
        self.child(TriggerSensor {
            id,
            group: Some(group),
            text,
            placement,
            wrap: false,
            pin_on_click: false,
            focus: None,
            only_when_truncated: None,
        })
    }

    fn hover_help(
        self,
        group: impl Into<SharedString>,
        text: impl Into<SharedString>,
        focus: FocusHandle,
    ) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let group = group.into();
        let id = stable_trigger_id(None, Some(&group), &text);
        self.track_focus(&focus).child(TriggerSensor {
            id,
            group: Some(group),
            text,
            placement: Placement::Right,
            wrap: true,
            pin_on_click: true,
            focus: Some(focus),
            only_when_truncated: None,
        })
    }

    fn hover_if_truncated(
        self,
        palette: Palette,
        font_size: f32,
        weight: FontWeight,
        text: impl Into<SharedString>,
    ) -> Self {
        self.hover_if_truncated_inset(palette, font_size, weight, 0., text)
    }

    fn hover_if_truncated_inset(
        self,
        palette: Palette,
        font_size: f32,
        weight: FontWeight,
        inset_x_dp: f32,
        text: impl Into<SharedString>,
    ) -> Self {
        let text = text.into();
        if text.trim().is_empty() {
            return self;
        }
        let id = stable_trigger_id(None, None, &text);
        self.child(TriggerSensor {
            id,
            group: None,
            text,
            placement: Placement::Top,
            wrap: true,
            pin_on_click: false,
            focus: None,
            only_when_truncated: Some(TruncateCheck {
                palette,
                font_size,
                weight,
                inset_x_dp,
            }),
        })
    }
}

/// Wraps a root container to drive the single-clock pointer velocity & hover-label coordinator.
/// `RootSensor` paints BEFORE `view`, so its listeners run FIRST in Capture phase and LAST in
/// Bubble phase across the entire window — even over `.occlude()` modals, dialogs, and previews.
pub fn attach_root(view: Div) -> Div {
    div()
        .relative()
        .size_full()
        .child(RootSensor)
        .child(view)
}

/// Window-wide mouse coordinator painted before all content children.
struct RootSensor;

impl IntoElement for RootSensor {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for RootSensor {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.size = Size::default();
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        window.on_mouse_event(|ev: &MouseMoveEvent, phase, window, cx| match phase {
            DispatchPhase::Capture => begin_mouse_move(window, ev.position, cx),
            DispatchPhase::Bubble => finish_mouse_move(window, ev.position, cx),
        });
        window.on_mouse_event(|_: &MouseExitEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                leave_window(window, cx);
            }
        });
        window.on_mouse_event(|_: &ScrollWheelEvent, phase, window, cx| {
            if phase == DispatchPhase::Capture {
                dismiss(window, cx);
            }
        });
        window.on_mouse_event(|ev: &MouseDownEvent, phase, window, cx| match phase {
            DispatchPhase::Capture => on_mouse_down(ev.position, window, cx),
            DispatchPhase::Bubble => on_mouse_down_bubble(ev.button, window, cx),
        });
    }
}

fn anchored_origin(
    anchor: Bounds<Pixels>,
    bubble: Size<Pixels>,
    placement: Placement,
    viewport: Size<Pixels>,
    gap: Pixels,
    margin: Pixels,
) -> Point<Pixels> {
    let place = |side: Placement| -> Point<Pixels> {
        match side {
            Placement::Top => point(
                anchor.center().x - bubble.width * 0.5,
                anchor.top() - bubble.height - gap,
            ),
            Placement::Bottom => point(
                anchor.center().x - bubble.width * 0.5,
                anchor.bottom() + gap,
            ),
            Placement::Right => point(
                anchor.right() + gap,
                anchor.center().y - bubble.height * 0.5,
            ),
            Placement::Left => point(
                anchor.left() - bubble.width - gap,
                anchor.center().y - bubble.height * 0.5,
            ),
        }
    };
    let fits = |pt: Point<Pixels>, side: Placement| match side {
        Placement::Top => pt.y >= margin,
        Placement::Bottom => pt.y + bubble.height <= viewport.height - margin,
        Placement::Right => pt.x + bubble.width <= viewport.width - margin,
        Placement::Left => pt.x >= margin,
    };
    let flipped = match placement {
        Placement::Top => Placement::Bottom,
        Placement::Bottom => Placement::Top,
        Placement::Right => Placement::Left,
        Placement::Left => Placement::Right,
    };
    let primary = place(placement);
    let chosen = if fits(primary, placement) {
        primary
    } else {
        let alt = place(flipped);
        if fits(alt, flipped) { alt } else { primary }
    };
    let max_x = (viewport.width - bubble.width - margin).max(margin);
    let max_y = (viewport.height - bubble.height - margin).max(margin);
    point(
        chosen.x.clamp(margin, max_x),
        chosen.y.clamp(margin, max_y),
    )
}

/// Renders the single floating hover-label layer for the current window.
/// Pure fade (`150ms` in, `120ms` out), anchored to the active trigger with viewport clamping.
pub fn layer(p: Palette, window: &Window, cx: &mut App) -> Option<AnyElement> {
    let host = host_for(window, cx);
    let now = Instant::now();
    let cfg = crate::motion::config();
    let transitions_off = crate::capsule::transitions_disabled();
    let reduced = crate::capsule::reduced_motion();

    let (spec, opacity, pinned, animate_next) = {
        let mut h = host.borrow_mut();
        if let Some(active) = h.state.active.clone() {
            let opacity = if active.instant || transitions_off {
                1.0
            } else {
                let dur = cfg.scale_ms(if reduced {
                    crate::motion::REDUCED
                } else {
                    cfg.tooltip_duration_ms.max(1.0)
                });
                let ms = now.saturating_duration_since(active.opened_at).as_secs_f32() * 1000.0;
                let t = (ms / dur.max(1.0)).clamp(0.0, 1.0);
                crate::motion::EASE_OUT.at(t)
            };
            (active.spec, opacity, active.pinned, opacity < 0.999)
        } else if let Some(exiting) = h.state.exiting.clone() {
            let dur = cfg.scale_ms(if reduced {
                crate::motion::REDUCED
            } else {
                LABEL_EXIT_MS
            });
            let ms = now.saturating_duration_since(exiting.closed_at).as_secs_f32() * 1000.0;
            if transitions_off || ms >= dur {
                h.state.exiting = None;
                h.popup_bounds = None;
                return None;
            }
            let t = (ms / dur.max(1.0)).clamp(0.0, 1.0);
            let opacity = exiting.from_opacity * (1.0 - crate::motion::EASE_IN.at(t));
            (exiting.spec, opacity, false, true)
        } else {
            h.popup_bounds = None;
            return None;
        }
    };

    if animate_next {
        window.request_animation_frame();
    }

    let viewport_dp = f32::from(window.viewport_size().width) * 16. / f32::from(window.rem_size());
    let limit = (if spec.wrap || spec.text.chars().count() > 26 {
        300.0_f32
    } else {
        260.0_f32
    })
    .min((viewport_dp - 16.).max(120.));
    let pad_x = if spec.wrap { 12. } else { 8. };
    let text_color: Hsla = if p.dark { p.ink } else { white().into() };
    let limit_bits = limit.to_bits();
    let rem_bits = f32::from(window.rem_size()).to_bits();
    let multiline = if let Some((ref t, lb, rb, font, cached)) = host.borrow().measured_multiline
        && t == &spec.text
        && lb == limit_bits
        && rb == rem_bits
        && font == p.fonts.ui
    {
        cached
    } else {
        let computed = if spec.text.contains('\n') {
            true
        } else {
            let max_line = spec
                .text
                .lines()
                .map(|line| {
                    p.text_width(
                        window,
                        SharedString::from(line.to_owned()),
                        12.,
                        FontWeight::MEDIUM,
                    )
                })
                .fold(0.0f32, f32::max);
            max_line + pad_x * 2. + 6. > limit
        };
        host.borrow_mut().measured_multiline =
            Some((spec.text.clone(), limit_bits, rem_bits, p.fonts.ui, computed));
        computed
    };
    let bubble = div()
        .px(dp(pad_x))
        .py(dp(if spec.wrap { 8. } else { 4. }))
        .when(multiline, |d| d.w(dp(limit)))
        .rounded(crate::widgets::radius::sm())
        .bg(if p.dark { rgb(0x232327) } else { rgb(0x18181b) })
        .border_1()
        .border_color(if p.dark {
            white().opacity(0.12)
        } else {
            black().opacity(0.08)
        })
        .shadow_md()
        .when(pinned, |d| d.occlude())
        .child({
            static TABULAR: std::sync::LazyLock<FontFeatures> = std::sync::LazyLock::new(|| {
                FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
            });
            let mut inner = if multiline {
                paragraph(spec.text.clone(), 12., text_color)
                    .line_height(dp(18.))
                    .font_weight(FontWeight::MEDIUM)
            } else {
                div()
                    .whitespace_nowrap()
                    .text_color(text_color)
                    .text_size(dp(12.))
                    .line_height(dp(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(spec.text.clone())
            };
            inner
                .text_style()
                .get_or_insert_with(Default::default)
                .font_features = Some(TABULAR.clone());
            inner
        });

    Some(
        AnchoredBubble {
            anchor: spec.anchor,
            placement: spec.placement,
            opacity,
            host,
            content: bubble.into_any_element(),
        }
        .into_any_element(),
    )
}

struct AnchoredBubble {
    anchor: Bounds<Pixels>,
    placement: Placement,
    opacity: f32,
    host: Rc<RefCell<HoverHost>>,
    content: AnyElement,
}

impl IntoElement for AnchoredBubble {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl Element for AnchoredBubble {
    type RequestLayoutState = ();
    type PrepaintState = (Point<Pixels>, Size<Pixels>, Hitbox);

    fn id(&self) -> Option<ElementId> {
        None
    }
    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }
    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.position = Position::Absolute;
        style.inset = Edges::all(px(0.).into());
        (window.request_layout(style, [], cx), ())
    }
    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> (Point<Pixels>, Size<Pixels>, Hitbox) {
        let bubble_size = self.content.layout_as_root(
            size(AvailableSpace::MaxContent, AvailableSpace::MinContent),
            window,
            cx,
        );
        let gap = dp(8.).to_pixels(window.rem_size());
        let margin = dp(8.).to_pixels(window.rem_size());
        let origin = anchored_origin(
            self.anchor,
            bubble_size,
            self.placement,
            window.viewport_size(),
            gap,
            margin,
        );
        self.host.borrow_mut().popup_bounds = Some(Bounds::new(origin, bubble_size));
        window.with_absolute_element_offset(origin, |w| self.content.prepaint(w, cx));
        let hitbox = window.insert_hitbox(Bounds::new(origin, bubble_size), HitboxBehavior::Normal);
        (origin, bubble_size, hitbox)
    }
    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        state: &mut (Point<Pixels>, Size<Pixels>, Hitbox),
        window: &mut Window,
        cx: &mut App,
    ) {
        let (origin, bubble_size, hitbox) = state.clone();
        // The bubble itself participates in hover: while the pointer is
        // over it the pinned popover stays open; a later move off its
        // right edge reports neither trigger nor bubble and closes it.
        let move_hitbox = hitbox.clone();
        window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
            if phase == DispatchPhase::Bubble && move_hitbox.is_hovered(window) {
                host_for(window, cx).borrow_mut().frame_popup = true;
            }
        });
        let bounds = Bounds::new(origin, bubble_size);
        let transform = (self.opacity < 0.999).then(|| {
            PaintTransform::new(bounds.center(), size(1., 1.), Point::default(), self.opacity)
        });
        window.with_paint_transform(transform, |w| {
            w.with_absolute_element_offset(origin, |w| self.content.paint(w, cx));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{
        HoverLabelState, LABEL_OPEN_DELAY, LabelSpec, Placement, TimerCommand, VELOCITY_RECHECK,
        is_point_in_triangle,
    };
    use gpui::{Bounds, SharedString, point, px, size};
    use std::time::{Duration, Instant};

    fn spec(id: &str, group: Option<&str>) -> LabelSpec {
        LabelSpec {
            id: SharedString::from(id.to_owned()),
            group: group.map(|g| SharedString::from(g.to_owned())),
            text: SharedString::from(format!("Tip {id}")),
            anchor: Bounds::new(point(px(100.), px(100.)), size(px(32.), px(32.))),
            placement: Placement::Top,
            wrap: false,
        }
    }

    #[test]
    fn fast_sweep_opens_nothing_and_resting_opens_after_500ms() {
        let t0 = Instant::now();
        let mut s = HoverLabelState::default();

        // Fast sweep across toolbar (> 0.1px/ms = > 10px in 100ms)
        let (_, cmd1) = s.enter_trigger(spec("a", Some("bar")), Some((0., 0.)), t0);
        let TimerCommand::Schedule(g1, d1) = cmd1 else {
            panic!("expected 500ms schedule");
        };
        assert_eq!(d1, Duration::from_millis(500));

        // Move fast to neighbour at 40ms (40px -> 1.0 px/ms): restarts wait
        let t1 = t0 + Duration::from_millis(40);
        let (_, cmd2) = s.enter_trigger(spec("b", Some("bar")), Some((40., 0.)), t1);
        let TimerCommand::Schedule(g2, _) = cmd2 else {
            panic!("expected restarted schedule");
        };
        assert_ne!(g1, g2);

        // Stale timer g1 is ignored
        assert_eq!(s.timer_fired(g1, t1 + Duration::from_millis(500)), (false, TimerCommand::None));
        assert!(s.active.is_none());

        // Fast pointer right when g2 fires defers by 60ms instead of opening
        let t2 = t1 + Duration::from_millis(500);
        s.record_pointer(40., 0., t2 - Duration::from_millis(20));
        s.record_pointer(60., 0., t2); // 1.0 px/ms
        let (changed, recheck) = s.timer_fired(g2, t2);
        assert!(!changed);
        let TimerCommand::Schedule(g3, d3) = recheck else {
            panic!("expected 60ms velocity recheck");
        };
        assert_eq!(d3, VELOCITY_RECHECK);
        assert!(s.active.is_none());

        // Pointer stopped at t2: still settling at +60ms (80ms since fast sample),
        // then cleanly below threshold at +120ms (~100-150ms after stopping).
        let t3 = t2 + VELOCITY_RECHECK;
        s.record_pointer(60., 0., t3);
        let (opened_early, recheck2) = s.timer_fired(g3, t3);
        assert!(!opened_early);
        let TimerCommand::Schedule(g4, d4) = recheck2 else {
            panic!("expected second 60ms velocity recheck");
        };
        assert_eq!(d4, VELOCITY_RECHECK);

        let t4 = t3 + VELOCITY_RECHECK;
        s.record_pointer(61., 0., t4); // tiny 1px jitter while resting
        let (opened, next) = s.timer_fired(g4, t4);
        assert!(opened);
        assert_eq!(next, TimerCommand::None);
        assert_eq!(s.active.as_ref().unwrap().spec.id.as_ref(), "b");
        assert!(!s.active.as_ref().unwrap().instant);
    }

    #[test]
    fn group_swaps_in_place_and_honors_400ms_cooldown() {
        let t0 = Instant::now();
        let mut s = HoverLabelState::default();

        let (_, TimerCommand::Schedule(g, _)) =
            s.enter_trigger(spec("a", Some("toolbar")), Some((10., 10.)), t0)
        else {
            panic!("expected schedule");
        };
        let t1 = t0 + LABEL_OPEN_DELAY;
        assert_eq!(s.timer_fired(g, t1), (true, TimerCommand::None));

        // Leave trigger a into gap within toolbar -> stays open
        assert!(!s.leave_trigger(&SharedString::from("a"), t1 + Duration::from_millis(20)));
        assert_eq!(s.active.as_ref().unwrap().spec.id.as_ref(), "a");

        // Enter neighbour b -> instant in-place swap (no fade-out/in)
        let (swapped, cmd) = s.enter_trigger(
            spec("b", Some("toolbar")),
            Some((44., 10.)),
            t1 + Duration::from_millis(40),
        );
        assert!(swapped);
        assert_eq!(cmd, TimerCommand::None);
        let active = s.active.as_ref().unwrap();
        assert_eq!(active.spec.id.as_ref(), "b");
        assert!(active.instant);

        // Leave group -> closes immediately, enters 400ms cooldown
        let t_leave = t1 + Duration::from_millis(100);
        assert!(s.leave_group(&SharedString::from("toolbar"), t_leave));
        assert!(s.active.is_none());

        // Re-enter within 400ms -> opens immediately
        let t_warm = t_leave + Duration::from_millis(250);
        let (reopened, cmd) = s.enter_trigger(spec("c", Some("toolbar")), Some((80., 10.)), t_warm);
        assert!(reopened);
        assert_eq!(cmd, TimerCommand::None);
        assert_eq!(s.active.as_ref().unwrap().spec.id.as_ref(), "c");

        // Leave again and wait > 400ms -> 500ms wait returns
        let t_leave2 = t_warm + Duration::from_millis(50);
        assert!(s.leave_group(&SharedString::from("toolbar"), t_leave2));
        let t_cold = t_leave2 + Duration::from_millis(450);
        let (cold_open, cold_cmd) =
            s.enter_trigger(spec("a", Some("toolbar")), Some((10., 10.)), t_cold);
        assert!(!cold_open);
        assert!(matches!(cold_cmd, TimerCommand::Schedule(_, LABEL_OPEN_DELAY)));
    }

    #[test]
    fn press_suppresses_until_leave_and_keyboard_focus_is_immediate() {
        let t0 = Instant::now();
        let mut s = HoverLabelState::default();

        // Keyboard focus shows immediately
        assert!(s.focus_trigger(spec("btn", None), t0));
        assert_eq!(s.active.as_ref().unwrap().spec.id.as_ref(), "btn");

        // Escape dismisses
        assert!(s.dismiss(t0 + Duration::from_millis(20)));
        assert!(s.active.is_none());

        // Hover open, then press -> hides and suppresses until pointer leaves
        let (_, TimerCommand::Schedule(g, _)) =
            s.enter_trigger(spec("btn", None), Some((0., 0.)), t0 + Duration::from_millis(30))
        else {
            panic!("expected schedule");
        };
        let t_open = t0 + Duration::from_millis(530);
        s.timer_fired(g, t_open);
        assert!(s.press_trigger(&SharedString::from("btn"), t_open + Duration::from_millis(10)));
        assert!(s.active.is_none());

        // Re-entering same trigger before leaving does nothing
        assert_eq!(
            s.enter_trigger(spec("btn", None), Some((1., 1.)), t_open + Duration::from_millis(20)),
            (false, TimerCommand::None)
        );

        // Leaving clears suppression so next hover schedules normally
        s.leave_trigger(&SharedString::from("btn"), t_open + Duration::from_millis(30));
        let (_, next_cmd) =
            s.enter_trigger(spec("btn", None), Some((2., 2.)), t_open + Duration::from_millis(40));
        assert!(matches!(next_cmd, TimerCommand::Schedule(_, LABEL_OPEN_DELAY)));
    }

    #[test]
    fn pinned_help_closes_when_pointer_leaves_group_and_stays_closed() {
        let t0 = Instant::now();
        let mut s = HoverLabelState::default();
        let mut help = spec("hint-x", Some("settings-help"));
        help.placement = Placement::Right;
        // Click the `?` to pin the help label open.
        assert!(s.toggle_pin(help.clone(), t0));
        assert!(s.active.as_ref().is_some_and(|a| a.pinned));
        // Sliding right off the group must dismiss it immediately.
        assert!(s.leave_group(&SharedString::from("settings-help"), t0 + Duration::from_millis(16)));
        assert!(s.active.is_none());
        // And it must not resurrect via the group warm-cooldown.
        let (changed, cmd) =
            s.enter_trigger(help, Some((200., 10.)), t0 + Duration::from_millis(32));
        assert!(!changed);
        assert!(matches!(cmd, TimerCommand::Schedule(_, LABEL_OPEN_DELAY)));
    }

    #[test]
    fn pinned_help_closes_when_pointer_leaves_bubble_to_the_right() {
        let t0 = Instant::now();
        let mut s = HoverLabelState::default();
        let mut help = spec("hint-x", Some("settings-help"));
        help.placement = Placement::Right;
        assert!(s.toggle_pin(help.clone(), t0));
        let popup = Bounds::new(point(px(140.), px(92.)), size(px(180.), px(48.)));
        // Still on the `?` trigger.
        assert!(!s.dismiss_if_pointer_outside(110., 110., Some(popup), t0));
        assert!(s.active.is_some());
        // Slid right onto the black bubble: stays open.
        assert!(!s.dismiss_if_pointer_outside(200., 110., Some(popup), t0));
        assert!(s.active.is_some());
        // Slid right off the bubble: closes immediately.
        assert!(s.dismiss_if_pointer_outside(340., 110., Some(popup), t0 + Duration::from_millis(16)));
        assert!(s.active.is_none());
    }

    #[test]
    fn pinned_help_survives_focus_repaint() {
        let t0 = Instant::now();
        let mut s = HoverLabelState::default();
        let mut help = spec("hint-x", Some("settings-help"));
        help.placement = Placement::Right;
        help.wrap = true;
        assert!(s.toggle_pin(help.clone(), t0));
        // Focus repaint of the same trigger must not downgrade the pin.
        assert!(s.focus_trigger(help.clone(), t0 + Duration::from_millis(8)));
        assert!(s.active.as_ref().is_some_and(|a| a.pinned && a.via_focus));
        // Leaving the window still closes it.
        assert!(s.leave_window(t0 + Duration::from_millis(16)));
        assert!(s.active.is_none());
    }

    #[test]
    fn safe_triangle_classifies_points() {
        assert!(is_point_in_triangle((5., 5.), (0., 0.), (10., 0.), (10., 10.)));
        assert!(!is_point_in_triangle((2., 8.), (0., 0.), (10., 0.), (10., 10.)));
    }
}
