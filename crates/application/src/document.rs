//! A grant belongs to one capture. A later grant can authorize a fresh read,
//! never the text retained by a suspended operation.
use crate::{Core, ResultOf, facade::OperationError};
use openless_dictation_contract::{HostError, TargetAccess, TargetReceipt};
use openless_lifecycle_contract::{
    LifecycleState, Permission, PermissionManager, PermissionStatus, PlatformError,
};
use openless_values::BoxFuture;
use std::future::{Future, poll_fn};
use std::sync::{Arc, Mutex, Weak};
use std::task::{Poll, ready};
use tokio::sync::watch;

const DENIED: OperationError = OperationError::Document(HostError::PermissionDenied);

struct Target {
    allowed: TargetAccess,
    retired: watch::Sender<bool>,
}

/// Only weak identities live here. A permission poll cannot prolong a
/// conversation, document selection or dictation session.
pub(super) struct Targets {
    live: Mutex<Vec<Weak<Target>>>,
    pub(super) changed: watch::Sender<()>,
}
impl Default for Targets {
    fn default() -> Self {
        Self {
            live: Mutex::default(),
            changed: watch::channel(()).0,
        }
    }
}
impl Targets {
    fn register(&self, allowed: TargetAccess) -> Arc<Target> {
        let target = Arc::new(Target {
            allowed,
            retired: watch::channel(false).0,
        });
        let mut active = self.live.lock().unwrap_or_else(|e| e.into_inner());
        active.retain(|v| v.strong_count() > 0);
        active.push(Arc::downgrade(&target));
        target
    }
    pub(super) fn refresh(&self) {
        // Never call the platform while holding the collection lock.
        let targets = self
            .live
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(Weak::upgrade)
            .collect::<Vec<_>>();
        for target in targets {
            let retired = *target.retired.borrow();
            if !retired && !(target.allowed)() && !target.retired.send_replace(true) {
                self.changed.send_replace(());
            }
        }
    }
}

#[derive(Clone)]
pub(crate) struct Grant {
    document: watch::Receiver<()>,
    materials: Option<watch::Receiver<()>>,
    cursor: Option<watch::Receiver<()>>,
    target: Option<Arc<Target>>,
}

// Lifecycle queries may make several host calls before publishing state.
// Retire access at each observation, before another permission or UI await.
impl PermissionManager for Core {
    fn status(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            if p == Permission::DocumentAccess {
                return self.document_status().await;
            }
            let observation = self.ports.lifecycle.permissions.status(p).await;
            self.observe_permission(p, observation);
            observation
        })
    }
    fn request(&self, p: Permission) -> BoxFuture<'_, Result<PermissionStatus, PlatformError>> {
        Box::pin(async move {
            let observation = self.ports.lifecycle.permissions.request(p).await;
            self.observe_permission(p, observation);
            observation
        })
    }
}
impl Core {
    fn observe_permission(&self, p: Permission, status: Result<PermissionStatus, PlatformError>) {
        if (p == Permission::DocumentAccess
            || self.options.platform.required_permissions().contains(&p))
            && !matches!(
                status,
                Ok(PermissionStatus::Granted | PermissionStatus::NotRequired)
            )
        {
            self.document_lost.send_replace(());
        }
        self.document_targets.refresh();
    }
    pub(crate) async fn document_status(&self) -> Result<PermissionStatus, PlatformError> {
        let permissions = &self.ports.lifecycle.permissions;
        let mut observed = permissions.status(Permission::DocumentAccess);
        let mut suspended = false;
        let mut status = poll_fn(|cx| {
            let result = observed.as_mut().poll(cx);
            suspended |= result.is_pending();
            result
        })
        .await;
        // A cross-thread host may have sampled permission before dispatch
        // stalled. Refresh a delayed approval once, never retry a denial.
        self.observe_permission(Permission::DocumentAccess, status);
        if suspended
            && matches!(
                status,
                Ok(PermissionStatus::Granted | PermissionStatus::NotRequired)
            )
        {
            status = permissions.status(Permission::DocumentAccess).await;
            self.observe_permission(Permission::DocumentAccess, status);
        }
        status
    }
    pub(crate) async fn document_allowed(&self) -> bool {
        self.events
            .read(|s| matches!(s.lifecycle, LifecycleState::Running { .. }))
            && matches!(
                self.document_status().await,
                Ok(PermissionStatus::Granted | PermissionStatus::NotRequired)
            )
    }
    pub(crate) fn cursor_consent(&self) -> Option<watch::Receiver<()>> {
        let token = self.cursor_lost.subscribe();
        self.cursor_context().then_some(token)
    }
    pub(crate) fn cursor_context(&self) -> bool {
        self.preferences
            .borrow()
            .as_ref()
            .is_some_and(|p| p.capture.insertion.cursor_context)
    }
}

