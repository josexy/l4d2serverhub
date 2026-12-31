use crate::errors::{AppError, AppResult};
use keyring::Entry;

// Keys never enter AppSettings, exports, events, or command responses.
pub fn validate(key: &str) -> AppResult<()> {
    if key.len() != 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(AppError::InvalidSettings(
            "Steam Web API Key must contain 32 hexadecimal characters".into(),
        ));
    }
    Ok(())
}

async fn with_entry<T: Send + 'static>(
    operation: impl FnOnce(Entry) -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    tokio::task::spawn_blocking(move || {
        let entry = Entry::new("com.l4d2serverhub.desktop", "steam-web-api")
            .map_err(|_| AppError::SteamKeyUnavailable)?;
        operation(entry)
    })
    .await
    .map_err(|_| AppError::SteamKeyUnavailable)?
}

pub async fn read() -> AppResult<Option<String>> {
    with_entry(|entry| read_entry(&entry)).await
}

fn read_entry(entry: &Entry) -> AppResult<Option<String>> {
    match entry.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err(AppError::SteamKeyUnavailable),
    }
}

pub async fn resolve(input: Option<String>) -> AppResult<String> {
    let key = match input {
        Some(value) => value.trim().to_owned(),
        None => read().await?.ok_or(AppError::SteamKeyMissing)?,
    };
    validate(&key)?;
    Ok(key)
}

pub async fn save(key: String) -> AppResult<()> {
    validate(key.trim())?;
    with_entry(move |entry| write_entry(&entry, &key)).await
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
    async fn key_validation_never_echoes_input() {
        let key = "0123456789abcdef0123456789ABCDEF";
        assert_eq!(resolve(Some(format!(" {key} "))).await.unwrap(), key);
        for value in ["bad-secret", "0123456789abcdef0123456789abcdeg"] {
            let error = resolve(Some(value.into())).await.unwrap_err();
            assert!(!error.to_string().contains(value));
        }
    }
}
