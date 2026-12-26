use serde::{Deserialize, Serialize};

use crate::error::{Result, S3FastError};

const SERVICE_NAME: &str = "s3fast";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StoredSecrets {
    pub secret_access_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
}

fn entry_user(account_id: &str) -> String {
    format!("account:{account_id}")
}

/// Returns whether the platform OS keyring is available at runtime.
pub fn is_keyring_available() -> bool {
    #[cfg(test)]
    {
        false
    }
    #[cfg(not(test))]
    {
        keyring::Entry::store_status().is_ok()
    }
}

/// Stores an account's secrets in the OS keyring.
/// Returns an error if the OS keyring is unavailable or rejects the write.
pub fn store_account_secrets(
    account_id: &str,
    secret_access_key: &str,
    session_token: Option<&str>,
) -> Result<()> {
    if secret_access_key.is_empty() {
        return Ok(());
    }
    if !is_keyring_available() {
        return Err(S3FastError::Config(
            "Operating system credential store is unavailable".into(),
        ));
    }

    let payload = StoredSecrets {
        secret_access_key: secret_access_key.to_string(),
        session_token: session_token
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned),
    };
    let serialized = serde_json::to_string(&payload).map_err(|err| {
        S3FastError::Config(format!("Failed to serialize account secrets: {err}"))
    })?;

    let entry = keyring::Entry::new(SERVICE_NAME, &entry_user(account_id))
        .map_err(|err| S3FastError::Config(format!("Failed to open OS keyring entry: {err}")))?;
    entry.set_password(&serialized).map_err(|err| {
        S3FastError::Config(format!("Failed to save credentials in OS keyring: {err}"))
    })
}

/// Loads an account's secrets from the OS keyring, if present.
pub fn load_account_secrets(account_id: &str) -> Option<StoredSecrets> {
    if !is_keyring_available() {
        return None;
    }

    let entry = keyring::Entry::new(SERVICE_NAME, &entry_user(account_id)).ok()?;
    let raw = entry.get_password().ok()?;
    serde_json::from_str::<StoredSecrets>(&raw).ok()
}

/// Removes an account's secrets from the OS keyring.
pub fn delete_account_secrets(account_id: &str) {
    if !is_keyring_available() {
        return;
    }
    if let Ok(entry) = keyring::Entry::new(SERVICE_NAME, &entry_user(account_id)) {
        let _ = entry.delete_credential();
    }
}
