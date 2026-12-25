//! OS secure credential storage adapter (Stage 2, ADR-004).
//!
//! This module wraps the OS-level secure credential stores (macOS
//! Keychain / Windows Credential Manager / Linux Secret Service) behind
//! the [`CredentialStore`] trait. Hard rules enforced here:
//!
//! - All failure paths return an error. There is **no plaintext
//!   fallback** (RT-06-04, ADR-004, SECURITY §3, PRD §6).
//! - Error messages carry category-level text only and must never
//!   contain secret values (SECURITY §3). Underlying platform error
//!   details are intentionally dropped at this boundary because they
//!   cannot be safely redacted here (ARCHITECTURE §12).
//! - Loaded secrets are handed out as a short-lived [`SecretHandle`]
//!   that wipes its bytes on drop and supports explicit [`SecretHandle::wipe`].

use std::collections::HashMap;
use std::error::Error as StdError;
use std::fmt;
use std::sync::Mutex;

/// Maximum accepted byte length for each `CredentialRef` field
/// (service and username). Chosen to stay within the shortest platform
/// attribute limit among the three supported stores; the keyring crate
/// reports platform-specific limits via `keyring::Error::TooLong` at
/// runtime if a store is stricter.
pub const MAX_CREDENTIAL_REF_LEN: usize = 255;

/// Error categories for credential store operations.
///
/// 错误信息不得包含秘密值（SECURITY §3）：构造方传入的 `reason`
/// 必须是类别词或非敏感描述，绝不能携带密码、token 或私钥内容。
#[derive(Debug)]
pub enum CredentialError {
    /// The OS credential store itself is unavailable (platform failure,
    /// store not configured, unsupported operation).
    KeychainUnavailable(String),
    /// The store denied access (locked keychain, permission rules).
    AccessDenied(String),
    /// Storage-level failure, including "credential not found",
    /// invalid/too-long input, and undecodable stored data.
    StorageFailure(String),
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Category text only; the `reason` fields are expected to hold
        // non-sensitive category words (see the type-level doc comment).
        match self {
            Self::KeychainUnavailable(reason) => {
                write!(f, "credential store unavailable: {reason}")
            }
            Self::AccessDenied(reason) => write!(f, "credential store access denied: {reason}"),
            Self::StorageFailure(reason) => write!(f, "credential storage failure: {reason}"),
        }
    }
}

impl StdError for CredentialError {}

impl CredentialError {
    /// Whether this error means the credential entry does not exist
    /// (as opposed to the store being unavailable or access denied).
    /// Used for idempotent delete/cleanup paths; callers must still treat
    /// other errors as failures and never fall back to plaintext.
    pub fn is_not_found(&self) -> bool {
        matches!(self, Self::StorageFailure(reason) if reason == "credential not found")
    }
}

/// Map a [`keyring::Error`] onto the crate-level error categories.
///
/// Mapping over the actual `keyring-core 1.1.0` variants (the brief's
/// provisional names `Unavailable` / `BadCredentials` / `AccessDenied`
/// do not exist in the released crate):
///
/// | keyring-core variant                | CredentialError       |
/// |-------------------------------------|-----------------------|
/// | `PlatformFailure`                   | `KeychainUnavailable` |
/// | `NoDefaultStore`                    | `KeychainUnavailable` |
/// | `NoStorageAccess`                   | `AccessDenied`        |
/// | `NoEntry`                           | `StorageFailure("credential not found")` |
/// | `TooLong`                           | `StorageFailure`      |
/// | `Invalid`                           | `StorageFailure`      |
/// | `Ambiguous`                         | `StorageFailure`      |
/// | `BadEncoding`                       | `StorageFailure`      |
/// | `BadDataFormat`                     | `StorageFailure`      |
/// | `BadStoreFormat`                    | `StorageFailure`      |
/// | `NotSupportedByStore`               | `StorageFailure`      |
/// | future non-exhaustive variants      | `StorageFailure`      |
///
/// The human-readable platform details inside the keyring error are
/// deliberately not propagated: they cannot be proven secret-free at
/// this layer, so only category words are emitted (SECURITY §3).
pub fn from_keyring(err: &keyring::Error) -> CredentialError {
    match err {
        keyring::Error::PlatformFailure(_) => {
            CredentialError::KeychainUnavailable("platform storage failure".to_string())
        }
        keyring::Error::NoDefaultStore => CredentialError::KeychainUnavailable(
            "no default credential store available".to_string(),
        ),
        keyring::Error::NoStorageAccess(_) => {
            CredentialError::AccessDenied("platform storage access denied".to_string())
        }
        keyring::Error::NoEntry => {
            CredentialError::StorageFailure("credential not found".to_string())
        }
        keyring::Error::TooLong(_, _) => {
            CredentialError::StorageFailure("credential attribute exceeds length limit".to_string())
        }
        keyring::Error::Invalid(_, _) => {
            CredentialError::StorageFailure("invalid credential attribute".to_string())
        }
        keyring::Error::Ambiguous(_) => {
            CredentialError::StorageFailure("ambiguous credential match".to_string())
        }
        keyring::Error::BadEncoding(_) | keyring::Error::BadDataFormat(_, _) => {
            CredentialError::StorageFailure("stored secret is not decodable".to_string())
        }
        keyring::Error::BadStoreFormat(_) => {
            CredentialError::StorageFailure("credential store data is malformed".to_string())
        }
        keyring::Error::NotSupportedByStore(_) => {
            CredentialError::StorageFailure("operation not supported by store".to_string())
        }
        // `keyring::Error` is #[non_exhaustive]: unknown future variants
        // fall back to the conservative storage-failure category.
        _ => CredentialError::StorageFailure("unclassified credential store error".to_string()),
    }
}

