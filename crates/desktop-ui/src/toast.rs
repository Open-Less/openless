use crate::{
    access::{self, Accessible},
    motion::{
        self, EASE_IN, EASE_OUT_STRONG, REDUCED, TOAST_DURATION_MS, TOAST_EXIT_MS,
        TOAST_ICON_SWAP_MS, TOAST_LINE_IN_DELAY_MS, TOAST_LINE_IN_END_MS, TOAST_LINE_OUT_MS,
        TOAST_OPACITY_MS,
    },
    notifications::{NotifAction, NotifKind, NotificationSpec},
    shell::Workspace,
    widgets::*,
};
use gpui::{prelude::*, *};
use std::{
    collections::VecDeque,
    f32::consts::{PI, TAU},
    rc::Rc,
    time::{Duration, Instant},
};

pub(crate) type ToastCallback = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastTone {
    Done,
    Error,
    Warning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToastKind {
    Status(ToastTone),
    Action { undo: bool },
    Progress,
}

#[derive(Clone)]
struct ToastAction {
    label: SharedString,
    callback: ToastCallback,
}

#[derive(Clone)]
struct ToastRequest {
    id: u64,
    message: SharedString,
    kind: ToastKind,
    action: Option<ToastAction>,
    restored_label: Option<SharedString>,
    duration_ms: Option<f32>,
}

/// Consuming the token prevents two finish handlers from resolving one request.
pub(crate) struct ProgressToast(u64);

pub(crate) struct CompletionNotice {
    message: SharedString,
    tone: ToastTone,
    action: Option<ToastAction>,
    inbox: Option<NotificationSpec>,
    background: bool,
}

impl CompletionNotice {
    pub(crate) fn inline(message: impl Into<SharedString>, tone: ToastTone) -> Self {
        Self {
            message: message.into(),
            tone,
            action: None,
            inbox: None,
            background: false,
        }
    }

    pub(crate) fn done(title: SharedString, detail: impl Into<SharedString>) -> Self {
        let mut result = Self::inline(title.clone(), ToastTone::Done);
        result.inbox = Some(NotificationSpec::new(title, detail, NotifKind::Success));
        result
    }

    pub(crate) fn failed(title: SharedString, detail: impl Into<SharedString>) -> Self {
        let detail = detail.into();
        let mut result = Self::inline(detail.clone(), ToastTone::Error);
        result.inbox = Some(NotificationSpec::new(title, detail, NotifKind::Error));
        result
    }

    pub(crate) fn action(mut self, label: SharedString, callback: ToastCallback) -> Self {
        if let Some(inbox) = self.inbox.take() {
            self.inbox = Some(inbox.action(NotifAction::primary(label.clone(), callback.clone())));
        }
        self.action = Some(ToastAction { label, callback });
        self
    }

    pub(crate) fn background(mut self, background: bool) -> Self {
        self.background = background;
        self
    }
}

impl Workspace {
    fn push_toast(&self, request: ToastRequest, cx: &mut Context<Self>) -> u64 {
        self.toasts_view
            .update(cx, |overlay, cx| overlay.push(request, cx))
    }

    pub(crate) fn toast_status(
        &self,
        message: impl Into<SharedString>,
        tone: ToastTone,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(ToastRequest::status(message, tone), cx);
    }

    pub(crate) fn toast_action(
        &self,
        message: impl Into<SharedString>,
        action_label: impl Into<SharedString>,
        callback: ToastCallback,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(ToastRequest::action(message, action_label, callback), cx);
    }

    pub(crate) fn toast_undo(
        &self,
        message: impl Into<SharedString>,
        callback: ToastCallback,
        cx: &mut Context<Self>,
    ) {
        self.push_toast(
            ToastRequest::undo(
                message,
                self.t("desktop.undo"),
                self.t("desktop.restored"),
                callback,
            ),
            cx,
        );
    }

    pub(crate) fn start_progress_toast(
        &self,
        message: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) -> ProgressToast {
        ProgressToast(self.push_toast(ToastRequest::progress(message), cx))
    }

    pub(crate) fn finish_progress_toast(
        &mut self,
        progress: ProgressToast,
        notice: CompletionNotice,
        cx: &mut Context<Self>,
    ) -> bool {
        let displayed = self.toasts_view.update(cx, |overlay, cx| {
            overlay.resolve_progress(progress.0, notice.message, notice.tone, notice.action, cx)
        });
        if (notice.background || !displayed)
            && let Some(inbox) = notice.inbox
        {
            self.notify(inbox, cx);
        }
        displayed
    }
}

impl ToastRequest {
    fn status(message: impl Into<SharedString>, tone: ToastTone) -> Self {
        let message = message.into();
        let duration = adaptive_status_ms(&message, tone);
        Self {
            id: 0,
            message,
            kind: ToastKind::Status(tone),
            action: None,
            restored_label: None,
            duration_ms: Some(duration),
        }
    }

    fn action(
        message: impl Into<SharedString>,
        action_label: impl Into<SharedString>,
        callback: ToastCallback,
    ) -> Self {
        Self {
            id: 0,
            message: message.into(),
            kind: ToastKind::Action { undo: false },
            action: Some(ToastAction {
                label: action_label.into(),
                callback,
            }),
            restored_label: None,
            duration_ms: Some(5500.),
        }
    }

    fn undo(
        message: impl Into<SharedString>,
        undo_label: impl Into<SharedString>,
        restored_label: impl Into<SharedString>,
        callback: ToastCallback,
    ) -> Self {
        Self {
            id: 0,
            message: message.into(),
            kind: ToastKind::Action { undo: true },
            action: Some(ToastAction {
                label: undo_label.into(),
                callback,
            }),
            restored_label: Some(restored_label.into()),
            duration_ms: Some(5500.),
        }
    }

    fn progress(message: impl Into<SharedString>) -> Self {
        Self {
            id: 0,
            message: message.into(),
            kind: ToastKind::Progress,
            action: None,
            restored_label: None,
            duration_ms: None,
        }
    }
}

pub(crate) fn adaptive_status_ms(message: &str, tone: ToastTone) -> f32 {
    let chars = message.chars().count() as f32;
    match tone {
        ToastTone::Done => 3000. + ((chars - 16.).max(0.) * 45.).min(1000.),
        ToastTone::Warning | ToastTone::Error => 4000.,
    }
}

struct MorphSnapshot {
    message: SharedString,
    kind: ToastKind,
    action_label: Option<SharedString>,
    started: Instant,
}

struct ActiveToast {
    req: ToastRequest,
    entered: Instant,
    exiting: Option<Instant>,
    morph: Option<MorphSnapshot>,
    total_ms: f32,
    remaining_ms: f32,
    timer_resumed: Option<Instant>,
    timer_task: Option<Task<()>>,
}

impl ActiveToast {
    fn from_request(req: ToastRequest, now: Instant) -> Self {
        let total = req.duration_ms.unwrap_or(0.);
        Self {
            req,
            entered: now,
            exiting: None,
            morph: None,
            total_ms: total,
            remaining_ms: total,
            timer_resumed: None,
            timer_task: None,
        }
    }

    fn current_remaining_ms(&self, now: Instant, paused: bool) -> f32 {
        if self.req.duration_ms.is_none() || self.exiting.is_some() {
            return self.remaining_ms;
        }
        if paused {
            return self.remaining_ms;
        }
        if let Some(resumed) = self.timer_resumed {
            let elapsed = now.duration_since(resumed).as_secs_f32() * 1000.;
            (self.remaining_ms - elapsed).max(0.)
        } else {
            self.remaining_ms
        }
    }

    fn pause_timer(&mut self, now: Instant) {
        if let Some(resumed) = self.timer_resumed.take() {
            let elapsed = now.duration_since(resumed).as_secs_f32() * 1000.;
            self.remaining_ms = (self.remaining_ms - elapsed).max(0.);
        }
        self.timer_task = None;
    }

    fn is_undo(&self) -> bool {
        matches!(self.req.kind, ToastKind::Action { undo: true })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PushDecision {
    Mount,
    Morph {
        suspend_progress: bool,
        suspend_undo: bool,
    },
    SuspendProgress,
    Enqueue,
}

fn plan_push(active_kind: Option<ToastKind>, incoming_kind: ToastKind) -> PushDecision {
    let Some(kind) = active_kind else {
        return PushDecision::Mount;
    };
    // Never let a long-running progress toast swallow immediate user feedback
    // (e.g. copy succeeded/failed): suspend progress and show feedback right away.
    if kind == ToastKind::Progress && incoming_kind != ToastKind::Progress {
        return PushDecision::Morph {
            suspend_progress: true,
            suspend_undo: false,
        };
    }
    // Keep an active short feedback/action toast readable when background progress starts.
    if incoming_kind == ToastKind::Progress && kind != ToastKind::Progress {
        return PushDecision::SuspendProgress;
    }
    // Preserve an active Undo/Action toast when a routine Done status arrives.
    if matches!(kind, ToastKind::Action { .. })
        && matches!(incoming_kind, ToastKind::Status(ToastTone::Done))
    {
        return PushDecision::Enqueue;
    }
    // Surface Error/Warning immediately while preserving an active Undo toast for restoration.
    if matches!(kind, ToastKind::Action { undo: true })
        && matches!(
            incoming_kind,
            ToastKind::Status(ToastTone::Error | ToastTone::Warning)
        )
    {
        return PushDecision::Morph {
            suspend_progress: false,
            suspend_undo: true,
        };
    }
    PushDecision::Morph {
        suspend_progress: false,
        suspend_undo: false,
    }
}

fn next_toast_after_exit(
    suspended_undo: &mut Option<ToastRequest>,
    queue: &mut VecDeque<ToastRequest>,
    suspended_progress: &mut Option<ToastRequest>,
) -> Option<(ToastRequest, bool)> {
    if let Some(undo) = suspended_undo.take() {
        return Some((undo, true));
    }
    if let Some(next) = queue.pop_front() {
        return Some((next, true));
    }
    suspended_progress.take().map(|prog| (prog, false))
}

fn push_queue_item(queue: &mut VecDeque<ToastRequest>, req: ToastRequest) {
    const MAX_QUEUE: usize = 3;
    if queue.len() >= MAX_QUEUE {
        if let Some(pos) = queue
            .iter()
            .position(|r| matches!(r.kind, ToastKind::Status(ToastTone::Done)))
        {
            queue.remove(pos);
        } else if let Some(pos) = queue
            .iter()
            .position(|r| !matches!(r.kind, ToastKind::Action { undo: true }))
        {
            queue.remove(pos);
        } else {
            queue.pop_front();
        }
    }
    queue.push_back(req);
}

/// Isolated top-center single-slot flat toast overlay with Status, Action/Undo, and Progress
/// states, hover/focus pause, opacity crossfades (no scale/offset/physics), and a persistent
/// AccessKit `Role::Status` live region.
pub(crate) struct ToastOverlay {
    palette: Palette,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    close_label: SharedString,
    seq: u64,
    active: Option<ActiveToast>,
    queue: VecDeque<ToastRequest>,
    suspended_undo: Option<ToastRequest>,
    suspended_progress: Option<ToastRequest>,
    hovered: bool,
    focused: bool,
    live_text: SharedString,
}

impl ToastOverlay {
    pub(crate) fn new(
        palette: Palette,
        workspace: WeakEntity<Workspace>,
        close_label: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            palette,
            workspace,
            focus: cx.focus_handle(),
            close_label,
            seq: 0,
            active: None,
            queue: VecDeque::new(),
            suspended_undo: None,
            suspended_progress: None,
            hovered: false,
            focused: false,
            live_text: SharedString::default(),
        }
    }

    pub(crate) fn set_palette(&mut self, palette: Palette, cx: &mut Context<Self>) {
        if self.palette.dark != palette.dark
            || self.palette.fonts.ui != palette.fonts.ui
            || self.palette.fonts.numbers != palette.fonts.numbers
        {
            self.palette = palette;
            cx.notify();
        }
    }

    pub(crate) fn set_close_label(&mut self, label: SharedString) {
        self.close_label = label;
    }

    pub(crate) fn has_active(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|toast| toast.exiting.is_none())
    }

    pub(crate) fn active_message(&self) -> Option<&str> {
        self.active
            .as_ref()
            .filter(|toast| toast.exiting.is_none())
            .map(|toast| toast.req.message.as_ref())
    }

    pub(crate) fn has_suspended_progress(&self) -> bool {
        self.suspended_progress.is_some()
    }

    pub(crate) fn queued_count(&self) -> usize {
        self.queue.len()
    }

    pub(crate) fn is_focused(&self, w: &Window) -> bool {
        self.focus.is_focused(w)
    }

    fn enqueue(&mut self, req: ToastRequest) {
        push_queue_item(&mut self.queue, req);
    }

    fn push(&mut self, mut req: ToastRequest, cx: &mut Context<Self>) -> u64 {
        self.seq = self.seq.wrapping_add(1).max(1);
        let id = self.seq;
        req.id = id;

        let active_kind = self
            .active
            .as_ref()
            .filter(|a| a.exiting.is_none())
            .map(|a| a.req.kind);
        match plan_push(active_kind, req.kind) {
            PushDecision::Mount => self.mount_fresh(req, true, cx),
            PushDecision::SuspendProgress => self.suspended_progress = Some(req),
            PushDecision::Enqueue => self.enqueue(req),
            PushDecision::Morph {
                suspend_progress,
                suspend_undo,
            } => {
                if suspend_progress
                    && let Some(prev) = self.active.as_ref()
                {
                    self.suspended_progress = Some(prev.req.clone());
                }
                if suspend_undo
                    && let Some(prev) = self.active.as_ref()
                {
                    let paused = self.hovered || self.focused;
                    let mut saved = prev.req.clone();
                    saved.duration_ms = Some(
                        prev.current_remaining_ms(Instant::now(), paused)
                            .max(2500.),
                    );
                    self.suspended_undo = Some(saved);
                }
                self.morph_active(req, true, cx);
            }
        }
        id
    }

    fn resolve_progress(
        &mut self,
        progress_id: u64,
        message: SharedString,
        tone: ToastTone,
        action: Option<ToastAction>,
        cx: &mut Context<Self>,
    ) -> bool {
        let duration = if action.is_some() {
            4500.
        } else {
            match tone {
                ToastTone::Done => 3000.,
                _ => adaptive_status_ms(&message, tone),
            }
        };
        let req = ToastRequest {
            id: progress_id,
            message,
            kind: ToastKind::Status(tone),
            action,
            restored_label: None,
            duration_ms: Some(duration),
        };
        if let Some(active) = self.active.as_ref()
            && active.exiting.is_none()
            && active.req.id == progress_id
        {
            self.morph_active(req, true, cx);
            return true;
        }
        if self
            .suspended_progress
            .as_ref()
            .is_some_and(|p| p.id == progress_id)
        {
            self.suspended_progress = None;
            self.enqueue(req);
            return true;
        }
        false
    }

    pub(crate) fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.active.as_mut()
            && active.exiting.is_none()
        {
            active.pause_timer(Instant::now());
            active.exiting = Some(Instant::now());
            self.live_text = SharedString::default();
            cx.notify();
        }
    }

    pub(crate) fn handle_escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.has_active() {
            self.dismiss(cx);
            true
        } else {
            false
        }
    }

    fn mount_fresh(&mut self, req: ToastRequest, announce: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        self.live_text = if announce {
            req.message.clone()
        } else {
            SharedString::default()
        };
        self.hovered = false;
        self.focused = false;
        let active = ActiveToast::from_request(req, now);
        self.active = Some(active);
        self.arm_timer(cx);
        cx.notify();
    }

    fn morph_active(&mut self, req: ToastRequest, announce: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        if announce {
            self.live_text = req.message.clone();
        }
        if let Some(active) = self.active.as_mut() {
            active.pause_timer(now);
            active.morph = Some(MorphSnapshot {
                message: active.req.message.clone(),
                kind: active.req.kind,
                action_label: active.req.action.as_ref().map(|a| a.label.clone()),
                started: now,
            });
            let total = req.duration_ms.unwrap_or(0.);
            active.req = req;
            active.exiting = None;
            active.total_ms = total;
            active.remaining_ms = total;
        }
        self.arm_timer(cx);
        cx.notify();
    }

    fn arm_timer(&mut self, cx: &mut Context<Self>) {
        let paused = self.hovered || self.focused;
        let Some(active) = self.active.as_mut() else {
            return;
        };
        if active.exiting.is_some() || active.req.duration_ms.is_none() {
            active.timer_task = None;
            active.timer_resumed = None;
            return;
        }
        if paused {
            active.pause_timer(Instant::now());
            return;
        }
        let now = Instant::now();
        let remaining = active.remaining_ms.max(0.);
        if remaining <= 1. {
            active.exiting = Some(now);
            active.timer_task = None;
            active.timer_resumed = None;
            self.live_text = SharedString::default();
            return;
        }
        active.timer_resumed = Some(now);
        let id = active.req.id;
        let wait = Duration::from_millis(remaining.ceil() as u64);
        active.timer_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(wait).await;
            let _ = this.update(cx, |s, cx| {
                let paused = s.hovered || s.focused;
                if paused {
                    return;
                }
                if let Some(active) = s.active.as_mut()
                    && active.req.id == id
                    && active.exiting.is_none()
                    && active.req.duration_ms.is_some()
                {
                    let rem = active.current_remaining_ms(Instant::now(), false);
                    if rem <= 16. {
                        active.pause_timer(Instant::now());
                        active.exiting = Some(Instant::now());
                        s.live_text = SharedString::default();
                        cx.notify();
                    } else {
                        s.arm_timer(cx);
                    }
                }
            });
        }));
    }

    fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        let was_paused = self.hovered || self.focused;
        self.hovered = hovered;
        let now_paused = self.hovered || self.focused;
        if was_paused != now_paused {
            if now_paused {
                if let Some(active) = self.active.as_mut() {
                    active.pause_timer(Instant::now());
                }
            } else {
                self.arm_timer(cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn trigger_action(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(active) = self.active.as_ref() else {
            return;
        };
        if active.exiting.is_some() {
            return;
        }
        let Some(action) = active.req.action.clone() else {
            return;
        };
        let is_undo = active.is_undo();
        let restored = active
            .req
            .restored_label
            .clone()
            .unwrap_or_else(|| SharedString::from("Restored"));
        let id = active.req.id;
        if is_undo {
            let req = ToastRequest {
                id,
                message: restored,
                kind: ToastKind::Status(ToastTone::Done),
                action: None,
                restored_label: None,
                duration_ms: Some(1500.),
            };
            self.morph_active(req, true, cx);
        } else {
            self.dismiss(cx);
        }
        // Defer workspace callback until after ToastOverlay's entity lease ends,
        // so callbacks that push/update toasts cannot re-entrantly lease this view.
        let ws = self.workspace.clone();
        let callback = action.callback;
        w.defer(cx, move |w, cx| {
            let _ = ws.update(cx, |ws, cx| callback(ws, w, cx));
        });
    }

    fn measure_toast_width(
        p: Palette,
        w: &Window,
        message: &SharedString,
        action_label: Option<&SharedString>,
        has_close: bool,
    ) -> f32 {
        let text_w = p.text_width(w, message.clone(), 14., FontWeight::MEDIUM);
        let mut total = 8. + 24. + 8. + text_w + 14.;
        if let Some(label) = action_label {
            let btn_w = p.text_width(w, label.clone(), 13., FontWeight::MEDIUM) + 20.;
            total += btn_w + 4.;
        }
        if has_close {
            total += 28. + 2.;
        }
        if action_label.is_some() || has_close {
            // 6dp right inset instead of 14dp text-only right pad
            total = total - 14. + 6. + 8.;
        }
        total.clamp(120., 520.)
    }

    fn icon_tile(
        p: Palette,
        kind: ToastKind,
        remaining_ms: f32,
        total_ms: f32,
        now: Instant,
        entered: Instant,
        reduced: bool,
    ) -> Div {
        let amber = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xd97706 }));
        match kind {
            ToastKind::Status(ToastTone::Done) => row()
                .size(dp(24.))
                .flex_shrink_0()
                .justify_center()
                .rounded(radius::sm())
                .bg(p.subtle)
                .child(icon("check", 14., p.accent())),
            ToastKind::Status(ToastTone::Error) => row()
                .size(dp(24.))
                .flex_shrink_0()
                .justify_center()
                .rounded(radius::sm())
                .bg(p.red.opacity(if p.dark { 0.18 } else { 0.12 }))
                .child(icon("x", 14., p.red)),
            ToastKind::Status(ToastTone::Warning) => row()
                .size(dp(24.))
                .flex_shrink_0()
                .justify_center()
                .rounded(radius::sm())
                .bg(amber.opacity(if p.dark { 0.18 } else { 0.14 }))
                .child(icon("alert", 14., amber)),
            ToastKind::Action { undo: false } => row()
                .size(dp(24.))
                .flex_shrink_0()
                .justify_center()
                .rounded(radius::sm())
                .bg(p.subtle)
                .child(icon("info", 14., p.accent())),
            ToastKind::Progress => {
                let turns = if reduced {
                    0.15
                } else {
                    (now.duration_since(entered).as_secs_f32() * 1.15).fract()
                };
                row()
                    .size(dp(24.))
                    .flex_shrink_0()
                    .justify_center()
                    .child(ring_canvas(
                        p.accent(),
                        p.ink.opacity(if p.dark { 0.16 } else { 0.10 }),
                        RingMode::Spinner(turns),
                    ))
            }
            ToastKind::Action { undo: true } => {
                let frac = if total_ms > 0. {
                    (remaining_ms / total_ms).clamp(0., 1.)
                } else {
                    0.
                };
                let secs = ((remaining_ms / 1000.).ceil() as u32).max(1);
                row()
                    .relative()
                    .size(dp(24.))
                    .flex_shrink_0()
                    .justify_center()
                    .child(ring_canvas(
                        p.accent(),
                        p.ink.opacity(if p.dark { 0.16 } else { 0.10 }),
                        RingMode::Countdown(frac),
                    ))
                    .child(
                        row()
                            .absolute()
                            .inset_0()
                            .justify_center()
                            .child(
                                p.numeric(secs.to_string(), 10.5, p.accent())
                                    .font_weight(FontWeight::SEMIBOLD),
                            ),
                    )
            }
        }
    }
}

