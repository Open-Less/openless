use crate::{
    access::{self, Accessible},
    locale::Language,
    motion::{
        self, EASE_IN, EASE_IOS_SHEET, EASE_OUT, Effect, MenuOrigin, NOTIF_CLOSE_GAP_MS,
        NOTIF_DISMISS_MS, NOTIF_DISMISS_OFFSET_X, NOTIF_ENTER_MS, NOTIF_ENTER_OFFSET,
        NOTIF_EXPAND_MS, REDUCED, Scalar, Surface,
    },
    shell::Workspace,
    widgets::*,
};
use gpui::{prelude::*, *};
use std::{
    cell::Cell,
    rc::Rc,
    time::{Instant, SystemTime},
};

pub(crate) type NotifCallback = Rc<dyn Fn(&mut Workspace, &mut Window, &mut Context<Workspace>)>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NotifKind {
    Info,
    Success,
    Warning,
    Error,
    Update,
    Security,
    Sync,
}

impl NotifKind {
    fn default_icon(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Success => "check",
            Self::Warning => "alert",
            Self::Error => "alert",
            Self::Update => "download",
            Self::Security => "shield",
            Self::Sync => "cloud",
        }
    }
}

#[derive(Clone)]
pub(crate) struct NotifAction {
    pub(crate) label: SharedString,
    pub(crate) primary: bool,
    pub(crate) danger: bool,
    pub(crate) callback: Option<NotifCallback>,
    /// Override action label when already on `Page::History`.
    /// `Some(empty)` hides the redundant action entirely.
    pub(crate) history_label: Option<SharedString>,
}

impl NotifAction {
    pub(crate) fn primary(label: impl Into<SharedString>, callback: NotifCallback) -> Self {
        Self {
            label: label.into(),
            primary: true,
            danger: false,
            callback: Some(callback),
            history_label: None,
        }
    }

