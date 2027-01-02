//! Handles COM initialization and cleanup.

use std::{cell::RefCell, marker::PhantomData};

use windows::Win32::{
    Foundation::{CO_E_NOTINITIALIZED, E_UNEXPECTED, RPC_E_CHANGED_MODE, S_FALSE, S_OK},
    System::Com::{CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED},
};

use super::wasapi::logic::{
    classify_coinit_hresult, ComInitOutcome, HRESULT_RPC_E_CHANGED_MODE, HRESULT_S_FALSE,
    HRESULT_S_OK,
};

const _: () = assert!(S_OK.0 == HRESULT_S_OK);
const _: () = assert!(S_FALSE.0 == HRESULT_S_FALSE);
const _: () = assert!(RPC_E_CHANGED_MODE.0 == HRESULT_RPC_E_CHANGED_MODE);

thread_local!(static COM_INITIALIZED: RefCell<Option<ComInitialized>> = const { RefCell::new(None) });

/// RAII object that guards the fact that COM is initialized on this thread.
///
/// We store a raw pointer `PhantomData` to keep the guard `!Send` and `!Sync`.
struct ComInitialized {
    _ptr: PhantomData<*mut ()>,
}

impl Drop for ComInitialized {
    fn drop(&mut self) {
        // SAFETY: only successful S_OK/S_FALSE calls install this guard.
        unsafe { CoUninitialize() };
    }
}

/// RAII wrapper for COM-allocated wide strings freed with `CoTaskMemFree`.
pub(super) struct ComString(pub windows::core::PWSTR);

impl Drop for ComString {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.as_ptr() as *mut _)) }
    }
}

/// Ensures that COM is initialized in this thread.
#[allow(dead_code)]
pub fn com_initialized() {
    try_com_initialized().expect("cpal: COM initialization failed");
}

/// Fallible entry point for enumeration and the stream startup handshake.
/// TLS cleanup runs after the worker's stack (including every COM interface) is gone.
///
/// Failed `CoInitializeEx` calls are not cached permanently and never register a
/// `CoUninitialize` call. Uses `try_with` so access during TLS teardown returns
/// `CO_E_NOTINITIALIZED` instead of panicking.
pub(super) fn try_com_initialized() -> Result<(), windows::core::Error> {
    COM_INITIALIZED
        .try_with(|slot| {
            let mut guard = slot
                .try_borrow_mut()
                .map_err(|_| windows::core::Error::from_hresult(E_UNEXPECTED))?;
            if guard.is_some() {
                return Ok(());
            }
            // Try to initialize COM with STA by default to avoid compatibility issues with the
            // ASIO backend (where CoInitialize() is called by the ASIO SDK) or winit (where
            // drag and drop requires STA).
            // This call can return RPC_E_CHANGED_MODE if another library initialized COM with MTA.
            // Reuse that apartment. This does not marshal any interface: callers must keep every
            // MMDevice interface in the thread that obtained it.
            let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            match classify_coinit_hresult(hr.0) {
                Ok(ComInitOutcome::OwnedApartment) => {
                    *guard = Some(ComInitialized { _ptr: PhantomData });
                    Ok(())
                }
                // The caller owns this MTA and may uninitialize it before the next
                // enumeration. Revalidate it on every entry without balancing it.
                Ok(ComInitOutcome::ReuseExistingApartment) => Ok(()),
                Err(err_hr) => Err(windows::core::Error::from_hresult(
                    windows::core::HRESULT(err_hr),
                )),
            }
        })
        .unwrap_or_else(|_| Err(windows::core::Error::from_hresult(CO_E_NOTINITIALIZED)))
}
