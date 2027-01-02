use super::*;

#[test]
fn target_token_requires_canonical_uuid_shape() {
    assert!(valid_target_token("550e8400-e29b-41d4-a716-446655440000"));
    assert!(!valid_target_token("550e8400e29b-41d4-a716-446655440000"));
    assert!(!valid_target_token("550e8400-e29b-41d4-a716-44665544000z"));
    assert!(!valid_target_token("550e8400-e29b-41d4-a716-446655440000-extra"));
}
#[derive(Default)]
struct FakeBridge {
    writes: Mutex<Vec<String>>,
    aborts: Mutex<usize>,
    captures: Mutex<usize>,
    copies: Mutex<Vec<String>>,
    copy_fails: bool,
    fail: bool,
}
impl TargetBridge for FakeBridge {
    fn capture(&self) -> Result<String, BackendError> {
        *self.captures.lock().unwrap() += 1;
        if self.fail {
            Err(unavailable())
        } else {
            Ok("opaque-token".into())
        }
    }
    fn finish(&self, _token: &str, text: &str) -> Result<(), BackendError> {
        self.writes.lock().unwrap().push(text.into());
        if self.fail {
            Err(rejected())
        } else {
            Ok(())
        }
    }
    fn abort(&self, _token: &str) {
        *self.aborts.lock().unwrap() += 1;
    }
    fn copy_fallback(&self, text: &str) -> Result<(), BackendError> {
        self.copies.lock().unwrap().push(text.into());
        if self.copy_fails { Err(unavailable()) } else { Ok(()) }
    }
}
fn session(bridge: Arc<FakeBridge>) -> InsertionSession {
    InsertionSession {
        lease: TokenLease::new(bridge, "opaque-token".into()),
    }
}

#[tokio::test]
async fn finish_is_single_shot_and_never_clipboard_fallback() {
    let bridge = Arc::new(FakeBridge::default());
    let insertion = session(bridge.clone());
    assert!(!insertion.supports_streaming());
    assert!(insertion.copy("secret".into()).await.is_err());
    assert!(insertion.write("secret".into()).await.is_err());
    assert_eq!(
        insertion.finish("dictated".into()).await.unwrap(),
        InsertOutcome::Inserted
    );
    assert!(insertion.finish("duplicate".into()).await.is_err());
    assert_eq!(*bridge.writes.lock().unwrap(), vec!["dictated"]);
}
#[tokio::test]
async fn abort_before_finish_does_not_write() {
    let bridge = Arc::new(FakeBridge::default());
    let insertion = session(bridge.clone());
    insertion.cancel().await.unwrap();
    insertion.cancel().await.unwrap();
    assert!(insertion.finish("text".into()).await.is_err());
    assert_eq!(*bridge.aborts.lock().unwrap(), 1);
    assert!(bridge.writes.lock().unwrap().is_empty());
}
#[tokio::test]
async fn failed_or_unknown_commit_may_not_retry() {
    let bridge = Arc::new(FakeBridge {
        fail: true,
        ..Default::default()
    });
    let insertion = session(bridge.clone());
    assert!(insertion.finish("text".into()).await.is_err());
    assert!(insertion.finish("retry".into()).await.is_err());
    insertion.cancel().await.unwrap();
    assert_eq!(bridge.writes.lock().unwrap().len(), 1);
    assert_eq!(*bridge.aborts.lock().unwrap(), 0);
}
#[tokio::test]
async fn failed_capture_finishes_to_clipboard_without_recapturing_current_focus() {
    let bridge = Arc::new(FakeBridge {
        fail: true,
        ..Default::default()
    });
    let inserter = NativeInserter {
        bridge: bridge.clone(),
        captured: None,
    };
    let frozen = inserter.capture_target().expect("capture failure must freeze a fallback adapter");
    let context = Arc::new(DictationContext::default());
    let session = frozen.inserter.begin(SessionId::new(), context.clone()).await.unwrap();
    assert!(!session.supports_streaming());
    assert_eq!(session.finish("recognized result".into()).await.unwrap(), InsertOutcome::CopiedFallback);
    assert!(session.finish("duplicate".into()).await.is_err());
    assert!(frozen.inserter.begin(SessionId::new(), context).await.is_err());
    assert_eq!(*bridge.captures.lock().unwrap(), 1);
    assert_eq!(*bridge.copies.lock().unwrap(), vec!["recognized result"]);
    assert!(bridge.writes.lock().unwrap().is_empty());
}
#[tokio::test]
async fn fallback_cancel_and_copy_failure_never_claim_success_or_write_to_an_editor() {
    for cancel in [true, false] {
        let bridge = Arc::new(FakeBridge { fail: true, copy_fails: true, ..Default::default() });
        let frozen = NativeInserter { bridge: bridge.clone(), captured: None }.capture_target().unwrap();
        let session = frozen.inserter.begin(SessionId::new(), Arc::new(DictationContext::default())).await.unwrap();
        assert!(session.finish(String::new()).await.is_err());
        assert!(session.write("stream".into()).await.is_err());
        if cancel { session.cancel().await.unwrap(); }
        assert!(session.finish("recognized".into()).await.is_err());
        assert!(session.finish("retry".into()).await.is_err());
        assert_eq!(bridge.copies.lock().unwrap().len(), if cancel { 0 } else { 1 });
        assert!(bridge.writes.lock().unwrap().is_empty());
        assert_eq!(*bridge.captures.lock().unwrap(), 1);
    }
}
#[tokio::test]
async fn empty_text_is_not_committed() {
    let bridge = Arc::new(FakeBridge::default());
    let insertion = session(bridge.clone());
    assert!(insertion.finish(String::new()).await.is_err());
    assert!(bridge.writes.lock().unwrap().is_empty());
}
#[tokio::test]
async fn concurrent_finishes_consume_only_one_target() {
    let bridge = Arc::new(FakeBridge::default());
    let insertion = Arc::new(session(bridge.clone()));
    let one = insertion.finish("one".into());
    let two = insertion.finish("two".into());
    let (a, b) = tokio::join!(one, two);
    assert!(a.is_ok());
    assert!(b.is_err());
    assert_eq!(bridge.writes.lock().unwrap().len(), 1);
}