#[derive(Clone, Copy)]
enum RingMode {
    Spinner(f32),
    Countdown(f32),
}

fn ring_canvas(color: Hsla, track_color: Hsla, mode: RingMode) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, w, _| {
            let center = bounds.center();
            let radius = f32::from(bounds.size.width.min(bounds.size.height)) * 0.42;
            let stroke = px(2.0);
            let mut track = PathBuilder::stroke(stroke);
            let steps = 32usize;
            for i in 0..=steps {
                let a = (i as f32 / steps as f32) * TAU;
                let pt = center + point(px(a.cos() * radius), px(a.sin() * radius));
                if i == 0 {
                    track.move_to(pt);
                } else {
                    track.line_to(pt);
                }
            }
            if let Ok(path) = track.build() {
                w.paint_path(path, track_color);
            }
            let (start, sweep) = match mode {
                RingMode::Spinner(turns) => (turns * TAU - PI * 0.5, PI * 0.72),
                RingMode::Countdown(frac) => (-PI * 0.5, frac.clamp(0., 1.) * TAU),
            };
            if sweep > 0.02 {
                let segs = ((sweep / TAU) * 32.).ceil().max(6.) as usize;
                let mut arc = PathBuilder::stroke(stroke);
                for i in 0..=segs {
                    let a = start + (i as f32 / segs as f32) * sweep;
                    let pt = center + point(px(a.cos() * radius), px(a.sin() * radius));
                    if i == 0 {
                        arc.move_to(pt);
                    } else {
                        arc.line_to(pt);
                    }
                }
                if let Ok(path) = arc.build() {
                    w.paint_path(path, color);
                }
            }
        },
    )
    .size(dp(24.))
    .flex_shrink_0()
}

