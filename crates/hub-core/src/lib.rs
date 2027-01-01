pub mod a2s_query;
mod service;
pub use service::{
    ConnectOutcome, DeleteCheck, Hub, SavedList, SavedQuery, SavedRecord, SnapshotRefresh,
    connect_to_server_with_launcher, write_export_file,
};
pub mod database;
pub mod errors;
pub mod favorites_store;
pub mod history_store;
pub mod import_export;
pub mod logging;
pub mod models;
pub mod search_history_store;
pub mod settings_store;
mod steam_key;
pub use steam_key::validate as validate_steam_key;
pub mod steam_launcher;
pub use database::{create_pool, create_pool_at_path};
pub mod upstream_api;
pub mod upstream_config_store;

use models::ServerListSource;
use sqlx::SqlitePool;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, RwLock};
use upstream_api::UpstreamApiConfig;
pub const LOG_FILE_NAME: &str = "l4d2-server-hub";
pub const DATABASE_FILE_NAME: &str = "l4d2-server-hub.sqlite";

pub struct UpstreamConfigState {
    current: RwLock<UpstreamApiConfig>,
    refresh_lock: Mutex<()>,
    source: tokio::sync::watch::Sender<ServerListSource>,
}

impl UpstreamConfigState {
    pub fn new(config: UpstreamApiConfig) -> Self {
        Self {
            current: RwLock::new(config),
            refresh_lock: Mutex::new(()),
            source: tokio::sync::watch::Sender::new(ServerListSource::default()),
        }
    }

    fn set_source(&self, source: ServerListSource) -> bool {
        self.source.send_if_modified(|current| {
            if *current == source {
                return false;
            }
            *current = source;
            true
        })
    }

    // Cancel in-flight third-party calls, including nonce retries, when the source changes.
    async fn third_party<T>(
        &self,
        request: impl std::future::Future<Output = errors::AppResult<T>>,
    ) -> errors::AppResult<T> {
        let mut source = self.source.subscribe();
        let changed = || errors::AppError::UpstreamUnavailable("Server list source changed".into());
        if *source.borrow() != ServerListSource::ThirdParty {
            return Err(changed());
        }
        tokio::select! {
            biased;
            _ = source.changed() => Err(changed()),
            result = request => result,
        }
    }

    pub async fn current(&self) -> UpstreamApiConfig {
        self.current.read().await.clone()
    }

    async fn replace(&self, config: UpstreamApiConfig) {
        *self.current.write().await = config;
    }
}

fn report_startup_timing(stage: &str, started_at: Instant, last_timing_at: &mut Instant) {
    let now = Instant::now();
    let step_elapsed = now.duration_since(*last_timing_at);
    let total_elapsed = now.duration_since(started_at);
    *last_timing_at = now;
    report_startup_timing_step(stage, step_elapsed, total_elapsed);
}

fn report_startup_timing_step(stage: &str, step_elapsed: Duration, total_elapsed: Duration) {
    let message = format!(
        "startup timing: {stage}: step={}ms total={}ms",
        step_elapsed.as_millis(),
        total_elapsed.as_millis()
    );
    log::info!("{message}");
}

async fn startup_upstream_config_from_cache(pool: &SqlitePool) -> Option<UpstreamApiConfig> {
    match upstream_config_store::get_cached_nonce(pool).await {
        Ok(Some(nonce)) => {
            let config = UpstreamApiConfig {
                nonce,
                ..UpstreamApiConfig::default()
            };
            log::info!("using cached startup nonce while refreshing in background");
            Some(config)
        }
        Ok(None) => {
            log::info!("no cached startup nonce available; using bundled default while refreshing");
            None
        }
        Err(err) => {
            log::warn!("failed to read cached startup nonce: {err}");
            None
        }
    }
}

pub async fn refresh_startup_upstream_config(
    pool: &SqlitePool,
    upstream_config: &UpstreamConfigState,
) -> UpstreamApiConfig {
    refresh_startup_upstream_config_if_stale(pool, upstream_config, None).await
}