struct CleanupProbe(std::sync::mpsc::SyncSender<(String, std::thread::ThreadId)>);
impl TargetBridge for CleanupProbe {
    fn capture(&self) -> Result<String, BackendError> {
        Ok("owned-token".into())
    }
    fn finish(&self, _token: &str, _text: &str) -> Result<(), BackendError> {
        panic!("cleanup must not insert")
    }
    fn abort(&self, token: &str) {
        self.0
            .try_send((token.into(), std::thread::current().id()))
            .unwrap();
    }
}
fn cleanup_probe() -> (
    Arc<dyn TargetBridge>,
    std::sync::mpsc::Receiver<(String, std::thread::ThreadId)>,
) {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    (Arc::new(CleanupProbe(tx)), rx)
}
fn assert_cleanup(
    rx: std::sync::mpsc::Receiver<(String, std::thread::ThreadId)>,
    dropping_thread: std::thread::ThreadId,
) {
    let (token, thread) = rx
        .recv_timeout(std::time::Duration::from_secs(3))
        .expect("asynchronous target cleanup");
    assert_eq!(token, "owned-token");
    assert_ne!(thread, dropping_thread);
    assert!(rx.try_recv().is_err());
}
#[tokio::test]
async fn frozen_target_drop_aborts_without_begin_and_off_the_dropping_thread() {
    let (bridge, rx) = cleanup_probe();
    let inserter = NativeInserter {
        bridge,
        captured: None,
    };
    let captured = inserter.capture_target().unwrap();
    let thread = std::thread::current().id();
    drop(captured);
    assert_cleanup(rx, thread);
}
#[tokio::test]
async fn never_polled_begin_future_drop_aborts_frozen_token() {
    let (bridge, rx) = cleanup_probe();
    let token = TokenLease::new(bridge, "owned-token".into());
    let pending = begin_captured(Ok(token));
    let thread = std::thread::current().id();
    drop(pending);
    assert_cleanup(rx, thread);
}
#[tokio::test]
async fn session_and_unpolled_finish_drop_abort_without_platform_write() {
    let (bridge, rx) = cleanup_probe();
    let token = TokenLease::new(bridge, "owned-token".into());
    let insertion = begin_captured(Ok(token)).await.unwrap();
    let finish = insertion.finish("never-polled".into());
    let thread = std::thread::current().id();
    drop(insertion);
    assert!(rx.try_recv().is_err());
    drop(finish);
    assert_cleanup(rx, thread);
}
