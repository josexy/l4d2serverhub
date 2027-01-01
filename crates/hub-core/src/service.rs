mod saved;
use crate::errors::{AppError, AppResult};
use crate::import_export::BackupPayload;
use crate::models::{
    AppSettings, SavedServerSnapshotQueryTarget, ServerDetails, ServerFilters, ServerListSource,
    ServerQueryParams, ServerQueryResult, ServerSnapshot, ServerSort,
};
use crate::upstream_api::{UpstreamApiConfig, UpstreamClientCache, UpstreamServerClient};
use crate::{
    UpstreamConfigState, history_store, import_export, logging::LogState, settings_store,
    steam_key::Credentials, steam_launcher,
};
pub use saved::{DeleteCheck, SavedList, SavedQuery, SavedRecord, SnapshotRefresh};
use sqlx::SqlitePool;
use std::sync::atomic::{AtomicU64, Ordering};
use std::{
    cmp::Reverse,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

/// One application's database, HTTP clients and credential entry.
pub struct Hub {
    pool: SqlitePool,
    config: Arc<UpstreamConfigState>,
    clients: UpstreamClientCache,
    keys: Credentials,
    log: Arc<LogState>,
    _logger: Option<crate::logging::LogGuard>,
    changes: Arc<Mutex<saved::RefreshOrder>>,
    next_refresh: AtomicU64,
    snapshot_epoch: AtomicU64,
    offline: Option<Offline>,
}

struct Offline {
    servers: Vec<ServerSnapshot>,
    players: std::collections::HashMap<String, Vec<crate::models::ServerPlayer>>,
}

impl Hub {
    pub async fn new(pool: SqlitePool) -> AppResult<Self> {
        Self::start(pool, None, None).await
    }

    /// All network and credential operations stay inside this fixture.
    pub async fn isolated(pool: SqlitePool, rows: Vec<ServerDetails>) -> AppResult<Self> {
        Self::start(pool, Some(rows), None).await
    }

    /// A log directory installs the process logger once. Supplying rows (even
    /// an empty list) isolates both networking and credentials.
    pub async fn start(
        pool: SqlitePool,
        isolated_rows: Option<Vec<ServerDetails>>,
        log_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
        let Some(rows) = isolated_rows else {
            return Self::load(pool, Credentials::system(), None, log_dir).await;
        };
        let mut servers = Vec::with_capacity(rows.len());
        let mut players = std::collections::HashMap::new();
        for row in rows {
            row.snapshot
                .validate_address_consistency()
                .map_err(AppError::InvalidAddress)?;
            players.insert(row.snapshot.address.clone(), row.players);
            servers.push(row.snapshot);
        }
        Self::load(
            pool,
            Credentials::isolated(),
            Some(Offline { servers, players }),
            log_dir,
        )
        .await
    }

    async fn load(
        pool: SqlitePool,
        keys: Credentials,
        offline: Option<Offline>,
        log_dir: Option<PathBuf>,
    ) -> AppResult<Self> {
        let settings = settings_store::get_settings(&pool).await?;
        settings.validate().map_err(AppError::InvalidSettings)?;
        let log = Arc::new(LogState::new(&settings.logging));
        let logger = log_dir
            .map(|dir| crate::logging::install(dir, log.clone()))
            .transpose()?;
        let config = UpstreamConfigState::new(
            crate::startup_upstream_config_from_cache(&pool)
                .await
                .unwrap_or_default(),
        );
        config.set_source(settings.server_list_source);
        Ok(Self {
            pool,
            config: Arc::new(config),
            clients: UpstreamClientCache::default(),
            keys,
            log,
            _logger: logger,
            changes: Arc::default(),
            next_refresh: AtomicU64::new(1),
            snapshot_epoch: AtomicU64::new(0),
            offline,
        })
    }

    pub fn pool(&self) -> &SqlitePool {
        &self.pool
    }
    pub fn log_state(&self) -> Arc<LogState> {
        Arc::clone(&self.log)
    }
    pub fn is_isolated(&self) -> bool {
        self.offline.is_some()
    }

    pub async fn refresh_nonce(&self) {
        if self.offline.is_none() {
            crate::refresh_startup_upstream_config(&self.pool, &self.config).await;
        }
    }

    pub async fn query(
        &self,
        mut params: ServerQueryParams,
        force_refresh: bool,
    ) -> AppResult<ServerQueryResult> {
        if params.page == 0 || params.page_size == 0 {
            return Err(AppError::InvalidSettings(
                "Page and page size must be positive".into(),
            ));
        }
        if let Some(offline) = &self.offline {
            normalize_query_addresses(&mut params)?;
            if self.settings().await?.server_list_source == ServerListSource::Steam {
                self.keys.resolve(None).await?;
            }
            return crate::upstream_api::steam::page(
                &offline.servers,
                &params,
                chrono::Utc::now(),
                false,
            );
        }
        query_servers_impl(
            &self.pool,
            &self.config,
            &self.clients,
            params,
            force_refresh,
            &self.keys,
        )
        .await
    }

    pub async fn details(
        &self,
        target: &SavedServerSnapshotQueryTarget,
    ) -> AppResult<ServerDetails> {
        let address = normalize_server_address(&target.address)?;
        let query_port = target.matching_snapshot().and_then(|s| s.query_port);
        if let Some(offline) = &self.offline {
            let mut snapshot = offline
                .servers
                .iter()
                .find(|row| row.address == address)
                .cloned()
                .ok_or(AppError::NetworkTimeout)?;
            snapshot.query_port = snapshot.query_port.or(query_port);
            return Ok(ServerDetails {
                snapshot,
                players: offline.players.get(&address).cloned().unwrap_or_default(),
            });
        }
        get_server_details_impl(
            &self.pool,
            &self.config,
            &self.clients,
            &address,
            target.server_id.as_deref(),
            target.fallback_name.as_deref(),
            query_port,
        )
        .await
    }

    pub async fn settings(&self) -> AppResult<AppSettings> {
        settings_store::get_settings(&self.pool).await
    }

    pub async fn has_key(&self) -> AppResult<bool> {
        Ok(self
            .keys
            .read()
            .await?
            .is_some_and(|value| !value.trim().is_empty()))
    }

    pub async fn test_steam(&self, settings: &AppSettings, input: Option<String>) -> AppResult<()> {
        settings.validate().map_err(AppError::InvalidSettings)?;
        let key = self.keys.resolve(input).await?;
        if self.offline.is_some() {
            return Ok(());
        }
        crate::upstream_api::steam::test_connection(settings, &key).await
    }

    /// Merge changed preferences under the same lock as import and explicit saves.
    pub async fn update_settings(
        &self,
        edit: impl FnOnce(&mut AppSettings),
        input: Option<String>,
    ) -> AppResult<AppSettings> {
        let mut order = self.changes.lock().await;
        let previous = self.settings().await?;
        let mut settings = previous.clone();
        edit(&mut settings);
        settings.validate().map_err(AppError::InvalidSettings)?;
        let key = input.filter(|value| !value.trim().is_empty());
        let changed = key.is_some();
        if let Some(key) = key {
            if settings.server_list_source != ServerListSource::Steam {
                return Err(AppError::InvalidSettings(
                    "Select Steam Web API to configure its key".into(),
                ));
            }
            self.keys.save(key).await?;
            self.clients.steam.clear().await;
        } else if settings.server_list_source == ServerListSource::Steam
            && previous.server_list_source != ServerListSource::Steam
        {
            self.keys.resolve(None).await?;
        }
        let saved = update_settings_impl(&self.pool, &self.log, settings)
            .await
            .map_err(|err| {
                if changed {
                    AppError::KeySavedSettingsFailed
                } else {
                    err
                }
            })?;
        self.config.set_source(saved.server_list_source);
        let invalidate = steam_query_changed(&previous, &saved, changed);
        if invalidate
            || previous.a2s_timeout_ms != saved.a2s_timeout_ms
            || previous.server_details_query_mode != saved.server_details_query_mode
        {
            order.clear();
            self.snapshot_epoch.fetch_add(1, Ordering::AcqRel);
        }
        if invalidate {
            self.clients.steam.clear().await;
        }
        Ok(saved)
    }

    pub async fn import(&self, payload: BackupPayload) -> AppResult<BackupPayload> {
        let mut order = self.changes.lock().await;
        let imported = import_data_impl(&self.pool, &self.log, payload).await?;
        order.clear();
        self.snapshot_epoch.fetch_add(1, Ordering::AcqRel);
        self.config.set_source(imported.settings.server_list_source);
        self.clients.steam.clear().await;
        Ok(imported)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum ConnectOutcome {
    Dispatched,
    Recorded,
    HistoryFailed,
}

/// Pass only the validated Steam URL to the injected system launcher. A bookkeeping
/// failure is not a launch error: callers must never retry a dispatched connection.
pub async fn connect_to_server_with_launcher(
    pool: &SqlitePool,
    address: &str,
    history_snapshot: Option<&ServerSnapshot>,
    launcher: impl FnOnce(&str) -> AppResult<()>,
) -> AppResult<ConnectOutcome> {
    let url = steam_launcher::build_steam_connect_url(address)?;
    if let Some(snapshot) = history_snapshot {
        snapshot.validate_for(address)?;
    }
    launcher(&url)?;
    let Some(snapshot) = history_snapshot else {
        return Ok(ConnectOutcome::Dispatched);
    };
    match history_store::add_history(pool, snapshot).await {
        Ok(_) => Ok(ConnectOutcome::Recorded),
        Err(_) => {
            log::warn!("connection dispatched but history could not be saved");
            Ok(ConnectOutcome::HistoryFailed)
        }
    }
}

async fn query_servers_impl(
    pool: &SqlitePool,
    upstream_config: &Arc<UpstreamConfigState>,
    upstream_client_cache: &UpstreamClientCache,
    mut params: ServerQueryParams,
    force_refresh: bool,
    keys: &crate::steam_key::Credentials,
) -> AppResult<ServerQueryResult> {
    let started_at = Instant::now();
    let settings = settings_store::get_settings(pool).await?;
    if settings.server_list_source == ServerListSource::Steam {
        normalize_query_addresses(&mut params)?;
        return upstream_client_cache
            .steam
            .query(&settings, &params, force_refresh, keys)
            .await;
    }
    log_query_timing("loaded settings", started_at.elapsed());
    upstream_config
        .third_party(query_third_party_servers(
            pool,
            upstream_config,
            upstream_client_cache,
            params,
            &settings,
            started_at,
        ))
        .await
}

async fn query_third_party_servers(
    pool: &SqlitePool,
    upstream_config: &Arc<UpstreamConfigState>,
    upstream_client_cache: &UpstreamClientCache,
    params: ServerQueryParams,
    settings: &AppSettings,
    started_at: Instant,
) -> AppResult<ServerQueryResult> {
    log::debug!(
        "query_servers requested: page={}, page_size={}, addresses={}",
        params.page,
        params.page_size,
        params.addresses.as_ref().map_or(0, Vec::len)
    );
    let upstream_config_value = upstream_config_for_request(upstream_config).await;
    log_query_timing("loaded upstream config", started_at.elapsed());
    let client = upstream_client_cache
        .get_or_create(
            Duration::from_millis(settings.http_timeout_ms),
            upstream_config_value,
            &settings.http_proxy,
        )
        .await?;
    log_query_timing("prepared upstream client", started_at.elapsed());

    let result = query_servers_with_client(params.clone(), &client).await;
    if should_refresh_upstream_config_after_error(&result) {
        log::info!(
            "query_servers failed with a refreshable upstream error; refreshing nonce and retrying once"
        );
        let stale_nonce = client.config().nonce.clone();
        let refreshed_config = crate::refresh_startup_upstream_config_if_stale(
            pool,
            upstream_config,
            Some(&stale_nonce),
        )
        .await;
        let refreshed_client = upstream_client_cache
            .get_or_create(
                Duration::from_millis(settings.http_timeout_ms),
                refreshed_config,
                &settings.http_proxy,
            )
            .await?;
        let retry_result = query_servers_with_client(params, &refreshed_client).await;
        log_query_timing(
            "completed upstream query after refresh retry",
            started_at.elapsed(),
        );
        return retry_result;
    }

    log_query_timing("completed upstream query", started_at.elapsed());
    result
}

async fn query_servers_with_client(
    mut params: ServerQueryParams,
    client: &dyn UpstreamServerClient,
) -> AppResult<ServerQueryResult> {
    normalize_query_addresses(&mut params)?;
    let mut result = client.query_servers(&params).await?;
    for row in &result.items {
        row.validate_address_consistency()
            .map_err(AppError::UpstreamUnavailable)?;
    }
    sort_query_result_items(&mut result, &params.sort);
    Ok(result)
}

fn normalize_query_addresses(params: &mut ServerQueryParams) -> AppResult<()> {
    let Some(addresses) = &params.addresses else {
        return Ok(());
    };

    if addresses.is_empty() {
        params.addresses = None;
        return Ok(());
    }

    let mut normalized = Vec::with_capacity(addresses.len());
    for address in addresses {
        let parsed = steam_launcher::parse_server_address(address)?;
        let address = parsed.as_string();
        if !normalized.contains(&address) {
            normalized.push(address);
        }
    }

    params.addresses = if normalized.is_empty() {
        None
    } else {
        Some(normalized)
    };

    Ok(())
}

fn sort_query_result_items(result: &mut ServerQueryResult, sort: &crate::models::ServerSort) {
    match sort {
        crate::models::ServerSort::None => {}
        crate::models::ServerSort::PlayersDesc => {
            result.items.sort_by_key(|item| Reverse(item.players));
        }
        crate::models::ServerSort::PlayersAsc => {
            result.items.sort_by_key(|item| item.players);
        }
    }
}

fn log_query_timing(stage: &str, elapsed: Duration) {
    log::info!("query_servers: {stage}: elapsed={}ms", elapsed.as_millis());
}

async fn get_server_details_impl(
    pool: &SqlitePool,
    upstream_config: &Arc<UpstreamConfigState>,
    upstream_client_cache: &UpstreamClientCache,
    address: &str,
    server_id: Option<&str>,
    fallback_name: Option<&str>,
    query_port: Option<std::num::NonZeroU16>,
) -> AppResult<ServerDetails> {
    let address = &normalize_server_address(address)?;
    let settings = settings_store::get_settings(pool).await?;
    if settings.use_a2s() {
        return crate::a2s_query::query_server_details(
            address,
            server_id,
            fallback_name,
            query_port,
            Duration::from_millis(settings.a2s_timeout_ms),
        )
        .await;
    }

    let mut details = upstream_config
        .third_party(get_third_party_details(
            pool,
            upstream_config,
            upstream_client_cache,
            address,
            server_id,
            fallback_name,
            &settings,
        ))
        .await?;
    details.snapshot.validate_for(address)?;
    details.snapshot.query_port = details.snapshot.query_port.or(query_port);
    Ok(details)
}

async fn get_third_party_details(
    pool: &SqlitePool,
    upstream_config: &Arc<UpstreamConfigState>,
    upstream_client_cache: &UpstreamClientCache,
    address: &str,
    server_id: Option<&str>,
    fallback_name: Option<&str>,
    settings: &AppSettings,
) -> AppResult<ServerDetails> {
    let upstream_config_value = upstream_config_for_request(upstream_config).await;
    let client = upstream_client_cache
        .get_or_create(
            Duration::from_millis(settings.http_timeout_ms),
            upstream_config_value,
            &settings.http_proxy,
        )
        .await?;

    let result = get_server_details_with_client(address, server_id, &client, fallback_name).await;
    if should_refresh_upstream_config_after_error(&result) {
        log::info!(
            "get_server_details failed with a refreshable upstream error; refreshing nonce and retrying once"
        );
        let stale_nonce = client.config().nonce.clone();
        let refreshed_config = crate::refresh_startup_upstream_config_if_stale(
            pool,
            upstream_config,
            Some(&stale_nonce),
        )
        .await;
        let refreshed_client = upstream_client_cache
            .get_or_create(
                Duration::from_millis(settings.http_timeout_ms),
                refreshed_config,
                &settings.http_proxy,
            )
            .await?;
        return get_server_details_with_client(
            address,
            server_id,
            &refreshed_client,
            fallback_name,
        )
        .await;
    }

    result
}

async fn upstream_config_for_request(
    upstream_config: &Arc<UpstreamConfigState>,
) -> UpstreamApiConfig {
    upstream_config.current().await
}

fn should_refresh_upstream_config_after_error<T>(result: &AppResult<T>) -> bool {
    matches!(result, Err(AppError::StaleUpstreamNonce(_)))
}

async fn get_server_details_with_client(
    address: &str,
    _server_id: Option<&str>,
    client: &dyn UpstreamServerClient,
    fallback_name: Option<&str>,
) -> AppResult<ServerDetails> {
    let normalized_address = normalize_server_address(address)?;
    let resolved_server_id =
        resolve_server_id_for_address_with_client(client, &normalized_address).await?;

    log::debug!(
        "resolved old server id {} to server id '{}' for address '{}'",
        _server_id.unwrap_or("unknown"),
        resolved_server_id,
        normalized_address
    );

    let details = client
        .get_server_details(
            &resolved_server_id,
            Some(&normalized_address),
            fallback_name,
        )
        .await?;
    details.snapshot.validate_for(&normalized_address)?;
    Ok(details)
}

fn normalize_server_address(address: &str) -> AppResult<String> {
    Ok(steam_launcher::parse_server_address(address)?.as_string())
}

async fn resolve_server_id_for_address_with_client(
    client: &dyn UpstreamServerClient,
    normalized_address: &str,
) -> AppResult<String> {
    let result = query_servers_with_client(
        ServerQueryParams {
            page: 1,
            page_size: 1,
            filters: ServerFilters::default(),
            sort: ServerSort::None,
            addresses: Some(vec![normalized_address.to_string()]),
        },
        client,
    )
    .await?;

    let snapshot = result
        .items
        .into_iter()
        .find(|snapshot| snapshot.address == normalized_address)
        .ok_or_else(|| {
            crate::errors::AppError::UpstreamUnavailable(format!(
                "upstream did not return server metadata for address '{}'",
                normalized_address
            ))
        })?;

    snapshot
        .server_id
        .as_deref()
        .map(str::trim)
        .filter(|server_id| !server_id.is_empty())
        .map(str::to_string)
        .ok_or_else(|| {
            crate::errors::AppError::UpstreamUnavailable(format!(
                "upstream did not return a server id for address '{}'",
                normalized_address
            ))
        })
}

fn steam_query_changed(previous: &AppSettings, next: &AppSettings, key_changed: bool) -> bool {
    key_changed
        || previous.server_list_source != next.server_list_source
        || previous.http_proxy != next.http_proxy
        || previous.http_timeout_ms != next.http_timeout_ms
}

async fn update_settings_impl(
    pool: &SqlitePool,
    log_state: &crate::logging::LogState,
    settings: AppSettings,
) -> AppResult<AppSettings> {
    let saved = settings_store::save_settings(pool, &settings).await?;
    log_state.apply_settings(&saved.logging);
    log::info!(
        "updated logging settings: enabled={}, level={:?}",
        saved.logging.enabled,
        saved.logging.level
    );
    Ok(saved)
}

async fn import_data_impl(
    pool: &SqlitePool,
    log_state: &crate::logging::LogState,
    payload: BackupPayload,
) -> AppResult<BackupPayload> {
    let imported = import_export::import_data(pool, payload).await?;
    log_state.apply_settings(&imported.settings.logging);
    log::info!(
        "applied imported logging settings: enabled={}, level={:?}",
        imported.settings.logging.enabled,
        imported.settings.logging.level
    );
    Ok(imported)
}

pub async fn write_export_file(path: &Path, contents: &str) -> AppResult<()> {
    if path.as_os_str().is_empty() {
        return Err(crate::errors::AppError::ExportFailed(
            "export path is empty".to_string(),
        ));
    }

    let path = path.to_owned();
    let contents = contents.to_owned();
    tokio::task::spawn_blocking(move || -> std::io::Result<()> {
        use std::io::Write;
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut temp = tempfile::NamedTempFile::new_in(dir)?;
        temp.write_all(contents.as_bytes())?;
        temp.as_file().sync_all()?;
        temp.persist(path).map_err(|err| err.error)?;
        Ok(())
    })
    .await
    .map_err(|e| AppError::ExportFailed(e.to_string()))?
    .map_err(|e| AppError::ExportFailed(e.to_string()))
}

#[cfg(test)]
mod tests;