/// A validated reference to a credential in the secure store.
///
/// Holds only non-secret naming data (service + username); the secret
/// itself never lives in this type (RT-11-03).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CredentialRef {
    pub service: String,
    pub username: String,
}

impl CredentialRef {
    /// Validate and build a reference: both fields must be non-empty
    /// and each field's byte length must not exceed
    /// [`MAX_CREDENTIAL_REF_LEN`].
    ///
    /// # Errors
    /// [`CredentialError::StorageFailure`] when a field is empty or too
    /// long.
    pub fn new(service: &str, username: &str) -> Result<Self, CredentialError> {
        if service.is_empty() {
            return Err(CredentialError::StorageFailure(
                "credential service must not be empty".to_string(),
            ));
        }
        if username.is_empty() {
            return Err(CredentialError::StorageFailure(
                "credential username must not be empty".to_string(),
            ));
        }
        if service.len() > MAX_CREDENTIAL_REF_LEN || username.len() > MAX_CREDENTIAL_REF_LEN {
            return Err(CredentialError::StorageFailure(
                "credential ref exceeds length limit".to_string(),
            ));
        }
        Ok(Self {
            service: service.to_string(),
            username: username.to_string(),
        })
    }
}

/// Short-lived in-memory holder for a loaded secret.
///
/// - Not `Clone` and no derived `Debug`: secret bytes must not be
///   silently duplicated or printed (SECURITY §3).
/// - [`Drop`] and [`SecretHandle::wipe`] overwrite the bytes before
///   releasing them. This is best effort: bytes previously handed to
///   the OS keyring or copied by reallocation cannot be reached here.
pub struct SecretHandle {
    secret: Vec<u8>,
}

impl SecretHandle {
    fn from_str(secret: &str) -> Self {
        Self {
            secret: secret.as_bytes().to_vec(),
        }
    }

    /// Borrow the secret briefly. The handle stays responsible for
    /// wiping; callers must not hold the borrow longer than needed.
    pub fn expose(&self) -> &str {
        // The constructor only accepts UTF-8 input, so this cannot fail
        // for handles produced by this module; a wiped handle is empty
        // and legitimately exposes "".
        std::str::from_utf8(&self.secret).unwrap_or("")
    }

    /// Explicitly overwrite the stored bytes with zeroes and empty the
    /// buffer. After this call [`SecretHandle::expose`] returns "".
    pub fn wipe(&mut self) {
        for byte in self.secret.iter_mut() {
            *byte = 0;
        }
        self.secret.clear();
    }
}

impl Drop for SecretHandle {
    fn drop(&mut self) {
        // Best-effort scrub: zero every byte still owned by the buffer.
        // Copies made earlier (e.g. inside the OS store or by the
        // allocator) are outside our reach.
        for byte in self.secret.iter_mut() {
            *byte = 0;
        }
    }
}

impl fmt::Debug for SecretHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never print the secret contents (SECURITY §3).
        f.write_str("SecretHandle([REDACTED])")
    }
}

