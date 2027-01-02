use super::system::take;
use openless_dictation_contract::*;
use openless_os_common::{Document, Editor, Mutation};
use openless_values::{BoxFuture, BoxStream, SessionId};
use std::{
    ffi::{CString, c_char, c_void},
    ptr::null_mut,
    sync::Arc,
};

unsafe extern "C" {
    fn ol_scoped_app_access() -> bool;
    fn ol_target_identity(focus: *mut c_void) -> *mut c_char;
    fn ol_target_access(bundle: *const c_char) -> bool;
    fn ol_capture(selected: *mut *mut c_char) -> *mut c_void;
    fn ol_release(focus: *mut c_void);
    fn ol_continuation(focus: *mut c_void) -> *mut c_void;
    fn ol_scene(focus: *mut c_void, domain: *mut *mut c_char, terminal: *mut bool) -> *mut c_char;
    fn ol_icon(focus: *mut c_void, len: *mut usize) -> *mut u8;
    fn ol_observed(focus: *mut c_void) -> *mut c_char;
    fn ol_writable(focus: *mut c_void) -> i32;
    fn ol_enter(focus: *mut c_void, sequence: u64) -> bool;
    fn ol_copy(text: *const c_char) -> bool;
    fn ol_replace(focus: *mut c_void, text: *const c_char, next: *mut *mut c_void) -> i32;
    fn free(data: *mut c_void);
}

/// A retained, immutable AX snapshot. The native layer only mutates a new snapshot before publication.
pub struct Focus(*mut c_void);
unsafe impl Send for Focus {}
unsafe impl Sync for Focus {}
impl Drop for Focus {
    fn drop(&mut self) {
        unsafe { ol_release(self.0) }
    }
}