impl Render for ToastOverlay {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let cfg = motion::config();
        let reduced = crate::capsule::reduced_motion();
        let disabled = crate::capsule::transitions_disabled();

        // Sync keyboard focus pause state cleanly without stealing focus.
        let now_focused = self.focus.is_focused(w);
        if self.focused != now_focused {
            let was_paused = self.hovered || self.focused;
            self.focused = now_focused;
            let now_paused = self.hovered || self.focused;
            if was_paused != now_paused {
                if now_paused {
                    if let Some(active) = self.active.as_mut() {
                        active.pause_timer(now);
                    }
                } else {
                    self.arm_timer(cx);
                }
            }
        }

        // Complete finished exits and promote any queued toast.
        let mut finished_exit = false;
        if let Some(active) = self.active.as_ref()
            && let Some(exiting) = active.exiting
        {
            let exit_dur = if disabled {
                0.
            } else if reduced {
                cfg.scale_ms(REDUCED)
            } else {
                cfg.scale_ms(TOAST_EXIT_MS)
            };
            if now.duration_since(exiting).as_secs_f32() * 1000. >= exit_dur {
                finished_exit = true;
            }
        }
        if finished_exit {
            self.active = None;
            if let Some((next, announce)) = next_toast_after_exit(
                &mut self.suspended_undo,
                &mut self.queue,
                &mut self.suspended_progress,
            ) {
                self.mount_fresh(next, announce, cx);
            }
        }