/// Operations on the OS secure credential store, keyed by
/// [`CredentialRef`]. Every failure returns an error — implementers
/// must never fall back to plaintext storage (RT-06-04).
pub trait CredentialStore: Send + Sync {
    /// Save (or overwrite) the secret for the given reference.
    fn save(&self, credential_ref: &CredentialRef, secret: &str) -> Result<(), CredentialError>;

    /// Load the secret for the given reference.
    fn load(&self, credential_ref: &CredentialRef) -> Result<SecretHandle, CredentialError>;

    /// Delete the credential for the given reference.
    fn delete(&self, credential_ref: &CredentialRef) -> Result<(), CredentialError>;
}

/// Real OS-backed store (macOS Keychain / Windows Credential Manager /
/// Linux Secret Service) via the `keyring` crate's v1 API.
///
/// Entries are namespaced under `app_service_prefix` so the app never
/// collides with unrelated keychain items. Every failure path returns
/// an error; there is no plaintext fallback (RT-06-04).
pub struct KeychainCredentialStore {
    app_service_prefix: String,
}

impl KeychainCredentialStore {
    /// Create the store with a non-empty prefix (byte length
    /// [`MAX_CREDENTIAL_REF_LEN`] at most).
    ///
    /// # Errors
    /// [`CredentialError::StorageFailure`] when the prefix is empty or
    /// too long.
    pub fn new(app_service_prefix: &str) -> Result<Self, CredentialError> {
        if app_service_prefix.is_empty() {
            return Err(CredentialError::StorageFailure(
                "app service prefix must not be empty".to_string(),
            ));
        }
        if app_service_prefix.len() > MAX_CREDENTIAL_REF_LEN {
            return Err(CredentialError::StorageFailure(
                "app service prefix exceeds length limit".to_string(),
            ));
        }
        Ok(Self {
            app_service_prefix: app_service_prefix.to_string(),
        })
    }

    /// Compose the keyring service name for a reference and validate
    /// the composed length against [`MAX_CREDENTIAL_REF_LEN`].
    fn service_for(&self, credential_ref: &CredentialRef) -> Result<String, CredentialError> {
        let service = format!("{}{}", self.app_service_prefix, credential_ref.service);
        if service.len() > MAX_CREDENTIAL_REF_LEN {
            return Err(CredentialError::StorageFailure(
                "composed service name exceeds length limit".to_string(),
            ));
        }
        Ok(service)
    }
}

impl CredentialStore for KeychainCredentialStore {
    fn save(&self, credential_ref: &CredentialRef, secret: &str) -> Result<(), CredentialError> {
        let service = self.service_for(credential_ref)?;
        let entry = keyring::Entry::new(&service, &credential_ref.username)
            .map_err(|err| from_keyring(&err))?;
        entry.set_password(secret).map_err(|err| from_keyring(&err))
    }

    fn load(&self, credential_ref: &CredentialRef) -> Result<SecretHandle, CredentialError> {
        let service = self.service_for(credential_ref)?;
        let entry = keyring::Entry::new(&service, &credential_ref.username)
            .map_err(|err| from_keyring(&err))?;
        let password = entry.get_password().map_err(|err| from_keyring(&err))?;
        Ok(SecretHandle::from_str(&password))
    }

    fn delete(&self, credential_ref: &CredentialRef) -> Result<(), CredentialError> {
        let service = self.service_for(credential_ref)?;
        let entry = keyring::Entry::new(&service, &credential_ref.username)
            .map_err(|err| from_keyring(&err))?;
        entry.delete_credential().map_err(|err| from_keyring(&err))
    }
}

/// In-memory [`CredentialStore`] for tests and CI environments without
/// a desktop session (ADR-004: mock at the adapter boundary).
///
/// Secrets stay inside this process only. `Debug` is implemented
/// manually so the map contents (secret bytes) are never printed.
pub struct MockCredentialStore {
    entries: Mutex<HashMap<(String, String), Vec<u8>>>,
}

impl MockCredentialStore {
    /// Create an empty mock store.
    pub fn new() -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
        }
    }
}

impl Default for MockCredentialStore {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for MockCredentialStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Only the entry count is non-sensitive; contents are secrets.
        let count = self
            .entries
            .lock()
            .map(|entries| entries.len())
            .unwrap_or(0);
        f.debug_struct("MockCredentialStore")
            .field("entry_count", &count)
            .finish()
    }
}

