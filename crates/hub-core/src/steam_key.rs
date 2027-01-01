use crate::errors::{AppError, AppResult};
use keyring::Entry;

// Keep keys out of settings, exports, logs and UI events.
pub fn validate(key: &str) -> AppResult<()> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::InvalidSettings(
            "Steam Web API Key must contain 32 hexadecimal characters".into(),
        ));
    }
    Ok(())
}

use std::sync::Arc;

/// The real entry is opened lazily, off the UI thread. Tests own an independent mock entry.
pub(crate) struct Credentials(Option<Arc<Entry>>);

impl Credentials {
    pub(crate) fn system() -> Self {
        Self(None)
    }

    pub(crate) fn isolated() -> Self {
        Self(Some(Arc::new(Entry::new_with_credential(Box::<
            keyring::mock::MockCredential,
        >::default(
        )))))
    }

    async fn with_entry<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&Entry) -> AppResult<T> + Send + 'static,
    ) -> AppResult<T> {
        let isolated = self.0.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(entry) = isolated {
                return operation(&entry);
            }
            let entry = Entry::new("com.l4d2serverhub.desktop", "steam-web-api")
                .map_err(|_| AppError::SteamKeyUnavailable)?;
            operation(&entry)
        })
        .await
        .map_err(|_| AppError::SteamKeyUnavailable)?
    }

    pub(crate) async fn read(&self) -> AppResult<Option<String>> {
        self.with_entry(read_entry).await
    }

    pub(crate) async fn resolve(&self, input: Option<String>) -> AppResult<String> {
        let key = match input.filter(|s| !s.trim().is_empty()) {
            Some(value) => value.trim().to_owned(),
            None => self.read().await?.ok_or(AppError::SteamKeyMissing)?,
        };
        validate(&key)?;
        Ok(key)
    }

    pub(crate) async fn save(&self, key: String) -> AppResult<()> {
        validate(key.trim())?;
        self.with_entry(move |entry| write_entry(entry, &key)).await
    }
}

fn read_entry(entry: &Entry) -> AppResult<Option<String>> {
    match entry.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(AppError::SteamKeyUnavailable),
    }
}

fn write_entry(entry: &Entry, key: &str) -> AppResult<()> {
    entry
        .set_password(key.trim())
        .map_err(|_| AppError::SteamKeyUnavailable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_and_replaced_keys_use_only_the_credential_entry() {
        let entry = Entry::new_with_credential(Box::<keyring::mock::MockCredential>::default());
        assert!(read_entry(&entry).unwrap().is_none());
        for key in ["a".repeat(32), "b".repeat(32)] {
            write_entry(&entry, &format!(" {key} ")).unwrap();
            assert_eq!(read_entry(&entry).unwrap(), Some(key));
        }
    }

    #[tokio::test]
    async fn credential_write_failure_is_redacted_and_preserves_previous_key() {
        let keys = Credentials::isolated();
        let old = "c".repeat(32);
        keys.save(old.clone()).await.unwrap();
        let entry = keys
            .0
            .as_ref()
            .unwrap()
            .get_credential()
            .downcast_ref::<keyring::mock::MockCredential>()
            .unwrap();
        let value = "d".repeat(32);
        entry.set_error(keyring::Error::Invalid("password".into(), value.clone()));
        let err = keys.save(value.clone()).await.unwrap_err();
        assert!(matches!(err, AppError::SteamKeyUnavailable));
        assert!(!err.to_string().contains(&value));
        assert_eq!(keys.read().await.unwrap(), Some(old));
    }

    #[tokio::test]
    async fn key_validation_never_echoes_input() {
        let key = "0123456789abcdef0123456789ABCDEF";
        assert_eq!(
            Credentials::isolated()
                .resolve(Some(format!(" {key} ")))
                .await
                .unwrap(),
            key
        );
        for value in ["bad-secret", "0123456789abcdef0123456789abcdeg"] {
            let error = Credentials::isolated()
                .resolve(Some(value.into()))
                .await
                .unwrap_err();
            assert!(!error.to_string().contains(value));
        }
    }
}
