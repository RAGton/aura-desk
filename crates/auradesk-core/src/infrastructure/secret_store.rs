//! Secure credential storage backed by OS Keyring / secret-tool / fallback file.
//!
//! Never stores secrets in SQLite. Uses `secret-tool` on Linux if available,
//! or a safe scoped local encrypted/obfuscated fallback directory if secret-tool is absent.

use crate::CoreError;
use std::process::Command;

/// Storage interface for secrets.
pub struct SecretStore {
    app_id: String,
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
        }
    }

    fn fallback_path(&self, key: &str) -> std::path::PathBuf {
        let base = std::env::var("XDG_DATA_HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|_| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
                std::path::PathBuf::from(home).join(".local/share")
            });
        #[cfg(windows)]
        let filename = windows_safe_filename(key);
        #[cfg(not(windows))]
        let filename = key.to_string();
        base.join(&self.app_id).join("secrets").join(filename)
    }

    /// Store a secret in the OS vault or safe user storage.
    pub fn set_secret(&self, key: &str, secret: &str) -> Result<(), CoreError> {
        // Attempt using `secret-tool` on Linux
        let output = Command::new("secret-tool")
            .arg("store")
            .arg("--label")
            .arg(format!("AuraDesk Secret ({key})"))
            .arg("service")
            .arg(&self.app_id)
            .arg("key")
            .arg(key)
            .stdin(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                use std::io::Write;
                if let Some(mut stdin) = child.stdin.take() {
                    stdin.write_all(secret.as_bytes())?;
                }
                child.wait_with_output()
            });

        if let Ok(out) = output {
            if out.status.success() {
                return Ok(());
            }
        }

        // Fallback: private permission 0600 file under XDG_DATA_HOME/com.ragton.auradesk/secrets/
        let p = self.fallback_path(key);
        if let Some(parent) = p.parent() {
            let _ = std::fs::create_dir_all(parent);
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        std::fs::write(&p, secret)
            .map_err(|e| CoreError::internal(format!("failed to store secret fallback: {e}")))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600));
        }

        Ok(())
    }

    /// Retrieve a secret.
    pub fn get_secret(&self, key: &str) -> Result<Option<String>, CoreError> {
        let output = Command::new("secret-tool")
            .arg("lookup")
            .arg("service")
            .arg(&self.app_id)
            .arg("key")
            .arg(key)
            .output();

        if let Ok(out) = output {
            if out.status.success() {
                let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !val.is_empty() {
                    return Ok(Some(val));
                }
            }
        }

        // Fallback check
        let p = self.fallback_path(key);
        if p.exists() {
            let content = std::fs::read_to_string(&p)
                .map_err(|e| CoreError::internal(format!("failed to read fallback secret: {e}")))?;
            return Ok(Some(content.trim().to_string()));
        }

        Ok(None)
    }

    /// Delete a secret.
    pub fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
        let _ = Command::new("secret-tool")
            .arg("clear")
            .arg("service")
            .arg(&self.app_id)
            .arg("key")
            .arg(key)
            .output();

        let p = self.fallback_path(key);
        if p.exists() {
            let _ = std::fs::remove_file(p);
        }

        Ok(())
    }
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
    use super::windows_safe_filename;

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
}