        let live_node = access::live_region("toast-live-region", self.live_text.clone(), false);
        let Some(active) = self.active.as_mut() else {
            return div().absolute().inset_0().child(live_node);
        };

        let p = self.palette;
        let paused = self.hovered || self.focused;
        let remaining_ms = active.current_remaining_ms(now, paused);
        let total_ms = active.total_ms;
        let mut need_frame = false;

        // Pure flat opacity fade: zero scale, zero displacement, zero spring physics.
        let outer_alpha = if disabled {
            1.
        } else if let Some(exiting) = active.exiting {
            let dur = cfg.scale_ms(if reduced { REDUCED } else { TOAST_EXIT_MS });
            let t = (now.duration_since(exiting).as_secs_f32() * 1000. / dur.max(1.)).clamp(0., 1.);
            if t < 1. {
                need_frame = true;
            }
            (1. - EASE_IN.at(t)).clamp(0., 1.)
        } else {
            let dur = cfg.scale_ms(if reduced { REDUCED } else { TOAST_OPACITY_MS.min(TOAST_DURATION_MS) });
            let elapsed_ms = now.duration_since(active.entered).as_secs_f32() * 1000.;
            let t = (elapsed_ms / dur.max(1.)).clamp(0., 1.);
            if t < 1. {
                need_frame = true;
            }
            EASE_OUT_STRONG.at(t)
        };

