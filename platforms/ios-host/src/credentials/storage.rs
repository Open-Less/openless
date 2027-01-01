//! Persistence boundary for iOS/macOS Keychain items and isolated in-memory storage.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Mutex;

use openless_core::errors::{BackendError, BackendErrorCode};
use zeroize::Zeroizing;

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
pub(super) const CREDENTIALS_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.credentials.v2";
#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
pub(super) const LEGACY_CREDENTIALS_KEYCHAIN_SERVICE_V1: &str =
    "app.openless.ios.corehost.credentials.v1";
#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
pub(super) const SHARED_ACCOUNT_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.account.v2";
#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
pub(super) const LEGACY_SHARED_ACCOUNT_KEYCHAIN_SERVICE_V1: &str =
    "app.openless.ios.corehost.account.v1";
#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
// This is the installed local recovery journal service. Its name must remain stable.
pub(super) const JOURNAL_KEYCHAIN_SERVICE: &str = "app.openless.ios.corehost.sync.v2";

// Apple Security.framework OSStatus constants.
pub(super) const ERR_SEC_UNIMPLEMENTED: i32 = -4;
pub(super) const ERR_SEC_PARAM: i32 = -50;
pub(super) const ERR_SEC_USER_CANCELED: i32 = -128;
pub(super) const ERR_SEC_BAD_REQ: i32 = -909;
pub(super) const ERR_SEC_NOT_AVAILABLE: i32 = -25291;
pub(super) const ERR_SEC_READ_ONLY: i32 = -25292;
pub(super) const ERR_SEC_AUTH_FAILED: i32 = -25293;
pub(super) const ERR_SEC_NO_SUCH_KEYCHAIN: i32 = -25294;
pub(super) const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
pub(super) const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
pub(super) const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;
pub(super) const ERR_SEC_MISSING_ENTITLEMENT: i32 = -34018;

/// Persistence abstraction for Keychain items so tests stay completely isolated
/// from the host macOS Keychain.
pub trait VaultStorage: Send + Sync {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError>;
    fn save(&self, bytes: &[u8]) -> Result<(), BackendError>;
    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError>;
    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError>;
    fn remove_named(&self, account: &str) -> Result<(), BackendError>;
}

impl<T: VaultStorage + ?Sized> VaultStorage for std::sync::Arc<T> {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        (**self).load()
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        (**self).save(bytes)
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        (**self).read_named(account)
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        (**self).write_named(account, bytes)
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        (**self).remove_named(account)
    }
}

pub(super) fn is_locked_status(code: i32) -> bool {
    matches!(
        code,
        ERR_SEC_INTERACTION_NOT_ALLOWED
            | ERR_SEC_NOT_AVAILABLE
            | ERR_SEC_AUTH_FAILED
            | ERR_SEC_NO_SUCH_KEYCHAIN
            | ERR_SEC_USER_CANCELED
    )
}

/// OSStatus codes that guarantee the Keychain rejected the write or delete
/// without mutating the stored item.
pub(super) fn is_unchanged_mutation_status(code: i32) -> bool {
    is_locked_status(code)
        || matches!(
            code,
            ERR_SEC_READ_ONLY
                | ERR_SEC_DUPLICATE_ITEM
                | ERR_SEC_ITEM_NOT_FOUND
                | ERR_SEC_PARAM
                | ERR_SEC_MISSING_ENTITLEMENT
                | ERR_SEC_UNIMPLEMENTED
                | ERR_SEC_BAD_REQ
        )
}

pub(super) fn classify_read_status(code: i32) -> BackendError {
    if is_locked_status(code) {
        BackendError::new(
            BackendErrorCode::VaultLocked,
            format!("credential Keychain locked or unavailable on read ({code})"),
        )
        .retryable(true)
    } else {
        BackendError::new(
            BackendErrorCode::Platform,
            format!("credential Keychain read failed ({code})"),
        )
    }
}

pub(super) fn classify_write_status(code: i32) -> BackendError {
    if is_locked_status(code) {
        BackendError::new(
            BackendErrorCode::VaultLocked,
            format!("credential Keychain locked or unavailable on write ({code})"),
        )
        .retryable(true)
    } else if is_unchanged_mutation_status(code) {
        BackendError::new(
            BackendErrorCode::Platform,
            format!("credential Keychain write failed ({code})"),
        )
    } else {
        BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            format!("credential Keychain write outcome uncertain ({code})"),
        )
        .retryable(true)
    }
}

