//! Secure credential storage for AuraDesk.
//!
//! Production keeps secrets in the OS credential store (libsecret, reached
//! through `secret-tool`). A plain file is a last resort: it is used only
//! when the operator asks for it explicitly, a keyring failure is never
//! papered over with a silent write to disk, and the store reports that it
//! runs degraded instead of pretending everything is fine.
//!
//! Secrets never reach SQLite, the browser storage or the logs. The
//! database only keeps the reference (`ai:credential:<id>`) that points
//! back here.

use crate::CoreError;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Selects the backend: `keyring` (default) or `file`.
pub const SECRET_STORE_ENV: &str = "AURADESK_SECRET_STORE";
/// Absolute path to the `secret-tool` binary, for the case where it is
/// installed but not on `PATH`.
pub const SECRET_TOOL_ENV: &str = "AURADESK_SECRET_TOOL";

/// Where a secret lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretBackend {
    /// OS credential store.
    Keyring,
    /// Owner-only file. Explicit opt-in only.
    File,
}

impl SecretBackend {
    /// Stable identifier used by the IPC layer.
    pub fn as_str(self) -> &'static str {
        match self {
            SecretBackend::Keyring => "keyring",
            SecretBackend::File => "file",
        }
    }
}

/// The state of the store: which backend is in use, and whether that is safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretStoreStatus {
    /// Backend in use. `None` when the store cannot be used at all.
    pub backend: Option<SecretBackend>,
    /// True when secrets are not held by the OS credential store.
    pub degraded: bool,
    /// Human readable reason. Never contains a secret value.
    pub detail: String,
}

/// Storage interface for secrets.
pub struct SecretStore {
    app_id: String,
    /// Backend forced by the caller. `None` means "ask the environment".
    forced_backend: Option<SecretBackend>,
    /// Base directory for the file backend. `None` means `$XDG_DATA_HOME`.
    data_dir: Option<PathBuf>,
}

impl Default for SecretStore {
    fn default() -> Self {
        Self::new("com.ragton.auradesk")
    }
}

impl SecretStore {
    /// Create a new SecretStore for the given app id.
    pub fn new(app_id: impl Into<String>) -> Self {
        Self {
            app_id: app_id.into(),
            forced_backend: None,
            data_dir: None,
        }
    }

    /// Force a backend, ignoring the environment.
    ///
    /// The test suite uses this to keep every secret inside a temporary
    /// directory instead of the credential store of the machine that runs
    /// the tests.
    pub fn with_backend(app_id: impl Into<String>, backend: SecretBackend) -> Self {
        Self {
            app_id: app_id.into(),
            forced_backend: Some(backend),
            data_dir: None,
        }
    }

