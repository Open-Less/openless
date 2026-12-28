use std::time::Duration;

use openless_windows::ime_protocol::{
    classify_protocol_probe, classify_query_reply as classify_wire_query_reply,
    classify_submit_ack, is_failed_hresult, next_submit_token, ImeSubmitOp, ImeSubmitStatus,
    QueryReply, SubmitAck, IME_STATUS_PROTOCOL_VERSION,
};

pub const IME_CLIENT_WAIT_TIMEOUT: Duration = Duration::from_millis(700);

pub const IME_SUBMIT_TIMEOUT: Duration = Duration::from_millis(5000);
const IME_SEND_TIMEOUT_MS: u32 = 2000;
const IME_QUERY_SEND_TIMEOUT_MS: u32 = 500;
const IME_QUERY_INTERVAL: Duration = Duration::from_millis(10);
const IME_WINDOW_RETRY_INTERVAL: Duration = Duration::from_millis(25);

fn diagnostic_build_id() -> &'static str {
    let value = option_env!("OPENLESS_BUILD_ID").unwrap_or("unbound");
    if value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        value
    } else {
        "unbound"
    }
}

fn emit_tsf_diagnostic_probe(
    probe_id: &str,
    hypothesis_ids: &str,
    session_id: &str,
    event: &str,
    outcome: &str,
    safe_fields: String,
) {
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    log::info!(
        target: "diagnosing-bugs",
        "{{\"schema\":\"diagnosing-bugs.v1\",\"session_id\":\"{}\",\"run_id\":\"tsf-runtime-{}\",\"build_id\":\"{}\",\"protocol_revision\":\"0x{:08X}\",\"probe_id\":\"{}\",\"hypothesis_ids\":{},\"event\":\"{}\",\"outcome\":\"{}\",\"safe\":{{{}}},\"ts\":{}}}",
        session_id,
        std::process::id(),
        diagnostic_build_id(),
        IME_STATUS_PROTOCOL_VERSION,
        probe_id,
        hypothesis_ids,
        event,
        outcome,
        safe_fields,
        ts,
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowsImeIpcError {
    NoReadyClient,
    TargetChanged,
    Busy(String),
    OutcomeUnknown(String),
    Protocol(String),
    Io(String),
}

impl std::fmt::Display for WindowsImeIpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Busy(message)
            | Self::OutcomeUnknown(message)
            | Self::Protocol(message)
            | Self::Io(message) => {
                write!(f, "{message}")
            }
            Self::TargetChanged => write!(f, "dictation target changed before TSF submission"),
            Self::NoReadyClient => write!(f, "no OpenLess IME client is ready"),
        }
    }
}

impl std::error::Error for WindowsImeIpcError {}

impl WindowsImeIpcError {
    pub fn is_outcome_unknown(&self) -> bool {
        matches!(self, Self::OutcomeUnknown(_))
    }
}

pub type WindowsImeIpcResult<T> = Result<T, WindowsImeIpcError>;

fn classify_submit_reply(reply: u32) -> WindowsImeIpcResult<Option<ImeSubmitStatus>> {
    match classify_submit_ack(reply) {
        SubmitAck::Accepted => Ok(None),
        SubmitAck::Busy => Err(WindowsImeIpcError::Busy(
            "IME is busy handling another submission".to_string(),
        )),
        SubmitAck::BadRequest => Err(WindowsImeIpcError::Protocol(
            "IME rejected the submit payload; the target process may still have an older OpenLessIme.dll loaded; restart the target app after updating OpenLess"
                .to_string(),
        )),
        SubmitAck::NotDispatched => Ok(Some(ImeSubmitStatus::NotDispatched)),
        SubmitAck::Ambiguous(other) => Err(WindowsImeIpcError::OutcomeUnknown(format!(
            "ambiguous IME submit reply 0x{other:08X}"
        ))),
    }
}