pub(super) fn classify_delete_status(code: i32) -> BackendError {
    if is_locked_status(code) {
        BackendError::new(
            BackendErrorCode::VaultLocked,
            format!("credential Keychain locked or unavailable on delete ({code})"),
        )
        .retryable(true)
    } else if is_unchanged_mutation_status(code) {
        BackendError::new(
            BackendErrorCode::Platform,
            format!("credential Keychain delete failed ({code})"),
        )
    } else {
        BackendError::new(
            BackendErrorCode::OutcomeUnknown,
            format!("credential Keychain delete outcome uncertain ({code})"),
        )
        .retryable(true)
    }
}

pub(super) fn is_missing_entitlement_error(err: &BackendError) -> bool {
    err.code == BackendErrorCode::Platform && err.message.contains("(-34018)")
}

#[derive(Default)]
pub struct MemoryVaultStorage {
    primary: Mutex<Option<Zeroizing<Vec<u8>>>>,
    named: Mutex<BTreeMap<String, Zeroizing<Vec<u8>>>>,
}

impl VaultStorage for MemoryVaultStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self
            .primary
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .map(|bytes| bytes.to_vec()))
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        let mut guard = self.primary.lock().unwrap_or_else(|e| e.into_inner());
        *guard = Some(Zeroizing::new(bytes.to_vec()));
        Ok(())
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Ok(self
            .named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(account)
            .map(|bytes| bytes.to_vec()))
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        self.named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(account.to_owned(), Zeroizing::new(bytes.to_vec()));
        Ok(())
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        self.named
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(account);
        Ok(())
    }
}

/// Optional volatile fallback wrapper ONLY for unsigned macOS host runs where
/// the initial Keychain access fails with `errSecMissingEntitlement` (-34018).
///
/// Safety invariants:
/// - Never enabled on iOS (`allow_initial_fallback == false`).
/// - Once any native Keychain call succeeds, the wrapper permanently latches to
///   native storage and NEVER switches to volatile memory mid-session.
#[cfg_attr(all(target_os = "ios", not(test)), allow(dead_code))]
pub(super) struct ResilientStorage<S> {
    primary: S,
    fallback: MemoryVaultStorage,
    allow_initial_fallback: bool,
    mode: AtomicU8,
}

#[cfg_attr(all(target_os = "ios", not(test)), allow(dead_code))]
impl<S: VaultStorage> ResilientStorage<S> {
    const UNDECIDED: u8 = 0;
    const NATIVE: u8 = 1;
    const VOLATILE: u8 = 2;

    pub(super) fn new(primary: S, allow_initial_fallback: bool) -> Self {
        Self {
            primary,
            fallback: MemoryVaultStorage::default(),
            allow_initial_fallback,
            mode: AtomicU8::new(if allow_initial_fallback {
                Self::UNDECIDED
            } else {
                Self::NATIVE
            }),
        }
    }