    /// Force a backend and the directory the file backend writes to.
    pub fn with_data_dir(
        app_id: impl Into<String>,
        backend: SecretBackend,
        data_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            app_id: app_id.into(),
            forced_backend: Some(backend),
            data_dir: Some(data_dir.into()),
        }
    }

    /// The service name the keyring entries belong to.
    pub fn app_id(&self) -> &str {
        &self.app_id
    }

    /// The backend the operator asked for.
    ///
    /// Defaults to the OS credential store. The file backend has to be
    /// requested explicitly, so a machine without a working keyring fails
    /// loudly instead of quietly writing credentials to disk.
    pub fn requested_backend(&self) -> Result<SecretBackend, CoreError> {
        if let Some(forced) = self.forced_backend {
            return Ok(forced);
        }
        let raw = std::env::var(SECRET_STORE_ENV).unwrap_or_default();
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "keyring" | "keychain" | "os" => Ok(SecretBackend::Keyring),
            "file" | "file-0600" => Ok(SecretBackend::File),
            other => Err(CoreError::internal(format!(
                "secret_store_unknown_backend: {SECRET_STORE_ENV}={other}"
            ))),
        }
    }

    /// Path of the `secret-tool` binary, when one can be found.
    ///
    /// The explicit override wins, so a NixOS install that ships libsecret
    /// outside `PATH` can still reach the credential store without
    /// reinstalling anything.
    pub fn secret_tool_path(&self) -> Option<PathBuf> {
        if let Ok(custom) = std::env::var(SECRET_TOOL_ENV) {
            let trimmed = custom.trim();
            if !trimmed.is_empty() {
                let path = PathBuf::from(trimmed);
                return if path.is_file() { Some(path) } else { None };
            }
        }
        let path_var = std::env::var("PATH").ok()?;
        std::env::split_paths(&path_var)
            .map(|dir| dir.join("secret-tool"))
            .find(|candidate| candidate.is_file())
    }

    /// What the store is doing right now.
    pub fn status(&self) -> SecretStoreStatus {
        let backend = match self.requested_backend() {
            Ok(backend) => backend,
            Err(err) => {
                return SecretStoreStatus {
                    backend: None,
                    degraded: true,
                    detail: err.to_string(),
                }
            }
        };
        match backend {
            SecretBackend::Keyring => match self.secret_tool_path() {
                Some(_) => SecretStoreStatus {
                    backend: Some(SecretBackend::Keyring),
                    degraded: false,
                    detail: "OS credential store".to_string(),
                },
                None => SecretStoreStatus {
                    backend: None,
                    degraded: true,
                    detail: format!(
                        "{SECRET_TOOL_ENV} is not set and secret-tool was not found in PATH"
                    ),
                },
            },
            SecretBackend::File => SecretStoreStatus {
                backend: Some(SecretBackend::File),
                degraded: true,
                detail: format!(
                    "file backend enabled by {SECRET_STORE_ENV}: secrets are stored unencrypted in {}",
                    self.fallback_dir().display()
                ),
            },
        }
    }

    fn fallback_dir(&self) -> PathBuf {
        if let Some(dir) = &self.data_dir {
            return dir.join(&self.app_id).join("secrets");
        }
        let base = std::env::var("XDG_DATA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|_| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
                PathBuf::from(home).join(".local/share")
            });
        base.join(&self.app_id).join("secrets")
    }

    fn fallback_path(&self, key: &str) -> PathBuf {
        #[cfg(windows)]
        let filename = windows_safe_filename(key);
        #[cfg(not(windows))]
        let filename = key.to_string();
        self.fallback_dir().join(filename)
    }

    /// Store a secret.
    pub fn set_secret(&self, key: &str, secret: &str) -> Result<(), CoreError> {
        match self.requested_backend()? {
            SecretBackend::Keyring => {
                let tool = self.require_secret_tool()?;
                self.keyring_set(&tool, key, secret)
            }
            SecretBackend::File => self.file_set(key, secret),
        }
    }

    /// Retrieve a secret.
    pub fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError> {
        match self.requested_backend()? {
            SecretBackend::Keyring => {
                let tool = self.require_secret_tool()?;
                let value = self.keyring_get(&tool, key)?;
                if value.is_some() {
                    return Ok(value);
                }
                // A secret written before the policy changed may still sit
                // in the file backend. Move it into the keyring so the
                // credential store becomes the single source of truth.
                if let Some(legacy) = self.file_get(key)? {
                    self.keyring_set(&tool, key, &legacy)?;
                    return Ok(Some(legacy));
                }
                Ok(None)
            }
            SecretBackend::File => self.file_get(key),
        }
    }

    /// Delete a secret.
    pub fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
        match self.requested_backend()? {
            SecretBackend::Keyring => {
                if let Some(tool) = self.secret_tool_path() {
                    self.keyring_delete(&tool, key)?;
                }
                // The file copy goes as well: a deleted credential that
                // survives on disk is deleted in name only.
                let path = self.fallback_path(key);
                if path.exists() {
                    let _ = fs::remove_file(&path);
                }
                Ok(())
            }
            SecretBackend::File => {
                let path = self.fallback_path(key);
                if path.exists() {
                    fs::remove_file(&path)
                        .map_err(|e| CoreError::internal(format!("secret_store_file_delete: {e}")))?;
                }
                Ok(())
            }
        }
    }

    fn require_secret_tool(&self) -> Result<PathBuf, CoreError> {
        self.secret_tool_path().ok_or_else(|| {
            CoreError::internal(format!(
                "secret_store_keyring_unavailable: {SECRET_TOOL_ENV} is not set and secret-tool was not found in PATH"
            ))
        })
    }

    fn keyring_set(&self, tool: &Path, key: &str, secret: &str) -> Result<(), CoreError> {
        let mut child = Command::new(tool)
            .arg("store")
            .arg("--label")
            .arg(format!("AuraDesk Secret ({key})"))
            .arg("service")
            .arg(&self.app_id)
            .arg("key")
            .arg(key)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| CoreError::internal(format!("secret_store_keyring_spawn: {e}")))?;
        {
            let mut stdin = child
                .stdin
                .take()
                .ok_or_else(|| CoreError::internal("secret_store_keyring_stdin"))?;
            stdin
                .write_all(secret.as_bytes())
                .map_err(|e| CoreError::internal(format!("secret_store_keyring_write: {e}")))?;
        }
        let status = child
            .wait()
            .map_err(|e| CoreError::internal(format!("secret_store_keyring_wait: {e}")))?;
        if !status.success() {
            // Only the exit status is reported, never the payload: the
            // child process never echoes the secret back.
            return Err(CoreError::internal(format!(
                "secret_store_keyring_store_failed: {status}"
            )));
        }
        Ok(())
    }

    fn keyring_get(&self, tool: &Path, key: &str) -> Result<Option<String>, CoreError> {
        let out = Command::new(tool)
            .arg("lookup")
            .arg("service")
            .arg(&self.app_id)
            .arg("key")
            .arg(key)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .map_err(|e| CoreError::internal(format!("secret_store_keyring_spawn: {e}")))?;
        if !out.status.success() {
            // `lookup` exits non-zero when the entry does not exist.
            return Ok(None);
        }
        let value = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Ok(if value.is_empty() { None } else { Some(value) })
    }

    fn keyring_delete(&self, tool: &Path, key: &str) -> Result<(), CoreError> {
        let _ = Command::new(tool)
            .arg("clear")
            .arg("service")
            .arg(&self.app_id)
            .arg("key")
            .arg(key)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }

    fn file_set(&self, key: &str, secret: &str) -> Result<(), CoreError> {
        let path = self.fallback_path(key);
        let dir = path
            .parent()
            .ok_or_else(|| CoreError::internal("secret_store_file_path"))?;
        fs::create_dir_all(dir)
            .map_err(|e| CoreError::internal(format!("secret_store_file_mkdir: {e}")))?;
        set_owner_only(dir, true);

        // Written to a temporary file and renamed, so the secret is never
        // readable under a wider mode than 0600, not even for a moment.
        let tmp = dir.join(format!(
            ".{}.tmp",
            path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "secret".to_string())
        ));
        write_owner_only(&tmp, secret)?;
        fs::rename(&tmp, &path)
            .map_err(|e| CoreError::internal(format!("secret_store_file_rename: {e}")))?;
        set_owner_only(&path, false);
        Ok(())
    }

    fn file_get(&self, key: &str) -> Result<Option<String>, CoreError> {
        let path = self.fallback_path(key);
        if !path.exists() {
            return Ok(None);
        }
        // A file that others can read is a leak. Tighten it instead of
        // serving the secret under the wrong permissions.
        set_owner_only(&path, false);
        let content = fs::read_to_string(&path)
            .map_err(|e| CoreError::internal(format!("secret_store_file_read: {e}")))?;
        let value = content.trim().to_string();
        Ok(if value.is_empty() {
            None
        } else {
            Some(value)
        })
    }
}

