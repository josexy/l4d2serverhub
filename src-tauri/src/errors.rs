use serde::Serialize;
use thiserror::Error;

#[derive(Debug, Clone, Error)]
pub enum AppError {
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
    #[error("Unexpected error: {0}")]
    Unexpected(String),
}

impl AppError {
    fn command_kind(&self) -> CommandErrorKind {
        match self {
            AppError::NetworkTimeout => CommandErrorKind::NetworkTimeout,
            AppError::SteamKeyMissing => CommandErrorKind::SteamKeyMissing,
            AppError::SteamKeyRejected => CommandErrorKind::SteamKeyRejected,
            AppError::SteamKeyUnavailable => CommandErrorKind::SteamKeyUnavailable,
            AppError::SteamRateLimited => CommandErrorKind::SteamRateLimited,
            AppError::SteamUnavailable => CommandErrorKind::SteamUnavailable,
            AppError::StaleUpstreamNonce(_) => CommandErrorKind::UpstreamUnavailable,
            AppError::UpstreamUnavailable(_) => CommandErrorKind::UpstreamUnavailable,
            AppError::InvalidAddress(_) => CommandErrorKind::InvalidAddress,
            AppError::LaunchFailed(_) => CommandErrorKind::LaunchFailed,
            AppError::Database(_) => CommandErrorKind::Database,
            AppError::ImportInvalid(_) => CommandErrorKind::ImportInvalid,
            AppError::InvalidSettings(_) => CommandErrorKind::InvalidSettings,
            AppError::ExportFailed(_) => CommandErrorKind::ExportFailed,
            AppError::LogOperationFailed(_) => CommandErrorKind::LogOperationFailed,
            AppError::Unexpected(_) => CommandErrorKind::Unexpected,
        }
    }

    fn command_message(&self) -> String {
        match self {
            AppError::Database(_) => "Local database operation failed".to_string(),
            AppError::Unexpected(_) => "Unexpected application error".to_string(),
            _ => self.to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CommandErrorKind {
    NetworkTimeout,
    SteamKeyMissing,
    SteamKeyRejected,
    SteamKeyUnavailable,
    SteamRateLimited,
    SteamUnavailable,
    UpstreamUnavailable,
    InvalidAddress,
    LaunchFailed,
    Database,
    ImportInvalid,
    InvalidSettings,
    ExportFailed,
    LogOperationFailed,
    Unexpected,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub kind: CommandErrorKind,
    pub message: String,
}

impl From<AppError> for CommandError {
    fn from(value: AppError) -> Self {
        Self {
            kind: value.command_kind(),
            message: value.command_message(),
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;
pub type CommandResult<T> = Result<T, CommandError>;
