//! A marker after GetProperty orders publication against the hotkey connection.
//! Only that worker owns the listener. Waiting for a marker must never keep a
//! dead listener alive, or authorize a binding on its replacement.
use super::{revoke, TextAccess};
use std::sync::{atomic::Ordering, mpsc};
use std::time::Instant;
use x11rb::connection::Connection;
use x11rb::protocol::{
    xproto::{
        ChangeWindowAttributesAux, ClientMessageEvent, ConnectionExt, CreateWindowAux, EventMask,
        WindowClass,
    },
    Event,
};

#[derive(Clone, Copy)]
struct Endpoint {
    root: u32,
    active: u32,
    mailbox: u32,
    marker: u32,
}

#[derive(Default, Clone, Copy)]
enum Source {
    // Fcitx5 or standalone AT-SPI. No X11 hotkey events to drain.
    #[default]
    Standalone,
    Offline,
    Listening(Endpoint),
}

struct Pending {
    token: [u32; 5],
    done: mpsc::Sender<u64>,
}

#[derive(Default)]
pub(super) struct WindowStream {
    revision: u64,
    source: Source,
    pending: Option<Pending>,
}

impl WindowStream {
    pub(super) fn epoch(&self) -> Option<(u64, bool)> {
        match self.source {
            Source::Offline => None,
            Source::Standalone => Some((self.revision, false)),
            Source::Listening(_) => Some((self.revision, true)),
        }
    }
}

pub(crate) struct WindowListener {
    access: TextAccess,
    revision: u64,
    endpoint: Endpoint,
}

impl TextAccess {
    // Lock order: field, stream, grabs. Changing the source is never the one
    // WM publication a provisional client can consume, even for identical XIDs.
    fn replace_stream(
        &self,
        source: Source,
        allowed: impl FnOnce(&WindowStream) -> bool,
    ) -> Option<u64> {
        let mut current = self.target.lock().unwrap();
        let mut stream = self.window_listener.lock().unwrap();
        if !allowed(&stream) {
            return None;
        }
        stream.pending = None;
        stream.source = source;
        stream.revision = stream.revision.wrapping_add(1);
        self.window_generation.fetch_add(1, Ordering::AcqRel);
        self.grabs.lock().unwrap().invalidate();
        if current.as_ref().is_some_and(|field| field.native_x11) {
            revoke(&mut current);
            self.focus_changed.notify_all();
        }
        Some(stream.revision)
    }

    /// A confirmed Fcitx5 registration can take over after X11 disconnected
    /// during backoff. A live listener owns its own handoff. Reapplying the
    /// same Fcitx5 settings must not invalidate an already standalone target.
    pub fn fcitx5_hotkeys_applied(&self) {
        self.replace_stream(Source::Standalone, |stream| {
            matches!(stream.source, Source::Offline)
        });
    }

