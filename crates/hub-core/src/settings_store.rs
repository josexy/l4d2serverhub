use crate::errors::{AppError, AppResult};
use crate::models::{
    AppSettings, HttpProxySettings, LanguagePreference, LoggingSettings, ServerBrowserSettings,
    ServerDetailsDisplayMode, ServerDetailsQueryMode, ServerListSource, ThemePreference,
};
use serde::{Deserialize, Deserializer, de::Error as _};
use sqlx::SqlitePool;

const SETTINGS_KEY: &str = "app";

// Only the SQLite and v1 backup boundaries accept the released 1.0.x shapes.
// A present field must have its real type, including when the value is null.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredSettings {
    #[serde(default, deserialize_with = "present")]
    server_list_source: Option<ServerListSource>,
    #[serde(default, deserialize_with = "present")]
    steam_cache_seconds: Option<u64>,
    #[serde(alias = "queryTimeoutMs")]
    http_timeout_ms: u64,
    a2s_timeout_ms: u64,
    server_details_query_mode: ServerDetailsQueryMode,
    #[serde(default, deserialize_with = "present")]
    server_details_display_mode: Option<ServerDetailsDisplayMode>,
    theme: ThemePreference,
    language: LanguagePreference,
    http_proxy: HttpProxySettings,
    server_browser: ServerBrowserSettings,
    logging: LoggingSettings,
}

impl StoredSettings {
    fn into_settings(self) -> Result<AppSettings, &'static str> {
        let (server_list_source, steam_cache_seconds, server_details_display_mode) = match (
            self.server_list_source,
            self.steam_cache_seconds,
            self.server_details_display_mode,
        ) {
            (Some(source), Some(cache), Some(display)) => (source, cache, display),
            (None, None, display) => (
                ServerListSource::ThirdParty,
                60,
                display.unwrap_or_default(),
            ),
            _ => return Err("Incomplete settings"),
        };
        Ok(AppSettings {
            server_list_source,
            steam_cache_seconds,
            server_details_display_mode,
            http_timeout_ms: self.http_timeout_ms,
            a2s_timeout_ms: self.a2s_timeout_ms,
            server_details_query_mode: self.server_details_query_mode,
            theme: self.theme,
            language: self.language,
            http_proxy: self.http_proxy,
            server_browser: self.server_browser,
            logging: self.logging,
        })
    }
}

pub(crate) fn deserialize_settings<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<AppSettings, D::Error> {
    StoredSettings::deserialize(d)?
        .into_settings()
        .map_err(D::Error::custom)
}

pub async fn get_settings(pool: &SqlitePool) -> AppResult<AppSettings> {
    let mut connection = pool.acquire().await.map_err(database_error)?;
    read_settings(&mut connection).await
}

pub(crate) async fn read_settings(
    connection: &mut sqlx::SqliteConnection,
) -> AppResult<AppSettings> {
    read_for_recovery(connection)
        .await
        .map(|(settings, _)| settings)
}

pub(crate) async fn read_for_recovery(
    connection: &mut sqlx::SqliteConnection,
) -> AppResult<(AppSettings, bool)> {
    let row: Option<(String,)> = sqlx::query_as("SELECT value_json FROM settings WHERE key = ?")
        .bind(SETTINGS_KEY)
        .fetch_optional(connection)
        .await
        .map_err(database_error)?;

    let Some((json,)) = row else {
        return Ok((AppSettings::default(), false));
    };
    let mut settings = serde_json::from_str::<StoredSettings>(&json)
        .map_err(|_| database_error("Invalid stored settings"))?
        .into_settings()
        .map_err(database_error)?;
    let replacement = settings.http_proxy.redacted_url();
    let redacted = replacement.is_some();
    if let Some(url) = replacement {
        settings.http_proxy.custom_url = url;
    }
    settings.validate().map_err(AppError::InvalidSettings)?;
    Ok((settings, redacted))
}

pub async fn save_settings(pool: &SqlitePool, settings: &AppSettings) -> AppResult<AppSettings> {
    settings.validate().map_err(AppError::InvalidSettings)?;

    let json = serde_json::to_string(settings).map_err(database_error)?;

    sqlx::query(
        "INSERT INTO settings (key, value_json) VALUES (?, ?)
         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json",
    )
    .bind(SETTINGS_KEY)
    .bind(json)
    .execute(pool)
    .await
    .map_err(database_error)?;

    log::info!(
        "saved settings: logging_enabled={}, logging_level={:?}",
        settings.logging.enabled,
        settings.logging.level
    );

    Ok(settings.clone())
}

fn database_error(err: impl ToString) -> AppError {
    AppError::Database(err.to_string())
}
