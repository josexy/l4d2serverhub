use thiserror::Error;

#[derive(Debug, Clone, Error)]
pub enum AppError {
    #[error("Server Hub is already running, or its instance lock is unavailable")]
    DataInUse,
    #[error("Saved records changed. Review them before retrying.")]
    SavedDataChanged,
    #[error("Network timeout")]
    NetworkTimeout,
    #[error("Configure a Steam Web API Key in Settings")]
    SteamKeyMissing,
    #[error("Steam rejected the Web API Key. Check the key in Settings.")]
    SteamKeyRejected,
    #[error("Cannot access the system credential store for the Steam Web API Key")]
    SteamKeyUnavailable,
    #[error("Steam rate limit reached. Try again later.")]
    SteamRateLimited,
    #[error("Cannot reach the Steam Web API. Check the network and HTTP proxy.")]
    SteamUnavailable,
    #[error("Upstream nonce expired: {0}")]
    StaleUpstreamNonce(String),
    #[error("Upstream request failed: {0}")]
    UpstreamUnavailable(String),
    #[error("Invalid address: {0}")]
    InvalidAddress(String),
    #[error("Steam launch failed: {0}")]
    LaunchFailed(String),
    #[error("Database missing. Preserve the remaining SQLite files and restore the database.")]
    DatabaseMissing,
    #[error("Database error: {0}")]
    Database(String),
    #[error("Import data invalid: {0}")]
    ImportInvalid(String),
    #[error("Invalid settings: {0}")]
    InvalidSettings(String),
    #[error("Export failed: {0}")]
    ExportFailed(String),
    #[error("Log operation failed: {0}")]
    LogOperationFailed(String),
    #[error(
        "The Steam key was updated, but the settings were not saved. Retry saving the settings."
    )]
    KeySavedSettingsFailed,
    #[error("Unexpected error: {0}")]
    Unexpected(String),
}

pub type AppResult<T> = Result<T, AppError>;

/// Treat snapshot errors as untrusted input. Redact before clipping to a single line.
pub fn query_error_summary(message: &str) -> String {
    use std::sync::LazyLock;
    static SENSITIVE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"(?i)[0-9a-f]{32,}|[a-z][a-z0-9+.-]*://\S+|\S+@\S+|",
            r#"(?:[a-z]:[\\/]|\\\\|/(?:home|users|var|tmp)/|(?:key|token|authorization|password|nonce)["']?\s*[:=]|\bbearer\s+).*"#,
        )).unwrap()
    });
    let line = message.replace(
        |c: char| c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}'),
        " ",
    );
    let safe = SENSITIVE.replace_all(line.trim(), "[redacted]");
    if let Some((end, _)) = safe.char_indices().nth(159) {
        format!("{}…", &safe[..end])
    } else {
        safe.into_owned()
    }
}