fn classify_query_reply(reply: u32) -> WindowsImeIpcResult<Option<ImeSubmitStatus>> {
    match classify_wire_query_reply(reply) {
        QueryReply::Pending => Ok(None),
        QueryReply::Status(status) => Ok(Some(status)),
        QueryReply::OutcomeUnknown(code) if is_failed_hresult(code) => {
            Err(WindowsImeIpcError::OutcomeUnknown(format!(
                "native IME submission outcome is unknown after hresult:0x{code:08X}"
            )))
        }
        QueryReply::OutcomeUnknown(other) => Err(WindowsImeIpcError::OutcomeUnknown(format!(
            "ambiguous post-dispatch reply 0x{other:08X}"
        ))),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ImeWindow {
    hwnd: isize,
    process_id: u32,
    thread_id: u32,
}

fn ordered_ime_windows(
    target: ImeSubmitTarget,
    windows: &[ImeWindow],
    allow_same_process_fallback: bool,
) -> Vec<ImeWindow> {
    let mut ordered = windows
        .iter()
        .copied()
        .filter(|window| {
            window.process_id == target.process_id
                && (window.thread_id == target.thread_id || allow_same_process_fallback)
        })
        .collect::<Vec<_>>();
    ordered.sort_by_key(|window| window.thread_id != target.thread_id);
    ordered
}

#[cfg(test)]
fn select_ime_window(
    target: ImeSubmitTarget,
    windows: &[ImeWindow],
    allow_same_process_fallback: bool,
) -> Option<ImeWindow> {
    ordered_ime_windows(target, windows, allow_same_process_fallback)
        .into_iter()
        .next()
}

fn select_ime_window_with_probe<F>(
    target: ImeSubmitTarget,
    windows: &[ImeWindow],
    allow_same_process_fallback: bool,
    mut probe: F,
) -> WindowsImeIpcResult<Option<ImeWindow>>
where
    F: FnMut(ImeWindow) -> WindowsImeIpcResult<()>,
{
    let candidates = ordered_ime_windows(target, windows, allow_same_process_fallback);
    if candidates.is_empty() {
        return Ok(None);
    }

    let mut last_error = None;
    for window in candidates {
        match probe(window) {
            Ok(()) => return Ok(Some(window)),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.expect("non-empty candidate list must produce a probe result"))
}

fn classify_protocol_probe_reply(reply: u32) -> WindowsImeIpcResult<()> {
    if classify_protocol_probe(reply) {
        Ok(())
    } else {
        Err(WindowsImeIpcError::Protocol(format!(
            "the target process has no current OpenLessIme.dll protocol; protocol probe returned 0x{reply:08X}"
        )))
    }
}

#[derive(Debug, Clone)]
pub struct ImeSubmitRequest {
    pub session_id: String,
    pub text: String,
    pub target: Option<ImeSubmitTarget>,
    pub op: ImeSubmitOp,
    pub composition_owner: u32,
    pub composition_process_id: u32,
    pub allow_same_process_fallback: bool,
}

impl ImeSubmitRequest {
    pub(crate) fn plain_commit(
        session_id: String,
        text: String,
        target: Option<ImeSubmitTarget>,
        composition_process_id: u32,
    ) -> Self {
        Self {
            session_id,
            text,
            target,
            op: ImeSubmitOp::Commit,
            composition_owner: 0,
            composition_process_id,
            allow_same_process_fallback: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImeSubmitTarget {
    pub process_id: u32,
    pub thread_id: u32,
    pub window_handle: usize,
}

pub async fn submit_text(
    request: ImeSubmitRequest,
    can_dispatch: impl Fn() -> bool + Send + 'static,
) -> WindowsImeIpcResult<ImeSubmitStatus> {
    use crate::hang_diagnostics::{Event, Facts, Operation, Outcome, Probe};
    let operation = Operation::new(Probe::P4);
    let _scope = operation.scope();
    operation.mark(Event::Requested);
    let result = tokio::task::spawn_blocking(move || {
        let _worker_scope = operation.scope();
        operation.mark(Event::Entered);
        let result = windows_message::submit_text_to_window(request, operation, can_dispatch);
        operation.record(
            Event::Returned,
            match &result {
                Ok(_) => Outcome::Returned,
                Err(error) if error.is_outcome_unknown() => Outcome::Unknown,
                Err(_) => Outcome::Error,
            },
            Facts {
                value: match &result {
                    Ok(ImeSubmitStatus::Committed) => 1,
                    Ok(ImeSubmitStatus::NotDispatched) => 2,
                    Ok(ImeSubmitStatus::CompositionConflict) => 3,
                    Ok(ImeSubmitStatus::CompositionRecoveryRequired) => 4,
                    Err(_) => 0,
                },
                ..Facts::default()
            },
        );
        result
    })
    .await
    .map_err(|error| {
        WindowsImeIpcError::OutcomeUnknown(format!("IME submit task failed: {error}"))
    });
    if result.is_err() {
        operation.record(Event::Returned, Outcome::Unknown, Facts::default());
    }
    result?
}

mod windows_message {
    use std::ffi::c_void;
    use std::time::Instant;
    use windows::Win32::Foundation::{SetLastError, ERROR_SUCCESS};

    use super::{
        classify_protocol_probe_reply, classify_query_reply, classify_submit_ack,
        classify_submit_reply, emit_tsf_diagnostic_probe, next_submit_token,
        select_ime_window_with_probe, ImeSubmitRequest, ImeSubmitTarget, ImeWindow,
        WindowsImeIpcError, WindowsImeIpcResult, IME_CLIENT_WAIT_TIMEOUT, IME_QUERY_INTERVAL,
        IME_QUERY_SEND_TIMEOUT_MS, IME_SEND_TIMEOUT_MS, IME_SUBMIT_TIMEOUT,
        IME_WINDOW_RETRY_INTERVAL,
    };
    use openless_windows::ime_protocol::{
        classify_protocol_probe, encode_composition_submit_payload, encode_query_payload,
        ImeSubmitStatus, SubmitAck, IME_COPYDATA_QUERY, IME_COPYDATA_VERSION, IME_MAX_SUBMIT_BYTES,
        OPENLESS_IME_MESSAGE_WINDOW_CLASS,
    };

    const HWND_MESSAGE: isize = -3;
    const WM_COPYDATA: u32 = 0x004A;
    const SMTO_ABORTIFHUNG: u32 = 0x0002;
    const ERROR_ACCESS_DENIED: u32 = 5;
    const ERROR_TIMEOUT: u32 = 1460;
    const MAX_ENUMERATED_WINDOWS: usize = 4096;

    #[repr(C)]
    struct CopyDataStruct {
        dw_data: usize,
        cb_data: u32,
        lp_data: *const c_void,
    }

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowExW(
            hWndParent: isize,
            hWndChildAfter: isize,
            lpszClass: *const u16,
            lpszWindow: *const u16,
        ) -> isize;
        fn GetWindowThreadProcessId(hWnd: isize, lpdwProcessId: *mut u32) -> u32;
        fn SendMessageTimeoutW(
            hWnd: isize,
            Msg: u32,
            wParam: usize,
            lParam: isize,
            fuFlags: u32,
            uTimeout: u32,
            lpdwResult: *mut usize,
        ) -> isize;
    }

    enum SendFailure {
        TimedOut,
        Failed(u32),
    }

    fn verify_protocol_version(hwnd: isize, timeout_ms: u32) -> WindowsImeIpcResult<()> {
        match send_copy_data(hwnd, IME_COPYDATA_VERSION, &[], timeout_ms) {
            Ok(reply) if classify_protocol_probe(reply) => {
                emit_tsf_diagnostic_probe(
                    "P1",
                    "[\"H1\",\"H2\"]",
                    "runtime",
                    "protocol_probe",
                    "current",
                    format!("\"raw_status\":\"0x{reply:08X}\""),
                );
                log::debug!(
                    "[windows-ime] protocol probe status=current raw_status=0x{:08X}",
                    reply,
                );
                Ok(())
            }
            Ok(reply) => {
                emit_tsf_diagnostic_probe(
                    "P1",
                    "[\"H1\",\"H2\"]",
                    "runtime",
                    "protocol_probe",
                    "rejected",
                    format!("\"raw_status\":\"0x{reply:08X}\""),
                );
                log::warn!(
                    "[windows-ime] protocol probe status=stale_or_unknown raw_status=0x{:08X}",
                    reply,
                );
                classify_protocol_probe_reply(reply)
            }
            Err(SendFailure::TimedOut) => {
                emit_tsf_diagnostic_probe(
                    "P1",
                    "[\"H1\",\"H2\"]",
                    "runtime",
                    "protocol_probe",
                    "timeout",
                    "\"error_class\":\"timeout\"".to_string(),
                );
                Err(WindowsImeIpcError::Protocol(
                    "the target process did not answer the OpenLessIme.dll protocol probe"
                        .to_string(),
                ))
            }
            Err(SendFailure::Failed(code)) => {
                emit_tsf_diagnostic_probe(
                    "P1",
                    "[\"H1\",\"H2\"]",
                    "runtime",
                    "protocol_probe",
                    "not_delivered",
                    format!("\"error_code\":{}", code),
                );
                Err(WindowsImeIpcError::Io(format!(
                    "sending the OpenLessIme.dll protocol probe failed: OS error {code}"
                )))
            }
        }
    }

    pub fn submit_text_to_window(
        request: ImeSubmitRequest,
        operation: crate::hang_diagnostics::Operation,
        can_dispatch: impl Fn() -> bool,
    ) -> WindowsImeIpcResult<ImeSubmitStatus> {
        let target = request.target.ok_or(WindowsImeIpcError::NoReadyClient)?;
        let token = next_submit_token();
        let payload = if request.op == openless_windows::ime_protocol::ImeSubmitOp::Commit {
            openless_windows::ime_protocol::encode_commit_submit_payload(
                token,
                request.composition_process_id,
                target.window_handle as u64,
                &request.text,
            )
        } else {
            encode_composition_submit_payload(
                token,
                request.composition_owner,
                request.composition_process_id,
                target.window_handle as u64,
                &request.text,
            )
        };
        if payload.len() > IME_MAX_SUBMIT_BYTES {
            return Err(WindowsImeIpcError::Protocol(format!(
                "text is too large for one IME submit ({} bytes)",
                payload.len()
            )));
        }

        let window = find_ime_window_with_retry(target, request.allow_same_process_fallback)?;
        operation.mark(crate::hang_diagnostics::Event::WindowFound);
        log::info!(
            "[windows-ime] submit begin op={} target_pid={} target_tid={} target_hwnd=0x{:X} ime_pid={} ime_tid={} owner={} process={} payload_bytes={} same_process_fallback={}",
            request.op.label(),
            target.process_id,
            target.thread_id,
            target.window_handle,
            window.process_id,
            window.thread_id,
            request.composition_owner,
            request.composition_process_id,
            payload.len(),
            request.allow_same_process_fallback,
        );

        let deadline = Instant::now() + IME_CLIENT_WAIT_TIMEOUT;
        let reply = openless_windows::ime_protocol::submit_when_ready(
            || {
                if !can_dispatch() {
                    return Err(WindowsImeIpcError::TargetChanged);
                }
                // A destroyed HWND may be reused during a busy interval.
                if !same_process_and_thread(window) {
                    return Err(WindowsImeIpcError::NoReadyClient);
                }
                send_copy_data(
                    window.hwnd,
                    request.op.copydata_tag(),
                    &payload,
                    IME_SEND_TIMEOUT_MS,
                )
                .map_err(|failure| match failure {
                    SendFailure::TimedOut => WindowsImeIpcError::OutcomeUnknown(
                        "OpenLess IME did not acknowledge the submit in time".to_string(),
                    ),
                    SendFailure::Failed(ERROR_ACCESS_DENIED) => WindowsImeIpcError::Io(
                        "IME window refused the message (target runs at a higher integrity level)"
                            .to_string(),
                    ),
                    SendFailure::Failed(code) => WindowsImeIpcError::OutcomeUnknown(format!(
                        "IME submit could not be verified: OS error {code}"
                    )),
                })
            },
            || {
                if deadline.saturating_duration_since(Instant::now()) <= IME_WINDOW_RETRY_INTERVAL {
                    return false;
                }
                std::thread::sleep(IME_WINDOW_RETRY_INTERVAL);
                Instant::now() < deadline
            },
        )?;
        let ack = classify_submit_ack(reply);
        operation.record(
            crate::hang_diagnostics::Event::SubmitAck,
            match ack {
                SubmitAck::Accepted => crate::hang_diagnostics::Outcome::Accepted,
                SubmitAck::Busy | SubmitAck::BadRequest | SubmitAck::NotDispatched => {
                    crate::hang_diagnostics::Outcome::Rejected
                }
                SubmitAck::Ambiguous(_) => crate::hang_diagnostics::Outcome::Unknown,
            },
            crate::hang_diagnostics::Facts::default(),
        );
        log::info!(
            "[windows-ime] submit ack op={} raw_status=0x{:08X}",
            request.op.label(),
            reply,
        );
        emit_tsf_diagnostic_probe(
            "P3",
            "[\"H4\"]",
            &request.session_id,
            "submit_ack",
            ack.diagnostic_label(),
            format!(
                "\"op\":\"{}\",\"raw_status\":\"0x{reply:08X}\"",
                request.op.label()
            ),
        );
        if let Some(status) = classify_submit_reply(reply)? {
            return Ok(status);
        }

        let deadline = Instant::now() + IME_SUBMIT_TIMEOUT;
        let query = encode_query_payload(token, request.composition_process_id);
        struct QueryCount(crate::hang_diagnostics::Operation, u64);
        impl Drop for QueryCount {
            fn drop(&mut self) {
                self.0.record(
                    crate::hang_diagnostics::Event::QueryCount,
                    crate::hang_diagnostics::Outcome::Observed,
                    crate::hang_diagnostics::Facts {
                        value: self.1,
                        ..Default::default()
                    },
                );
            }
        }
        let mut query_count = QueryCount(operation, 0);
        loop {
            std::thread::sleep(IME_QUERY_INTERVAL);
            query_count.1 += 1;
            if !same_process_and_thread(window) {
                return Err(WindowsImeIpcError::OutcomeUnknown(
                    "The IME owner changed before acknowledging the edit".into(),
                ));
            }
            match send_copy_data(
                window.hwnd,
                IME_COPYDATA_QUERY,
                &query,
                IME_QUERY_SEND_TIMEOUT_MS,
            ) {
                Ok(reply) => {
                    log::debug!(
                        "[windows-ime] submit query op={} raw_status=0x{:08X}",
                        request.op.label(),
                        reply,
                    );
                    if let Some(status) = classify_query_reply(reply)? {
                        emit_tsf_diagnostic_probe(
                            "P3",
                            "[\"H4\"]",
                            &request.session_id,
                            "submit_complete",
                            match status {
                                ImeSubmitStatus::Committed => "committed",
                                ImeSubmitStatus::NotDispatched => "not_dispatched",
                                ImeSubmitStatus::CompositionConflict => "composition_conflict",
                                ImeSubmitStatus::CompositionRecoveryRequired => {
                                    "composition_recovery_required"
                                }
                            },
                            format!(
                                "\"op\":\"{}\",\"raw_status\":\"0x{reply:08X}\"",
                                request.op.label()
                            ),
                        );
                        log::info!(
                            "[windows-ime] submit complete op={} status={:?}",
                            request.op.label(),
                            status,
                        );
                        return Ok(status);
                    }
                }
                Err(SendFailure::TimedOut) => {}
                Err(SendFailure::Failed(code)) => {
                    return Err(WindowsImeIpcError::OutcomeUnknown(format!(
                        "IME window went away after submit dispatch: OS error {code}"
                    )));
                }
            }
            if Instant::now() >= deadline {
                return Err(WindowsImeIpcError::OutcomeUnknown(
                    "OpenLess IME IPC timed out after submit dispatch".to_string(),
                ));
            }
        }
    }

    fn find_ime_window_with_retry(
        target: ImeSubmitTarget,
        allow_same_process_fallback: bool,
    ) -> WindowsImeIpcResult<ImeWindow> {
        let deadline = Instant::now() + IME_CLIENT_WAIT_TIMEOUT;
        let mut last_probe_error = None;
        loop {
            let windows = enumerate_ime_windows();
            log::debug!(
                "[windows-ime] discover target_pid={} target_tid={} candidates={} same_process_fallback={}",
                target.process_id,
                target.thread_id,
                windows.len(),
                allow_same_process_fallback,
            );
            match select_ime_window_with_probe(
                target,
                &windows,
                allow_same_process_fallback,
                |window| {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    let timeout_ms = remaining.as_millis().min(u32::MAX as u128) as u32;
                    let result = if timeout_ms == 0 {
                        Err(WindowsImeIpcError::Protocol(
                            "the IME protocol probe deadline expired".to_string(),
                        ))
                    } else {
                        verify_protocol_version(window.hwnd, timeout_ms)
                    };
                    if let Err(error) = &result {
                        log::debug!(
                            "[windows-ime] protocol candidate rejected pid={} tid={} hwnd=0x{:X} error={}",
                            window.process_id,
                            window.thread_id,
                            window.hwnd,
                            error,
                        );
                    }
                    emit_tsf_diagnostic_probe(
                        "P2",
                        "[\"H1\",\"H3\"]",
                        "runtime",
                        "ime_candidate_probe",
                        if result.is_ok() { "accepted" } else { "rejected" },
                        format!(
                            "\"candidate_pid\":{},\"candidate_tid\":{},\"target_pid\":{},\"target_tid\":{},\"same_process_fallback\":{}",
                            window.process_id,
                            window.thread_id,
                            target.process_id,
                            target.thread_id,
                            allow_same_process_fallback,
                        ),
                    );
                    result
                },
            ) {
                Ok(Some(window)) => {
                    if window.thread_id != target.thread_id {
                        log::info!(
                            "[windows-ime] no IME window on target thread {}; using current same-process thread {}",
                            target.thread_id,
                            window.thread_id
                        );
                    } else {
                        log::debug!(
                            "[windows-ime] selected current exact target thread pid={} tid={}",
                            window.process_id,
                            window.thread_id,
                        );
                    }
                    return Ok(window);
                }
                Ok(None) => {}
                Err(error) => {
                    last_probe_error = Some(error);
                }
            }

            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                if let Some(error) = last_probe_error {
                    return Err(error);
                }
                log::warn!(
                    "[windows-ime] no message window for target_pid={} target_tid={} after {:?}",
                    target.process_id,
                    target.thread_id,
                    IME_CLIENT_WAIT_TIMEOUT,
                );
                return Err(WindowsImeIpcError::NoReadyClient);
            }
            std::thread::sleep(remaining.min(IME_WINDOW_RETRY_INTERVAL));
        }
    }

    fn enumerate_ime_windows() -> Vec<ImeWindow> {
        let class_name = OPENLESS_IME_MESSAGE_WINDOW_CLASS
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<u16>>();

        let mut windows = Vec::new();
        let mut previous = 0isize;
        for _ in 0..MAX_ENUMERATED_WINDOWS {
            let hwnd = unsafe {
                FindWindowExW(
                    HWND_MESSAGE,
                    previous,
                    class_name.as_ptr(),
                    std::ptr::null(),
                )
            };
            if hwnd == 0 {
                break;
            }
            let mut process_id = 0u32;
            let thread_id = unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) };
            if thread_id != 0 && process_id != 0 {
                windows.push(ImeWindow {
                    hwnd,
                    process_id,
                    thread_id,
                });
            }
            previous = hwnd;
        }
        windows
    }

    fn same_process_and_thread(window: ImeWindow) -> bool {
        let mut pid = 0;
        // SAFETY: pid is valid writable storage for the duration of this call.
        let tid = unsafe { GetWindowThreadProcessId(window.hwnd, &mut pid) };
        tid != 0 && tid == window.thread_id && pid == window.process_id
    }

    fn send_copy_data(
        hwnd: isize,
        kind: usize,
        payload: &[u8],
        timeout_ms: u32,
    ) -> Result<u32, SendFailure> {
        let data = CopyDataStruct {
            dw_data: kind,
            cb_data: payload.len() as u32,
            lp_data: payload.as_ptr().cast(),
        };
        let mut reply = 0usize;
        let delivered = unsafe {
            // A timeout need not set last-error. Never inherit an earlier
            // ACCESS_DENIED and misclassify an uncertain write as rejected.
            SetLastError(ERROR_SUCCESS);
            SendMessageTimeoutW(
                hwnd,
                WM_COPYDATA,
                0,
                &data as *const CopyDataStruct as isize,
                SMTO_ABORTIFHUNG,
                timeout_ms,
                &mut reply,
            )
        };
        if delivered != 0 {
            return Ok(reply as u32);
        }

        match std::io::Error::last_os_error()
            .raw_os_error()
            .map(|code| code as u32)
        {
            None | Some(0) | Some(ERROR_TIMEOUT) => Err(SendFailure::TimedOut),
            Some(code) => Err(SendFailure::Failed(code)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openless_windows::ime_protocol::{
        IME_STATUS_ACCEPTED, IME_STATUS_BAD_REQUEST, IME_STATUS_BUSY, IME_STATUS_COMMITTED,
        IME_STATUS_COMPOSITION_CONFLICT, IME_STATUS_COMPOSITION_RECOVERY_REQUIRED,
        IME_STATUS_NOT_DISPATCHED, IME_STATUS_PENDING, IME_STATUS_UNKNOWN_TOKEN,
    };

    fn window(hwnd: isize, process_id: u32, thread_id: u32) -> ImeWindow {
        ImeWindow {
            hwnd,
            process_id,
            thread_id,
        }
    }

    #[test]
    fn submit_timeout_stays_within_followup_stall_budget() {
        assert_eq!(IME_SUBMIT_TIMEOUT, Duration::from_millis(5000));
    }

    #[test]
    fn only_post_dispatch_failures_have_unknown_outcomes() {
        assert!(WindowsImeIpcError::OutcomeUnknown("fixture".to_string()).is_outcome_unknown());
        assert!(!WindowsImeIpcError::NoReadyClient.is_outcome_unknown());
        let busy = WindowsImeIpcError::Busy("busy".to_string());
        assert!(matches!(busy, WindowsImeIpcError::Busy(_)));
        assert!(!busy.is_outcome_unknown());
    }

    #[test]
    fn submit_tokens_are_nonzero_and_change_between_submits() {
        let first = next_submit_token();
        let second = next_submit_token();
        assert_ne!(first, 0);
        assert_ne!(second, 0);
        assert_ne!(first, second);
    }

    #[test]
    fn exact_thread_window_wins_over_same_process_window() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [
            window(1, 4321, 1111),
            window(2, 1234, 9999),
            window(3, 1234, 5678),
        ];
        assert_eq!(select_ime_window(target, &windows, true), Some(windows[2]));
    }

    #[test]
    fn same_process_window_is_used_only_for_explicit_recovery() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 4321, 5678), window(2, 1234, 9999)];
        assert_eq!(select_ime_window(target, &windows, true), Some(windows[1]));
        assert_eq!(select_ime_window(target, &windows, false), None);
        assert_eq!(select_ime_window(target, &windows[..1], true), None);
    }

    #[test]
    fn composition_requires_a_window_on_the_captured_thread() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 4321, 5678), window(2, 1234, 9999)];
        assert_eq!(select_ime_window(target, &windows, false), None);
    }

    #[test]
    fn protocol_candidates_keep_exact_thread_first() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [
            window(1, 1234, 9999),
            window(2, 1234, 5678),
            window(3, 1234, 9999),
        ];
        assert_eq!(
            ordered_ime_windows(target, &windows, true),
            vec![windows[1], windows[0], windows[2]]
        );
    }

    #[test]
    fn stale_protocol_candidate_is_skipped_for_current_candidate() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 1234, 5678), window(2, 1234, 5678)];
        let mut probed = Vec::new();
        let selected = select_ime_window_with_probe(target, &windows, false, |candidate| {
            probed.push(candidate.hwnd);
            if candidate.hwnd == 2 {
                Ok(())
            } else {
                classify_protocol_probe_reply(0x4F4C_0005)
            }
        })
        .expect("a current candidate should be selected");
        assert_eq!(selected, Some(windows[1]));
        assert_eq!(probed, vec![1, 2]);
    }

    #[test]
    fn current_protocol_candidate_short_circuits_probe() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 1234, 5678), window(2, 1234, 5678)];
        let mut probed = Vec::new();
        let selected = select_ime_window_with_probe(target, &windows, false, |candidate| {
            probed.push(candidate.hwnd);
            Ok(())
        })
        .expect("the first current candidate should be selected");
        assert_eq!(selected, Some(windows[0]));
        assert_eq!(probed, vec![1]);
    }

    #[test]
    fn ordinary_probe_does_not_cross_same_process_threads() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 1234, 9999)];
        let mut probed = Vec::new();
        assert_eq!(
            select_ime_window_with_probe(target, &windows, false, |candidate| {
                probed.push(candidate.hwnd);
                Ok(())
            })
            .expect("no eligible candidate is not a probe error"),
            None
        );
        assert!(probed.is_empty());
    }

    #[test]
    fn recovery_probe_can_cross_to_same_process_thread() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 4321, 5678), window(2, 1234, 9999)];
        let selected = select_ime_window_with_probe(target, &windows, true, |_| Ok(()))
            .expect("same-process recovery candidate should be eligible");
        assert_eq!(selected, Some(windows[1]));
    }

    #[test]
    fn all_protocol_candidates_return_the_last_probe_error() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 1234, 5678), window(2, 1234, 5678)];
        let error = select_ime_window_with_probe(target, &windows, false, |candidate| {
            Err(WindowsImeIpcError::Protocol(format!(
                "stale hwnd={}",
                candidate.hwnd
            )))
        })
        .expect_err("all stale candidates should preserve a definite protocol error");
        assert_eq!(
            error,
            WindowsImeIpcError::Protocol("stale hwnd=2".to_string())
        );
    }

    #[test]
    fn no_eligible_protocol_candidate_is_not_a_probe_failure() {
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 0,
        };
        let windows = [window(1, 4321, 5678)];
        assert_eq!(
            select_ime_window_with_probe(target, &windows, true, |_| {
                panic!("other-process windows must not be probed")
            })
            .expect("other-process windows are ineligible"),
            None
        );
    }

    #[test]
    fn protocol_probe_accepts_only_the_current_version() {
        assert_eq!(
            classify_protocol_probe_reply(IME_STATUS_PROTOCOL_VERSION),
            Ok(())
        );
        for reply in [
            0,
            0x4F4C_0005,
            0x4F4C_000A,
            IME_STATUS_BUSY,
            IME_STATUS_BAD_REQUEST,
        ] {
            assert!(matches!(
                classify_protocol_probe_reply(reply),
                Err(WindowsImeIpcError::Protocol(_))
            ));
        }
        let target = ImeSubmitTarget {
            process_id: 1234,
            thread_id: 5678,
            window_handle: 99,
        };
        let windows = [window(1, 1234, 5678)];
        assert!(matches!(
            select_ime_window_with_probe(target, &windows, false, |_| {
                classify_protocol_probe_reply(0x4F4C_000A)
            }),
            Err(WindowsImeIpcError::Protocol(_))
        ));
    }

    #[test]
    fn submit_reply_maps_busy_preflight_and_ambiguous_acks() {
        assert_eq!(classify_submit_reply(IME_STATUS_ACCEPTED), Ok(None));
        assert_eq!(
            classify_submit_reply(IME_STATUS_NOT_DISPATCHED),
            Ok(Some(ImeSubmitStatus::NotDispatched))
        );
        let busy = classify_submit_reply(IME_STATUS_BUSY).unwrap_err();
        assert!(matches!(busy, WindowsImeIpcError::Busy(_)));
        assert!(!busy.is_outcome_unknown());
        assert!(matches!(
            classify_submit_reply(IME_STATUS_BAD_REQUEST),
            Err(WindowsImeIpcError::Protocol(_))
        ));
        for reply in [
            0,
            0x8007_000E,
            0x8007_0718,
            IME_STATUS_PENDING,
            IME_STATUS_COMMITTED,
            IME_STATUS_UNKNOWN_TOKEN,
            IME_STATUS_COMPOSITION_CONFLICT,
            IME_STATUS_COMPOSITION_RECOVERY_REQUIRED,
            IME_STATUS_PROTOCOL_VERSION,
            0x8000_4005,
            0x8007_05B4,
            0x8007_04C7,
            0x8007_03E3,
            0x1234,
        ] {
            assert!(
                matches!(
                    classify_submit_reply(reply),
                    Err(WindowsImeIpcError::OutcomeUnknown(_))
                ),
                "reply 0x{reply:08X}"
            );
        }
    }

    #[test]
    fn query_reply_maps_distinct_statuses_and_treats_failures_as_outcome_unknown() {
        assert_eq!(classify_query_reply(IME_STATUS_PENDING), Ok(None));
        assert_eq!(
            classify_query_reply(IME_STATUS_COMMITTED),
            Ok(Some(ImeSubmitStatus::Committed))
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_NOT_DISPATCHED),
            Ok(Some(ImeSubmitStatus::NotDispatched))
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_COMPOSITION_CONFLICT),
            Ok(Some(ImeSubmitStatus::CompositionConflict))
        );
        assert_eq!(
            classify_query_reply(IME_STATUS_COMPOSITION_RECOVERY_REQUIRED),
            Ok(Some(ImeSubmitStatus::CompositionRecoveryRequired))
        );
        for reply in [
            0,
            IME_STATUS_UNKNOWN_TOKEN,
            IME_STATUS_ACCEPTED,
            IME_STATUS_BAD_REQUEST,
            IME_STATUS_BUSY,
            0x8000_4005,
            0x8007_000E,
            0x8007_04C7,
            0x8007_05B4,
            0x8007_03E3,
            0x1234,
        ] {
            assert!(
                matches!(
                    classify_query_reply(reply),
                    Err(WindowsImeIpcError::OutcomeUnknown(_))
                ),
                "reply 0x{reply:08X}"
            );
        }
    }
}