pub async fn refresh_startup_upstream_config_if_stale(
    pool: &SqlitePool,
    upstream_config: &UpstreamConfigState,
    stale_nonce: Option<&str>,
) -> UpstreamApiConfig {
    let _refresh_guard = upstream_config.refresh_lock.lock().await;
    if let Some(stale_nonce) = stale_nonce {
        let current = upstream_config.current().await;
        if current.nonce != stale_nonce {
            log::info!("upstream nonce was refreshed by another task; reusing latest config");
            return current;
        }
    }

    let started_at = Instant::now();
    let mut last_timing_at = started_at;
    let settings = match settings_store::get_settings(pool).await {
        Ok(settings) if settings.server_list_source == ServerListSource::ThirdParty => settings,
        Ok(_) => return upstream_config.current().await,
        Err(err) => {
            log::warn!("skipping nonce fetch after settings read failure: {err}");
            return upstream_config.current().await;
        }
    };
    report_startup_timing(
        "loaded settings for upstream startup config",
        started_at,
        &mut last_timing_at,
    );

    let startup_config_result = upstream_config
        .third_party(upstream_api::HttpUpstreamServerClient::startup_config(
            upstream_config.current().await,
            std::time::Duration::from_millis(settings.http_timeout_ms),
            &settings.http_proxy,
        ))
        .await;
    report_startup_timing(
        "fetched upstream startup nonce",
        started_at,
        &mut last_timing_at,
    );

    match startup_config_result {
        Ok(config) => {
            if let Err(err) = upstream_config_store::save_cached_nonce(pool, &config.nonce).await {
                log::warn!("failed to persist startup nonce cache: {err}");
            }
            upstream_config.replace(config.clone()).await;
            log::info!("loaded startup nonce");
            config
        }
        Err(err) => {
            log::warn!("failed to load startup nonce, falling back to bundled default: {err}");
            upstream_config.current().await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use uuid::Uuid;

    #[tokio::test]
    async fn steam_mode_blocks_nonce_and_cancels_third_party_work_until_switched_back() {
        let pool = create_pool("sqlite::memory:").await.unwrap();
        let settings = models::AppSettings {
            server_list_source: ServerListSource::Steam,
            ..Default::default()
        };
        settings_store::save_settings(&pool, &settings)
            .await
            .unwrap();
        let config = UpstreamConfigState::new(UpstreamApiConfig::default());
        let request = config.third_party(async {
            config.set_source(ServerListSource::Steam);
            std::future::pending::<errors::AppResult<()>>().await
        });
        assert!(
            tokio::time::timeout(Duration::from_secs(1), request)
                .await
                .unwrap()
                .is_err()
        );
        let blocked: errors::AppResult<()> = config
            .third_party(async { panic!("must not start any new third-party requests") })
            .await;
        assert!(blocked.is_err());
        assert_eq!(
            refresh_startup_upstream_config(&pool, &config).await,
            UpstreamApiConfig::default()
        );
        assert!(
            upstream_config_store::get_cached_nonce(&pool)
                .await
                .unwrap()
                .is_none()
        );
        config.set_source(ServerListSource::ThirdParty);
        assert!(config.third_party(async { Ok(()) }).await.is_ok());
    }

    #[tokio::test]
    async fn create_pool_at_path_opens_file_backed_database_and_initializes_schema() {
        let temp_dir =
            std::env::temp_dir().join(format!("l4d2-server-hub-test-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&temp_dir).unwrap();
        let database_path = temp_dir.join("app.sqlite");

        let pool = create_pool_at_path(&database_path).await.unwrap();
        let groups = crate::favorites_store::list_groups(&pool).await.unwrap();

        assert!(database_path.exists());
        assert!(groups.iter().any(|group| group.id == "default"));

        pool.close().await;
        drop(pool);
        remove_dir_all_with_retries(&temp_dir);
    }

    fn remove_dir_all_with_retries(path: impl AsRef<std::path::Path>) {
        let path = path.as_ref();
        const ATTEMPTS: usize = 20;
        const RETRY_DELAY: std::time::Duration = std::time::Duration::from_millis(100);

        for attempt in 1..=ATTEMPTS {
            match std::fs::remove_dir_all(path) {
                Ok(()) => return,
                Err(err) if attempt == ATTEMPTS => {
                    panic!(
                        "failed to remove temporary directory '{}' after {ATTEMPTS} attempts: {err}",
                        path.display()
                    );
                }
                Err(_) => std::thread::sleep(RETRY_DELAY),
            }
        }
    }
}