impl Grant {
    pub(crate) async fn permits(binding: Option<&Self>, core: &Core) -> bool {
        match binding {
            Some(grant) => grant.check(core).await.is_ok(),
            None => false,
        }
    }
    pub(crate) async fn acquire(core: &Core) -> ResultOf<Self> {
        let grant = Self {
            document: core.document_lost.subscribe(),
            materials: None,
            cursor: None,
            target: None,
        };
        grant.check(core).await?;
        Ok(grant)
    }

    pub(crate) async fn bind(mut self, core: &Core, receipt: TargetReceipt) -> ResultOf<Self> {
        let access = core
            .ports
            .dictation
            .document
            .target_access(receipt)
            .map_err(OperationError::Document)?;
        if let Some(check) = access {
            self.target = Some(core.document_targets.register(check));
            self.check(core).await?;
        }
        Ok(self)
    }
    /// Attach the exact opt-in observed before capture. Delivery and
    /// explicit selection editing retain their separate document grants.
    pub(crate) fn with_cursor(&self, consent: watch::Receiver<()>) -> Self {
        Self {
            cursor: Some(consent),
            ..self.clone()
        }
    }
    pub(crate) fn with_references(&self, materials: &Self) -> Self {
        Self {
            materials: materials.materials.clone(),
            ..self.clone()
        }
    }
    pub(crate) fn for_materials(&self, core: &Core) -> Self {
        Self {
            materials: Some(core.references_lost.subscribe()),
            ..self.clone()
        }
    }
    pub(crate) fn expired(&self) -> bool {
        self.document.has_changed().unwrap_or(true)
            || self
                .cursor
                .as_ref()
                .is_some_and(|c| c.has_changed().unwrap_or(true))
            || self.target.as_ref().is_some_and(|s| *s.retired.borrow())
            || self
                .materials
                .as_ref()
                .is_some_and(|r| r.has_changed().unwrap_or(true))
    }

    pub(crate) async fn check(&self, core: &Core) -> ResultOf {
        if !self.watch(core.document_allowed()).await? {
            return Err(DENIED);
        }
        Ok(())
    }

    /// Watch a complete operation, including time spent between stages.
    pub(crate) async fn watch<T>(&self, work: impl Future<Output = T>) -> ResultOf<T> {
        let mut revoked = self.document.clone();
        let mut disabled = self.materials.clone();
        let mut cursor = self.cursor.clone();
        let mut target = self.target.as_ref().map(|s| s.retired.subscribe());
        tokio::select! {
            biased;
            _ = revoked.changed() => Err(DENIED),
            _ = async{if let Some(c)=&mut cursor{let _=c.changed().await;}else{std::future::pending().await}} => Err(DENIED),
            _ = async {if let Some(t)=&mut target{let _=t.wait_for(|lost|*lost).await;}else{std::future::pending().await}} => Err(DENIED),
            _ = async{if let Some(d)=&mut disabled{let _=d.changed().await;}else{std::future::pending().await}} => Err(DENIED),
            result = work => if self.expired() { Err(DENIED) } else { Ok(result) },
        }
    }

    pub(crate) async fn stage<T>(
        &self,
        job: &crate::Job,
        work: impl Future<Output = ResultOf<T>>,
    ) -> ResultOf<T> {
        let staged = job.wait(self.watch(work)).await?;
        staged?
    }

    /// A provider can suspend for credentials or a connection handshake before
    /// sending. Recheck live access before advancing that preparation, even
    /// when the OS hasn't delivered a permission-change notification.
    pub(crate) async fn prepare<T>(
        &self,
        core: &Core,
        work: impl Future<Output = T>,
    ) -> ResultOf<T> {
        let mut work = std::pin::pin!(work);
        let mut check = Box::pin(self.check(core));
        self.watch(poll_fn(|cx| {
            ready!(check.as_mut().poll(cx))?;
            match work.as_mut().poll(cx) {
                Poll::Ready(result) => Poll::Ready(Ok(result)),
                Poll::Pending => {
                    check = Box::pin(self.check(core));
                    Poll::Pending
                }
            }
        }))
        .await?
    }
}