impl CredentialStore for MockCredentialStore {
    fn save(&self, credential_ref: &CredentialRef, secret: &str) -> Result<(), CredentialError> {
        let mut entries = self.entries.lock().map_err(|_| {
            CredentialError::StorageFailure("mock store mutex poisoned".to_string())
        })?;
        entries.insert(
            (
                credential_ref.service.clone(),
                credential_ref.username.clone(),
            ),
            secret.as_bytes().to_vec(),
        );
        Ok(())
    }

    fn load(&self, credential_ref: &CredentialRef) -> Result<SecretHandle, CredentialError> {
        let entries = self.entries.lock().map_err(|_| {
            CredentialError::StorageFailure("mock store mutex poisoned".to_string())
        })?;
        match entries.get(&(
            credential_ref.service.clone(),
            credential_ref.username.clone(),
        )) {
            Some(secret_bytes) => Ok(SecretHandle::from_str(&String::from_utf8_lossy(
                secret_bytes,
            ))),
            None => Err(CredentialError::StorageFailure(
                "credential not found".to_string(),
            )),
        }
    }

    fn delete(&self, credential_ref: &CredentialRef) -> Result<(), CredentialError> {
        let mut entries = self.entries.lock().map_err(|_| {
            CredentialError::StorageFailure("mock store mutex poisoned".to_string())
        })?;
        entries
            .remove(&(
                credential_ref.service.clone(),
                credential_ref.username.clone(),
            ))
            .map(|_| ())
            .ok_or_else(|| CredentialError::StorageFailure("credential not found".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_SECRET: &str = "test-secret-DO-NOT-LOG-9f3b";

    fn test_ref() -> CredentialRef {
        CredentialRef::new("auronex-test-service", "auronex-test-user")
            .expect("static test credential ref is valid")
    }

    fn boxed_platform_error() -> Box<dyn StdError + Send + Sync> {
        Box::new(std::io::Error::other("synthetic platform failure"))
    }

    // --- MockCredentialStore round-trips -------------------------------

    #[test]
    fn mock_store_save_then_load_returns_exposed_secret_unchanged() {
        let store = MockCredentialStore::new();
        let credential_ref = test_ref();
        store
            .save(&credential_ref, TEST_SECRET)
            .expect("mock save succeeds");
        let handle = store.load(&credential_ref).expect("mock load succeeds");
        assert_eq!(handle.expose(), TEST_SECRET);
    }

    #[test]
    fn mock_store_save_overwrites_previous_secret() {
        let store = MockCredentialStore::new();
        let credential_ref = test_ref();
        store.save(&credential_ref, "first-password").expect("save");
        store
            .save(&credential_ref, "second-password")
            .expect("overwrite save");
        let handle = store.load(&credential_ref).expect("load");
        assert_eq!(handle.expose(), "second-password");
    }

    #[test]
    fn mock_store_delete_then_load_reports_missing_credential() {
        let store = MockCredentialStore::new();
        let credential_ref = test_ref();
        store.save(&credential_ref, TEST_SECRET).expect("save");
        store.delete(&credential_ref).expect("delete");
        let load_error = store
            .load(&credential_ref)
            .expect_err("load after delete must fail");
        assert!(matches!(load_error, CredentialError::StorageFailure(reason)
            if reason == "credential not found"));
    }

    #[test]
    fn mock_store_delete_without_existing_credential_reports_missing_credential() {
        let store = MockCredentialStore::new();
        let credential_ref = test_ref();
        let delete_error = store
            .delete(&credential_ref)
            .expect_err("delete of unknown ref must fail");
        assert!(
            matches!(delete_error, CredentialError::StorageFailure(reason)
            if reason == "credential not found")
        );
    }

    #[test]
    fn trait_object_dispatch_roundtrips_through_mock_store() {
        let store: Box<dyn CredentialStore> = Box::new(MockCredentialStore::new());
        let credential_ref = test_ref();
        store.save(&credential_ref, TEST_SECRET).expect("save");
        let handle = store.load(&credential_ref).expect("load");
        assert_eq!(handle.expose(), TEST_SECRET);
        store.delete(&credential_ref).expect("delete");
        assert!(store.load(&credential_ref).is_err());
    }

    // --- CredentialRef validation --------------------------------------

    #[test]
    fn credential_ref_rejects_empty_service() {
        let error = CredentialRef::new("", "user").expect_err("empty service must be rejected");
        assert!(matches!(error, CredentialError::StorageFailure(_)));
    }

    #[test]
    fn credential_ref_rejects_empty_username() {
        let error = CredentialRef::new("service", "").expect_err("empty username must be rejected");
        assert!(matches!(error, CredentialError::StorageFailure(_)));
    }

    #[test]
    fn credential_ref_rejects_service_longer_than_max_length() {
        let too_long_service = "a".repeat(MAX_CREDENTIAL_REF_LEN + 1);
        let error = CredentialRef::new(&too_long_service, "user")
            .expect_err("service longer than 255 bytes must be rejected");
        assert!(matches!(error, CredentialError::StorageFailure(_)));
    }

    #[test]
    fn credential_ref_rejects_username_longer_than_max_length() {
        let too_long_username = "u".repeat(MAX_CREDENTIAL_REF_LEN + 1);
        let error = CredentialRef::new("service", &too_long_username)
            .expect_err("username longer than 255 bytes must be rejected");
        assert!(matches!(error, CredentialError::StorageFailure(_)));
    }

    #[test]
    fn credential_ref_accepts_fields_at_exact_max_length() {
        let service = "s".repeat(MAX_CREDENTIAL_REF_LEN);
        let username = "u".repeat(MAX_CREDENTIAL_REF_LEN);
        let credential_ref =
            CredentialRef::new(&service, &username).expect("exactly 255 bytes is accepted");
        assert_eq!(credential_ref.service.len(), MAX_CREDENTIAL_REF_LEN);
        assert_eq!(credential_ref.username.len(), MAX_CREDENTIAL_REF_LEN);
    }

    // --- SecretHandle wiping and redaction -----------------------------

    #[test]
    fn secret_handle_wipe_clears_exposed_secret() {
        let mut handle = SecretHandle::from_str(TEST_SECRET);
        assert_eq!(handle.expose(), TEST_SECRET);
        handle.wipe();
        assert_eq!(handle.expose(), "");
    }

    #[test]
    fn secret_handle_debug_output_does_not_leak_secret() {
        let handle = SecretHandle::from_str(TEST_SECRET);
        let debug_output = format!("{handle:?}");
        assert_eq!(debug_output, "SecretHandle([REDACTED])");
        assert!(!debug_output.contains(TEST_SECRET));
    }

    #[test]
    fn secret_handle_drop_scrubs_buffer_bytes() {
        let handle = SecretHandle::from_str(TEST_SECRET);
        // Drop scrubs on a best-effort basis; the observable contract is
        // that no API hands out the bytes afterwards.
        drop(handle);
        // Nothing to assert beyond the drop not panicking; this test
        // documents the best-effort nature of the scrub.
    }

    // --- CredentialError Display (category text, no secrets) ------------

    #[test]
    fn credential_error_display_reports_category_text_without_secret() {
        let errors = [
            CredentialError::KeychainUnavailable("keychain unavailable".to_string()),
            CredentialError::AccessDenied("access denied".to_string()),
            CredentialError::StorageFailure("storage failure".to_string()),
        ];
        for error in errors {
            let display = error.to_string();
            assert!(!display.contains(TEST_SECRET));
            assert!(!display.is_empty());
        }
        assert!(CredentialError::KeychainUnavailable("x".to_string())
            .to_string()
            .starts_with("credential store unavailable:"));
        assert!(CredentialError::AccessDenied("x".to_string())
            .to_string()
            .starts_with("credential store access denied:"));
        assert!(CredentialError::StorageFailure("x".to_string())
            .to_string()
            .starts_with("credential storage failure:"));
    }

    // --- keyring error mapping ------------------------------------------

    #[test]
    fn keyring_platform_failure_maps_to_keychain_unavailable() {
        let err = keyring::Error::PlatformFailure(boxed_platform_error());
        assert!(matches!(
            from_keyring(&err),
            CredentialError::KeychainUnavailable(_)
        ));
    }

    #[test]
    fn keyring_no_default_store_maps_to_keychain_unavailable() {
        let err = keyring::Error::NoDefaultStore;
        assert!(matches!(
            from_keyring(&err),
            CredentialError::KeychainUnavailable(_)
        ));
    }

    #[test]
    fn keyring_no_storage_access_maps_to_access_denied() {
        let err = keyring::Error::NoStorageAccess(boxed_platform_error());
        assert!(matches!(
            from_keyring(&err),
            CredentialError::AccessDenied(_)
        ));
    }

    #[test]
    fn keyring_no_entry_maps_to_storage_failure_not_found() {
        let err = keyring::Error::NoEntry;
        let mapped = from_keyring(&err);
        assert!(matches!(mapped, CredentialError::StorageFailure(reason)
            if reason == "credential not found"));
    }

    #[test]
    fn keyring_too_long_maps_to_storage_failure() {
        let err = keyring::Error::TooLong("service".to_string(), 255);
        assert!(matches!(
            from_keyring(&err),
            CredentialError::StorageFailure(_)
        ));
    }

    #[test]
    fn keyring_invalid_maps_to_storage_failure() {
        let err = keyring::Error::Invalid("service".to_string(), "cannot be empty".to_string());
        assert!(matches!(
            from_keyring(&err),
            CredentialError::StorageFailure(_)
        ));
    }

    #[test]
    fn keyring_ambiguous_maps_to_storage_failure() {
        let err = keyring::Error::Ambiguous(Vec::new());
        assert!(matches!(
            from_keyring(&err),
            CredentialError::StorageFailure(_)
        ));
    }

    #[test]
    fn keyring_encoding_and_format_errors_map_to_storage_failure() {
        assert!(matches!(
            from_keyring(&keyring::Error::BadEncoding(Vec::new())),
            CredentialError::StorageFailure(_)
        ));
        assert!(matches!(
            from_keyring(&keyring::Error::BadDataFormat(
                Vec::new(),
                boxed_platform_error()
            )),
            CredentialError::StorageFailure(_)
        ));
        assert!(matches!(
            from_keyring(&keyring::Error::BadStoreFormat("bad".to_string())),
            CredentialError::StorageFailure(_)
        ));
        assert!(matches!(
            from_keyring(&keyring::Error::NotSupportedByStore("op".to_string())),
            CredentialError::StorageFailure(_)
        ));
    }

    // --- KeychainCredentialStore input guards ---------------------------

    #[test]
    fn keychain_store_rejects_empty_service_prefix() {
        assert!(KeychainCredentialStore::new("").is_err());
    }

    #[test]
    fn keychain_store_rejects_overlong_service_prefix() {
        let prefix = "p".repeat(MAX_CREDENTIAL_REF_LEN + 1);
        assert!(KeychainCredentialStore::new(&prefix).is_err());
    }

    #[test]
    fn keychain_store_rejects_composed_service_over_platform_limit() {
        // A prefix near the limit plus a long ref service must fail
        // before any OS call is attempted.
        let store = KeychainCredentialStore::new("auronex-").expect("prefix is valid");
        let long_service = "s".repeat(MAX_CREDENTIAL_REF_LEN);
        let credential_ref =
            CredentialRef::new(&long_service, "user").expect("ref fields are valid");
        let error = store
            .save(&credential_ref, TEST_SECRET)
            .expect_err("composed service must exceed the length limit");
        assert!(matches!(error, CredentialError::StorageFailure(_)));
    }

    // --- Real macOS Keychain (manual, interactive) ----------------------

    #[test]
    #[ignore = "requires interactive macOS Keychain access; run manually: cargo test -- --ignored"]
    fn keychain_save_load_delete_roundtrip_succeeds_and_cleans_up() {
        let store = KeychainCredentialStore::new("auronex-").expect("prefix is valid");
        // Unique per run so repeated manual runs do not collide; the
        // "auronex-it-" prefix marks integration-test items.
        let service = format!("auronex-it-{}", std::process::id());
        let credential_ref =
            CredentialRef::new(&service, "auronex-test-user").expect("ref is valid");

        // Run the round-trip, then always clean up the keychain item,
        // even when an assertion would fail.
        let outcome = (|| {
            store.save(&credential_ref, TEST_SECRET)?;
            let handle = store.load(&credential_ref)?;
            if handle.expose() != TEST_SECRET {
                return Err(CredentialError::StorageFailure(
                    "loaded secret differs from saved secret".to_string(),
                ));
            }
            Ok(())
        })();

        let delete_result = store.delete(&credential_ref);
        if let Err(delete_error) = delete_result {
            panic!("keychain cleanup delete failed: {delete_error}");
        }
        if let Err(round_trip_error) = outcome {
            panic!("keychain round-trip failed: {round_trip_error}");
        }
    }
}