    fn latch_native(&self) {
        let _ = self.mode.compare_exchange(
            Self::UNDECIDED,
            Self::NATIVE,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    fn try_activate_fallback(&self, err: &BackendError) -> bool {
        if !self.allow_initial_fallback || !is_missing_entitlement_error(err) {
            return false;
        }
        if self
            .mode
            .compare_exchange(
                Self::UNDECIDED,
                Self::VOLATILE,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            log::warn!(
                "[CoreHost] Keychain entitlement unavailable on unsigned host (-34018); using volatile memory storage for this session"
            );
            true
        } else {
            self.mode.load(Ordering::Acquire) == Self::VOLATILE
        }
    }
}

impl<S: VaultStorage> VaultStorage for ResilientStorage<S> {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        if self.mode.load(Ordering::Acquire) == Self::VOLATILE {
            return self.fallback.load();
        }
        match self.primary.load() {
            Ok(bytes) => {
                self.latch_native();
                Ok(bytes)
            }
            Err(err) if self.try_activate_fallback(&err) => self.fallback.load(),
            Err(err) => Err(err),
        }
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        if self.mode.load(Ordering::Acquire) == Self::VOLATILE {
            return self.fallback.save(bytes);
        }
        match self.primary.save(bytes) {
            Ok(()) => {
                self.latch_native();
                Ok(())
            }
            Err(err) if self.try_activate_fallback(&err) => self.fallback.save(bytes),
            Err(err) => Err(err),
        }
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        if self.mode.load(Ordering::Acquire) == Self::VOLATILE {
            return self.fallback.read_named(account);
        }
        match self.primary.read_named(account) {
            Ok(bytes) => {
                self.latch_native();
                Ok(bytes)
            }
            Err(err) if self.try_activate_fallback(&err) => self.fallback.read_named(account),
            Err(err) => Err(err),
        }
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        if self.mode.load(Ordering::Acquire) == Self::VOLATILE {
            return self.fallback.write_named(account, bytes);
        }
        match self.primary.write_named(account, bytes) {
            Ok(()) => {
                self.latch_native();
                Ok(())
            }
            Err(err) if self.try_activate_fallback(&err) => {
                self.fallback.write_named(account, bytes)
            }
            Err(err) => Err(err),
        }
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        if self.mode.load(Ordering::Acquire) == Self::VOLATILE {
            return self.fallback.remove_named(account);
        }
        match self.primary.remove_named(account) {
            Ok(()) => {
                self.latch_native();
                Ok(())
            }
            Err(err) if self.try_activate_fallback(&err) => self.fallback.remove_named(account),
            Err(err) => Err(err),
        }
    }
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
pub(super) struct KeychainStorage {
    service: &'static str,
    account: String,
    named_service: &'static str,
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
impl KeychainStorage {
    fn service_for_secret(&self, account: &str) -> &'static str {
        match account {
            "sync.device_seed" | "sync.dav_password" | "sync.session_token" => {
                "app.openless.ios.corehost.webdav"
            }
            _ => self.named_service,
        }
    }

    pub(super) fn primary_v2() -> Self {
        Self {
            service: CREDENTIALS_KEYCHAIN_SERVICE,
            account: "standard".into(),
            named_service: JOURNAL_KEYCHAIN_SERVICE,
        }
    }

    pub(super) fn legacy_v2_developer() -> Self {
        Self {
            service: CREDENTIALS_KEYCHAIN_SERVICE,
            account: "developer".into(),
            named_service: JOURNAL_KEYCHAIN_SERVICE,
        }
    }

    pub(super) fn legacy_v1(account: &str) -> Self {
        Self {
            service: LEGACY_CREDENTIALS_KEYCHAIN_SERVICE_V1,
            account: account.to_owned(),
            named_service: JOURNAL_KEYCHAIN_SERVICE,
        }
    }

    pub(super) fn shared_account_v2() -> Self {
        Self {
            service: SHARED_ACCOUNT_KEYCHAIN_SERVICE,
            account: "shared".into(),
            named_service: SHARED_ACCOUNT_KEYCHAIN_SERVICE,
        }
    }

    pub(super) fn legacy_shared_account_v1() -> Self {
        Self {
            service: LEGACY_SHARED_ACCOUNT_KEYCHAIN_SERVICE_V1,
            account: "shared".into(),
            named_service: LEGACY_SHARED_ACCOUNT_KEYCHAIN_SERVICE_V1,
        }
    }

    #[cfg(target_os = "ios")]
    pub(super) fn ensure_accessibility_upgraded() {
        ios_keychain::upgrade_services_once();
    }

    fn load_item(service: &str, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        #[cfg(target_os = "ios")]
        {
            ios_keychain::load(service, account).map_err(classify_read_status)
        }
        #[cfg(target_os = "macos")]
        {
            macos_keychain::load(service, account)
        }
    }

    fn save_item(service: &str, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        #[cfg(target_os = "ios")]
        {
            ios_keychain::save(service, account, bytes).map_err(classify_write_status)
        }
        #[cfg(target_os = "macos")]
        {
            macos_keychain::save(service, account, bytes)
        }
    }

    fn delete_item(service: &str, account: &str) -> Result<(), BackendError> {
        #[cfg(target_os = "ios")]
        {
            ios_keychain::delete(service, account).map_err(classify_delete_status)
        }
        #[cfg(target_os = "macos")]
        {
            macos_keychain::delete(service, account)
        }
    }
}

#[cfg(all(any(target_os = "ios", target_os = "macos"), not(test)))]
impl VaultStorage for KeychainStorage {
    fn load(&self) -> Result<Option<Vec<u8>>, BackendError> {
        Self::load_item(self.service, &self.account)
    }

    fn save(&self, bytes: &[u8]) -> Result<(), BackendError> {
        Self::save_item(self.service, &self.account, bytes)
    }

    fn read_named(&self, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        Self::load_item(self.service_for_secret(account), account)
    }

    fn write_named(&self, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        Self::save_item(self.service_for_secret(account), account, bytes)
    }

    fn remove_named(&self, account: &str) -> Result<(), BackendError> {
        Self::delete_item(self.service_for_secret(account), account)
    }
}

#[cfg(all(target_os = "macos", not(test)))]
mod macos_keychain {
    use std::sync::{Mutex, OnceLock};

    use openless_core::errors::BackendError;
    use security_framework::os::macos::keychain::SecKeychain;
    use security_framework::passwords::{
        delete_generic_password_options, generic_password, set_generic_password_options,
        PasswordOptions,
    };

    use super::{
        classify_delete_status, classify_read_status, classify_write_status, ERR_SEC_ITEM_NOT_FOUND,
    };

    static UI_SUPPRESSION_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

    /// Suppresses interactive macOS Keychain prompts during background/non-UI calls
    /// while preserving the caller's prior interaction state across concurrent calls.
    fn with_no_ui<T>(f: impl FnOnce() -> T) -> T {
        let _lock = UI_SUPPRESSION_LOCK
            .get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let was_allowed = SecKeychain::user_interaction_allowed().unwrap_or(true);
        let _guard = if was_allowed {
            SecKeychain::disable_user_interaction().ok()
        } else {
            None
        };
        f()
    }

    fn options(service: &str, account: &str) -> PasswordOptions {
        let mut opts = PasswordOptions::new_generic_password(service, account);
        opts.set_access_synchronized(Some(false));
        opts
    }

    pub(super) fn load(service: &str, account: &str) -> Result<Option<Vec<u8>>, BackendError> {
        with_no_ui(|| match generic_password(options(service, account)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(err) => Err(classify_read_status(err.code())),
        })
    }

    pub(super) fn save(service: &str, account: &str, bytes: &[u8]) -> Result<(), BackendError> {
        with_no_ui(|| {
            set_generic_password_options(bytes, options(service, account))
                .map_err(|err| classify_write_status(err.code()))
        })
    }

    pub(super) fn delete(service: &str, account: &str) -> Result<(), BackendError> {
        with_no_ui(
            || match delete_generic_password_options(options(service, account)) {
                Ok(()) => Ok(()),
                Err(err) if err.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(err) => Err(classify_delete_status(err.code())),
            },
        )
    }
}

#[cfg(all(target_os = "ios", not(test)))]
mod ios_keychain {
    use std::sync::atomic::{AtomicBool, Ordering};

    use core_foundation::base::{CFType, CFTypeRef, TCFType};
    use core_foundation::boolean::CFBoolean;
    use core_foundation::data::CFData;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::{CFString, CFStringRef};
    use security_framework_sys::access_control::kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly;
    use security_framework_sys::base::{
        errSecDuplicateItem, errSecItemNotFound, errSecParam, errSecSuccess,
    };
    use security_framework_sys::item::{
        kSecAttrAccount, kSecAttrService, kSecAttrSynchronizable, kSecClass,
        kSecClassGenericPassword, kSecReturnData, kSecUseAuthenticationUI, kSecValueData,
    };
    use security_framework_sys::keychain_item::{
        SecItemAdd, SecItemCopyMatching, SecItemDelete, SecItemUpdate,
    };

    use super::{
        CREDENTIALS_KEYCHAIN_SERVICE, SHARED_ACCOUNT_KEYCHAIN_SERVICE, JOURNAL_KEYCHAIN_SERVICE,
    };

    #[link(name = "Security", kind = "framework")]
    extern "C" {
        static kSecAttrAccessible: CFStringRef;
        static kSecUseAuthenticationUIFail: CFStringRef;
    }

    static UPGRADED_CREDENTIALS: AtomicBool = AtomicBool::new(false);
    static UPGRADED_ACCOUNT: AtomicBool = AtomicBool::new(false);
    static UPGRADED_SYNC: AtomicBool = AtomicBool::new(false);

    fn service_query(service: &str) -> Vec<(CFString, CFType)> {
        unsafe {
            vec![
                (
                    CFString::wrap_under_get_rule(kSecClass),
                    CFString::wrap_under_get_rule(kSecClassGenericPassword).into_CFType(),
                ),
                (
                    CFString::wrap_under_get_rule(kSecAttrService),
                    CFString::from(service).into_CFType(),
                ),
                (
                    CFString::wrap_under_get_rule(kSecAttrSynchronizable),
                    CFBoolean::from(false).into_CFType(),
                ),
                (
                    CFString::wrap_under_get_rule(kSecUseAuthenticationUI),
                    CFString::wrap_under_get_rule(kSecUseAuthenticationUIFail).into_CFType(),
                ),
            ]
        }
    }

    fn item_query(service: &str, account: &str) -> Vec<(CFString, CFType)> {
        let mut fields = service_query(service);
        fields.push((
            unsafe { CFString::wrap_under_get_rule(kSecAttrAccount) },
            CFString::from(account).into_CFType(),
        ));
        fields
    }

    fn accessibility() -> (CFString, CFType) {
        unsafe {
            (
                CFString::wrap_under_get_rule(kSecAttrAccessible),
                CFString::wrap_under_get_rule(kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly)
                    .into_CFType(),
            )
        }
    }

    pub(super) fn upgrade_services_once() {
        for (service, done) in [
            (CREDENTIALS_KEYCHAIN_SERVICE, &UPGRADED_CREDENTIALS),
            (SHARED_ACCOUNT_KEYCHAIN_SERVICE, &UPGRADED_ACCOUNT),
            (JOURNAL_KEYCHAIN_SERVICE, &UPGRADED_SYNC),
        ] {
            if done.load(Ordering::Acquire) {
                continue;
            }
            let query = CFDictionary::from_CFType_pairs(&service_query(service));
            let attrs = CFDictionary::from_CFType_pairs(&[accessibility()]);
            let status =
                unsafe { SecItemUpdate(query.as_concrete_TypeRef(), attrs.as_concrete_TypeRef()) };
            if status == errSecSuccess || status == errSecItemNotFound {
                done.store(true, Ordering::Release);
            } else {
                log::warn!(
                    "[CoreHost] Keychain accessibility migration for {service} will retry on next startup ({status})"
                );
            }
        }
    }

    pub(super) fn load(service: &str, account: &str) -> Result<Option<Vec<u8>>, i32> {
        let mut fields = item_query(service, account);
        fields.push((
            unsafe { CFString::wrap_under_get_rule(kSecReturnData) },
            CFBoolean::from(true).into_CFType(),
        ));
        let query = CFDictionary::from_CFType_pairs(&fields);
        let mut raw: CFTypeRef = std::ptr::null();
        let status = unsafe { SecItemCopyMatching(query.as_concrete_TypeRef(), &mut raw) };
        if status == errSecItemNotFound {
            return Ok(None);
        }
        if status != errSecSuccess {
            return Err(status);
        }
        if raw.is_null() {
            return Err(errSecParam);
        }
        let cf_value = unsafe { CFType::wrap_under_create_rule(raw) };
        let Some(data) = cf_value.downcast_into::<CFData>() else {
            return Err(errSecParam);
        };
        Ok(Some(data.bytes().to_vec()))
    }

    pub(super) fn save(service: &str, account: &str, bytes: &[u8]) -> Result<(), i32> {
        let query_fields = item_query(service, account);
        let attrs = [
            accessibility(),
            (
                unsafe { CFString::wrap_under_get_rule(kSecValueData) },
                CFData::from_buffer(bytes).into_CFType(),
            ),
        ];
        let query = CFDictionary::from_CFType_pairs(&query_fields);
        let updates = CFDictionary::from_CFType_pairs(&attrs);
        let mut status =
            unsafe { SecItemUpdate(query.as_concrete_TypeRef(), updates.as_concrete_TypeRef()) };
        if status == errSecItemNotFound {
            let mut add_fields = unsafe {
                vec![
                    (
                        CFString::wrap_under_get_rule(kSecClass),
                        CFString::wrap_under_get_rule(kSecClassGenericPassword).into_CFType(),
                    ),
                    (
                        CFString::wrap_under_get_rule(kSecAttrService),
                        CFString::from(service).into_CFType(),
                    ),
                    (
                        CFString::wrap_under_get_rule(kSecAttrAccount),
                        CFString::from(account).into_CFType(),
                    ),
                    (
                        CFString::wrap_under_get_rule(kSecAttrSynchronizable),
                        CFBoolean::from(false).into_CFType(),
                    ),
                ]
            };
            add_fields.extend(attrs);
            let item = CFDictionary::from_CFType_pairs(&add_fields);
            status = unsafe { SecItemAdd(item.as_concrete_TypeRef(), std::ptr::null_mut()) };
            if status == errSecDuplicateItem {
                status = unsafe {
                    SecItemUpdate(query.as_concrete_TypeRef(), updates.as_concrete_TypeRef())
                };
            }
        }
        if status == errSecSuccess {
            Ok(())
        } else {
            Err(status)
        }
    }

    pub(super) fn delete(service: &str, account: &str) -> Result<(), i32> {
        let query = CFDictionary::from_CFType_pairs(&item_query(service, account));
        let status = unsafe { SecItemDelete(query.as_concrete_TypeRef()) };
        if status == errSecSuccess || status == errSecItemNotFound {
            Ok(())
        } else {
            Err(status)
        }
    }
}