        // Keep continuous animation frames while spinner or active Undo countdown runs.
        if active.exiting.is_none()
            && !disabled
            && (active.req.kind == ToastKind::Progress || (active.is_undo() && !paused))
        {
            need_frame = true;
        }

        // Compute in-place flat opacity crossfade state (no offset, no scale, no sheen).
        let morph_ms = if reduced || disabled {
            active.morph = None;
            None
        } else if let Some(m) = active.morph.as_ref() {
            let ms = now.duration_since(m.started).as_secs_f32() * 1000. * cfg.effective_speed();
            if ms >= TOAST_LINE_IN_END_MS {
                active.morph = None;
                None
            } else {
                need_frame = true;
                Some(ms)
            }
        } else {
            None
        };

        let has_close = active.req.action.is_some()
            || matches!(
                active.req.kind,
                ToastKind::Status(ToastTone::Error | ToastTone::Warning)
            );
        let action_label = active.req.action.as_ref().map(|a| a.label.clone());
        let width_dp = Self::measure_toast_width(
            p,
            w,
            &active.req.message,
            action_label.as_ref(),
            has_close,
        );

        if need_frame {
            w.request_animation_frame();
        }

        let is_exiting = active.exiting.is_some();
        let surface_bg = p.bg;
        let border_col = p.hairline();

