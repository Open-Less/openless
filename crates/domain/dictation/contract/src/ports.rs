use crate::model::*;
use openless_values::{AudioFrame, BoxFuture, BoxStream, NormalizedPcm, OperationId, SessionId};

/// Dropping the stream ends microphone capture for this session.
pub trait AudioCapture: Send + Sync {
    fn capture(&self, session: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>>;
}

/// Timestamped output frames for acoustic echo cancellation.
pub trait EchoReference: Send + Sync {
    fn reference(&self, session: SessionId) -> BoxStream<'static, Result<AudioFrame, AudioError>>;
}

pub trait AudioPlayback: Send + Sync {
    fn play(
        &self,
        operation: OperationId,
        audio: BoxStream<'static, Result<NormalizedPcm, AudioError>>,
    ) -> BoxFuture<'_, Result<(), AudioError>>;
    fn stop(&self, operation: OperationId) -> BoxFuture<'_, Result<(), AudioError>>;
}

/// Report raw transitions for registered chords so gesture timing stays in the domain.
pub trait HotkeySource: Send + Sync {
    fn listen(&self, shortcuts: Vec<Shortcut>) -> BoxStream<'static, Result<KeyEvent, HostError>>;
}

pub trait HostDocument: Send + Sync {
    fn selection(&self) -> BoxFuture<'_, Result<SelectionSnapshot, HostError>>;
    /// End observation immediately on focus or document loss.
    fn observe(&self, edit: EditReceipt) -> BoxStream<'static, Result<EditObservation, HostError>>;
}

/// Revalidate the receipt at the point of mutation. An error guarantees no write.
/// Reusing an operation ID must never apply a mutation twice.
pub trait TextDelivery: Send + Sync {
    fn apply(
        &self,
        operation: OperationId,
        target: TargetReceipt,
        replacement: String,
    ) -> BoxFuture<'_, Result<DeliveryOutcome, HostError>>;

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
    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), HostError>>;
}

pub trait ForegroundContext: Send + Sync {
    fn scene(&self, target: TargetReceipt) -> BoxFuture<'_, Result<ForegroundScene, HostError>>;
}