#[cfg(unix)]
fn set_owner_only(path: &Path, directory: bool) {
    use std::os::unix::fs::PermissionsExt;
    let mode = if directory { 0o700 } else { 0o600 };
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_owner_only(_path: &Path, _directory: bool) {}

#[cfg(unix)]
fn write_owner_only(path: &Path, secret: &str) -> Result<(), CoreError> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map_err(|e| CoreError::internal(format!("secret_store_file_open: {e}")))?;
    file.write_all(secret.as_bytes())
        .map_err(|e| CoreError::internal(format!("secret_store_file_write: {e}")))?;
    let _ = file.sync_all();
    Ok(())
}

#[cfg(not(unix))]
fn write_owner_only(path: &Path, secret: &str) -> Result<(), CoreError> {
    let mut file = fs::File::create(path)
        .map_err(|e| CoreError::internal(format!("secret_store_file_create: {e}")))?;
    file.write_all(secret.as_bytes())
        .map_err(|e| CoreError::internal(format!("secret_store_file_write: {e}")))?;
    Ok(())
}

#[cfg(any(windows, test))]
fn windows_safe_filename(key: &str) -> String {
    const ENCODED_PREFIX: &str = "_encoded_";
    const INVALID_CHARS: &[char] = &['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

    let reserved_name = key
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    let reserved_device = matches!(
        reserved_name.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        reserved_name
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.len() == 1 && matches!(suffix.as_bytes()[0], b'1'..=b'9'))
    });
    let safe = !key.is_empty()
        && !key.ends_with(['.', ' '])
        && !reserved_device
        && !key
            .chars()
            .any(|c| c.is_control() || INVALID_CHARS.contains(&c));

    if safe && !key.starts_with(ENCODED_PREFIX) {
        return key.to_string();
    }

    let mut encoded = String::with_capacity(ENCODED_PREFIX.len() + key.len() * 2);
    encoded.push_str(ENCODED_PREFIX);
    for byte in key.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // The backend is resolved from the environment, so the tests that
    // exercise it have to run one at a time.
    static ENV_LOCK: Mutex<()> = Mutex::new(());

    fn with_env<T>(vars: &[(&str, Option<&str>)], body: impl FnOnce() -> T) -> T {
        let _guard = ENV_LOCK.lock().unwrap_or_else(|err| err.into_inner());
        let previous: Vec<(String, Option<String>)> = vars
            .iter()
            .map(|(key, _)| ((*key).to_string(), std::env::var(key).ok()))
            .collect();
        for (key, value) in vars {
            unsafe {
                match value {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
        }
        let out = body();
        for (key, value) in previous {
            unsafe {
                match value {
                    Some(v) => std::env::set_var(&key, v),
                    None => std::env::remove_var(&key),
                }
            }
        }
        out
    }

    #[test]
    fn windows_safe_filename_preserves_safe_keys() {
        assert_eq!(windows_safe_filename("credential-id_1"), "credential-id_1");
    }

    #[test]
    fn windows_safe_filename_encodes_invalid_and_reserved_names() {
        assert_eq!(
            windows_safe_filename("ai:credential:id"),
            "_encoded_61693a63726564656e7469616c3a6964"
        );
        assert_eq!(windows_safe_filename("CON"), "_encoded_434f4e");
        assert_eq!(windows_safe_filename("key:1"), "_encoded_6b65793a31");
    }

    #[test]
    fn keyring_is_the_default_backend() {
        with_env(&[(SECRET_STORE_ENV, None)], || {
            let store = SecretStore::default();
            assert_eq!(store.requested_backend().unwrap(), SecretBackend::Keyring);
        });
    }

    #[test]
    fn unknown_backend_is_rejected() {
        with_env(&[(SECRET_STORE_ENV, Some("carrier-pigeon"))], || {
            let store = SecretStore::default();
            assert!(store.requested_backend().is_err());
            assert!(store.status().degraded);
        });
    }

    #[test]
    fn file_backend_is_only_used_when_asked_for() {
        with_env(&[(SECRET_STORE_ENV, Some("file"))], || {
            let store = SecretStore::default();
            assert_eq!(store.requested_backend().unwrap(), SecretBackend::File);
            let status = store.status();
            assert!(status.degraded);
            assert!(status.detail.contains("unencrypted"));
        });
    }

    #[test]
    fn missing_keyring_binary_is_reported_not_downgraded() {
        with_env(
            &[
                (SECRET_STORE_ENV, None),
                (SECRET_TOOL_ENV, Some("/nonexistent/secret-tool")),
            ],
            || {
                let store = SecretStore::default();
                assert_eq!(store.requested_backend().unwrap(), SecretBackend::Keyring);
                let status = store.status();
                assert!(status.degraded);
                assert!(status.backend.is_none());
                // Storing must fail loudly instead of writing to disk.
                let err = store
                    .set_secret("probe", "value")
                    .expect_err("keyring failure must not fall back to disk");
                assert!(err.to_string().contains("secret_store_keyring_unavailable"));
            },
        );
    }
}
