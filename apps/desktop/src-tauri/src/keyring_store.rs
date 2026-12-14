use voice_flow_core::secrets::{SecretKey, SecretStore};
use voice_flow_core::CoreError;

const SERVICE_NAME: &str = "dev.voiceflow.desktop";

/// OS-native encrypted credential store backed by Windows Credential Manager / DPAPI.
#[derive(Debug, Default, Clone)]
pub struct KeyringSecretStore;

impl SecretStore for KeyringSecretStore {
    fn get(&self, key: SecretKey) -> Result<Option<String>, CoreError> {
        let entry = keyring::Entry::new(SERVICE_NAME, key.storage_name())
            .map_err(|e| CoreError::SecretStore(e.to_string()))?;
        match entry.get_password() {
            Ok(val) => {
                let trimmed = val.trim().to_string();
                if trimmed.is_empty() {
                    Ok(None)
                } else {
                    Ok(Some(trimmed))
                }
            }
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(CoreError::SecretStore(e.to_string())),
        }
    }

    fn set(&self, key: SecretKey, value: &str) -> Result<(), CoreError> {
        let trimmed = value.trim();
        if trimmed.is_empty() {
            return self.delete(key);
        }
        let entry = keyring::Entry::new(SERVICE_NAME, key.storage_name())
            .map_err(|e| CoreError::SecretStore(e.to_string()))?;
        entry
            .set_password(trimmed)
            .map_err(|e| CoreError::SecretStore(e.to_string()))
    }

    fn delete(&self, key: SecretKey) -> Result<(), CoreError> {
        let entry = keyring::Entry::new(SERVICE_NAME, key.storage_name())
            .map_err(|e| CoreError::SecretStore(e.to_string()))?;
        match entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(CoreError::SecretStore(e.to_string())),
        }
    }
}