    pub(crate) fn watch_active_window(
        &self,
        conn: &impl Connection,
        root: u32,
    ) -> Option<WindowListener> {
        let revision = self.replace_stream(Source::Offline, |_| true)?;
        let atom = |name: &[u8]| Some(conn.intern_atom(false, name).ok()?.reply().ok()?.atom);
        let active = atom(b"_NET_ACTIVE_WINDOW")?;
        let marker = atom(b"_OPENLESS_FOCUS_BARRIER")?;
        let mask = conn
            .get_window_attributes(root)
            .ok()?
            .reply()
            .ok()?
            .your_event_mask;
        conn.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(mask | EventMask::PROPERTY_CHANGE),
        )
        .ok()?
        .check()
        .ok()?;
        let mailbox = conn.generate_id().ok()?;
        // This unmapped window belongs to the worker connection and is
        // destroyed by X11 on disconnect, including abnormal worker exit.
        conn.create_window(
            0,
            mailbox,
            root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_ONLY,
            0,
            &CreateWindowAux::new(),
        )
        .ok()?
        .check()
        .ok()?;
        self.install_listener(
            revision,
            Endpoint {
                root,
                active,
                mailbox,
                marker,
            },
        )
    }

    fn install_listener(&self, revision: u64, endpoint: Endpoint) -> Option<WindowListener> {
        let mut stream = self.window_listener.lock().unwrap();
        if stream.revision != revision || !matches!(stream.source, Source::Offline) {
            return None;
        }
        stream.source = Source::Listening(endpoint);
        Some(WindowListener {
            access: self.clone(),
            revision,
            endpoint,
        })
    }

    // Return the generation at marker dispatch, not at worker wakeup. A
    // notification between the two belongs to the next activation.
    pub(super) fn sync_window_events(&self, deadline: Instant) -> Option<u64> {
        self.order_window_events(deadline, |endpoint, event| {
            let (conn, screen) = x11rb::connect(None).ok()?;
            if conn.setup().roots.get(screen)?.root != endpoint.root || Instant::now() >= deadline {
                return None;
            }
            conn.send_event(false, endpoint.mailbox, EventMask::NO_EVENT, event)
                .ok()?
                .check()
                .ok()?;
            Some(())
        })
    }

    fn order_window_events(
        &self,
        deadline: Instant,
        send: impl FnOnce(Endpoint, ClientMessageEvent) -> Option<()>,
    ) -> Option<u64> {
        let mut stream = self.window_listener.lock().unwrap();
        let endpoint = match stream.source {
            Source::Standalone => return Some(self.window_generation.load(Ordering::Acquire)),
            Source::Offline => return None,
            Source::Listening(endpoint) => endpoint,
        };
        if Instant::now() >= deadline || stream.pending.is_some() {
            return None;
        }
        let revision = stream.revision;
        let id = uuid::Uuid::new_v4().as_u128();
        let token = [
            id as u32,
            (id >> 32) as u32,
            (id >> 64) as u32,
            (id >> 96) as u32,
            0,
        ];
        let (done, response) = mpsc::channel();
        stream.pending = Some(Pending { token, done });
        drop(stream);
        let event = ClientMessageEvent::new(32, endpoint.mailbox, endpoint.marker, token);
        let received = send(endpoint, event)
            .and_then(|()| deadline.checked_duration_since(Instant::now()))
            .and_then(|left| response.recv_timeout(left).ok());
        let mut stream = self.window_listener.lock().unwrap();
        stream.pending.take_if(|pending| pending.token == token);
        received.filter(|_| stream.revision == revision && Instant::now() < deadline)
    }
}

