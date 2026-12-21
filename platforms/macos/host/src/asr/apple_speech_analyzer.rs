//! Bridge to SpeechAnalyzer + SpeechTranscriber (macOS 26+, Apple Silicon).

use std::time::{Duration, Instant};

pub(super) enum Outcome {
    Text(String),
    Unsupported,
    ModelMissing,
    Stopped,
    Failed(String),
}

/// Leaves the old engine enough of the session timeout when this one hangs.
fn time_budget(duration_ms: u64) -> Duration {
    Duration::from_secs(10).max(Duration::from_millis(duration_ms / 5))
}

#[cfg(target_arch = "aarch64")]
mod ffi {
    use super::*;
    use std::ffi::{c_char, c_void, CStr, CString};

    unsafe extern "C" {
        fn openless_speech_analyzer_transcribe(
            locale: *const c_char,
            samples: *const i16,
            count: isize,
            context: *mut c_void,
            proceed: extern "C" fn(*mut c_void) -> bool,
            output: *mut *mut c_char,
        ) -> i32;
        fn openless_speech_analyzer_install(
            locale: *const c_char,
            context: *mut c_void,
            report: extern "C" fn(*mut c_void, f64),
            output: *mut *mut c_char,
        ) -> i32;
    }

    // Status values mirror apple_speech_analyzer.swift.
    unsafe fn outcome(status: i32, output: *mut c_char) -> Outcome {
        let text = if output.is_null() {
            String::new()
        } else {
            let text = CStr::from_ptr(output).to_string_lossy().into_owned();
            libc::free(output.cast());
            text
        };
        match status {
            0 => Outcome::Text(text),
            1 => Outcome::Unsupported,
            2 => Outcome::ModelMissing,
            3 => Outcome::Stopped,
            _ => Outcome::Failed(text),
        }
    }

    fn locale_arg(locale: Option<&str>) -> Option<CString> {
        locale.and_then(|locale| CString::new(locale).ok())
    }

    extern "C" fn proceed(context: *mut c_void) -> bool {
        // SAFETY: `transcribe` passes a live `&dyn Fn` for the blocking call.
        unsafe { (*context.cast::<&dyn Fn() -> bool>())() }
    }

    extern "C" fn report(context: *mut c_void, fraction: f64) {
        // SAFETY: `install` passes a live `&dyn Fn` for the blocking call.
        unsafe { (*context.cast::<&dyn Fn(f64)>())(fraction) }
    }

    pub fn transcribe(
        samples: &[i16],
        locale: Option<&str>,
        keep_going: &dyn Fn() -> bool,
    ) -> Outcome {
        let locale = locale_arg(locale);
        let mut context = keep_going;
        let mut output = std::ptr::null_mut();
        // SAFETY: every pointer outlives the call; Swift copies the samples and
        // invokes the callback only on this thread before returning.
        unsafe {
            let status = openless_speech_analyzer_transcribe(
                locale.as_ref().map_or(std::ptr::null(), |l| l.as_ptr()),
                samples.as_ptr(),
                samples.len() as isize,
                (&raw mut context).cast(),
                proceed,
                &mut output,
            );
            outcome(status, output)
        }
    }

    pub fn install(locale: Option<&str>, progress: &dyn Fn(f64)) -> Outcome {
        let locale = locale_arg(locale);
        let mut context = progress;
        let mut output = std::ptr::null_mut();
        // SAFETY: as in `transcribe`.
        unsafe {
            let status = openless_speech_analyzer_install(
                locale.as_ref().map_or(std::ptr::null(), |l| l.as_ptr()),
                (&raw mut context).cast(),
                report,
                &mut output,
            );
            outcome(status, output)
        }
    }
}

// The Intel release runner's default Xcode has no macOS 26 SDK.
#[cfg(not(target_arch = "aarch64"))]
mod ffi {
    use super::*;
    pub fn transcribe(_: &[i16], _: Option<&str>, _: &dyn Fn() -> bool) -> Outcome {
        Outcome::Unsupported
    }
    pub fn install(_: Option<&str>, _: &dyn Fn(f64)) -> Outcome {
        Outcome::Unsupported
    }
}

pub(super) use ffi::install;

pub(super) fn transcribe(
    samples: &[i16],
    duration_ms: u64,
    locale: Option<&str>,
    cancelled: &dyn Fn() -> bool,
) -> Outcome {
    let deadline = Instant::now() + time_budget(duration_ms);
    match ffi::transcribe(samples, locale, &|| {
        !cancelled() && Instant::now() < deadline
    }) {
        Outcome::Text(text) => Outcome::Text(tidy(&text)),
        Outcome::Stopped if !cancelled() => Outcome::Failed("timed out".into()),
        other => other,
    }
}

/// SpeechTranscriber puts spaces around Chinese punctuation ("不错 ，我们").
fn tidy(text: &str) -> String {
    let chars: Vec<char> = text.trim().chars().collect();
    let cjk = |index: Option<usize>| {
        index
            .and_then(|i| chars.get(i))
            .is_some_and(|c| super::is_cjk_punctuation(*c))
    };
    chars
        .iter()
        .enumerate()
        .filter(|(i, c)| **c != ' ' || !(cjk(i.checked_sub(1)) || cjk(Some(i + 1))))
        .map(|(_, c)| *c)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tidy_only_removes_spaces_next_to_cjk_punctuation() {
        assert_eq!(
            tidy("今天不错 ，我们 3点开会 。 好"),
            "今天不错，我们 3点开会。好"
        );
        assert_eq!(
            tidy("用 Blender 建模, then export."),
            "用 Blender 建模, then export."
        );
        assert_eq!(tidy(" "), "");
    }

    #[test]
    fn time_budget_scales_with_long_audio() {
        assert_eq!(time_budget(5_000), Duration::from_secs(10));
        assert_eq!(time_budget(600_000), Duration::from_secs(120));
    }

    #[test]
    fn cancellation_stops_before_the_old_engine_is_considered() {
        let outcome = transcribe(&[0; 16_000 * 30], 30_000, Some("zh-CN"), &|| true);
        // Unsupported or ModelMissing on hosts without the engine or its model.
        assert!(!matches!(outcome, Outcome::Failed(_)));
    }

    #[test]
    fn unsupported_language_is_reported_without_an_error() {
        let outcome = transcribe(&[0; 1_600], 100, Some("nl-NL"), &|| false);
        assert!(matches!(outcome, Outcome::Unsupported));
    }
}