        // Build current line + optional outgoing crossfade line (opacity only, zero displacement).
        let new_line_alpha = morph_ms
            .map(|ms| {
                let t = ((ms - TOAST_LINE_IN_DELAY_MS)
                    / (TOAST_LINE_IN_END_MS - TOAST_LINE_IN_DELAY_MS))
                    .clamp(0., 1.);
                EASE_OUT_STRONG.at(t)
            })
            .unwrap_or(1.);

        let new_icon_t = morph_ms
            .map(|ms| EASE_OUT_STRONG.at((ms / TOAST_ICON_SWAP_MS).clamp(0., 1.)))
            .unwrap_or(1.);

        let current_icon_el = {
            let tile = Self::icon_tile(
                p,
                active.req.kind,
                remaining_ms,
                total_ms,
                now,
                active.entered,
                reduced,
            );
            if new_icon_t < 1. {
                motion::project(tile, 1., Point::default(), new_icon_t, false)
            } else {
                tile.into_any_element()
            }
        };

        let old_icon_el = morph_ms.and_then(|ms| {
            let snap = active.morph.as_ref()?;
            let t = (ms / TOAST_LINE_OUT_MS).clamp(0., 1.);
            if t >= 1. {
                return None;
            }
            let eased = EASE_IN.at(t);
            let tile = Self::icon_tile(
                p,
                snap.kind,
                0.,
                1.,
                now,
                active.entered,
                true,
            );
            Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(motion::project(
                        tile,
                        1.,
                        Point::default(),
                        (1. - eased).clamp(0., 1.),
                        false,
                    )),
            )
        });

        let icon_slot = row()
            .relative()
            .size(dp(24.))
            .flex_shrink_0()
            .justify_center()
            .children(old_icon_el)
            .child(current_icon_el);

        let close_label = self.close_label.clone();
        let current_line = row()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(dp(8.))
            .child({
                use crate::hover::HoverExt as _;
                label(active.req.message.clone(), 14., p.ink)
                    .line_height(dp(20.))
                    .font_weight(FontWeight::MEDIUM)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .hover_if_truncated(p, 14., FontWeight::MEDIUM, active.req.message.clone())
            })
            .when(action_label.is_some() || has_close, |d| {
                d.child(
                    row()
                        .flex_shrink_0()
                        .gap(dp(2.))
                        .when_some(action_label.clone(), |r, text| {
                            r.child(
                                row()
                                    .id("toast-action-btn")
                                    .named(text.clone())
                                    .whitespace_nowrap()
                                    .flex_shrink_0()
                                    .h(dp(28.))
                                    .px(dp(10.))
                                    .justify_center()
                                    .rounded(radius::inner(radius::LG, 8.))
                                    .cursor_pointer()
                                    .text_size(dp(13.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.accent())
                                    .hover(move |s| s.bg(p.subtle))
                                    .active(move |s| s.bg(p.subtle).opacity(0.8))
                                    .when_else(
                                        !is_exiting,
                                        |d| {
                                            d.on_press(cx.listener(|s, _, w, cx| {
                                                cx.stop_propagation();
                                                s.trigger_action(w, cx);
                                            }))
                                        },
                                        |d| d.cursor_default(),
                                    )
                                    .child(text),
                            )
                        })
                        .when(has_close, |r| {
                            r.child(
                                row()
                                    .id("toast-close-btn")
                                    .named(close_label)
                                    .size(dp(28.))
                                    .justify_center()
                                    .rounded(radius::inner(radius::LG, 8.))
                                    .cursor_pointer()
                                    .hover(move |s| s.bg(p.hover))
                                    .active(move |s| s.bg(p.active))
                                    .when_else(
                                        !is_exiting,
                                        |d| {
                                            d.on_press(cx.listener(|s, _, _, cx| {
                                                cx.stop_propagation();
                                                s.dismiss(cx);
                                            }))
                                        },
                                        |d| d.cursor_default(),
                                    )
                                    .child(icon("x", 13., p.muted)),
                            )
                        }),
                )
            });

        let old_line_el = morph_ms.and_then(|ms| {
            let snap = active.morph.as_ref()?;
            let t = (ms / TOAST_LINE_OUT_MS).clamp(0., 1.);
            if t >= 1. {
                return None;
            }
            let eased = EASE_IN.at(t);
            let row_el = row()
                .size_full()
                .gap(dp(8.))
                .child(
                    label(snap.message.clone(), 14., p.ink)
                        .line_height(dp(20.))
                        .font_weight(FontWeight::MEDIUM)
                        .flex_1()
                        .min_w_0()
                        .truncate(),
                )
                .when_some(snap.action_label.clone(), |r, text| {
                    r.child(
                        label(text, 13., p.accent())
                            .font_weight(FontWeight::MEDIUM)
                            .px(dp(10.)),
                    )
                });
            Some(
                div()
                    .absolute()
                    .inset_0()
                    .child(motion::project(
                        row_el,
                        1.,
                        Point::default(),
                        (1. - eased).clamp(0., 1.),
                        false,
                    )),
            )
        });

        let line_slot = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .children(old_line_el)
            .child(motion::project(
                current_line,
                1.,
                Point::default(),
                new_line_alpha,
                false,
            ));

        let right_pad = if action_label.is_some() || has_close {
            6.
        } else {
            14.
        };
        let card = row()
            .id(("toast-card", active.req.id))
            .track_focus(&self.focus)
            .relative()
            .overflow_hidden()
            .h(dp(40.))
            .w(dp(width_dp))
            .max_w(dp(520.))
            .pl(dp(8.))
            .pr(dp(right_pad))
            .gap(dp(8.))
            .rounded(radius::lg())
            .bg(surface_bg)
            .border_1()
            .border_color(border_col)
            .shadow(p.popup_shadow())
            .when(!is_exiting, |d| {
                d.occlude()
                    .on_hover(cx.listener(|s, hovered, _, cx| s.set_hovered(*hovered, cx)))
                    .on_key_down(cx.listener(|s, event: &KeyDownEvent, _, cx| {
                        if event.keystroke.key.as_str() == "escape" {
                            cx.stop_propagation();
                            s.dismiss(cx);
                        }
                    }))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
            })
            .child(icon_slot)
            .child(line_slot);

        let projected = motion::project(card, 1., Point::default(), outer_alpha, false);

        let top_dp = if cfg!(target_os = "macos") { 39. } else { 12. };
        div()
            .absolute()
            .inset_0()
            .child(live_node)
            .child(
                row()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(dp(top_dp))
                    .px(dp(16.))
                    .justify_center()
                    .child(projected),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActiveToast, PushDecision, ToastKind, ToastRequest, ToastTone, adaptive_status_ms,
        next_toast_after_exit, plan_push, push_queue_item,
    };
    use std::{
        collections::VecDeque,
        rc::Rc,
        time::{Duration, Instant},
    };

    #[test]
    fn adaptive_toast_durations_respect_bounds_and_tone() {
        let short_done = adaptive_status_ms("Copied", ToastTone::Done);
        let long_done = adaptive_status_ms(
            "Exported recording-2026-12-17-16-50-00.wav to Downloads",
            ToastTone::Done,
        );
        let err = adaptive_status_ms("Failed", ToastTone::Error);

        assert!((3000.0..=4000.0).contains(&short_done));
        assert!(long_done > short_done && long_done <= 4000.0);
        assert_eq!(err, 4000.0);

        let undo = ToastRequest::undo("Reset", "Undo", "Restored", Rc::new(|_, _, _| {}));
        assert!(undo.duration_ms.unwrap_or(0.) >= 5000.0);
        assert_eq!(undo.kind, ToastKind::Action { undo: true });

        let status = ToastRequest::status("Copied", ToastTone::Done);
        assert_eq!(status.kind, ToastKind::Status(ToastTone::Done));
        assert_eq!(status.duration_ms, Some(short_done));
    }

    #[test]
    fn hover_pause_freezes_remaining_countdown() {
        let now = Instant::now();
        let mut active = ActiveToast::from_request(
            ToastRequest::undo("Cleared", "Undo", "Restored", Rc::new(|_, _, _| {})),
            now,
        );
        active.timer_resumed = Some(now);
        let later = now + Duration::from_millis(1200);
        let rem_running = active.current_remaining_ms(later, false);
        assert!((rem_running - 4300.0).abs() < 25.0);

        active.pause_timer(later);
        let much_later = later + Duration::from_secs(10);
        assert_eq!(active.current_remaining_ms(much_later, true), active.remaining_ms);
    }

    #[test]
    fn push_plan_surfaces_copy_feedback_and_preserves_undo_and_progress() {
        let done = ToastKind::Status(ToastTone::Done);
        let err = ToastKind::Status(ToastTone::Error);
        let warn = ToastKind::Status(ToastTone::Warning);
        let undo = ToastKind::Action { undo: true };
        let action = ToastKind::Action { undo: false };
        let progress = ToastKind::Progress;

        assert_eq!(plan_push(None, done), PushDecision::Mount);
        assert_eq!(
            plan_push(Some(progress), done),
            PushDecision::Morph {
                suspend_progress: true,
                suspend_undo: false,
            }
        );
        assert_eq!(
            plan_push(Some(progress), err),
            PushDecision::Morph {
                suspend_progress: true,
                suspend_undo: false,
            }
        );
        assert_eq!(plan_push(Some(done), progress), PushDecision::SuspendProgress);
        assert_eq!(plan_push(Some(undo), progress), PushDecision::SuspendProgress);
        assert_eq!(plan_push(Some(undo), done), PushDecision::Enqueue);
        assert_eq!(plan_push(Some(action), done), PushDecision::Enqueue);
        assert_eq!(
            plan_push(Some(undo), err),
            PushDecision::Morph {
                suspend_progress: false,
                suspend_undo: true,
            }
        );
        assert_eq!(
            plan_push(Some(undo), warn),
            PushDecision::Morph {
                suspend_progress: false,
                suspend_undo: true,
            }
        );
        assert_eq!(
            plan_push(Some(done), err),
            PushDecision::Morph {
                suspend_progress: false,
                suspend_undo: false,
            }
        );
    }

    #[test]
    fn queue_and_exit_restore_preserve_undo_over_routine_status() {
        let mut q = VecDeque::new();
        push_queue_item(&mut q, ToastRequest::status("d1", ToastTone::Done));
        push_queue_item(
            &mut q,
            ToastRequest::action("a1", "Retry", Rc::new(|_, _, _| {})),
        );
        push_queue_item(&mut q, ToastRequest::status("d2", ToastTone::Done));
        push_queue_item(&mut q, ToastRequest::status("e1", ToastTone::Error));

        assert_eq!(q.len(), 3);
        let msgs: Vec<&str> = q.iter().map(|r| r.message.as_ref()).collect();
        assert_eq!(msgs, vec!["a1", "d2", "e1"]);

        push_queue_item(&mut q, ToastRequest::status("d3", ToastTone::Done));
        assert_eq!(q.len(), 3);
        let msgs: Vec<&str> = q.iter().map(|r| r.message.as_ref()).collect();
        assert_eq!(msgs, vec!["a1", "e1", "d3"]);

        // Overflowing with no Done items still protects Undo over non-undo Action/Error.
        let mut undo_q = VecDeque::new();
        push_queue_item(
            &mut undo_q,
            ToastRequest::undo("u1", "Undo", "Restored", Rc::new(|_, _, _| {})),
        );
        push_queue_item(
            &mut undo_q,
            ToastRequest::action("a2", "Open", Rc::new(|_, _, _| {})),
        );
        push_queue_item(&mut undo_q, ToastRequest::status("e2", ToastTone::Error));
        push_queue_item(&mut undo_q, ToastRequest::status("e3", ToastTone::Error));
        let undo_msgs: Vec<&str> = undo_q.iter().map(|r| r.message.as_ref()).collect();
        assert_eq!(undo_msgs, vec!["u1", "e2", "e3"]);

        let mut suspended_undo = Some(ToastRequest::undo(
            "u-saved",
            "Undo",
            "Restored",
            Rc::new(|_, _, _| {}),
        ));
        let mut suspended_progress = Some(ToastRequest::progress("working"));
        let (first, ann_first) =
            next_toast_after_exit(&mut suspended_undo, &mut undo_q, &mut suspended_progress)
                .expect("undo restored first");
        assert_eq!(first.message.as_ref(), "u-saved");
        assert!(ann_first);

        let (second, ann_second) =
            next_toast_after_exit(&mut suspended_undo, &mut undo_q, &mut suspended_progress)
                .expect("queued next");
        assert_eq!(second.message.as_ref(), "u1");
        assert!(ann_second);

        let _ = next_toast_after_exit(&mut suspended_undo, &mut undo_q, &mut suspended_progress);
        let _ = next_toast_after_exit(&mut suspended_undo, &mut undo_q, &mut suspended_progress);
        let (last, ann_last) =
            next_toast_after_exit(&mut suspended_undo, &mut undo_q, &mut suspended_progress)
                .expect("progress restored last");
        assert_eq!(last.message.as_ref(), "working");
        assert!(!ann_last);
    }

    #[test]
    fn warning_toast_mounts_in_overlay_with_extended_readable_duration() {
        let req = ToastRequest::status("Heads up", ToastTone::Warning);
        assert_eq!(req.kind, ToastKind::Status(ToastTone::Warning));
        assert!(req.duration_ms.unwrap_or_default() >= 4000.);
        assert_eq!(plan_push(None, req.kind), PushDecision::Mount);
        assert_eq!(
            plan_push(Some(ToastKind::Action { undo: true }), req.kind),
            PushDecision::Morph {
                suspend_progress: false,
                suspend_undo: true,
            }
        );
    }
}