impl WindowListener {
    pub(crate) fn dispatch(&self, event: &Event) -> bool {
        let endpoint = self.endpoint;
        match event {
            Event::PropertyNotify(ev)
                if ev.window == endpoint.root && ev.atom == endpoint.active =>
            {
                let mut current = self.access.target.lock().unwrap();
                if self.access.window_listener.lock().unwrap().revision == self.revision {
                    self.access.window_changed_locked(&mut current);
                }
            }
            Event::ClientMessage(ev)
                if ev.window == endpoint.mailbox
                    && ev.type_ == endpoint.marker
                    && ev.format == 32 =>
            {
                let mut stream = self.access.window_listener.lock().unwrap();
                if stream.revision == self.revision {
                    if let Some(request) =
                        stream.pending.take_if(|p| p.token == ev.data.as_data32())
                    {
                        let generation = self.access.window_generation.load(Ordering::Acquire);
                        let _ = request.done.send(generation);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn handoff(self) {
        self.access.replace_stream(Source::Standalone, |stream| {
            stream.revision == self.revision
        });
    }
}

impl Drop for WindowListener {
    fn drop(&mut self) {
        // An explicit handoff or replacement has already advanced the revision.
        self.access
            .replace_stream(Source::Offline, |stream| stream.revision == self.revision);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::active_window::X11Focus;
    use std::time::Duration;
    use x11rb::protocol::xproto::PropertyNotifyEvent;

    const ENDPOINT: Endpoint = Endpoint {
        root: 2,
        active: 3,
        mailbox: 4,
        marker: 5,
    };
    const EDITOR: X11Focus = X11Focus {
        previous: None,
        keyboard: 8,
        client: 9,
        active: 9,
        pid: Some(42),
    };

    fn register(access: &TextAccess) -> WindowListener {
        let revision = access.replace_stream(Source::Offline, |_| true).unwrap();
        access.install_listener(revision, ENDPOINT).unwrap()
    }

    fn property() -> Event {
        Event::PropertyNotify(PropertyNotifyEvent {
            window: ENDPOINT.root,
            atom: ENDPOINT.active,
            ..Default::default()
        })
    }

    fn deadline() -> Instant {
        Instant::now() + Duration::from_secs(1)
    }

    #[test]
    fn missing_listener_after_registration_is_not_a_successful_barrier() {
        let access = TextAccess::default();
        assert!(access.sync_window_events(deadline()).is_some());
        let watch = register(&access);
        let active = access.probe_epoch();
        assert!(active.is_some());
        drop(watch);
        assert!(access.sync_window_events(deadline()).is_none());
        assert!(access.probe_epoch().is_none());
        assert!(access
            .initial_keyboard_focus(42, active, || Some(EDITOR), || panic!())
            .client
            .is_none());
    }

    #[test]
    fn queued_notification_precedes_matching_marker_and_never_grants_a_second_event() {
        let access = TextAccess::default();
        let listener = register(&access);
        let generation = access.window_generation.load(Ordering::Acquire);
        assert!(access
            .order_window_events(deadline(), |_, marker| {
                assert!(
                    !listener.dispatch(&Event::ClientMessage(ClientMessageEvent {
                        window: 6,
                        ..marker
                    }))
                );
                let mut token = marker.data.as_data32();
                token[0] ^= 1;
                assert!(listener.dispatch(&Event::ClientMessage(ClientMessageEvent {
                    data: token.into(),
                    ..marker
                })));
                assert!(access.window_listener.lock().unwrap().pending.is_some());
                assert!(listener.dispatch(&property()));
                assert!(access.window_listener.lock().unwrap().pending.is_some());
                assert!(listener.dispatch(&Event::ClientMessage(marker)));
                Some(())
            })
            .is_some());
        let client = super::super::KeyboardClient::track(42, Some(EDITOR), generation + 1).unwrap();
        assert!(client.is_published(
            access.window_generation.load(Ordering::Acquire),
            EDITOR.owner()
        ));
        assert!(listener.dispatch(&property()));
        assert!(client
            .confirm(access.window_generation.load(Ordering::Acquire), || panic!(
                "second event"
            ))
            .is_none());
    }

    #[test]
    fn superseded_listener_cannot_complete_barriers_or_invalidate_its_successor() {
        let access = TextAccess::default();
        let first = register(&access);
        let before = access.window_generation.load(Ordering::Acquire);
        let mut replacement = None;
        assert!(access
            .order_window_events(deadline(), |_, marker| {
                assert!(first.dispatch(&Event::ClientMessage(marker)));
                replacement = Some(register(&access));
                Some(())
            })
            .is_none());
        let replacement = replacement.unwrap();
        assert!(access.check_window(None, before).is_err());
        let current = access.window_generation.load(Ordering::Acquire);
        assert!(access
            .order_window_events(deadline(), |_, marker| {
                first.dispatch(&property());
                first.dispatch(&Event::ClientMessage(marker));
                first.handoff();
                assert!(access.window_listener.lock().unwrap().pending.is_some());
                assert_eq!(access.window_generation.load(Ordering::Acquire), current);
                assert!(replacement.dispatch(&Event::ClientMessage(marker)));
                Some(())
            })
            .is_some());
        assert!(access
            .order_window_events(deadline(), |_, _| {
                drop(replacement);
                Some(())
            })
            .is_none());
        assert!(access.check_window(None, current).is_err());
        assert!(access.probe_epoch().is_none());
    }

    #[test]
    fn clean_fcitx_handoff_allows_fresh_focus_only_and_can_return_to_x11() {
        let access = TextAccess::default();
        for _ in 0..2 {
            let listener = register(&access);
            let before = access.probe_epoch();
            let generation = access.window_generation.load(Ordering::Acquire);
            access.note_x11_grab(11);
            listener.handoff();
            assert!(access.check_window(None, generation).is_err());
            assert!(access.sync_window_events(deadline()).is_some());
            assert!(access
                .initial_keyboard_focus(42, before, || Some(EDITOR), || panic!())
                .client
                .is_none());
            let now = access.probe_epoch();
            let client = access
                .initial_keyboard_focus(42, now, || Some(EDITOR), || Some(true))
                .client
                .unwrap();
            assert!(client.is_published(
                access.window_generation.load(Ordering::Acquire),
                EDITOR.owner()
            ));
        }
    }

    #[test]
    fn disconnected_x11_recovers_only_after_confirmed_fcitx_takeover() {
        let access = TextAccess::default();
        let listener = register(&access);
        let before = access.probe_epoch();
        let active = access.window_generation.load(Ordering::Acquire);
        access.fcitx5_hotkeys_applied();
        assert_eq!(access.window_generation.load(Ordering::Acquire), active);
        assert!(access.probe_epoch() == before);
        drop(listener);
        let gap = access.window_generation.load(Ordering::Acquire);
        assert_ne!(gap, active);
        assert!(access.probe_epoch().is_none());
        assert!(access.sync_window_events(deadline()).is_none());

        access.fcitx5_hotkeys_applied();
        let fcitx = access.window_generation.load(Ordering::Acquire);
        assert_eq!(fcitx, gap + 1);
        assert!(access.check_window(None, gap).is_err());
        assert!(access.sync_window_events(deadline()).is_some());
        for stale in [before, None] {
            assert!(access
                .initial_keyboard_focus(42, stale, || Some(EDITOR), || panic!())
                .client
                .is_none());
        }
        let fresh = access
            .initial_keyboard_focus(42, access.probe_epoch(), || Some(EDITOR), || Some(true))
            .client
            .unwrap();
        assert!(fresh.is_published(fcitx, EDITOR.owner()));
        access.fcitx5_hotkeys_applied();
        assert_eq!(access.window_generation.load(Ordering::Acquire), fcitx);
        let _reconnected = register(&access);
        assert!(access.check_window(None, fcitx).is_err());
    }

    #[test]
    fn fcitx_takeover_rejects_a_marker_acknowledged_by_the_lost_listener() {
        let access = TextAccess::default();
        let listener = register(&access);
        assert!(access
            .order_window_events(deadline(), |_, marker| {
                assert!(listener.dispatch(&Event::ClientMessage(marker)));
                drop(listener);
                access.fcitx5_hotkeys_applied();
                Some(())
            })
            .is_none());
        assert!(access.sync_window_events(deadline()).is_some());
    }

    #[test]
    fn failed_send_and_stale_registration_never_leave_a_pending_marker() {
        let access = TextAccess::default();
        let stale = access.replace_stream(Source::Offline, |_| true).unwrap();
        let live = register(&access);
        assert!(access.install_listener(stale, ENDPOINT).is_none());
        assert!(access
            .order_window_events(deadline(), |_, _| None)
            .is_none());
        assert!(access.window_listener.lock().unwrap().pending.is_none());
        assert!(access
            .order_window_events(deadline(), |_, marker| {
                live.dispatch(&Event::ClientMessage(marker));
                Some(())
            })
            .is_some());
    }

    #[test]
    fn marker_records_the_boundary_even_if_the_worker_wakes_after_a_switch() {
        let access = TextAccess::default();
        let listener = register(&access);
        let before = access.window_generation.load(Ordering::Acquire);
        let acknowledged = access.order_window_events(deadline(), |_, marker| {
            assert!(listener.dispatch(&property()));
            assert!(listener.dispatch(&property()));
            assert!(listener.dispatch(&Event::ClientMessage(marker)));
            assert!(listener.dispatch(&property()));
            Some(())
        });
        assert_eq!(acknowledged, Some(before + 2));
        assert_eq!(access.window_generation.load(Ordering::Acquire), before + 3);
    }
}
