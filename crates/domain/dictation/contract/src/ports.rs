use crate::{DeliveryPart, UserCopy, model::*};
use openless_values::{AudioFrame, BoxFuture, BoxStream, NormalizedPcm, OperationId, SessionId};

/// Dropping the stream ends microphone capture for this session.
pub trait AudioCapture: Send + Sync {
    fn microphones(&self) -> Result<Vec<Microphone>, AudioError>;
    /// Applies to subsequent streams. None follows the system default.
    fn select(&self, id: Option<&str>) -> Result<(), AudioError>;
    fn meter(&self) -> BoxStream<'static, Result<u16, AudioError>>;
    fn capture(&self, session: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>>;
}

/// Timestamped output frames for acoustic echo cancellation.
pub trait EchoReference: Send + Sync {
    fn reference(&self, session: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>>;
}

pub trait AudioPlayback: Send + Sync {
    /// Elapsed source audio consumed by the active hardware callback.
    fn position_ms(&self, operation: OperationId) -> Option<u64>;
    fn play(
        &self,
        operation: OperationId,
        audio: BoxStream<'static, Result<NormalizedPcm, AudioError>>,
    ) -> BoxFuture<'_, Result<(), AudioError>>;
    fn stop(&self, operation: OperationId) -> BoxFuture<'_, Result<(), AudioError>>;
}

/// Report raw transitions for registered chords so gesture timing stays in the domain.
pub trait HotkeySource: Send + Sync {
    /// Native hooks consume Escape only while a recording can be cancelled.
    fn recording(&self, _active: bool) {}
    /// Intercept an unmodified Return pair only for an eligible toggle session.
    fn consume_enter(&self, _enabled: bool) {}
    fn listen(&self, shortcuts: Vec<Shortcut>) -> BoxStream<'static, Result<KeyEvent, HostError>>;
}

pub type TargetAccess = Box<dyn Fn() -> bool + Send + Sync>;

pub trait HostDocument: Send + Sync {
    /// Bind a live, non-prompting access check to a captured application.
    /// None means the platform has only an aggregate permission. The check
    /// must retain no selected text and outlive consumption of the receipt.
    fn target_access(&self, _target: TargetReceipt) -> Result<Option<TargetAccess>, HostError> {
        Ok(None)
    }
    /// Query the captured field without changing its selection or contents.
    fn writable(&self, _target: TargetReceipt) -> Result<bool, HostError> {
        Err(HostError::Unsupported)
    }
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>>;
    /// End observation immediately on focus or document loss.
    fn observe(&self, edit: EditReceipt) -> BoxStream<'static, Result<EditObservation, HostError>>;
}

/// Revalidate the receipt at the point of mutation. An error guarantees no write.
/// Reusing an operation ID must never apply a mutation twice.
pub trait TextDelivery: Send + Sync {
    fn supports_continuation(&self) -> bool {
        false
    }
    /// Attest the caret immediately after this confirmed insertion, without
    /// replacing the original edit's undo receipt with an arbitrary selection.
    fn continuation(&self, _edit: EditReceipt) -> BoxFuture<'_, Result<TargetReceipt, HostError>> {
        Box::pin(async { Err(HostError::Unsupported) })
    }

    fn apply(
        &self,
        operation: OperationId,
        target: TargetReceipt,
        replacement: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>>;

    /// Revalidate the complete target and ownership of every local handle.
    /// A dispatch without conclusive native read-back returns OutcomeUnknown.
    fn apply_materials(
        &self,
        _operation: OperationId,
        _target: TargetReceipt,
        _session: SessionId,
        _parts: Vec<DeliveryPart>,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>> {
        Box::pin(async { Ok(DeliveryOutcome::DefinitelyUnapplied) })
    }

    /// Restore only while the edited range still matches the confirmed edit.
    ///
    /// ```
    /// use openless_dictation_contract::{EditReceipt, TextDelivery};
    /// use openless_values::OperationId;
    /// async fn undo(host: &dyn TextDelivery, op: OperationId, edit: EditReceipt) {
    ///     let _ = host.restore(op, edit).await;
    /// }
    /// ```
    ///
    /// A pre-edit selection cannot authorize restoration.
    ///
    /// ```compile_fail,E0308
    /// use openless_dictation_contract::{TargetReceipt, TextDelivery};
    /// use openless_values::OperationId;
    /// async fn undo(host: &dyn TextDelivery, op: OperationId, target: TargetReceipt) {
    ///     let _ = host.restore(op, target).await;
    /// }
    /// ```
    fn restore(
        &self,
        operation: OperationId,
        edit: EditReceipt,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>>;
}

pub trait Clipboard: Send + Sync {
    /// Capture only deliberate copies made after opening this stream. Skip
    /// concealed, automatically generated, preexisting and app-owned content.
    /// Dropping the stream ends observation without invalidating held handles.
    fn references(
        &self,
        _session: SessionId,
    ) -> Option<BoxStream<'static, Result<UserCopy, HostError>>> {
        None
    }
    /// A previously approved, bounded local raster preview only. Never reread
    /// the pasteboard, resolve a file path, or accept another session's handle.
    /// Hosts without a retained preview return None.
    fn material_image(
        &self,
        _session: SessionId,
        _id: crate::MaterialId,
    ) -> BoxFuture<'_, Result<Option<Vec<u8>>, HostError>> {
        Box::pin(async { Ok(None) })
    }
    /// Forget all handles belonging to the completed or cancelled session.
    fn release_references(&self, _session: SessionId) {}

    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), HostError>>;
}

pub trait ForegroundContext: Send + Sync {
    fn scene(&self, target: TargetReceipt) -> BoxFuture<'_, Result<ForegroundScene, HostError>>;
}
