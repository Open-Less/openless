//! Inbox entries retain handles only. Copy is explicit and never reads the text back into a scene.
use super::*;

pub(super) struct Notice {
    item: UnsavedDictation,
    until: MonotonicTick,
    unread: bool,
    pub(super) dismissed: bool,
    busy: bool,
    status: Option<(&'static str, MonotonicTick)>,
}
impl Desktop {
    pub(crate) fn read_unsaved(&mut self) {
        let requested = self.env.uptime;
        self.query(
            || SnapshotRequest::UnsavedDictations,
            move |d, p| {
                let Projection::UnsavedDictations(items) = p else {
                    return;
                };
                let queue = &mut d.notices.recovery;
                queue.retain(|n| items.iter().any(|item| item.session == n.item.session));
                for item in items {
                    let until =
                        MonotonicTick(requested.0.saturating_add(item.remaining.as_nanos() as u64));
                    if let Some(entry) = queue.iter_mut().find(|n| n.item.session == item.session) {
                        entry.item = item.clone();
                        entry.until = entry.until.min(until);
                    } else if until > d.env.uptime {
                        queue.insert(
                            0,
                            Notice {
                                item: item.clone(),
                                until,
                                unread: true,
                                dismissed: false,
                                busy: false,
                                status: None,
                            },
                        );
                    }
                }
                d.expire_recoveries()
            },
        );
    }
    pub(super) fn expire_recoveries(&mut self) {
        for entry in &mut self.notices.recovery {
            if entry.until <= self.env.uptime {
                entry.dismissed = true
            }
            if entry
                .status
                .is_some_and(|(_, until)| until <= self.env.uptime)
            {
                entry.status = None
            }
        }
    }
    pub(super) fn unread(&self) -> usize {
        self.notices.unread
            + self
                .notices
                .recovery
                .iter()
                .filter(|n| !n.dismissed && n.unread)
                .count()
    }
    pub(super) fn read_notices(&mut self) {
        self.notices.unread = 0;
        for n in &mut self.notices.recovery {
            n.unread = false
        }
    }
    pub(super) fn clear_notices(&mut self) {
        self.notices.entries.clear();
        self.notices.unread = 0;
        for n in &mut self.notices.recovery {
            n.dismissed = true
        }
    }
    fn copy_recovery(&mut self, session: SessionId, original: bool) {
        let Some(entry) = self
            .notices
            .recovery
            .iter_mut()
            .find(|n| n.item.session == session && !n.dismissed)
        else {
            return;
        };
        if entry.busy || !entry.item.can_copy || original && !entry.item.has_original {
            return;
        }
        entry.busy = true;
        entry.unread = false;
        self.start_tracked(
            Command::CopyUnsaved { session, original },
            move |d| d.recovery_status(session, false),
            |_, _| {},
            move |d, _, r| d.recovery_status(session, matches!(r, Ok(OperationOutput::Completed))),
        )
    }
    fn recovery_status(&mut self, session: SessionId, copied: bool) {
        if let Some(n) = self
            .notices
            .recovery
            .iter_mut()
            .find(|n| n.item.session == session && !n.dismissed)
        {
            n.busy = false;
            n.status = Some((
                if copied {
                    "common.copied"
                } else {
                    "insertFallbackCard.copyFailed"
                },
                MonotonicTick(self.env.uptime.0.saturating_add(2_000_000_000)),
            ));
        }
    }
    pub(super) fn recovery_rows(&self, u: &Ui) -> Vec<Control> {
        self.notices
            .recovery
            .iter()
            .filter(|n| !n.dismissed)
            .map(|n| {
                let session = n.item.session;
                let mut rows = vec![u.row(vec![
                        u.glyph("alert", 16., u.p.red),
                        u.text(
                            u.t("desktop.archiveWarning"),
                            13.,
                            Weight::Semibold,
                            u.p.ink,
                        )
                        .grow(),
                        u.icon(
                            ("dismiss-archive", session),
                            "common.close",
                            "close",
                            move |d| {
                                if let Some(n) = d
                                    .notices
                                    .recovery
                                    .iter_mut()
                                    .find(|n| n.item.session == session)
                                {
                                    n.dismissed = true
                                }
                            },
                        )
                        .size(22., 22.),
                    ])];
                if n.item.can_copy {
                    rows.push(u.hint("desktop.temporaryCopy"));
                    let mut buttons = vec![];
                    if let Some((status, _)) = n.status {
                        buttons.push(u.hint(status))
                    }
                    for original in [true, false] {
                        if original && !n.item.has_original {
                            continue;
                        }
                        let (key, variant) = if original {
                            ("desktop.copyOriginal", Button::Secondary)
                        } else {
                            ("desktop.copyOutput", Button::Primary)
                        };
                        buttons.push(
                            u.tap(
                                ("temporary-copy", session, original),
                                u.t(key),
                                Kind::Button(variant),
                                move |d| d.copy_recovery(session, original),
                            )
                            .height(27.)
                            .active_if(!n.busy),
                        );
                    }
                    rows.push(u.row(buttons).gap(8.).wrap().justify(Justify::End))
                }
                u.card(rows).pad(10., 10.).gap(8.)
            })
            .collect()
    }
}
