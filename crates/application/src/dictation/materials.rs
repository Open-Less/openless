//! Clipboard observation belongs to a single active microphone. Processing
//! keeps the approved items and a lease on local media, never the stream.
use super::*;
use crate::document::Grant;
use openless_domain_dictation::Materials;

pub(super) type Copies = BoxStream<'static, Result<UserCopy, HostError>>;

pub(super) struct Captured {
    session: SessionId,
    clipboard: Arc<dyn Clipboard>,
    pub items: Materials,
    pub grant: Grant,
}
impl Captured {
    /// Resolve only approved handles while their originating lease is held.
    /// Never fall back to reading the current clipboard or a local path.
    pub(super) async fn retain(self, core: &Core, entry: &mut crate::history::Entry) {
        use openless_history_contract::RetainedMaterial;
        if self.items.is_empty() {
            return;
        }
        let mut rows: Vec<_> = self
            .items
            .kinds()
            .into_iter()
            .enumerate()
            .map(|(index, kind)| RetainedMaterial {
                sequence: index as u32 + 1,
                kind,
                image: None,
            })
            .collect();
        let mut budget = 100 * 1024 * 1024;
        let result = self
            .grant
            .prepare(core, async {
                for (sequence, handle) in self.items.approved_images() {
                    if let Ok(Some(image)) =
                        self.clipboard.material_image(self.session, handle).await
                        && image.len() <= 20 * 1024 * 1024
                        && image.len() <= budget
                    {
                        budget -= image.len();
                        rows[sequence as usize - 1].image = Some(image);
                    }
                }
            })
            .await;
        if result.is_ok() {
            entry.materials = Some((self.grant.clone(), rows))
        }
    }
}
impl Drop for Captured {
    fn drop(&mut self) {
        self.clipboard.release_references(self.session)
    }
}
impl Session {
    pub(super) fn has_materials(&self) -> bool {
        self.received_copy
    }
}

impl Speech {
    pub(super) fn start_references(&mut self) {
        let Some(s) = self.active.session.as_mut() else {
            return;
        };
        let Some(grant) = s.binding.as_ref() else {
            return;
        };
        if !matches!(s.purpose, Purpose::Deliver)
            || s.blocked_by.is_some()
            || self.active.engine.input_session() != Some(s.id)
            || self.active.engine.bound_target().is_none()
            || !self.active.engine.eligible_for_materials()
            || grant.expired()
            || !self
                .core
                .preferences
                .borrow()
                .as_ref()
                .is_some_and(|p| p.capture.dictation_references_enabled)
        {
            return;
        }
        let grant = grant.for_materials(&self.core);
        let clipboard = self.core.ports.dictation.clipboard.clone();
        let started = self.core.ports.lifecycle.clock.monotonic();
        if let Some(stream) = clipboard.references(s.id) {
            self.copies = Some(stream);
            s.materials = Some(Captured {
                session: s.id,
                clipboard,
                grant,
                items: Materials::new(s.id, started),
            });
        }
    }
    pub(super) fn retire_scoped_references(&mut self) {
        for processor in &mut self.earlier {
            if let Some(s) = &mut processor.session {
                s.materials.take_if(|m| m.grant.expired());
            }
        }
        if let Some(s) = &mut self.active.session
            && s.materials.take_if(|m| m.grant.expired()).is_some()
        {
            self.copies = None;
            self.publish();
        }
    }
    pub(super) fn discard_references(&mut self) {
        self.copies = None;
        let mut changed = false;
        for processor in self
            .earlier
            .iter_mut()
            .chain(std::iter::once(&mut self.active))
        {
            if let Some(s) = &mut processor.session {
                changed |= s.materials.take().is_some();
            }
        }
        if changed {
            self.publish()
        }
    }
    pub(super) async fn copied(&mut self, value: Option<Result<UserCopy, HostError>>) {
        let Some(session) = self.active.session.as_mut() else {
            self.copies = None;
            return;
        };
        let Some(items) = session.materials.as_mut() else {
            self.copies = None;
            return;
        };
        if items.grant.check(&self.core).await.is_err() {
            self.discard_references();
            return;
        }
        match value {
            Some(Ok(copy)) => items
                .items
                .collect(copy, self.core.ports.lifecycle.clock.monotonic()),
            Some(Err(_)) => {
                items.items.failed();
                self.copies = None;
            }
            None => self.copies = None,
        }
        session.received_copy |= !items.items.is_empty();
        self.publish();
    }
}