    pub(crate) fn secondary(label: impl Into<SharedString>, callback: NotifCallback) -> Self {
        Self {
            label: label.into(),
            primary: false,
            danger: false,
            callback: Some(callback),
            history_label: None,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn danger(label: impl Into<SharedString>, callback: NotifCallback) -> Self {
        Self {
            label: label.into(),
            primary: true,
            danger: true,
            callback: Some(callback),
            history_label: None,
        }
    }

    pub(crate) fn in_history(mut self, label: impl Into<SharedString>) -> Self {
        self.history_label = Some(label.into());
        self
    }

    pub(crate) fn hide_in_history(mut self) -> Self {
        self.history_label = Some(SharedString::default());
        self
    }

    pub(crate) fn resolved_label(&self, in_history: bool) -> Option<SharedString> {
        if !in_history {
            return Some(self.label.clone());
        }
        match &self.history_label {
            Some(override_label) if override_label.is_empty() => None,
            Some(override_label) => Some(override_label.clone()),
            None => Some(self.label.clone()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ActionCopyStatus {
    Copied,
    Failed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ActionFeedback {
    seq: u64,
    slots: [Option<(ActionCopyStatus, u64)>; 2],
    latest: Option<usize>,
}

impl ActionFeedback {
    fn record(&mut self, action_idx: usize, ok: bool) -> Option<u64> {
        if action_idx >= self.slots.len() {
            return None;
        }
        self.seq = self.seq.wrapping_add(1).max(1);
        let seq = self.seq;
        let status = if ok {
            ActionCopyStatus::Copied
        } else {
            ActionCopyStatus::Failed
        };
        self.slots[action_idx] = Some((status, seq));
        self.latest = Some(action_idx);
        Some(seq)
    }

    fn clear(&mut self, action_idx: usize, seq: u64) -> bool {
        if action_idx >= self.slots.len() {
            return false;
        }
        if !self.slots[action_idx].is_some_and(|(_, owner)| owner == seq) {
            return false;
        }
        self.slots[action_idx] = None;
        if self.latest == Some(action_idx) {
            self.latest = self
                .slots
                .iter()
                .enumerate()
                .filter_map(|(idx, slot)| {
                    slot.and_then(|(status, slot_seq)| {
                        (status == ActionCopyStatus::Failed).then_some((slot_seq, idx))
                    })
                })
                .max_by_key(|(slot_seq, _)| *slot_seq)
                .map(|(_, idx)| idx);
        }
        true
    }

    fn status(&self, action_idx: usize) -> Option<ActionCopyStatus> {
        self.slots.get(action_idx).copied().flatten().map(|(s, _)| s)
    }

    fn active(&self) -> Option<(usize, ActionCopyStatus)> {
        let idx = self.latest?;
        self.status(idx).map(|s| (idx, s))
    }

    fn has_failure(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| matches!(slot, Some((ActionCopyStatus::Failed, _))))
    }

    fn reset(&mut self) {
        self.slots = [None; 2];
        self.latest = None;
    }
}

#[derive(Clone)]
pub(crate) struct NotificationSpec {
    pub(crate) dedup_key: Option<SharedString>,
    pub(crate) title: SharedString,
    pub(crate) body: SharedString,
    pub(crate) kind: NotifKind,
    pub(crate) icon: Option<&'static str>,
    pub(crate) actions: Vec<NotifAction>,
    /// Decision notifications (updates, sync conflicts, security/permissions) remain
    /// in the bell inbox even after being dismissed from the floating screen stack.
    pub(crate) needs_decision: bool,
    /// Explicit opt-in for truly high-risk, immediate top-right popups.
    /// Regular notices, optional actions, ordinary errors, updates, login prompts,
    /// and first-time consent invitations stay in the top-left inbox.
    pub(crate) urgent_popup: bool,
    /// Opt-in strictly for temporary recovery notifications so repeated copy
    /// actions keep the inbox open and leave the entry available until it is
    /// explicitly closed, cleared, or pruned by Core.
    pub(crate) keep_on_action: bool,
}

impl NotificationSpec {
    pub(crate) fn new(
        title: impl Into<SharedString>,
        body: impl Into<SharedString>,
        kind: NotifKind,
    ) -> Self {
        Self {
            dedup_key: None,
            title: title.into(),
            body: body.into(),
            kind,
            icon: None,
            actions: Vec::new(),
            needs_decision: false,
            urgent_popup: false,
            keep_on_action: false,
        }
    }

    pub(crate) fn key(mut self, key: impl Into<SharedString>) -> Self {
        self.dedup_key = Some(key.into());
        self
    }

    pub(crate) fn decision(mut self) -> Self {
        self.needs_decision = true;
        self
    }

    pub(crate) fn urgent(mut self) -> Self {
        self.needs_decision = true;
        self.urgent_popup = true;
        self
    }

    pub(crate) fn keep_on_action(mut self) -> Self {
        self.keep_on_action = true;
        self.needs_decision = false;
        self.urgent_popup = false;
        self
    }

    pub(crate) fn allows_screen_popup(&self) -> bool {
        !self.keep_on_action
            && self.urgent_popup
            && self.needs_decision
            && matches!(self.kind, NotifKind::Error | NotifKind::Security)
    }

    pub(crate) fn action(mut self, action: NotifAction) -> Self {
        if self.actions.len() < 2 {
            self.actions.push(action);
        }
        self
    }

    pub(crate) fn is_sticky_decision(&self) -> bool {
        self.needs_decision && !self.keep_on_action && !self.actions.is_empty()
    }
}

const MAX_INBOX_ITEMS: usize = 40;

fn evict_index(items: &[NotificationItem]) -> Option<usize> {
    if items.is_empty() {
        return None;
    }
    items
        .iter()
        .rposition(|i| !i.in_inbox)
        .or_else(|| {
            items.iter().rposition(|i| {
                !i.spec.is_sticky_decision() && !i.spec.keep_on_action && !i.on_screen
            })
        })
        .or_else(|| {
            items
                .iter()
                .rposition(|i| !i.spec.is_sticky_decision() && i.read && !i.on_screen)
        })
        .or_else(|| {
            items
                .iter()
                .rposition(|i| !i.spec.is_sticky_decision() && !i.on_screen)
        })
        .or_else(|| items.iter().rposition(|i| !i.spec.is_sticky_decision()))
        .or_else(|| items.iter().rposition(|i| !i.on_screen))
        .or(Some(items.len() - 1))
}

const INBOX_MARGIN_DP: f32 = 12.0;
const INBOX_PANEL_PAD_DP: f32 = 12.0;
// Panel padding (24dp) + worst-case 1px top/bottom border at 1x (2dp) + max header height (26dp + 8dp pb) + gap (4dp).
const INBOX_CHROME_H_DP: f32 = INBOX_PANEL_PAD_DP * 2.0 + 2.0 + 34.0 + 4.0;
// Gap before footer (4dp) + pt (6dp) + single-line 11.5dp hint (16.675dp rounded up to 18dp).
const INBOX_DECISION_HINT_H_DP: f32 = 4.0 + 6.0 + 18.0;
const INBOX_LIST_MIN_H_DP: f32 = 120.0;
const INBOX_LIST_BASE_MAX_H_DP: f32 = 410.0;
const INBOX_LIST_TALL_MAX_H_DP: f32 = 580.0;

fn inbox_scrolls_panel(list_max_h: f32) -> bool {
    list_max_h < INBOX_LIST_MIN_H_DP
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BadgeVisual {
    icon: &'static str,
    bg: Hsla,
    fg: Hsla,
}

fn badge_visual(
    p: Palette,
    kind: NotifKind,
    custom_icon: Option<&'static str>,
    read: bool,
    has_failure: bool,
) -> BadgeVisual {
    let icon = custom_icon.unwrap_or_else(|| kind.default_icon());
    if read && !has_failure {
        let (icon, fg) = match kind {
            NotifKind::Error => (icon, rgb(if p.dark { 0xd98a8f } else { 0xa64a50 }).into()),
            NotifKind::Warning | NotifKind::Security => {
                (icon, rgb(if p.dark { 0xcfa55b } else { 0x9a6324 }).into())
            }
            NotifKind::Info | NotifKind::Success | NotifKind::Update | NotifKind::Sync => {
                ("check", p.muted)
            }
        };
        return BadgeVisual { icon, bg: p.surface, fg };
    }
    let amber = Hsla::from(rgb(if p.dark { 0xfbbf24 } else { 0xd97706 }));
    let (bg, fg) = match kind {
        NotifKind::Success => (p.green.opacity(if p.dark { 0.18 } else { 0.12 }), p.green),
        NotifKind::Error => (p.red.opacity(if p.dark { 0.18 } else { 0.12 }), p.red),
        NotifKind::Warning | NotifKind::Security => {
            (amber.opacity(if p.dark { 0.18 } else { 0.14 }), amber)
        }
        NotifKind::Info | NotifKind::Update | NotifKind::Sync => (p.subtle, p.accent()),
    };
    BadgeVisual {
        icon,
        bg,
        fg,
    }
}

fn feedback_fg(p: Palette, status: ActionCopyStatus) -> Hsla {
    match status {
        ActionCopyStatus::Copied if p.dark => p.green,
        ActionCopyStatus::Copied => Hsla::from(rgb(0x357647)),
        ActionCopyStatus::Failed if p.dark => p.red,
        ActionCopyStatus::Failed => Hsla::from(rgb(0xc92d36)),
    }
}

fn highlighted_action_status(
    is_recovery: bool,
    active: Option<(usize, ActionCopyStatus)>,
    action_idx: usize,
) -> Option<ActionCopyStatus> {
    if !is_recovery {
        return None;
    }
    active.and_then(|(idx, status)| (idx == action_idx).then_some(status))
}

pub(crate) fn inbox_placement(
    vw_dp: f32,
    vh_dp: f32,
    _in_settings: bool,
    is_macos: bool,
    has_decision: bool,
) -> (f32, f32, f32, f32) {
    let margin = INBOX_MARGIN_DP;
    let top_base = crate::shell::sidebar_top_pt_dp(is_macos);
    let sidebar_w = crate::shell::SIDEBAR_WIDTH_DP;
    let beside_left = sidebar_w + 8.0;
    let available_beside = vw_dp - beside_left - margin;
    let (left_dp, top_dp, panel_w) = if available_beside >= 280.0 {
        (beside_left, top_base, available_beside.min(360.0))
    } else {
        // Narrow viewport: anchor below the 28dp sidebar bell button.
        let below_top = top_base + crate::shell::SIDEBAR_BELL_DP + 8.0;
        let width = (vw_dp - margin * 2.0).clamp(240.0, 360.0);
        (margin, below_top, width)
    };
    let panel_max_h = (vh_dp - top_dp - margin).max(0.0);
    let chrome_h = INBOX_CHROME_H_DP
        + if has_decision {
            INBOX_DECISION_HINT_H_DP
        } else {
            0.0
        };
    let available_h = (panel_max_h - chrome_h).max(0.0);
    let cap_h = (vh_dp * 0.70).clamp(INBOX_LIST_BASE_MAX_H_DP, INBOX_LIST_TALL_MAX_H_DP);
    let list_max_h = available_h.min(cap_h);
    (left_dp, top_dp, panel_w, list_max_h)
}

fn should_preserve_existing_on_dedup(
    existing: &NotificationSpec,
    incoming: &NotificationSpec,
) -> bool {
    existing.keep_on_action && !incoming.keep_on_action
}

fn push_item_preserving_recovery(
    items: &mut Vec<NotificationItem>,
    seq: &mut u64,
    spec: NotificationSpec,
    now: Instant,
) -> (u64, SharedString, bool) {
    // Deduplicate only live inbox items so logically closed cards finishing
    // their exit animation never reuse an old identity or key. Hidden sticky
    // decisions stay in the inbox and merge in place without re-popping.
    // Hard invariant: non-recovery notifications never overwrite or downgrade
    // an existing `keep_on_action` recovery card.
    let announcement = NotificationOverlay::announcement_for(&spec);
    if let Some(key) = spec.dedup_key.as_ref()
        && let Some(pos) = items.iter().position(|i| {
            i.matches_active_key(key.as_ref())
                && !should_preserve_existing_on_dedup(&i.spec, &spec)
        })
    {
        let mut existing = items.remove(pos);
        let keep_visible = existing.is_active_on_screen() && spec.allows_screen_popup();
        if existing.is_active_on_screen() && !spec.allows_screen_popup() {
            existing.begin_screen_exit(now);
        }
        existing.spec = spec;
        existing.created_at = SystemTime::now();
        if keep_visible {
            existing.entered = now;
        }
        existing.in_inbox = true;
        existing.read = false;
        existing.seen_in_open_inbox = false;
        existing.action_feedback.reset();
        let id = existing.id;
        items.insert(0, existing);
        return (id, announcement, keep_visible);
    }
    *seq = seq.wrapping_add(1).max(1);
    let id = *seq;
    let alert = spec.allows_screen_popup();
    items.insert(0, NotificationItem::new(id, spec, now));
    (id, announcement, alert)
}

fn can_mark_ordinary_read(spec: &NotificationSpec) -> bool {
    !spec.is_sticky_decision() && !spec.keep_on_action
}

fn should_show_inbox_total(panel_w: f32) -> bool {
    panel_w >= 330.0
}

fn inbox_header_summary(
    lang: Language,
    unread_count: usize,
    total_count: usize,
) -> Option<(SharedString, Option<SharedString>)> {
    if total_count == 0 {
        return None;
    }
    if unread_count == 0 {
        return Some((
            lang.t("desktop.notificationsAllRead"),
            Some(lang.fmt("desktop.notificationsTotal", &[("count", total_count.to_string())])),
        ));
    }
    let unread_label = lang.fmt(
        "desktop.notificationsUnread",
        &[("count", unread_count.to_string())],
    );
    let total_label = (total_count > unread_count)
        .then(|| lang.fmt("desktop.notificationsTotal", &[("count", total_count.to_string())]));
    Some((unread_label, total_label))
}

struct NotificationItem {
    id: u64,
    spec: NotificationSpec,
    created_at: SystemTime,
    entered: Instant,
    on_screen: bool,
    exiting_screen: Option<Instant>,
    in_inbox: bool,
    read: bool,
    seen_in_open_inbox: bool,
    action_feedback: ActionFeedback,
    height_dp: Rc<Cell<f32>>,
    offset_y: Scalar,
    scale: Scalar,
    clip_h: Scalar,
}

impl NotificationItem {
    fn new(id: u64, spec: NotificationSpec, now: Instant) -> Self {
        let on_screen = spec.allows_screen_popup();
        Self {
            id,
            spec,
            created_at: SystemTime::now(),
            entered: now,
            on_screen,
            exiting_screen: None,
            in_inbox: true,
            read: false,
            seen_in_open_inbox: false,
            action_feedback: ActionFeedback::default(),
            height_dp: Rc::new(Cell::new(0.)),
            offset_y: Scalar::at(0.),
            scale: Scalar::at(1.),
            clip_h: Scalar::at(112.),
        }
    }

    fn measured_h(&self) -> f32 {
        let h = self.height_dp.get();
        if h > 10. { h } else { 104. }
    }

    fn is_active_on_screen(&self) -> bool {
        self.in_inbox && self.on_screen && self.exiting_screen.is_none()
    }

    fn matches_active_key(&self, key: &str) -> bool {
        self.in_inbox && self.spec.dedup_key.as_ref().map(|k| k.as_ref()) == Some(key)
    }

    fn begin_screen_exit(&mut self, now: Instant) {
        if self.on_screen && self.exiting_screen.is_none() {
            self.exiting_screen = Some(now);
        }
    }

    fn remove_from_inbox(&mut self, now: Instant) {
        self.begin_screen_exit(now);
        self.in_inbox = false;
        self.spec.dedup_key = None;
        for action in &mut self.spec.actions {
            action.callback = None;
        }
        self.action_feedback.reset();
    }
}

/// Isolated top-right 344dp stacked urgent notification overlay + sidebar bell inbox popover.
pub(crate) struct NotificationOverlay {
    palette: Palette,
    lang: Language,
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    inbox_focus: FocusHandle,
    inbox_surface: Surface,
    focus_inbox_pending: bool,
    in_settings: bool,
    in_history: bool,
    seq: u64,
    items: Vec<NotificationItem>,
    stack_hovered: bool,
    stack_tapped_open: bool,
    hovered_card: Option<u64>,
    inbox_open: bool,
    live_text: SharedString,
    live_alert: bool,
}

#[derive(Clone, Copy)]
struct CardRenderContext {
    show_content: bool,
    in_inbox: bool,
    in_history: bool,
    can_close: bool,
}

impl NotificationOverlay {
    pub(crate) fn new(
        palette: Palette,
        lang: Language,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            palette,
            lang,
            workspace,
            focus: cx.focus_handle(),
            inbox_focus: cx.focus_handle(),
            inbox_surface: Surface::default(),
            focus_inbox_pending: false,
            in_settings: false,
            in_history: false,
            seq: 0,
            items: Vec::new(),
            stack_hovered: false,
            stack_tapped_open: false,
            hovered_card: None,
            inbox_open: false,
            live_text: SharedString::default(),
            live_alert: false,
        }
    }

    pub(crate) fn set_in_settings(&mut self, in_settings: bool) {
        self.in_settings = in_settings;
    }

    pub(crate) fn set_in_history(&mut self, in_history: bool, cx: &mut Context<Self>) {
        if self.in_history != in_history {
            self.in_history = in_history;
            cx.notify();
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

    pub(crate) fn set_lang(&mut self, lang: Language, cx: &mut Context<Self>) {
        if self.lang.code != lang.code {
            self.lang = lang;
            cx.notify();
        }
    }

    pub(crate) fn unread_count(&self) -> usize {
        self.items.iter().filter(|i| i.in_inbox && !i.read).count()
    }

    pub(crate) fn on_screen_count(&self) -> usize {
        self.items
            .iter()
            .filter(|i| i.is_active_on_screen())
            .count()
    }

    pub(crate) fn total_count(&self) -> usize {
        self.items.iter().filter(|i| i.in_inbox).count()
    }

    pub(crate) fn is_on_screen_by_key(&self, key: &str) -> bool {
        self.items
            .iter()
            .any(|i| i.matches_active_key(key) && i.is_active_on_screen())
    }

    pub(crate) fn title_for_key(&self, key: &str) -> Option<SharedString> {
        self.items
            .iter()
            .find(|i| i.matches_active_key(key))
            .map(|i| i.spec.title.clone())
    }

    pub(crate) fn id_for_key(&self, key: &str) -> Option<u64> {
        self.items
            .iter()
            .find(|i| i.matches_active_key(key))
            .map(|i| i.id)
    }

    pub(crate) fn is_read_by_key(&self, key: &str) -> Option<bool> {
        self.items
            .iter()
            .find(|i| i.matches_active_key(key))
            .map(|i| i.read)
    }

    pub(crate) fn action_copy_status_by_key(
        &self,
        key: &str,
        action_idx: usize,
    ) -> Option<ActionCopyStatus> {
        self.items
            .iter()
            .find(|i| i.matches_active_key(key))
            .and_then(|i| i.action_feedback.status(action_idx))
    }

    pub(crate) fn inbox_open(&self) -> bool {
        self.inbox_open
    }

    fn mark_seen_on_open(&mut self) {
        for item in &mut self.items {
            item.seen_in_open_inbox = item.in_inbox;
        }
    }

    fn mark_seen_ordinary_items_read(&mut self) -> bool {
        let mut changed = false;
        for item in &mut self.items {
            let was_seen = std::mem::take(&mut item.seen_in_open_inbox);
            if was_seen && item.in_inbox && !item.read && can_mark_ordinary_read(&item.spec) {
                item.read = true;
                changed = true;
            }
        }
        changed
    }

    fn finish_close_inbox(&mut self, cx: &mut Context<Self>) {
        self.inbox_open = false;
        self.focus_inbox_pending = false;
        if self.mark_seen_ordinary_items_read() {
            self.clear_live_if_empty();
        }
        cx.notify();
    }

    pub(crate) fn mark_item_read(&mut self, id: u64, cx: &mut Context<Self>) -> bool {
        let Some(item) = self
            .items
            .iter_mut()
            .find(|i| i.id == id && i.in_inbox && !i.read && can_mark_ordinary_read(&i.spec))
        else {
            return false;
        };
        item.read = true;
        item.seen_in_open_inbox = false;
        self.clear_live_if_empty();
        cx.notify();
        true
    }

    pub(crate) fn toggle_inbox(&mut self, cx: &mut Context<Self>) {
        if !self.inbox_open {
            self.inbox_open = true;
            self.stack_tapped_open = false;
            self.focus_inbox_pending = true;
            self.mark_seen_on_open();
            cx.notify();
        } else {
            self.finish_close_inbox(cx);
        }
    }

    pub(crate) fn close_inbox(&mut self, cx: &mut Context<Self>) -> bool {
        if self.inbox_open {
            self.finish_close_inbox(cx);
            true
        } else {
            false
        }
    }

    pub(crate) fn handle_escape(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        if self.inbox_open {
            self.finish_close_inbox(cx);
            return true;
        }
        if self.focus.is_focused(w)
            && let Some(front_id) = self
                .items
                .iter()
                .find(|i| i.is_active_on_screen())
                .map(|i| i.id)
        {
            self.dismiss_from_screen(front_id, false, cx);
            return true;
        }
        false
    }

    fn clear_stale_hover(&mut self) {
        if self
            .hovered_card
            .is_some_and(|hid| !self.items.iter().any(|i| i.id == hid && i.is_active_on_screen()))
        {
            self.hovered_card = None;
        }
    }

    fn clear_live_if_empty(&mut self) {
        if self.unread_count() == 0 && self.on_screen_count() == 0 {
            self.live_text = SharedString::default();
            self.live_alert = false;
        }
    }

    pub(crate) fn push(&mut self, spec: NotificationSpec, cx: &mut Context<Self>) -> u64 {
        let now = Instant::now();
        let (id, announcement, alert) =
            push_item_preserving_recovery(&mut self.items, &mut self.seq, spec, now);
        self.items.retain(|i| i.in_inbox || i.on_screen);
        // Cap inbox history at 40 items (preserving sticky decision & on-screen items first).
        while self.items.len() > MAX_INBOX_ITEMS {
            let Some(pos) = evict_index(&self.items) else {
                break;
            };
            self.items.remove(pos);
        }
        self.clear_stale_hover();
        self.live_text = announcement;
        self.live_alert = alert;
        cx.notify();
        id
    }

    /// Removes any notification matching `dedup_key` from both screen and inbox
    /// once the underlying condition (e.g. sync conflict or hotkey failure) is resolved.
    pub(crate) fn resolve_by_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;
        for item in &mut self.items {
            if item.matches_active_key(key) {
                item.remove_from_inbox(now);
                changed = true;
            }
        }
        let before = self.items.len();
        self.items.retain(|i| i.in_inbox || i.on_screen);
        if changed || self.items.len() != before {
            self.clear_stale_hover();
            self.clear_live_if_empty();
            cx.notify();
        }
    }

    fn announcement_for(spec: &NotificationSpec) -> SharedString {
        if spec.body.trim().is_empty() {
            spec.title.clone()
        } else {
            format!("{} —\u{00A0}{}", spec.title, spec.body).into()
        }
    }

    pub(crate) fn dismiss_from_screen(&mut self, id: u64, handled: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id && i.in_inbox) {
            if handled || !item.spec.is_sticky_decision() {
                item.remove_from_inbox(now);
            } else {
                item.begin_screen_exit(now);
            }
        }
        self.items.retain(|i| i.in_inbox || i.on_screen);
        self.clear_stale_hover();
        self.clear_live_if_empty();
        cx.notify();
    }

    pub(crate) fn prune_retained(
        &mut self,
        mut keep: impl FnMut(&str) -> bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let before = self.items.len();
        self.items.retain(|i| {
            if !i.in_inbox || !i.spec.keep_on_action {
                return true;
            }
            match i.spec.dedup_key.as_ref() {
                Some(key) => keep(key.as_ref()),
                None => true,
            }
        });
        let removed = self.items.len() != before;
        if removed {
            self.clear_stale_hover();
            self.clear_live_if_empty();
            cx.notify();
        }
        removed
    }

    pub(crate) fn set_action_copy_result(
        &mut self,
        key: &str,
        action_idx: usize,
        ok: bool,
        cx: &mut Context<Self>,
    ) -> Option<u64> {
        let seq = {
            let item = self
                .items
                .iter_mut()
                .find(|i| i.spec.keep_on_action && i.matches_active_key(key))?;
            if ok {
                item.read = true;
            }
            item.action_feedback.record(action_idx, ok)?
        };
        self.clear_live_if_empty();
        cx.notify();
        Some(seq)
    }

    pub(crate) fn clear_action_copy_feedback(
        &mut self,
        key: &str,
        action_idx: usize,
        seq: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self
            .items
            .iter_mut()
            .find(|i| i.spec.keep_on_action && i.matches_active_key(key))
        else {
            return;
        };
        if item.action_feedback.clear(action_idx, seq) {
            cx.notify();
        }
    }

    pub(crate) fn dismiss_from_inbox(&mut self, id: u64, force_remove: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id && i.in_inbox) {
            if force_remove || !item.spec.is_sticky_decision() {
                item.remove_from_inbox(now);
            } else {
                item.begin_screen_exit(now);
            }
        }
        self.items.retain(|i| i.in_inbox || i.on_screen);
        self.clear_stale_hover();
        self.clear_live_if_empty();
        cx.notify();
    }

    pub(crate) fn clear_all_screen(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        for item in &mut self.items {
            // Temporary recovery actions have no screen popup. Clearing
            // urgent alerts must not discard the only copy of a transcript.
            if !item.in_inbox || item.spec.keep_on_action {
                continue;
            }
            if !item.spec.is_sticky_decision() {
                item.remove_from_inbox(now);
            } else {
                item.begin_screen_exit(now);
            }
        }
        self.items.retain(|i| i.in_inbox || i.on_screen);
        self.stack_hovered = false;
        self.stack_tapped_open = false;
        self.hovered_card = None;
        self.clear_live_if_empty();
        cx.notify();
    }

    pub(crate) fn clear_all_inbox(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        for item in &mut self.items {
            if !item.in_inbox {
                continue;
            }
            if !item.spec.is_sticky_decision() {
                item.remove_from_inbox(now);
            } else {
                item.begin_screen_exit(now);
            }
        }
        self.items.retain(|i| i.in_inbox || i.on_screen);
        self.clear_stale_hover();
        self.clear_live_if_empty();
        cx.notify();
    }

    pub(crate) fn invoke_action(
        &mut self,
        item_id: u64,
        action_index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invoke_action_inner(item_id, action_index, false, w, cx);
    }

    pub(crate) fn invoke_screen_action(
        &mut self,
        item_id: u64,
        action_index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.invoke_action_inner(item_id, action_index, true, w, cx);
    }

    fn invoke_action_inner(
        &mut self,
        item_id: u64,
        action_index: usize,
        require_on_screen: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self
            .items
            .iter()
            .find(|i| {
                i.id == item_id
                    && i.in_inbox
                    && (!require_on_screen || i.is_active_on_screen())
            })
            .and_then(|i| {
                i.spec
                    .actions
                    .get(action_index)
                    .and_then(|a| a.callback.clone())
                    .map(|cb| (cb, i.spec.keep_on_action))
            });
        if let Some((cb, keep_on_action)) = found {
            if !keep_on_action {
                self.dismiss_from_screen(item_id, true, cx);
                if self.inbox_open {
                    self.finish_close_inbox(cx);
                }
            }
            // Defer workspace callback until after NotificationOverlay's entity lease ends,
            // so callbacks that push/resolve notifications cannot re-entrantly lease this view.
            let ws = self.workspace.clone();
            w.defer(cx, move |w, cx| {
                let _ = ws.update(cx, |ws, cx| cb(ws, w, cx));
            });
        }
    }

    fn relative_time(lang: Language, created: SystemTime) -> SharedString {
        let secs = created.elapsed().map(|d| d.as_secs()).unwrap_or(0);
        if secs < 60 {
            lang.t("desktop.justNow")
        } else if secs < 3600 {
            lang.fmt("desktop.minutesAgo", &[("count", (secs / 60).to_string())])
        } else if secs < 86_400 {
            lang.fmt(
                "desktop.hoursAgo",
                &[("count", (secs / 3600).to_string())],
            )
        } else {
            lang.fmt(
                "desktop.daysAgo",
                &[("count", (secs / 86_400).to_string())],
            )
        }
    }

    fn badge_tile(
        p: Palette,
        kind: NotifKind,
        custom_icon: Option<&'static str>,
        read: bool,
        has_failure: bool,
    ) -> Div {
        let visual = badge_visual(p, kind, custom_icon, read, has_failure);
        row()
            .size(dp(32.))
            .flex_shrink_0()
            .justify_center()
            .rounded(radius::inner(radius::CARD_SM, 12.))
            .bg(visual.bg)
            .child(icon(visual.icon, 16., visual.fg))
    }

    fn render_card_body(
        p: Palette,
        lang: Language,
        item: &NotificationItem,
        opts: CardRenderContext,
        cx: &Context<Self>,
    ) -> Div {
        let CardRenderContext {
            show_content,
            in_inbox,
            in_history,
            can_close,
        } = opts;
        let id = item.id;
        let time = Self::relative_time(lang, item.created_at);
        let (inline_time, sub_time) = if in_inbox {
            (None, Some(time))
        } else {
            (Some(time), None)
        };
        let interactive = in_inbox || item.is_active_on_screen();
        let is_read = in_inbox && item.read;
        let is_recovery = item.spec.keep_on_action;
        let has_failure = is_recovery && item.action_feedback.has_failure();
        let active_feedback = is_recovery.then(|| item.action_feedback.active()).flatten();
        let title_color = if is_read { p.secondary } else { p.ink };
        let body_color = if is_read { p.muted } else { p.secondary };
        // Order buttons so the primary action is ALWAYS last (bottom-right), per 4B.
        let mut ordered: Vec<(usize, &NotifAction, SharedString)> = item
            .spec
            .actions
            .iter()
            .enumerate()
            .filter_map(|(idx, act)| {
                let label = act.resolved_label(in_inbox && in_history)?;
                Some((idx, act, label))
            })
            .collect();
        ordered.sort_by_key(|(_, a, _)| a.primary);

        let content = col()
            .flex_1()
            .min_w_0()
            .gap(dp(4.))
            .child(
                row()
                    .w_full()
                    .items_start()
                    .gap(dp(8.))
                    .child(
                        paragraph(item.spec.title.clone(), 14., title_color)
                            .w_auto()
                            .flex_1()
                            .min_w_0()
                            .line_height(dp(20.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_clamp(3)
                            .text_ellipsis(),
                    )
                    .when(in_inbox && can_close, |d| {
                        let close_label = lang.t("common.close");
                        d.child(
                            row()
                                .id(("inbox-dismiss", id))
                                .named(close_label)
                                .flex_shrink_0()
                                .size(dp(22.))
                                .justify_center()
                                .rounded(dp(8.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(p.hover))
                                .active(move |s| s.bg(p.active))
                                .on_press(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.dismiss_from_inbox(id, true, cx);
                                }))
                                .child(icon("x", 12., p.muted)),
                        )
                    })
                    .when_some(inline_time, |d, t| {
                        d.child(p.numeric(t, 12., p.muted).flex_shrink_0())
                    }),
            )
            .when_some(sub_time, |d, t| {
                d.child(
                    row()
                        .gap(dp(6.))
                        .flex_shrink_0()
                        .child(p.numeric(t, 11.5, p.muted).flex_shrink_0())
                        .when(!is_read, |r| {
                            r.child(
                                div()
                                    .size(dp(6.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(p.accent()),
                            )
                        }),
                )
            })
            .when(!item.spec.body.is_empty(), |d| {
                d.child(
                    paragraph(item.spec.body.clone(), 13., body_color)
                        .line_height(dp(20.))
                        .line_clamp(3)
                        .text_ellipsis(),
                )
            })
            .when(!ordered.is_empty(), |d| {
                d.child(
                    row()
                        .w_full()
                        .pt(dp(6.))
                        .gap(dp(8.))
                        .flex_wrap()
                        .justify_end()
                        .children(ordered.into_iter().map(|(act_idx, act, act_label)| {
                            let btn_id: ElementId = if in_inbox {
                                ("inbox-act", id * 4 + act_idx as u64).into()
                            } else {
                                ("notif-act", id * 4 + act_idx as u64).into()
                            };
                            let status =
                                highlighted_action_status(is_recovery, active_feedback, act_idx);
                            let btn = if act.danger {
                                p.solid(btn_id, p.red)
                                    .named(act_label.clone())
                                    .px(dp(12.))
                                    .h(dp(32.))
                                    .rounded(radius::inner(radius::CARD_SM, 12.))
                                    .when(is_recovery, |b| {
                                        let border = status
                                            .map(|st| feedback_fg(p, st))
                                            .unwrap_or_else(transparent_black);
                                        b.border_1().border_color(border)
                                    })
                                    .child(act_label.clone())
                            } else if act.primary {
                                p.primary(btn_id, act_label.clone())
                                    .h(dp(32.))
                                    .px(dp(12.))
                                    .rounded(radius::inner(radius::CARD_SM, 12.))
                                    .when(is_recovery, |b| {
                                        let border = status
                                            .map(|st| feedback_fg(p, st))
                                            .unwrap_or_else(transparent_black);
                                        b.border_1().border_color(border)
                                    })
                            } else {
                                let base = p
                                    .button(btn_id, act_label.clone())
                                    .h(dp(32.))
                                    .px(dp(12.))
                                    .rounded(radius::inner(radius::CARD_SM, 12.))
                                    .bg(p.bg)
                                    .border_1()
                                    .border_color(p.line_strong());
                                match status {
                                    Some(st @ ActionCopyStatus::Copied) => base
                                        .bg(p.green.opacity(if p.dark { 0.14 } else { 0.08 }))
                                        .border_color(feedback_fg(p, st)),
                                    Some(st @ ActionCopyStatus::Failed) => base
                                        .bg(p.red.opacity(if p.dark { 0.14 } else { 0.08 }))
                                        .border_color(feedback_fg(p, st)),
                                    None => base,
                                }
                            };
                            if interactive && act.callback.is_some() {
                                btn.on_press(cx.listener(move |s, _, w, cx| {
                                    cx.stop_propagation();
                                    if in_inbox {
                                        s.invoke_action(id, act_idx, w, cx);
                                    } else {
                                        s.invoke_screen_action(id, act_idx, w, cx);
                                    }
                                }))
                            } else {
                                btn.cursor_default()
                            }
                        })),
                )
            })
            .when(is_recovery, |d| {
                let feedback = active_feedback
                    .and_then(|(idx, status)| item.spec.actions.get(idx).map(|act| (act, status)));
                d.child(
                    row()
                        .h(dp(18.))
                        .w_full()
                        .min_w_0()
                        .gap(dp(4.))
                        .justify_end()
                        .when_some(feedback, |r, (act, status)| {
                            let (glyph, key) = match status {
                                ActionCopyStatus::Copied => ("check", "common.copied"),
                                ActionCopyStatus::Failed => {
                                    ("x", "insertFallbackCard.copyFailed")
                                }
                            };
                            let color = feedback_fg(p, status);
                            let text = SharedString::from(format!("{} · {}", act.label, lang.t(key)));
                            r.child(icon(glyph, 12., color))
                                .child(p.truncated(text, 11.5, FontWeight::NORMAL, color))
                        }),
                )
            });

        row()
            .w_full()
            .items_start()
            .gap(dp(12.))
            .opacity(if show_content { 1. } else { 0. })
            .child(Self::badge_tile(
                p,
                item.spec.kind,
                item.spec.icon,
                is_read,
                has_failure,
            ))
            .child(content)
    }

    fn render_inbox_popover(&self, w: &Window, cx: &Context<Self>) -> Stateful<Div> {
        let p = self.palette;
        let rem = f32::from(w.rem_size()).max(1.);
        let viewport = w.viewport_size();
        let vw_dp = f32::from(viewport.width) * 16. / rem;
        let vh_dp = f32::from(viewport.height) * 16. / rem;
        let inbox_items: Vec<&NotificationItem> =
            self.items.iter().filter(|i| i.in_inbox).collect();
        let has_decision = inbox_items.iter().any(|i| i.spec.is_sticky_decision());
        let has_clearable = inbox_items.iter().any(|i| !i.spec.is_sticky_decision());
        let (left_dp, top_dp, panel_w, list_max_h) = inbox_placement(
            vw_dp,
            vh_dp,
            self.in_settings,
            cfg!(target_os = "macos"),
            has_decision,
        );
        let panel_max_h = (vh_dp - top_dp - INBOX_MARGIN_DP).max(0.0);
        let scroll_panel = inbox_scrolls_panel(list_max_h);
        let border_col = if p.dark { p.line_strong() } else { p.line };

        let unread_count = inbox_items.iter().filter(|i| !i.read).count();
        let total_count = inbox_items.len();
        let show_total = should_show_inbox_total(panel_w);
        let count_summary = inbox_header_summary(self.lang, unread_count, total_count);
        let header = row()
            .w_full()
            .min_w_0()
            .gap(dp(8.))
            .px(dp(4.))
            .pb(dp(8.))
            .justify_between()
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .gap(dp(6.))
                    .child(p.truncated(
                        self.lang.t("desktop.notifications"),
                        15.,
                        FontWeight::SEMIBOLD,
                        p.ink,
                    ))
                    .when_some(count_summary, |d, (primary, secondary)| {
                        d.child(
                            p.badge(primary)
                                .min_w_0()
                                .truncate()
                                .bg(if unread_count > 0 {
                                    p.accent().opacity(if p.dark { 0.2 } else { 0.12 })
                                } else {
                                    p.surface
                                })
                                .text_color(if unread_count > 0 {
                                    p.accent()
                                } else {
                                    p.muted
                                }),
                        )
                        .when_some(secondary.filter(|_| show_total), |d, total_label| {
                            d.child(
                                label(total_label, 11.5, p.muted)
                                    .whitespace_nowrap()
                                    .flex_shrink_0(),
                            )
                        })
                    }),
            )
            .when(has_clearable, |d| {
                d.child(
                    row()
                        .id("inbox-clear-all")
                        .named(self.lang.t("desktop.notificationsClearAll"))
                        .whitespace_nowrap()
                        .flex_shrink_0()
                        .h(dp(26.))
                        .px(dp(8.))
                        .rounded(radius::sm())
                        .cursor_pointer()
                        .text_size(dp(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.accent())
                        .hover(move |s| s.bg(p.subtle))
                        .active(move |s| s.bg(p.active).text_color(p.ink))
                        .on_press(cx.listener(|s, _, _, cx| {
                            cx.stop_propagation();
                            s.clear_all_inbox(cx);
                        }))
                        .child(self.lang.t("desktop.notificationsClearAll")),
                )
            });

        let list = if inbox_items.is_empty() {
            let empty_body = col()
                .w_full()
                .flex_shrink_0()
                .py(dp(36.))
                .items_center()
                .gap(dp(8.))
                .child(
                    row()
                        .size(dp(36.))
                        .justify_center()
                        .rounded(radius::md())
                        .bg(p.surface)
                        .child(icon("bell", 18., p.muted)),
                )
                .child(label(
                    self.lang.t("desktop.notificationsEmpty"),
                    13.,
                    p.muted,
                ));
            if scroll_panel {
                empty_body.into_any_element()
            } else {
                col()
                    .id("inbox-empty")
                    .w_full()
                    .max_h(dp(list_max_h))
                    .overflow_y_scroll()
                    .child(empty_body)
                    .into_any_element()
            }
        } else {
            col()
                .id("inbox-list")
                .w_full()
                .when(!scroll_panel, |d| {
                    d.max_h(dp(list_max_h)).overflow_y_scroll()
                })
                .gap(dp(8.))
                .children(inbox_items.into_iter().map(|item| {
                    let item_id = item.id;
                    let can_close = !item.spec.is_sticky_decision();
                    let can_read_on_click = !item.read && can_mark_ordinary_read(&item.spec);
                    let card_bg = if item.read { p.bg } else { p.card };
                    let card_border = if item.read {
                        p.line.opacity(if p.dark { 0.72 } else { 0.65 })
                    } else {
                        border_col
                    };
                    div()
                        .id(("inbox-item", item_id))
                        .w_full()
                        .flex_shrink_0()
                        .p(dp(12.))
                        .rounded(radius::inner(radius::CARD_SM, 8.))
                        .bg(card_bg)
                        .border_1()
                        .border_color(card_border)
                        .when(can_read_on_click, |d| {
                            d.cursor_pointer()
                                .hover(move |s| s.bg(p.hover))
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.mark_item_read(item_id, cx);
                                }))
                        })
                        .child(Self::render_card_body(
                            p,
                            self.lang,
                            item,
                            CardRenderContext {
                                show_content: true,
                                in_inbox: true,
                                in_history: self.in_history,
                                can_close,
                            },
                            cx,
                        ))
                }))
                .into_any_element()
        };

        let decision_hint = has_decision.then(|| {
            div().pt(dp(6.)).px(dp(4.)).child(label(
                self.lang.t("desktop.notificationsClearHint"),
                11.5,
                p.muted,
            ))
        });

        let panel_base = col()
            .id("notification-inbox-popover")
            .occlude()
            .track_focus(&self.inbox_focus)
            .absolute()
            .top(dp(top_dp))
            .left(dp(left_dp))
            .w(dp(panel_w))
            .max_h(dp(panel_max_h))
            .rounded(radius::card_sm())
            .bg(p.bg)
            .border_1()
            .border_color(border_col)
            .shadow(notif_front_shadows(p.dark))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key.as_str() == "escape" && s.handle_escape(w, cx) {
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());

        let panel = if scroll_panel {
            // Ultra-short views scroll the entire popover once so header, actions, empty state, and hint stay reachable.
            let inner_max_h = (panel_max_h - 2.0 * 16.0 / rem).max(0.0);
            panel_base.overflow_hidden().child(
                col()
                    .id("inbox-scroll")
                    .w_full()
                    .max_h(dp(inner_max_h))
                    .overflow_y_scroll()
                    .child(
                        col()
                            .w_full()
                            .flex_shrink_0()
                            .p(dp(INBOX_PANEL_PAD_DP))
                            .gap(dp(4.))
                            .child(header)
                            .child(list)
                            .when_some(decision_hint, |d, hint| d.child(hint)),
                    ),
            )
        } else {
            panel_base
                .p(dp(INBOX_PANEL_PAD_DP))
                .gap(dp(4.))
                .child(header)
                .child(list)
                .when_some(decision_hint, |d, hint| d.child(hint))
        };

        let animated_panel =
            self.inbox_surface
                .show((), Effect::Menu(MenuOrigin::TopLeft), panel, w);

        div()
            .id("inbox-scrim")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.finish_close_inbox(cx);
                }),
            )
            .child(animated_panel)
    }
}

fn notif_front_shadows(dark: bool) -> Vec<BoxShadow> {
    if dark {
        vec![
            BoxShadow {
                color: Hsla::from(rgb(0x000000)).opacity(0.46),
                offset: point(px(0.), px(16.)),
                blur_radius: px(36.),
                spread_radius: px(0.),
            },
            BoxShadow {
                color: Hsla::from(rgb(0x000000)).opacity(0.28),
                offset: point(px(0.), px(4.)),
                blur_radius: px(10.),
                spread_radius: px(0.),
            },
        ]
    } else {
        vec![
            BoxShadow {
                color: Hsla::from(rgb(0x09090b)).opacity(0.10),
                offset: point(px(0.), px(16.)),
                blur_radius: px(36.),
                spread_radius: px(0.),
            },
            BoxShadow {
                color: Hsla::from(rgb(0x09090b)).opacity(0.05),
                offset: point(px(0.), px(3.)),
                blur_radius: px(10.),
                spread_radius: px(0.),
            },
        ]
    }
}

fn notif_list_shadows(dark: bool) -> Vec<BoxShadow> {
    if dark {
        vec![BoxShadow {
            color: Hsla::from(rgb(0x000000)).opacity(0.24),
            offset: point(px(0.), px(4.)),
            blur_radius: px(12.),
            spread_radius: px(0.),
        }]
    } else {
        vec![BoxShadow {
            color: Hsla::from(rgb(0x09090b)).opacity(0.05),
            offset: point(px(0.), px(3.)),
            blur_radius: px(10.),
            spread_radius: px(0.),
        }]
    }
}

impl Render for NotificationOverlay {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let cfg = motion::config();
        let reduced = crate::capsule::reduced_motion();
        let disabled = crate::capsule::transitions_disabled();

        // Complete finished screen dismissals.
        let dismiss_dur = if disabled {
            0.
        } else if reduced {
            cfg.scale_ms(REDUCED)
        } else {
            cfg.scale_ms(NOTIF_DISMISS_MS)
        };
        let mut any_dropped = false;
        for item in &mut self.items {
            if let Some(ex) = item.exiting_screen
                && now.duration_since(ex).as_secs_f32() * 1000. >= dismiss_dur
            {
                item.on_screen = false;
                item.exiting_screen = None;
                any_dropped = true;
            }
        }
        if any_dropped {
            self.items.retain(|i| i.in_inbox || i.on_screen);
            self.clear_stale_hover();
            if !self.items.iter().any(|i| i.on_screen) {
                self.stack_hovered = false;
                self.stack_tapped_open = false;
                self.hovered_card = None;
            }
            self.clear_live_if_empty();
        }

        if self.inbox_open && std::mem::take(&mut self.focus_inbox_pending) {
            w.focus(&self.inbox_focus);
        }

        let live_node = access::live_region(
            "notification-live-region",
            self.live_text.clone(),
            self.live_alert,
        );

        let visible_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.on_screen)
            .map(|(idx, _)| idx)
            .collect();

        let inbox_layer: Option<AnyElement> = if self.inbox_open {
            Some(self.render_inbox_popover(w, cx).into_any_element())
        } else {
            self.inbox_surface.hide(w)
        };

        if visible_indices.is_empty() {
            return div()
                .absolute()
                .inset_0()
                .child(live_node)
                .children(inbox_layer);
        }

        let p = self.palette;
        let rem = f32::from(w.rem_size()).max(1.);
        let vw_dp = f32::from(w.viewport_size().width) * 16. / rem;
        let stack_w = 352.0_f32.min((vw_dp - 32.0).max(240.0));
        let card_w = (stack_w - 8.0).max(232.0);
        let expanded = (self.stack_hovered || self.stack_tapped_open) && !self.inbox_open;

        // Determine active (non-exiting) slots so exiting cards slide out cleanly
        // while remaining cards close the gap in 400ms.
        let mut active_slot = 0usize;
        let mut front_h = 104.0_f32;
        for &idx in &visible_indices {
            let item = &self.items[idx];
            if item.exiting_screen.is_none() {
                if active_slot == 0 {
                    front_h = item.measured_h();
                }
                active_slot += 1;
            }
        }

        // Precompute enter progress of the newest active card so the card behind it
        // keeps showing its content while the new card is still sliding over it.
        let newest_entering = visible_indices
            .iter()
            .find_map(|&idx| {
                let item = &self.items[idx];
                if item.exiting_screen.is_none() {
                    let dur = cfg.scale_ms(if reduced { REDUCED } else { NOTIF_ENTER_MS });
                    let t = (now.duration_since(item.entered).as_secs_f32() * 1000. / dur.max(1.))
                        .clamp(0., 1.);
                    Some(t < 0.72)
                } else {
                    None
                }
            })
            .unwrap_or(false);

        let mut need_frame = false;
        let mut expanded_y = 0.0_f32;
        let mut active_rank = 0usize;
        let mut rendered_cards: Vec<(usize, AnyElement)> = Vec::new();
        let mut max_stack_bottom = 0.0_f32;
        let border_col = if p.dark { p.line_strong() } else { p.line };
        let close_label = self.lang.t("common.close");

        for &idx in &visible_indices {
            let item = &mut self.items[idx];
            let id = item.id;
            let is_exiting = item.exiting_screen.is_some();
            let slot = active_rank;
            if !is_exiting {
                active_rank += 1;
            }

            // Stacked view shows at most 3 cards; expanded shows all on-screen cards.
            if !expanded && !is_exiting && slot >= 3 {
                continue;
            }

            let own_h = item.measured_h();
            let (target_y, target_scale, target_clip_h) = if expanded {
                let y = expanded_y;
                if !is_exiting {
                    expanded_y += own_h + 8.;
                }
                (y, 1.0, own_h)
            } else {
                let rank = slot.min(2) as f32;
                let y = rank * 12.;
                let sc = match slot {
                    0 => 1.0,
                    1 => 0.95,
                    _ => 0.90,
                };
                (y, sc, front_h)
            };

            let move_dur = if expanded {
                NOTIF_EXPAND_MS
            } else {
                NOTIF_CLOSE_GAP_MS
            };
            let current_y = item.offset_y.value(target_y, move_dur, EASE_IOS_SHEET, w);
            let current_scale = item.scale.value(target_scale, NOTIF_EXPAND_MS, EASE_IOS_SHEET, w);
            let current_clip = item.clip_h.value(target_clip_h, NOTIF_EXPAND_MS, EASE_IOS_SHEET, w);
            max_stack_bottom = max_stack_bottom.max(current_y + current_clip);

            // Enter & exit offsets/alphas
            let (enter_dy, enter_alpha) = if disabled {
                (0., 1.)
            } else {
                let dur = cfg.scale_ms(if reduced { REDUCED } else { NOTIF_ENTER_MS });
                let t = (now.duration_since(item.entered).as_secs_f32() * 1000. / dur.max(1.))
                    .clamp(0., 1.);
                if t < 1. {
                    need_frame = true;
                }
                if reduced {
                    (0., EASE_OUT.at(t))
                } else {
                    let m = EASE_IOS_SHEET.at(t);
                    let alpha = EASE_OUT.at((t / 0.55).min(1.));
                    (-NOTIF_ENTER_OFFSET * (1. - m), alpha)
                }
            };

            let (exit_dx, exit_alpha) = if let Some(ex) = item.exiting_screen {
                if disabled {
                    (0., 0.)
                } else {
                    let dur = cfg.scale_ms(if reduced { REDUCED } else { NOTIF_DISMISS_MS });
                    let t =
                        (now.duration_since(ex).as_secs_f32() * 1000. / dur.max(1.)).clamp(0., 1.);
                    if t < 1. {
                        need_frame = true;
                    }
                    let eased = EASE_IN.at(t);
                    let dx = if reduced {
                        0.
                    } else {
                        NOTIF_DISMISS_OFFSET_X * eased
                    };
                    (dx, (1. - eased).clamp(0., 1.))
                }
            } else {
                (0., 1.)
            };

            let show_content = expanded || slot == 0 || (slot == 1 && newest_entering);
            let is_front_stacked = !expanded && slot == 0;
            let shadows = if is_front_stacked {
                notif_front_shadows(p.dark)
            } else {
                notif_list_shadows(p.dark)
            };

            let height_cell = item.height_dp.clone();
            let card_hovered = self.hovered_card == Some(id) && !is_exiting;
            let body = Self::render_card_body(
                p,
                self.lang,
                item,
                CardRenderContext {
                    show_content,
                    in_inbox: false,
                    in_history: false,
                    can_close: false,
                },
                cx,
            );

            let card_inner = div()
                .w(dp(card_w))
                .p(dp(12.))
                .on_children_prepainted(move |bounds, w, _| {
                    if let Some(child) = bounds.first() {
                        let h_dp = f32::from(child.size.height) * 16. / rem + 24.;
                        let prev = height_cell.get();
                        if (h_dp - prev).abs() > 0.5 {
                            height_cell.set(h_dp);
                            w.request_animation_frame();
                        }
                    }
                })
                .child(body);

            let card_surface = div()
                .id(("notif-card", id))
                .when(!is_exiting, |d| d.occlude())
                .relative()
                .w(dp(card_w))
                .when(!expanded, |d| d.h(dp(current_clip)).overflow_hidden())
                .rounded(radius::card_sm())
                .bg(p.bg)
                .border_1()
                .border_color(border_col)
                .shadow(shadows)
                .when(!is_exiting, |d| {
                    d.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, _, _, cx| {
                            cx.stop_propagation();
                            // Touch / tap fallback to spread stack when not hovered
                            if !s.stack_hovered
                                && !s.stack_tapped_open
                                && s.on_screen_count() > 1
                            {
                                s.stack_tapped_open = true;
                                cx.notify();
                            }
                        }),
                    )
                })
                .child(card_inner);