pub struct Accessibility;
impl Accessibility {
    /// Supply this capability to the Guide, Settings and Overview resources.
    pub fn scoped_app_access() -> bool {
        // SAFETY: The bridge queries OS availability only.
        unsafe { ol_scoped_app_access() }
    }
    pub fn icon(document: &Document<Self>, target: TargetReceipt) -> Result<Vec<u8>, HostError> {
        document.at_target(target, |_, focus| {
            let mut len = 0;
            let data = unsafe { ol_icon(focus.0, &mut len) };
            if data.is_null() {
                return Err(HostError::Unavailable);
            }
            unsafe {
                let result = std::slice::from_raw_parts(data, len).to_vec();
                free(data.cast());
                Ok(result)
            }
        })
    }
}
impl Editor for Accessibility {
    type Focus = Arc<Focus>;
    const CAN_CONTINUE: bool = true;
    fn target_access(&self, focus: &Self::Focus) -> Result<Option<TargetAccess>, HostError> {
        if !Self::scoped_app_access() {
            return Ok(None);
        }
        // SAFETY: The guard keeps the immutable snapshot alive for this call.
        let bundle =
            take(unsafe { ol_target_identity(focus.0) }).ok_or(HostError::PermissionDenied)?;
        let bundle = CString::new(bundle).map_err(|_| HostError::PermissionDenied)?;
        // SAFETY: Native code checks synchronously and retains no C pointer.
        Ok(Some(Box::new(move || unsafe {
            ol_target_access(bundle.as_ptr())
        })))
    }
    fn writable(&self, focus: &Self::Focus) -> Result<bool, HostError> {
        match unsafe { ol_writable(focus.0) } {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(HostError::StaleReceipt),
        }
    }
    fn continuation(&self, edit: &Self::Focus) -> Result<Self::Focus, HostError> {
        let next = unsafe { ol_continuation(edit.0) };
        if next.is_null() {
            return Err(HostError::StaleReceipt);
        }
        Ok(Arc::new(Focus(next)))
    }
    fn capture(&self) -> Result<(Self::Focus, String), HostError> {
        if crate::isolated() {
            return Err(HostError::PermissionDenied);
        }
        let mut selected = null_mut();
        let focus = unsafe { ol_capture(&mut selected) };
        if focus.is_null() {
            return Err(HostError::Unavailable);
        }
        Ok((
            Arc::new(Focus(focus)),
            take(selected).ok_or(HostError::Unavailable)?,
        ))
    }
    fn context(&self, target: &Self::Focus) -> Result<ForegroundScene, HostError> {
        let (mut domain, mut terminal) = (null_mut(), false);
        let app = unsafe { ol_scene(target.0, &mut domain, &mut terminal) };
        Ok(ForegroundScene {
            application: take(app).ok_or(HostError::StaleReceipt)?,
            browser_domain: take(domain),
            terminal,
        })
    }
    fn replace(
        &self,
        target: &Self::Focus,
        text: &str,
    ) -> Result<Mutation<Self::Focus>, HostError> {
        let value = CString::new(text).map_err(|_| HostError::Unsupported)?;
        let mut next = null_mut();
        Ok(
            match unsafe { ol_replace(target.0, value.as_ptr(), &mut next) } {
                1 if !next.is_null() => Mutation::Confirmed(Arc::new(Focus(next))),
                0 => Mutation::Changed,
                -1 => Mutation::Rejected,
                _ => Mutation::Uncertain,
            },
        )
    }
    fn replace_materials(
        &self,
        target: &Self::Focus,
        session: SessionId,
        parts: &[DeliveryPart],
    ) -> Result<Mutation<Self::Focus>, HostError> {
        if parts.iter().all(|p| matches!(p, DeliveryPart::Text(_))) {
            let text = parts
                .iter()
                .filter_map(|part| match part {
                    DeliveryPart::Text(t) => Some(t.as_str()),
                    _ => None,
                })
                .collect::<String>();
            return self.replace(target, &text);
        }
        Ok(match crate::materials::mixed(target.0, session, parts)? {
            0 => Mutation::Changed,
            -1 => Mutation::Rejected,
            _ => Mutation::Uncertain,
        })
    }
    fn observed(&self, target: &Self::Focus) -> Result<String, HostError> {
        take(unsafe { ol_observed(target.0) }).ok_or(HostError::StaleReceipt)
    }
}
impl Clipboard for Accessibility {
    fn references(
        &self,
        session: SessionId,
    ) -> Option<BoxStream<'static, Result<UserCopy, HostError>>> {
        crate::materials::references(session)
    }
    fn material_image(
        &self,
        session: SessionId,
        id: MaterialId,
    ) -> BoxFuture<'_, Result<Option<Vec<u8>>, HostError>> {
        Box::pin(async move { Ok(crate::materials::image(session, id)) })
    }
    fn release_references(&self, session: SessionId) {
        crate::materials::release(session)
    }

    fn copy(&self, text: String) -> BoxFuture<'_, Result<(), HostError>> {
        Box::pin(async move {
            if crate::isolated() {
                return Err(HostError::PermissionDenied);
            }
            let value = CString::new(text).map_err(|_| HostError::Unsupported)?;
            unsafe { ol_copy(value.as_ptr()) }
                .then_some(())
                .ok_or(HostError::Unavailable)
        })
    }
}
pub(crate) async fn auto_enter(
    document: &Document<Accessibility>,
    edit: EditReceipt,
    delay: u32,
) -> Result<(), AudioError> {
    let target = document
        .continuation(edit)
        .await
        .map_err(|_| AudioError::Interrupted)?;
    let sequence = unsafe { ol_input_count() };
    if delay > 0 {
        futures_timer::Delay::new(std::time::Duration::from_millis(delay.into())).await;
    }
    document
        .at_target(target, |_, s| {
            unsafe { ol_enter(s.0, sequence) }
                .then_some(())
                .ok_or(HostError::StaleReceipt)
        })
        .map_err(|_| AudioError::Interrupted)
}
unsafe extern "C" {
    fn ol_input_count() -> u64;
}

#[test]
fn paste_requires_same_target_and_verified_readback() {
    use std::process::Command;
    let scratch = tempfile::tempdir().unwrap();
    let executable = scratch.path().join("editor");
    let compiler = Command::new("/usr/bin/clang")
        .args([
            "-fobjc-arc",
            "-fblocks",
            "-framework",
            "AppKit",
            "-framework",
            "ApplicationServices",
            "-framework",
            "Carbon",
            "tests/editor.m",
            "-o",
        ])
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        compiler.status.success(),
        "{}",
        String::from_utf8_lossy(&compiler.stderr)
    );
    let test = Command::new(executable)
        .current_dir(scratch.path())
        .env("HOME", scratch.path())
        .env("CFFIXED_USER_HOME", scratch.path())
        .output()
        .unwrap();
    assert!(
        test.status.success(),
        "{}",
        String::from_utf8_lossy(&test.stderr)
    );
}