            // macOS-style 24dp close button pinned to top-left corner on card hover
            let close_btn = (card_hovered && (expanded || slot == 0)).then(|| {
                row()
                    .id(("notif-close", id))
                    .named(close_label.clone())
                    .absolute()
                    .top_0()
                    .left_0()
                    .size(dp(24.))
                    .justify_center()
                    .rounded(dp(10.))
                    .bg(p.bg)
                    .border_1()
                    .border_color(border_col)
                    .shadow(notif_list_shadows(p.dark))
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover))
                    .active(move |s| s.bg(p.active))
                    .on_press(cx.listener(move |s, _, _, cx| {
                        cx.stop_propagation();
                        s.dismiss_from_screen(id, false, cx);
                    }))
                    .child(icon("x", 12., p.secondary))
            });

            let wrapped = div()
                .id(("notif-wrap", id))
                .absolute()
                .top(dp(current_y - 6.))
                .right_0()
                .pt(dp(6.))
                .pl(dp(6.))
                .when(!is_exiting, |d| {
                    d.on_hover(cx.listener(move |s, hovered, _, cx| {
                        if *hovered {
                            if s.hovered_card != Some(id) {
                                s.hovered_card = Some(id);
                                cx.notify();
                            }
                        } else if s.hovered_card == Some(id) {
                            s.hovered_card = None;
                            cx.notify();
                        }
                    }))
                })
                .child(card_surface)
                .children(close_btn);

            let projected = motion::project(
                wrapped,
                current_scale,
                point(
                    dp(exit_dx).to_pixels(w.rem_size()),
                    dp(enter_dy).to_pixels(w.rem_size()),
                ),
                (enter_alpha * exit_alpha).clamp(0., 1.),
                true,
            );
            rendered_cards.push((slot, projected));
        }

        if need_frame {
            w.request_animation_frame();
        }

        // Paint back-to-front so slot 0 (newest) is always rendered on top of older cards.
        rendered_cards.sort_by_key(|a| std::cmp::Reverse(a.0));

        let show_clear_all = expanded && active_rank > 0;
        let container_h = if show_clear_all {
            expanded_y + 36.
        } else {
            max_stack_bottom + 12.
        };
        let top_dp = if cfg!(target_os = "macos") { 39. } else { 12. };

        let stack = div()
            .id("notification-stack")
            .track_focus(&self.focus)
            .absolute()
            .top(dp(top_dp))
            .right(dp(16.))
            .w(dp(stack_w))
            .h(dp(container_h.max(40.)))
            .pl(dp(8.))
            .on_hover(cx.listener(|s, hovered, _, cx| {
                if s.stack_hovered != *hovered {
                    s.stack_hovered = *hovered;
                    if !*hovered {
                        s.stack_tapped_open = false;
                        s.hovered_card = None;
                    }
                    cx.notify();
                }
            }))
            .on_key_down(cx.listener(|s, event: &KeyDownEvent, w, cx| {
                if event.keystroke.key.as_str() == "escape" && s.handle_escape(w, cx) {
                    cx.stop_propagation();
                }
            }))
            .children(rendered_cards.into_iter().map(|(_, el)| el))
            .when(show_clear_all, |d| {
                d.child(
                    row()
                        .absolute()
                        .top(dp(expanded_y))
                        .right_0()
                        .child(
                            row()
                                .id("notif-clear-all")
                                .named(self.lang.t("desktop.notificationsClearAll"))
                                .occlude()
                                .whitespace_nowrap()
                                .flex_shrink_0()
                                .h(dp(30.))
                                .px(dp(12.))
                                .justify_center()
                                .rounded(radius::inner(radius::CARD_SM, 12.))
                                .bg(p.bg)
                                .border_1()
                                .border_color(border_col)
                                .shadow(notif_list_shadows(p.dark))
                                .cursor_pointer()
                                .text_size(dp(12.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.secondary)
                                .hover(move |s| s.bg(p.hover).text_color(p.ink))
                                .active(move |s| s.bg(p.active).text_color(p.ink))
                                .on_press(cx.listener(|s, _, _, cx| {
                                    cx.stop_propagation();
                                    s.clear_all_screen(cx);
                                }))
                                .child(self.lang.t("desktop.notificationsClearAll")),
                        ),
                )
            });

        div()
            .absolute()
            .inset_0()
            .child(live_node)
            .child(stack)
            .children(inbox_layer)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ActionCopyStatus, ActionFeedback, INBOX_CHROME_H_DP, INBOX_DECISION_HINT_H_DP,
        INBOX_LIST_MIN_H_DP, INBOX_MARGIN_DP, NotifAction, NotifCallback, NotifKind,
        NotificationItem, NotificationSpec, badge_visual, evict_index, feedback_fg,
        highlighted_action_status, inbox_placement, inbox_scrolls_panel,
    };
    use crate::widgets::{Palette, contrast_ratio};
    use std::{rc::Rc, sync::Arc, time::Instant};

    #[test]
    fn decision_notification_spec_limits_actions_to_two_and_sets_flags() {
        let cb: NotifCallback = Rc::new(|_, _, _| {});
        let spec = NotificationSpec::new("Sync conflict", "Review changes", NotifKind::Sync)
            .key("cloud-sync-conflict")
            .decision()
            .action(NotifAction::secondary("Later", cb.clone()))
            .action(NotifAction::primary("Review", cb.clone()))
            .action(NotifAction::secondary("Ignored third", cb));

        assert_eq!(
            spec.dedup_key.as_ref().map(|k| k.as_ref()),
            Some("cloud-sync-conflict")
        );
        assert!(spec.needs_decision);
        assert!(!spec.urgent_popup);
        assert!(!spec.allows_screen_popup());
        assert!(spec.is_sticky_decision());
        assert_eq!(spec.actions.len(), 2);
        assert_eq!(NotifKind::Security.default_icon(), "shield");

        // Actionless decision notices remain dismissible and stay in inbox only.
        let actionless = NotificationSpec::new("Notice", "Transient warning", NotifKind::Warning)
            .decision();
        assert!(actionless.needs_decision);
        assert!(!actionless.allows_screen_popup());
        assert!(!actionless.is_sticky_decision());
    }

    #[test]
    fn popup_eligibility_requires_explicit_urgent_high_risk_kind() {
        for kind in [
            NotifKind::Info,
            NotifKind::Success,
            NotifKind::Warning,
            NotifKind::Error,
            NotifKind::Update,
            NotifKind::Security,
            NotifKind::Sync,
        ] {
            assert!(!NotificationSpec::new("t", "b", kind).allows_screen_popup());
            assert!(
                !NotificationSpec::new("t", "b", kind)
                    .decision()
                    .allows_screen_popup()
            );
        }

        // Ordinary / optional / update / sync notices never pop even if `.urgent()` is misused.
        for kind in [
            NotifKind::Info,
            NotifKind::Success,
            NotifKind::Warning,
            NotifKind::Update,
            NotifKind::Sync,
        ] {
            assert!(
                !NotificationSpec::new("t", "b", kind)
                    .urgent()
                    .allows_screen_popup()
            );
        }

        // Only explicit `.urgent()` high-risk Error or Security notices may pop top-right.
        assert!(
            NotificationSpec::new("Fatal", "Core stopped", NotifKind::Error)
                .urgent()
                .allows_screen_popup()
        );
        assert!(
            NotificationSpec::new("Critical", "Key revoked", NotifKind::Security)
                .urgent()
                .allows_screen_popup()
        );
    }

    #[test]
    fn inbox_placement_avoids_settings_sidebar_traffic_lights_and_narrow_viewports() {
        let (mac_bell_x, mac_bell_y) = crate::shell::sidebar_bell_origin_dp(true);
        let (_, other_bell_y) = crate::shell::sidebar_bell_origin_dp(false);
        let badge_right =
            mac_bell_x + crate::shell::SIDEBAR_BELL_DP - crate::shell::SIDEBAR_BELL_BADGE_RIGHT_DP;
        let ring_right = mac_bell_x + crate::shell::SIDEBAR_BELL_DP + 3.;

        let (left_main, top_main, w_main, h_main) =
            inbox_placement(1440., 900., false, true, false);
        assert_eq!(left_main, crate::shell::SIDEBAR_WIDTH_DP + 8.);
        assert_eq!(left_main, 234.);
        assert_eq!(top_main, mac_bell_y);
        assert_eq!(w_main, 360.);
        assert_eq!(h_main, 580.);
        assert!(left_main > badge_right);
        assert!(left_main > ring_right);

        // Settings sidebar shares the same fixed 226dp width and right-side bell anchor.
        let (left_set, top_set, w_set, _) = inbox_placement(1440., 900., true, true, true);
        assert_eq!(left_set, left_main);
        assert_eq!(top_set, top_main);
        assert_eq!(w_set, 360.);

        // Non-macOS has no traffic lights, stays below top margin and aligned to settings bell.
        let (left_win, top_win, _, _) = inbox_placement(1200., 800., true, false, false);
        assert_eq!(left_win, 234.);
        assert_eq!(top_win, other_bell_y);

        // Narrow window drops below the 28dp bell button and open ring without covering clicks.
        let (left_narrow, top_narrow, w_narrow, h_narrow) =
            inbox_placement(480., 520., false, true, false);
        assert_eq!(left_narrow, 12.);
        assert_eq!(top_narrow, 80.);
        assert!(top_narrow > mac_bell_y + crate::shell::SIDEBAR_BELL_DP + 3.);
        assert_eq!(w_narrow, 360.);
        assert!(h_narrow <= 520. - top_narrow - 12.);

        let (left_tiny, top_tiny, w_tiny, _) = inbox_placement(360., 520., true, false, true);
        assert_eq!(left_tiny, 12.);
        assert_eq!(top_tiny, 52.);
        assert!(top_tiny > other_bell_y + crate::shell::SIDEBAR_BELL_DP + 3.);
        assert_eq!(w_tiny, 336.);
    }

    #[test]
    fn inbox_placement_scales_modestly_for_tall_and_mid_viewports() {
        let (_, top_850, _, h_850) = inbox_placement(1240., 850., false, false, false);
        assert_eq!(h_850, 580.);
        assert!(!inbox_scrolls_panel(h_850));
        assert!(top_850 + INBOX_CHROME_H_DP + h_850 <= 850. - INBOX_MARGIN_DP);

        let (_, top_850_dec, _, h_850_dec) = inbox_placement(1240., 850., false, false, true);
        assert_eq!(h_850_dec, 580.);
        assert!(!inbox_scrolls_panel(h_850_dec));
        assert!(
            top_850_dec + INBOX_CHROME_H_DP + INBOX_DECISION_HINT_H_DP + h_850_dec
                <= 850. - INBOX_MARGIN_DP
        );

        let (_, top_800, _, h_800) = inbox_placement(1200., 800., false, false, false);
        assert_eq!(h_800, 560.);
        assert!(!inbox_scrolls_panel(h_800));
        assert!(top_800 + INBOX_CHROME_H_DP + h_800 <= 800. - INBOX_MARGIN_DP);

        let (_, top_720, _, h_720) = inbox_placement(1280., 720., false, false, false);
        assert_eq!(h_720, 504.);
        assert!(!inbox_scrolls_panel(h_720));
        assert!(top_720 + INBOX_CHROME_H_DP + h_720 <= 720. - INBOX_MARGIN_DP);

        for vh_dp in [200., 213.] {
            for vw_dp in [360., 800.] {
                for is_macos in [false, true] {
                    for has_decision in [false, true] {
                        let (_, top_dp, _, list_h) =
                            inbox_placement(vw_dp, vh_dp, false, is_macos, has_decision);
                        let chrome_h = INBOX_CHROME_H_DP
                            + if has_decision {
                                INBOX_DECISION_HINT_H_DP
                            } else {
                                0.
                            };
                        let expected_h = (vh_dp - top_dp - INBOX_MARGIN_DP - chrome_h).max(0.);
                        assert_eq!(list_h, expected_h);
                        assert!(top_dp + chrome_h + list_h <= vh_dp - INBOX_MARGIN_DP);
                        assert_eq!(
                            inbox_scrolls_panel(list_h),
                            expected_h < INBOX_LIST_MIN_H_DP
                        );
                    }
                }
            }
        }

        // Ultra-short viewport clamps list height to 0 and falls back to panel scrolling.
        let (_, top_tiny_h, _, h_tiny_h) = inbox_placement(360., 150., false, true, true);
        assert_eq!(top_tiny_h, 80.);
        assert_eq!(h_tiny_h, 0.);
        assert!(inbox_scrolls_panel(h_tiny_h));
    }

    #[test]
    fn read_risk_notifications_keep_subdued_semantic_icon_instead_of_check() {
        for dark in [false, true] {
            let p = Palette::new(dark);

            let read_error = badge_visual(p, NotifKind::Error, None, true, false);
            assert_eq!(read_error.icon, "alert");
            assert_eq!(read_error.bg, p.surface);
            assert_ne!(read_error.fg, p.red);
            assert_ne!(read_error.fg, p.muted);

            let read_warning = badge_visual(p, NotifKind::Warning, None, true, false);
            assert_eq!(read_warning.icon, "alert");
            assert_eq!(read_warning.bg, p.surface);
            assert_ne!(read_warning.fg, p.muted);

            let read_security = badge_visual(p, NotifKind::Security, None, true, false);
            assert_eq!(read_security.icon, "shield");
            assert_eq!(read_security.bg, p.surface);
            assert_ne!(read_security.fg, p.muted);

            let failed_error = badge_visual(p, NotifKind::Error, None, true, true);
            assert_eq!(failed_error.icon, "alert");
            assert_eq!(failed_error.fg, p.red);
            assert_ne!(failed_error.bg, p.surface);

            for kind in [NotifKind::Info, NotifKind::Success] {
                let benign = badge_visual(p, kind, None, true, false);
                assert_eq!(benign.icon, "check");
                assert_eq!(benign.bg, p.surface);
                assert_eq!(benign.fg, p.muted);
            }
        }
    }

    #[test]
    fn only_latest_recovery_action_is_highlighted_and_feedback_colors_pass_aa() {
        let mut fb = ActionFeedback::default();
        let _ok1 = fb.record(1, true).expect("slot 1 copy");
        assert_eq!(
            highlighted_action_status(true, fb.active(), 0),
            None
        );
        assert_eq!(
            highlighted_action_status(true, fb.active(), 1),
            Some(ActionCopyStatus::Copied)
        );

        let _ok0 = fb.record(0, true).expect("slot 0 copy");
        assert_eq!(
            highlighted_action_status(true, fb.active(), 0),
            Some(ActionCopyStatus::Copied)
        );
        assert_eq!(highlighted_action_status(true, fb.active(), 1), None);
        assert_eq!(fb.status(1), Some(ActionCopyStatus::Copied));

        let _fail0 = fb.record(0, false).expect("slot 0 failure");
        let ok1_retry = fb.record(1, true).expect("slot 1 retry");
        assert_eq!(highlighted_action_status(true, fb.active(), 0), None);
        assert_eq!(
            highlighted_action_status(true, fb.active(), 1),
            Some(ActionCopyStatus::Copied)
        );
        assert!(fb.has_failure());

        assert!(fb.clear(1, ok1_retry));
        assert_eq!(
            highlighted_action_status(true, fb.active(), 0),
            Some(ActionCopyStatus::Failed)
        );
        assert_eq!(highlighted_action_status(true, fb.active(), 1), None);
        assert_eq!(highlighted_action_status(false, fb.active(), 0), None);

        for dark in [false, true] {
            let p = Palette::new(dark);
            for bg in [p.bg, p.card] {
                for status in [ActionCopyStatus::Copied, ActionCopyStatus::Failed] {
                    assert!(contrast_ratio(feedback_fg(p, status), bg) >= 4.5);
                }
            }
            for kind in [NotifKind::Error, NotifKind::Warning, NotifKind::Security] {
                let badge = badge_visual(p, kind, None, true, false);
                assert!(contrast_ratio(badge.fg, badge.bg) >= 3.0);
            }
        }
    }

    #[test]
    fn ordinary_notifications_mark_read_on_close_or_click_while_sticky_and_recovery_stay_unread() {
        use super::can_mark_ordinary_read;

        let now = Instant::now();
        let cb: NotifCallback = Rc::new(|_, _, _| {});

        let mut ordinary_warn = NotificationItem::new(
            1,
            NotificationSpec::new("Warn", "Ordinary warning", NotifKind::Warning),
            now,
        );
        let mut ordinary_with_action = NotificationItem::new(
            2,
            NotificationSpec::new("History", "Load failed", NotifKind::Error)
                .action(NotifAction::primary("Retry", cb.clone())),
            now,
        );
        let mut sticky = NotificationItem::new(
            3,
            NotificationSpec::new("Conflict", "Choose", NotifKind::Sync)
                .decision()
                .action(NotifAction::primary("Review", cb.clone())),
            now,
        );
        let mut recovery = NotificationItem::new(
            4,
            NotificationSpec::new("Archive", "Copy", NotifKind::Error)
                .keep_on_action()
                .action(NotifAction::primary("Copy", cb)),
            now,
        );
        let mut arrived_after_open = NotificationItem::new(
            5,
            NotificationSpec::new("Late", "New warning", NotifKind::Warning),
            now,
        );

        assert!(can_mark_ordinary_read(&ordinary_warn.spec));
        assert!(can_mark_ordinary_read(&ordinary_with_action.spec));
        assert!(!can_mark_ordinary_read(&sticky.spec));
        assert!(!can_mark_ordinary_read(&recovery.spec));

        // Simulate open -> seen snapshot on items 1..=4 only, item 5 arrives while open.
        for item in [
            &mut ordinary_warn,
            &mut ordinary_with_action,
            &mut sticky,
            &mut recovery,
        ] {
            item.seen_in_open_inbox = true;
        }
        // Items stay unread while inbox is open.
        assert!(!ordinary_warn.read);
        assert!(!ordinary_with_action.read);
        assert!(!sticky.read);
        assert!(!recovery.read);

        // Simulate closing the inbox: only seen ordinary items become read.
        for item in [
            &mut ordinary_warn,
            &mut ordinary_with_action,
            &mut sticky,
            &mut recovery,
            &mut arrived_after_open,
        ] {
            let was_seen = std::mem::take(&mut item.seen_in_open_inbox);
            if was_seen && item.in_inbox && !item.read && can_mark_ordinary_read(&item.spec) {
                item.read = true;
            }
        }
        assert!(ordinary_warn.read);
        assert!(ordinary_with_action.read);
        assert!(!sticky.read);
        assert!(!recovery.read);
        assert!(!arrived_after_open.read);

        // Subdued semantic warning icon is now genuinely reached for read warnings.
        for dark in [false, true] {
            let p = Palette::new(dark);
            let visual = badge_visual(p, ordinary_warn.spec.kind, None, ordinary_warn.read, false);
            assert_eq!(visual.icon, "alert");
            assert_eq!(visual.bg, p.surface);
            assert_ne!(visual.fg, p.muted);
        }
    }

    #[test]
    fn marking_item_read_drops_unread_count_and_keeps_ordinary_inbox_only() {
        let now = Instant::now();
        let mut item = NotificationItem::new(
            1,
            NotificationSpec::new("Notice", "Ordinary", NotifKind::Info),
            now,
        );
        assert!(item.in_inbox);
        assert!(!item.on_screen);
        assert!(!item.read);
        let unread =
            |items: &[NotificationItem]| items.iter().filter(|i| i.in_inbox && !i.read).count();
        assert_eq!(
            crate::shell::unread_badge_text(unread(std::slice::from_ref(&item))),
            Some("1".into())
        );
        item.read = true;
        assert_eq!(
            crate::shell::unread_badge_text(unread(std::slice::from_ref(&item))),
            None
        );
    }

    #[test]
    fn evict_index_preserves_sticky_and_on_screen_items() {
        let now = Instant::now();
        let cb: NotifCallback = Rc::new(|_, _, _| {});
        let sticky = NotificationItem::new(
            1,
            NotificationSpec::new("Keep", "Sticky", NotifKind::Update)
                .decision()
                .action(NotifAction::primary("Open", cb.clone())),
            now,
        );
        let regular = NotificationItem::new(
            2,
            NotificationSpec::new("Drop", "Regular", NotifKind::Info),
            now,
        );
        let urgent = NotificationItem::new(
            3,
            NotificationSpec::new("Urgent", "Visible", NotifKind::Error)
                .urgent()
                .action(NotifAction::primary("Fix", cb)),
            now,
        );
        assert_eq!(evict_index(&[sticky, regular, urgent]), Some(1));
    }

    #[test]
    fn keep_on_action_spec_is_inbox_only_and_clearable() {
        let cb: NotifCallback = Rc::new(|_, _, _| {});
        let spec = NotificationSpec::new("Archive", "Copy", NotifKind::Error)
            .key("dictation-test")
            .urgent()
            .decision()
            .keep_on_action()
            .action(NotifAction::primary("Result", cb.clone()))
            .action(NotifAction::secondary("Original", cb));

        assert!(spec.keep_on_action);
        assert!(!spec.needs_decision);
        assert!(!spec.urgent_popup);
        assert!(!spec.allows_screen_popup());
        assert!(!spec.is_sticky_decision());
    }

    #[test]
    fn evict_index_prefers_regular_then_read_recovery_then_unread_recovery_then_sticky() {
        let now = Instant::now();
        let cb: NotifCallback = Rc::new(|_, _, _| {});
        let sticky = NotificationItem::new(
            1,
            NotificationSpec::new("Keep", "Sticky", NotifKind::Update)
                .decision()
                .action(NotifAction::primary("Open", cb.clone())),
            now,
        );
        let unread_recovery = NotificationItem::new(
            2,
            NotificationSpec::new("Rec", "Unread", NotifKind::Error)
                .keep_on_action()
                .action(NotifAction::primary("Copy", cb.clone())),
            now,
        );
        let mut read_recovery = NotificationItem::new(
            3,
            NotificationSpec::new("Rec", "Read", NotifKind::Error)
                .keep_on_action()
                .action(NotifAction::primary("Copy", cb)),
            now,
        );
        read_recovery.read = true;
        let regular = NotificationItem::new(
            4,
            NotificationSpec::new("Drop", "Regular", NotifKind::Info),
            now,
        );

        let mut items = vec![sticky, unread_recovery, read_recovery, regular];
        assert_eq!(evict_index(&items), Some(3));
        items.remove(3);
        assert_eq!(evict_index(&items), Some(2));
        items.remove(2);
        assert_eq!(evict_index(&items), Some(1));
    }

    #[test]
    fn action_feedback_tracks_both_buttons_and_blocks_stale_clears() {
        let mut fb = ActionFeedback::default();
        assert_eq!(fb.active(), None);
        assert!(!fb.has_failure());

        let fail0 = fb.record(0, false).expect("slot 0 failure");
        assert_eq!(fb.status(0), Some(ActionCopyStatus::Failed));
        assert_eq!(fb.active(), Some((0, ActionCopyStatus::Failed)));
        assert!(fb.has_failure());

        // Copying the other button keeps slot 0's failure intact and falls back to it after clear.
        let ok1 = fb.record(1, true).expect("slot 1 success");
        assert_eq!(fb.status(1), Some(ActionCopyStatus::Copied));
        assert_eq!(fb.active(), Some((1, ActionCopyStatus::Copied)));
        assert!(fb.has_failure());
        assert!(!fb.clear(1, fail0));
        assert!(fb.clear(1, ok1));
        assert_eq!(fb.status(1), None);
        assert_eq!(fb.active(), Some((0, ActionCopyStatus::Failed)));

        // Retrying slot 0 succeeds and a stale clear from the earlier attempt is ignored.
        let ok0 = fb.record(0, true).expect("slot 0 retry success");
        assert_eq!(fb.status(0), Some(ActionCopyStatus::Copied));
        assert!(!fb.has_failure());
        assert!(!fb.clear(0, fail0));
        assert_eq!(fb.status(0), Some(ActionCopyStatus::Copied));

        // Reset keeps `seq` monotonic so pre-reset timers cannot clear post-reset feedback.
        fb.reset();
        assert_eq!(fb.active(), None);
        let after_reset = fb.record(0, true).expect("post-reset seq");
        assert!(after_reset > ok0);
        assert!(!fb.clear(0, ok0));
        assert_eq!(fb.status(0), Some(ActionCopyStatus::Copied));
    }

    #[test]
    fn evict_index_evicts_exiting_shells_before_live_inbox_items() {
        let now = Instant::now();
        let regular = NotificationItem::new(
            1,
            NotificationSpec::new("Live", "Keep me", NotifKind::Info),
            now,
        );
        let mut exiting = NotificationItem::new(
            2,
            NotificationSpec::new("Gone", "Exiting", NotifKind::Security)
                .key("gone")
                .urgent(),
            now,
        );
        exiting.remove_from_inbox(now);

        assert_eq!(evict_index(&[regular, exiting]), Some(1));
    }

    #[test]
    fn remove_from_inbox_releases_key_and_callbacks_while_preserving_exit_state() {
        let now = Instant::now();
        let later = now + std::time::Duration::from_millis(50);
        let token = Arc::new(());
        let token_cb = token.clone();
        let cb: NotifCallback = Rc::new(move |_, _, _| {
            let _strong = Arc::strong_count(&token_cb);
        });
        let mut item = NotificationItem::new(
            7,
            NotificationSpec::new("Danger", "Confirm", NotifKind::Security)
                .key("danger-unit")
                .urgent()
                .action(NotifAction::danger("Delete", cb)),
            now,
        );

        assert_eq!(Arc::strong_count(&token), 2);
        assert!(item.is_active_on_screen());
        assert!(item.matches_active_key("danger-unit"));

        item.remove_from_inbox(now);
        assert!(!item.in_inbox);
        assert!(item.on_screen);
        assert_eq!(item.exiting_screen, Some(now));
        assert!(!item.is_active_on_screen());
        assert!(!item.matches_active_key("danger-unit"));
        assert!(item.spec.dedup_key.is_none());
        assert!(item.spec.actions[0].callback.is_none());
        assert_eq!(Arc::strong_count(&token), 1);

        item.remove_from_inbox(later);
        assert_eq!(item.exiting_screen, Some(now));
    }

    #[test]
    fn inbox_header_summary_clarifies_unread_vs_total_and_history_actions_adapt() {
        let en = crate::locale::Language::new("en");
        assert!(super::inbox_header_summary(en, 0, 0).is_none());
        assert_eq!(
            super::inbox_header_summary(en, 2, 2),
            Some(("2 unread".into(), None))
        );
        assert_eq!(
            super::inbox_header_summary(en, 2, 5),
            Some(("2 unread".into(), Some("5 total".into())))
        );
        assert_eq!(
            super::inbox_header_summary(en, 0, 3),
            Some(("All read".into(), Some("3 total".into())))
        );

        let cb: NotifCallback = Rc::new(|_, _, _| {});
        let open_with_id = NotifAction::primary("Open history", cb.clone()).in_history("View record");
        assert_eq!(open_with_id.resolved_label(false), Some("Open history".into()));
        assert_eq!(open_with_id.resolved_label(true), Some("View record".into()));

        let open_no_id = NotifAction::primary("Open history", cb).hide_in_history();
        assert_eq!(open_no_id.resolved_label(false), Some("Open history".into()));
        assert_eq!(open_no_id.resolved_label(true), None);
        assert!(!super::should_show_inbox_total(280.0));
        assert!(super::should_show_inbox_total(360.0));
    }

    #[test]
    fn non_recovery_notifications_never_overwrite_recovery_card_in_either_order() {
        let now = Instant::now();
        let cb: NotifCallback = Rc::new(|_, _, _| {});
        let make_recovery = || {
            NotificationSpec::new("Save failed", "Copy text", NotifKind::Error)
                .key("dictation-42")
                .keep_on_action()
                .action(NotifAction::primary("Copy result", cb.clone()))
                .action(NotifAction::secondary("Copy original", cb.clone()))
        };
        let make_warning = || {
            NotificationSpec::new("Polish fallback", "Used raw", NotifKind::Warning)
                .key("dictation-42")
        };

        // Order A: recovery card arrives first, then ordinary warning with same key.
        let mut order_a = Vec::new();
        let mut seq_a = 0;
        super::push_item_preserving_recovery(&mut order_a, &mut seq_a, make_recovery(), now);
        super::push_item_preserving_recovery(&mut order_a, &mut seq_a, make_warning(), now);
        assert_eq!(order_a.len(), 2);
        let recovery_a = order_a
            .iter()
            .find(|i| i.spec.keep_on_action)
            .expect("recovery card must survive");
        assert_eq!(recovery_a.spec.title.as_ref(), "Save failed");
        assert_eq!(recovery_a.spec.actions.len(), 2);
        // A repeated ordinary warning deduplicates with the warning, never touching the recovery card.
        super::push_item_preserving_recovery(&mut order_a, &mut seq_a, make_warning(), now);
        assert_eq!(order_a.len(), 2);
        assert!(order_a.iter().any(|i| i.spec.keep_on_action));

        // Order B: ordinary warning arrives first, then recovery card upgrades it in place.
        let mut order_b = Vec::new();
        let mut seq_b = 0;
        super::push_item_preserving_recovery(&mut order_b, &mut seq_b, make_warning(), now);
        super::push_item_preserving_recovery(&mut order_b, &mut seq_b, make_recovery(), now);
        assert_eq!(order_b.len(), 1);
        assert!(order_b[0].spec.keep_on_action);
        assert_eq!(order_b[0].spec.title.as_ref(), "Save failed");
        assert_eq!(order_b[0].spec.actions.len(), 2);
    }
}
