use super::*;
use crate::errors::AppError;
use crate::logging::LogState;
use crate::models::ServerSnapshotInput;
use crate::models::{
    LanguagePreference, LogLevel, ServerFilters, ServerPlayer, ServerSort, ThemePreference,
};
use crate::{
    favorites_store,
    logging::clear_log_files_in_dir,
    models::{FavoriteGroup, FavoriteInput},
};
use async_trait::async_trait;
use chrono::{Duration as ChronoDuration, TimeZone, Utc};
use sqlx::SqlitePool;
use std::collections::HashMap;
use std::sync::Mutex;

async fn memory_pool() -> SqlitePool {
    crate::create_pool("sqlite::memory:").await.unwrap()
}

#[tokio::test]
async fn query_servers_returns_upstream_page() {
    let params = ServerQueryParams {
        page: 2,
        page_size: 25,
        filters: ServerFilters::default(),
        sort: ServerSort::PlayersDesc,
        addresses: None,
    };
    let client = FakeUpstreamClient::with_single_detail(sample_query_result(), sample_details());

    let result = query_servers_with_client(params, &client).await.unwrap();

    assert_eq!(result.page, 1);
    assert_eq!(result.page_size, 50);
    assert_eq!(result.total, 247);
    assert_eq!(result.items[0].server_id.as_deref(), Some("server854"));
}

#[tokio::test]
async fn query_servers_resorts_page_items_by_players_desc() {
    let params = ServerQueryParams {
        page: 1,
        page_size: 50,
        filters: ServerFilters::default(),
        sort: ServerSort::PlayersDesc,
        addresses: None,
    };
    let client =
        FakeUpstreamClient::with_single_detail(sample_unsorted_query_result(), sample_details());

    let result = query_servers_with_client(params, &client).await.unwrap();

    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.players)
            .collect::<Vec<_>>(),
        vec![9, 4, 1]
    );
}

#[tokio::test]
async fn query_servers_resorts_page_items_by_players_asc() {
    let params = ServerQueryParams {
        page: 1,
        page_size: 50,
        filters: ServerFilters::default(),
        sort: ServerSort::PlayersAsc,
        addresses: None,
    };
    let client =
        FakeUpstreamClient::with_single_detail(sample_unsorted_query_result(), sample_details());

    let result = query_servers_with_client(params, &client).await.unwrap();

    assert_eq!(
        result
            .items
            .iter()
            .map(|item| item.players)
            .collect::<Vec<_>>(),
        vec![1, 4, 9]
    );
}

#[tokio::test]
async fn query_servers_rejects_invalid_address_filters() {
    let params = ServerQueryParams {
        page: 1,
        page_size: 50,
        filters: ServerFilters::default(),
        sort: ServerSort::None,
        addresses: Some(vec!["https://1.2.3.4:27015".to_string()]),
    };
    let client = FakeUpstreamClient::with_single_detail(sample_query_result(), sample_details());

    let error = query_servers_with_client(params, &client)
        .await
        .expect_err("invalid address filters should fail before upstream query");

    assert!(matches!(error, AppError::InvalidAddress(_)));
}

#[tokio::test]
async fn get_server_details_returns_snapshot_and_players() {
    let client = FakeUpstreamClient::with_single_detail(sample_query_result(), sample_details());

    let result =
        get_server_details_with_client("103.28.54.212:27035", Some("server854"), &client, None)
            .await
            .unwrap();

    assert_eq!(result.snapshot.server_id.as_deref(), Some("server854"));
    assert_eq!(result.players.len(), 1);
    assert_eq!(result.players[0].name, "Alice");
}

#[tokio::test]
async fn get_server_details_resolves_authoritative_server_id_from_address() {
    let client = FakeUpstreamClient::with_single_detail(
        sample_query_result_with_server_id("2.2.2.2:9999", "server2"),
        sample_details_with_server_id("2.2.2.2:9999", "server2"),
    );

    let result = get_server_details_with_client(
        "2.2.2.2:9999",
        Some("server1"),
        &client,
        Some("Renamed server"),
    )
    .await
    .unwrap();

    let query_calls = client.take_query_calls();
    assert_eq!(query_calls.len(), 1);
    assert_eq!(query_calls[0].page, 1);
    assert_eq!(query_calls[0].page_size, 1);
    assert_eq!(query_calls[0].sort, ServerSort::None);
    assert_eq!(query_calls[0].filters, ServerFilters::default());
    assert_eq!(
        query_calls[0].addresses.as_ref(),
        Some(&vec!["2.2.2.2:9999".to_string()])
    );

    let detail_calls = client.take_detail_calls();
    assert_eq!(detail_calls.len(), 1);
    assert_eq!(detail_calls[0].server_id, "server2");
    assert_eq!(
        detail_calls[0].fallback_address.as_deref(),
        Some("2.2.2.2:9999")
    );
    assert_eq!(
        detail_calls[0].fallback_name.as_deref(),
        Some("Renamed server")
    );
    assert_eq!(result.snapshot.server_id.as_deref(), Some("server2"));
}

#[tokio::test]
async fn get_server_details_errors_when_address_lookup_returns_no_match() {
    let client = FakeUpstreamClient::with_single_detail(
        ServerQueryResult {
            possibly_truncated: false,
            items: Vec::new(),
            page: 1,
            page_size: 1,
            total: 0,
            refreshed_at: None,
        },
        sample_details(),
    );

    let error =
        get_server_details_with_client("103.28.54.212:27035", Some("server854"), &client, None)
            .await
            .expect_err("missing address lookup should fail");

    assert!(matches!(error, AppError::UpstreamUnavailable(_)));
    assert!(client.take_detail_calls().is_empty());
}

#[tokio::test]
async fn get_server_details_succeeds_without_cached_server_id() {
    let client = FakeUpstreamClient::with_single_detail(sample_query_result(), sample_details());

    let result = get_server_details_with_client("103.28.54.212:27035", None, &client, None)
        .await
        .unwrap();

    assert_eq!(result.snapshot.server_id.as_deref(), Some("server854"));
    let detail_calls = client.take_detail_calls();
    assert_eq!(detail_calls.len(), 1);
    assert_eq!(detail_calls[0].server_id, "server854");
}

#[tokio::test]
async fn get_server_details_rejects_invalid_address_before_upstream_queries() {
    let client = FakeUpstreamClient::with_single_detail(sample_query_result(), sample_details());

    let error = get_server_details_with_client("https://1.2.3.4:27015", None, &client, None)
        .await
        .expect_err("invalid address should fail before upstream query");

    assert!(matches!(error, AppError::InvalidAddress(_)));
    assert!(client.take_query_calls().is_empty());
    assert!(client.take_detail_calls().is_empty());
}

#[tokio::test]
async fn steam_source_overrides_http_details_and_never_falls_back_on_list_errors() {
    let pool = memory_pool().await;
    let settings = AppSettings {
        server_list_source: ServerListSource::Steam,
        server_details_query_mode: crate::models::ServerDetailsQueryMode::Http,
        ..Default::default()
    };
    settings_store::save_settings(&pool, &settings)
        .await
        .unwrap();
    let config = Arc::new(UpstreamConfigState::new(UpstreamApiConfig::default()));
    config.set_source(ServerListSource::Steam);
    let clients = UpstreamClientCache::default();
    let result =
        get_server_details_impl(&pool, &config, &clients, "not-a-server", None, None, None).await;
    assert!(matches!(result, Err(AppError::InvalidAddress(_))));
    let params = ServerQueryParams {
        page: 1,
        page_size: 50,
        filters: ServerFilters::default(),
        sort: ServerSort::None,
        addresses: Some(vec!["invalid".into()]),
    };
    let result = query_servers_impl(
        &pool,
        &config,
        &clients,
        params,
        false,
        &Credentials::isolated(),
    )
    .await;
    assert!(matches!(result, Err(AppError::InvalidAddress(_))));
}

#[tokio::test]
async fn get_server_details_a2s_mode_does_not_prepare_http_client() {
    let pool = memory_pool().await;
    let settings = AppSettings {
        server_details_query_mode: ServerDetailsQueryMode::A2sUdp,
        a2s_timeout_ms: 250,
        http_proxy: crate::models::HttpProxySettings {
            mode: HttpProxyMode::Custom,
            custom_url: "not a proxy url".into(),
        },
        ..Default::default()
    };
    sqlx::query("INSERT INTO settings (key, value_json) VALUES ('app', ?)")
        .bind(serde_json::to_string(&settings).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    let upstream_config = Arc::new(UpstreamConfigState::new(UpstreamApiConfig::default()));
    let upstream_client_cache = UpstreamClientCache::default();

    let error = get_server_details_impl(
        &pool,
        &upstream_config,
        &upstream_client_cache,
        "https://1.2.3.4:27015",
        None,
        None,
        None,
    )
    .await
    .expect_err("A2S mode should validate the server address before HTTP client setup");

    assert!(matches!(error, AppError::InvalidAddress(_)));
}

#[tokio::test]
async fn update_settings_persists_theme_language_and_page_size() {
    let pool = memory_pool().await;
    let mut settings = settings_store::get_settings(&pool).await.unwrap();
    settings.theme = ThemePreference::Dark;
    settings.language = LanguagePreference::ZhCn;
    settings.server_browser.page_size = 25;

    let log_state = LogState::default();
    let saved = update_settings_impl(&pool, &log_state, settings)
        .await
        .unwrap();
    let loaded = settings_store::get_settings(&pool).await.unwrap();

    assert_eq!(saved.server_browser.page_size, 25);
    assert!(matches!(loaded.theme, ThemePreference::Dark));
    assert!(matches!(loaded.language, LanguagePreference::ZhCn));
    assert_eq!(loaded.server_browser.page_size, 25);
}

#[test]
fn changing_steam_network_options_invalidates_pending_work_but_filters_do_not() {
    let original = AppSettings {
        server_list_source: ServerListSource::Steam,
        ..Default::default()
    };
    let mut updated = original.clone();
    updated.server_browser.filters.query = "coop".into();
    updated.a2s_timeout_ms = 1000;
    assert!(!steam_query_changed(&original, &updated, false));
    assert!(steam_query_changed(&original, &updated, true));
    updated.http_proxy.mode = crate::models::HttpProxyMode::None;
    assert!(steam_query_changed(&original, &updated, false));
    updated.http_proxy = original.http_proxy.clone();
    updated.http_timeout_ms = 30000;
    assert!(steam_query_changed(&original, &updated, false));
    updated.http_timeout_ms = original.http_timeout_ms;
    updated.server_list_source = ServerListSource::ThirdParty;
    assert!(steam_query_changed(&original, &updated, false));
}

#[tokio::test]
async fn update_settings_applies_logging_state() {
    let pool = memory_pool().await;
    let log_state = LogState::default();
    let mut settings = settings_store::get_settings(&pool).await.unwrap();
    settings.logging.enabled = true;
    settings.logging.level = LogLevel::Debug;

    update_settings_impl(&pool, &log_state, settings)
        .await
        .unwrap();

    assert!(log_state.enabled());
    assert!(matches!(log_state.level(), LogLevel::Debug));
}

#[tokio::test]
async fn import_data_applies_imported_logging_state() {
    let pool = memory_pool().await;
    let log_state = LogState::default();
    let mut settings = AppSettings::default();
    settings.logging.enabled = true;
    settings.logging.level = LogLevel::Trace;

    import_data_impl(
        &pool,
        &log_state,
        BackupPayload {
            version: 1,
            settings,
            groups: vec![FavoriteGroup {
                id: "default".to_string(),
                name: "Default".to_string(),
                created_at: Utc::now(),
                updated_at: Utc::now(),
            }],
            favorites: Vec::new(),
            history: Vec::new(),
        },
    )
    .await
    .unwrap();

    assert!(log_state.enabled());
    assert!(matches!(log_state.level(), LogLevel::Trace));
}

#[tokio::test]
async fn write_export_file_writes_contents_to_selected_path() {
    let temp_dir =
        std::env::temp_dir().join(format!("l4d2-server-hub-export-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let path = temp_dir.join("backup.json");

    write_export_file(&path, r#"{"version":1}"#).await.unwrap();

    let contents = std::fs::read_to_string(&path).unwrap();
    assert_eq!(contents, r#"{"version":1}"#);

    std::fs::remove_dir_all(temp_dir).unwrap();
}

#[tokio::test]
async fn clear_log_files_truncates_active_log_and_removes_rotated_logs() {
    let temp_dir =
        std::env::temp_dir().join(format!("l4d2-server-hub-logs-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir).unwrap();
    let current_log = temp_dir.join("l4d2-server-hub.log");
    let rotated_log = temp_dir.join("l4d2-server-hub_2026-05-25.log");
    let unrelated_log = temp_dir.join("other.log");
    let nested_dir = temp_dir.join("l4d2-server-hub_nested.log");
    std::fs::write(&current_log, "current").unwrap();
    std::fs::write(&rotated_log, "rotated").unwrap();
    std::fs::write(&unrelated_log, "other").unwrap();
    std::fs::create_dir_all(&nested_dir).unwrap();

    let cleared = clear_log_files_in_dir(&temp_dir).await.unwrap();

    assert_eq!(cleared, 2);
    assert!(current_log.exists());
    assert_eq!(std::fs::read_to_string(&current_log).unwrap(), "");
    assert!(!rotated_log.exists());
    assert!(unrelated_log.exists());
    assert!(nested_dir.exists());

    std::fs::remove_dir_all(temp_dir).unwrap();
}

#[tokio::test]
async fn favorite_can_be_created_refreshed_moved_and_deleted() {
    let pool = memory_pool().await;
    let input = FavoriteInput {
        address: "10.0.0.1:27015".to_string(),
        server_id: Some("server10".to_string()),
        group_id: "default".to_string(),
        custom_name: Some("Alpha shortcut".to_string()),
        notes: "Original notes".to_string(),
        tags: vec!["coop".to_string()],
    };

    let favorite = favorites_store::add_favorite_with_snapshot(&pool, input.clone(), None)
        .await
        .unwrap();
    let favorites = favorites_store::list_favorites(&pool).await.unwrap();

    assert_eq!(favorite.address, input.address);
    assert_eq!(favorites.len(), 1);
    assert_eq!(favorites[0].id, favorite.id);

    let updated_input = FavoriteInput {
        custom_name: Some("Updated Alpha".to_string()),
        notes: "Updated notes".to_string(),
        tags: vec!["coop".to_string(), "friends".to_string()],
        ..input
    };
    let updated = favorites_store::update_favorite(&pool, favorite.id.clone(), updated_input)
        .await
        .unwrap();

    assert_eq!(updated.custom_name.as_deref(), Some("Updated Alpha"));
    assert_eq!(updated.notes, "Updated notes");
    assert_eq!(
        updated.tags,
        vec!["coop".to_string(), "friends".to_string()]
    );
    assert_eq!(updated.server_id.as_deref(), Some("server10"));

    let foreign = sample_details().snapshot;
    assert!(
        favorites_store::update_favorite_snapshot(&pool, favorite.id.clone(), &foreign)
            .await
            .is_err()
    );
    let snapshot = sample_snapshot_with_server_id(&favorite.address, "Alpha", "server854");
    let refreshed =
        favorites_store::update_favorite_snapshot(&pool, favorite.id.clone(), &snapshot)
            .await
            .unwrap();
    assert_eq!(refreshed.server_id.as_deref(), Some("server854"));
    assert_eq!(
        refreshed
            .last_snapshot
            .as_ref()
            .map(|snapshot| snapshot.address.as_str()),
        Some("10.0.0.1:27015")
    );

    let group = favorites_store::create_group(&pool, "Moved".to_string())
        .await
        .unwrap();
    let moved = favorites_store::move_favorites_to_group(
        &pool,
        vec![favorite.id.clone()],
        group.id.clone(),
    )
    .await
    .unwrap();
    assert_eq!(moved.len(), 1);
    assert_eq!(moved[0].id, favorite.id);
    assert_eq!(moved[0].group_id, group.id);

    favorites_store::delete_favorite(&pool, favorite.id)
        .await
        .unwrap();
    let favorites = favorites_store::list_favorites(&pool).await.unwrap();

    assert!(favorites.is_empty());
}

#[tokio::test]
async fn update_favorite_snapshot_errors_for_missing_favorite() {
    let pool = memory_pool().await;
    let snapshot = sample_details().snapshot;

    let error = favorites_store::update_favorite_snapshot(&pool, "missing".to_string(), &snapshot)
        .await
        .expect_err("missing favorite should fail");

    assert!(matches!(error, AppError::Unexpected(_)));
}

#[tokio::test]
async fn connect_to_server_writes_history_when_snapshot_is_supplied() {
    let pool = memory_pool().await;
    let snapshot = sample_snapshot("10.0.0.1:27015", "Alpha Safe Room");

    connect_to_server_with_launcher(&pool, &snapshot.address, Some(&snapshot), |_| Ok(()))
        .await
        .unwrap();
    let history = history_store::list_history(&pool).await.unwrap();

    assert_eq!(history.len(), 1);
    assert_eq!(history[0].address, snapshot.address);
    assert_eq!(history[0].server_name, snapshot.name);
}

#[tokio::test]
async fn connect_to_server_skips_history_when_snapshot_is_absent() {
    let pool = memory_pool().await;

    connect_to_server_with_launcher(&pool, "10.0.0.1:27015", None, |_| Ok(()))
        .await
        .unwrap();
    let history = history_store::list_history(&pool).await.unwrap();

    assert!(history.is_empty());
}

#[tokio::test]
async fn connect_to_server_does_not_write_history_when_launcher_fails() {
    let pool = memory_pool().await;
    let snapshot = sample_snapshot("10.0.0.1:27015", "Alpha Safe Room");

    let result = connect_to_server_with_launcher(&pool, &snapshot.address, Some(&snapshot), |_| {
        Err(AppError::LaunchFailed("launcher unavailable".to_string()))
    })
    .await;
    let history = history_store::list_history(&pool).await.unwrap();

    assert!(matches!(result, Err(AppError::LaunchFailed(_))));
    assert!(history.is_empty());
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DetailCall {
    server_id: String,
    fallback_address: Option<String>,
    fallback_name: Option<String>,
}

struct FakeUpstreamClient {
    query_result: ServerQueryResult,
    details_by_server_id: HashMap<String, ServerDetails>,
    query_calls: Mutex<Vec<ServerQueryParams>>,
    detail_calls: Mutex<Vec<DetailCall>>,
}

impl FakeUpstreamClient {
    fn with_single_detail(query_result: ServerQueryResult, details: ServerDetails) -> Self {
        let detail_server_id = details
            .snapshot
            .server_id
            .clone()
            .expect("test details should include a server id");
        let mut details_by_server_id = HashMap::new();
        details_by_server_id.insert(detail_server_id, details);

        Self {
            query_result,
            details_by_server_id,
            query_calls: Mutex::new(Vec::new()),
            detail_calls: Mutex::new(Vec::new()),
        }
    }

    fn take_query_calls(&self) -> Vec<ServerQueryParams> {
        self.query_calls.lock().unwrap().clone()
    }

    fn take_detail_calls(&self) -> Vec<DetailCall> {
        self.detail_calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl UpstreamServerClient for FakeUpstreamClient {
    async fn query_servers(&self, params: &ServerQueryParams) -> AppResult<ServerQueryResult> {
        self.query_calls.lock().unwrap().push(params.clone());
        Ok(self.query_result.clone())
    }

    async fn get_server_details(
        &self,
        server_id: &str,
        fallback_address: Option<&str>,
        fallback_name: Option<&str>,
    ) -> AppResult<ServerDetails> {
        self.detail_calls.lock().unwrap().push(DetailCall {
            server_id: server_id.to_string(),
            fallback_address: fallback_address.map(str::to_string),
            fallback_name: fallback_name.map(str::to_string),
        });

        self.details_by_server_id
            .get(server_id)
            .cloned()
            .ok_or_else(|| {
                AppError::Unexpected(format!("unexpected detail request '{}'", server_id))
            })
    }
}

fn sample_query_result() -> ServerQueryResult {
    sample_query_result_with_server_id("103.28.54.212:27035", "server854")
}

fn sample_query_result_with_server_id(address: &str, server_id: &str) -> ServerQueryResult {
    ServerQueryResult {
        possibly_truncated: false,
        items: vec![sample_snapshot_with_server_id(
            address,
            "Valve Left4Dead 2 Hong Kong Server",
            server_id,
        )],
        page: 1,
        page_size: 50,
        total: 247,
        refreshed_at: Some(
            Utc.with_ymd_and_hms(2026, 5, 24, 8, 0, 0)
                .single()
                .expect("test timestamp should be valid"),
        ),
    }
}

fn sample_unsorted_query_result() -> ServerQueryResult {
    ServerQueryResult {
        possibly_truncated: false,
        items: vec![
            sample_snapshot_with_players("10.0.0.1:27015", "Middle", 4),
            sample_snapshot_with_players("10.0.0.2:27015", "Low", 1),
            sample_snapshot_with_players("10.0.0.3:27015", "High", 9),
        ],
        page: 1,
        page_size: 50,
        total: 3,
        refreshed_at: Some(
            Utc.with_ymd_and_hms(2026, 5, 24, 8, 0, 0)
                .single()
                .expect("test timestamp should be valid"),
        ),
    }
}

fn sample_details() -> ServerDetails {
    sample_details_with_server_id("103.28.54.212:27035", "server854")
}

fn sample_details_with_server_id(address: &str, server_id: &str) -> ServerDetails {
    ServerDetails {
        snapshot: sample_snapshot_with_server_id(
            address,
            "Valve Left4Dead 2 Hong Kong Server",
            server_id,
        ),
        players: vec![ServerPlayer {
            name: "Alice".to_string(),
            score: 15,
            duration_sec: 1524.47,
            duration_formatted: "25分钟".to_string(),
        }],
    }
}

fn sample_snapshot(address: &str, name: &str) -> ServerSnapshot {
    sample_snapshot_with_server_id(address, name, "server854")
}

fn sample_snapshot_with_server_id(address: &str, name: &str, server_id: &str) -> ServerSnapshot {
    sample_snapshot_with_players_and_server_id(address, name, 3, server_id)
}

fn sample_snapshot_with_players(address: &str, name: &str, players: u32) -> ServerSnapshot {
    sample_snapshot_with_players_and_server_id(address, name, players, "server854")
}

fn sample_snapshot_with_players_and_server_id(
    address: &str,
    name: &str,
    players: u32,
    server_id: &str,
) -> ServerSnapshot {
    let (ip, port) = address
        .split_once(':')
        .expect("test address should include port");
    let last_seen_at = Utc
        .with_ymd_and_hms(2026, 5, 23, 8, 0, 0)
        .single()
        .expect("test timestamp should be valid")
        + ChronoDuration::minutes(5);

    ServerSnapshot::try_new(ServerSnapshotInput {
        server_id: Some(server_id.to_string()),
        address: address.to_string(),
        ip: ip.to_string(),
        port: port.parse().expect("test port should be valid"),
        name: name.to_string(),
        map: "c12m4_barn".to_string(),
        mode_tags: vec!["coop".to_string(), "secure".to_string()],
        game_description: Some("Left 4 Dead 2".to_string()),
        server_type: Some("Dedicated".to_string()),
        environment: Some("Linux".to_string()),
        version: Some("2.2.4.3".to_string()),
        players,
        max_players: 16,
        bots: 0,
        ping_ms: Some(793),
        vac_secured: true,
        last_seen_at,
        last_query_error: None,
    })
    .expect("test snapshot should be valid")
}

#[tokio::test]
async fn key_input_is_temporary_until_save_and_retry_reports_real_state() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.sqlite");
    let db = crate::create_pool_at_path(&path).await.unwrap();
    let hub = Hub::isolated(db.clone(), vec![]).await.unwrap();
    let draft = AppSettings {
        server_list_source: ServerListSource::Steam,
        ..Default::default()
    };
    let first = "A".repeat(32);
    let second = "B".repeat(32);
    assert!(matches!(
        hub.test_steam(&draft, None).await,
        Err(AppError::SteamKeyMissing)
    ));
    hub.test_steam(&draft, Some(first.clone())).await.unwrap();
    assert!(!hub.has_key().await.unwrap());
    assert!(
        hub.update_settings(|s| *s = draft.clone(), Some("   ".into()))
            .await
            .is_err()
    );
    hub.update_settings(|s| *s = draft.clone(), Some(first.clone()))
        .await
        .unwrap();
    assert_eq!(hub.keys.resolve(Some("  ".into())).await.unwrap(), first);
    hub.test_steam(&draft, Some(second.clone())).await.unwrap();
    assert_eq!(hub.keys.resolve(None).await.unwrap(), first);
    sqlx::query("CREATE TRIGGER fail BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT, 'interrupted'); END").execute(&db).await.unwrap();
    let err = hub
        .update_settings(|s| s.http_timeout_ms = 2500, Some(second.clone()))
        .await
        .unwrap_err();
    assert!(matches!(err, AppError::KeySavedSettingsFailed));
    assert!(!err.to_string().contains(&second));
    assert_eq!(hub.keys.resolve(None).await.unwrap(), second);
    assert_eq!(hub.settings().await.unwrap(), draft);
    sqlx::query("DROP TRIGGER fail").execute(&db).await.unwrap();
    hub.update_settings(|s| s.http_timeout_ms = 2500, None)
        .await
        .unwrap();
    assert_eq!(hub.settings().await.unwrap().http_timeout_ms, 2500);
    let json = serde_json::to_string(&import_export::export_data(&db).await.unwrap()).unwrap();
    assert!(!json.contains(&first) && !json.contains(&second));
    db.close().await;
    let bytes = std::fs::read(path).unwrap();
    for key in [first, second] {
        assert!(!bytes.windows(key.len()).any(|w| w == key.as_bytes()));
    }
}

#[tokio::test]
async fn quick_theme_and_browser_edits_do_not_replace_other_changes() {
    let hub = Hub::isolated(memory_pool().await, vec![]).await.unwrap();
    let (theme, browser) = tokio::join!(
        hub.update_settings(|s| s.theme = ThemePreference::Light, None),
        hub.update_settings(|s| s.server_browser.page_size = 100, None)
    );
    theme.unwrap();
    browser.unwrap();
    let settings = hub.settings().await.unwrap();
    assert_eq!(settings.server_browser.page_size, 100);
    assert_eq!(settings.theme, ThemePreference::Light);
}

#[tokio::test]
async fn concurrent_stale_requests_share_one_nonce_fetch_and_retry_only_once() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let gets = Arc::new(AtomicUsize::new(0));
    let posts = Arc::new(AtomicUsize::new(0));
    let gate = Arc::new(tokio::sync::Barrier::new(2));
    let service = tokio::spawn({
        let (gets, posts) = (gets.clone(), posts.clone());
        async move {
            let mut handlers = tokio::task::JoinSet::new();
            for _ in 0..5 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let (gets, posts, gate) = (gets.clone(), posts.clone(), gate.clone());
                handlers.spawn(async move {
                    let mut bytes=Vec::new();
                    let mut buf=[0;4096];
                    loop {
                        let count=stream.read(&mut buf).await.unwrap();
                        assert_ne!(count,0);
                        bytes.extend_from_slice(&buf[..count]);
                        let text=String::from_utf8_lossy(&bytes);
                        if let Some((headers,body))=text.split_once("\r\n\r\n"){
                            let len=headers.to_ascii_lowercase().lines().find_map(|line|line.strip_prefix("content-length: ").and_then(|s| s.parse::<usize>().ok())).unwrap_or_default();
                            if body.len()>=len {break}
                        }
                    }
                    let request=String::from_utf8(bytes).unwrap();
                    let reply=if request.starts_with("GET /public ") {
                        gets.fetch_add(1,Ordering::SeqCst);
                        "formData.append('action', 'l4d2_get_public_servers_page'); formData.append('nonce', '01234fedcb')"
                    } else {
                        assert!(request.starts_with("POST /query "));
                        let n=posts.fetch_add(1,Ordering::SeqCst);
                        if n<2 {assert!(request.contains("ab01234567"));gate.wait().await;}
                        else {assert!(request.contains("01234fedcb"));}
                        r#"{"success":false,"data":{"message":"安全验证失败"}}"#
                    };
                    stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",reply.len()).as_bytes()).await.unwrap();
                });
            }
            while let Some(result) = handlers.join_next().await {
                result.unwrap();
            }
        }
    });
    let pool = memory_pool().await;
    let mut settings = AppSettings::default();
    settings.http_proxy.mode = crate::models::HttpProxyMode::None;
    settings_store::save_settings(&pool, &settings)
        .await
        .unwrap();
    let hub = Hub::load(pool, Credentials::isolated(), None, None)
        .await
        .unwrap();
    hub.config
        .replace(UpstreamApiConfig {
            nonce: "ab01234567".into(),
            public_servers_url: format!("{url}/public"),
            post_url: format!("{url}/query"),
            ..Default::default()
        })
        .await;
    let params = ServerQueryParams {
        page: 1,
        page_size: 50,
        filters: ServerFilters::default(),
        sort: ServerSort::None,
        addresses: None,
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let (a, b) = tokio::join!(hub.query(params.clone(), false), hub.query(params, false));
        assert!(matches!(a, Err(AppError::StaleUpstreamNonce(_))), "{a:?}");
        assert!(matches!(b, Err(AppError::StaleUpstreamNonce(_))), "{b:?}");
        service.await.unwrap();
    })
    .await
    .unwrap();
    assert_eq!(gets.load(Ordering::SeqCst), 1);
    assert_eq!(posts.load(Ordering::SeqCst), 4);
    assert_eq!(
        crate::upstream_config_store::get_cached_nonce(hub.pool())
            .await
            .unwrap()
            .as_deref(),
        Some("01234fedcb")
    );
}

#[tokio::test]
async fn steam_startup_with_no_key_never_attempts_a_third_party_request() {
    let pool = memory_pool().await;
    settings_store::save_settings(
        &pool,
        &AppSettings {
            server_list_source: ServerListSource::Steam,
            server_details_query_mode: crate::models::ServerDetailsQueryMode::Http,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    let hub = Hub::load(pool, Credentials::isolated(), None, None)
        .await
        .unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    hub.config
        .replace(UpstreamApiConfig {
            post_url: url.clone(),
            public_servers_url: url,
            ..Default::default()
        })
        .await;
    hub.refresh_nonce().await;
    let error = hub
        .query(
            ServerQueryParams {
                page: 1,
                page_size: 50,
                filters: Default::default(),
                sort: ServerSort::None,
                addresses: None,
            },
            false,
        )
        .await
        .unwrap_err();
    assert!(matches!(error, AppError::SteamKeyMissing));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), listener.accept())
            .await
            .is_err()
    );
    hub.update_settings(
        |s| s.server_list_source = ServerListSource::ThirdParty,
        None,
    )
    .await
    .unwrap();
    assert!(!hub.settings().await.unwrap().use_a2s());
}

use crate::models::{HttpProxyMode, SavedServerSnapshotQueryParams, ServerDetailsQueryMode};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

async fn saved_http_hub() -> (Hub, TcpListener) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let hub = Hub::load(memory_pool().await, Credentials::isolated(), None, None)
        .await
        .unwrap();
    hub.update_settings(
        |s| {
            s.http_proxy.mode = HttpProxyMode::None;
            s.server_details_query_mode = ServerDetailsQueryMode::Http;
            s.http_timeout_ms = 2000;
            s.a2s_timeout_ms = 2000;
        },
        None,
    )
    .await
    .unwrap();
    hub.config
        .replace(UpstreamApiConfig {
            post_url: format!("{url}/query"),
            public_servers_url: format!("{url}/public"),
            nonce: "ab01234567".into(),
            ..Default::default()
        })
        .await;
    (hub, listener)
}

async fn accept_saved_request(listener: &TcpListener) -> (TcpStream, String) {
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(5), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let mut buf = [0u8; 16384];
    let mut count = 0;
    loop {
        let n = stream.read(&mut buf[count..]).await.unwrap();
        assert!(n > 0);
        count += n;
        let request = String::from_utf8_lossy(&buf[..count]);
        let Some((headers, body)) = request.split_once("\r\n\r\n") else {
            continue;
        };
        let length = headers
            .to_ascii_lowercase()
            .lines()
            .find_map(|line| {
                line.strip_prefix("content-length: ")
                    .and_then(|n| n.parse::<usize>().ok())
            })
            .unwrap();
        if body.len() >= length {
            assert!(headers.starts_with("POST /query "));
            return (stream, body.to_string());
        }
    }
}

async fn respond(mut stream: TcpStream, status: u16, reply: String) {
    stream
        .write_all(
            format!(
                "HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{reply}",
                reply.len()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
}

fn http_item(address: &str) -> serde_json::Value {
    serde_json::json!({
        "online":true,"name":"Loopback","map":"c12m4_barn","players":{"online":3,"max":4},
        "ping":14,"game_desc":"Left 4 Dead 2","keywords":"coop","version":"2.2.4.3",
        "server_type":"Dedicated","environment":"Linux","vac":1,"bots":0,"addr":address,"playerList":[]
    })
}

fn http_detail(address: &str, name: &str) -> String {
    let mut item = http_item(address);
    item["name"] = name.into();
    serde_json::json!({
        "success":true, "data":{"addr":address, "basic_info":item,
            "map":"c12m4_barn","name":name,"online":true,"players":[]}
    })
    .to_string()
}

fn http_page(address: &str, page: usize, total: usize) -> String {
    serde_json::json!({
        "success":true, "data":{
            "servers":{"id":address},"items":{"id":http_item(address)},
            "pagination":{"enabled":true,"pageSize":1,"totalCount":total,"totalOnline":total,"totalPages":total,"currentPage":page}
        }
    }).to_string()
}

fn request_for_ports(ports: impl IntoIterator<Item = u16>) -> SavedServerSnapshotQueryParams {
    SavedServerSnapshotQueryParams {
        targets: ports
            .into_iter()
            .map(|port| {
                let address = format!("127.0.0.1:{port}");
                SavedServerSnapshotQueryTarget {
                    fallback_snapshot: Some(sample_snapshot(&address, "Keep me")),
                    address,
                    server_id: None,
                    fallback_name: None,
                }
            })
            .collect(),
        page: 1,
        page_size: 100,
        request_id: None,
    }
}

#[tokio::test]
async fn saved_http_refresh_fetches_capped_pages_once_and_keeps_missing_addresses() {
    let (hub, listener) = saved_http_hub().await;
    let service = tokio::spawn(async move {
        for page in 1..=2 {
            let (stream, body) = accept_saved_request(&listener).await;
            assert!(body.contains(&format!("name=\"page\"\r\n\r\n{page}\r\n")));
            assert_eq!(body.matches("127.0.0.1:27015").count(), 1);
            let address = format!("127.0.0.1:{}", 27014 + page);
            respond(stream, 200, http_page(&address, page, 2)).await;
        }
    });
    let mut request = request_for_ports([27015, 27016, 27015, 27017]);
    request.page = 2;
    request.page_size = 1;
    request.request_id = Some("batch".into());
    let events = Arc::new(Mutex::new(vec![]));
    let collect = events.clone();
    let rows = tokio::time::timeout(
        Duration::from_secs(5),
        hub.query_saved(
            request,
            Some(Arc::new(move |event| collect.lock().unwrap().push(event))),
        ),
    )
    .await
    .unwrap()
    .unwrap();
    service.await.unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].name, "Loopback");
    assert_eq!(rows[1].name, "Loopback");
    assert_eq!(rows[2].name, "Keep me");
    assert!(rows[2].last_query_error.is_some());
    let events = events.lock().unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(events[2].completed, 3);
    assert_eq!(events[2].request_id, "batch");
}

#[tokio::test]
async fn saved_http_page_failure_preserves_hits_and_the_transport_error() {
    for timeout in [false, true] {
        let (hub, listener) = saved_http_hub().await;
        if timeout {
            hub.update_settings(|s| s.http_timeout_ms = 500, None)
                .await
                .unwrap();
        }
        let service = async {
            let (first, _) = accept_saved_request(&listener).await;
            respond(first, 200, http_page("127.0.0.1:27015", 1, 2)).await;
            let (second, body) = accept_saved_request(&listener).await;
            assert!(body.contains("name=\"page\"\r\n\r\n2\r\n"));
            if timeout {
                // join! keeps the connection open until the client's deadline.
                Some(second)
            } else {
                respond(second, 500, String::new()).await;
                None
            }
        };
        let (result, _socket) = tokio::join!(
            hub.query_saved_with_status(request_for_ports(27015..=27017), None),
            service
        );
        let batch = result.unwrap();
        assert_eq!(batch.snapshots[0].name, "Loopback");
        assert!(batch.snapshots[0].last_query_error.is_none());
        assert_eq!(batch.incomplete.len(), 2);
        for row in &batch.snapshots[1..] {
            assert_eq!(row.name, "Keep me");
            assert!(batch.incomplete.contains(&row.address));
            let message = row.last_query_error.as_deref().unwrap();
            assert!(
                message.contains(if timeout { "timeout" } else { "HTTP 500" }),
                "{message}"
            );
            assert!(!message.contains("missing"));
        }
    }
}

#[tokio::test]
async fn saved_http_chunk_failure_is_distinct_from_confirmed_absence() {
    let (hub, listener) = saved_http_hub().await;
    let service = async {
        let (first, body) = accept_saved_request(&listener).await;
        assert!(!body.contains("127.0.0.1:27115"));
        respond(first, 200, http_page("127.0.0.1:27015", 1, 1)).await;
        let (second, body) = accept_saved_request(&listener).await;
        assert!(body.contains("127.0.0.1:27115"));
        respond(second, 500, String::new()).await;
    };
    let (result, ()) = tokio::join!(
        hub.query_saved_with_status(request_for_ports(27015..=27115), None),
        service
    );
    let batch = result.unwrap();
    assert_eq!(batch.snapshots.len(), 101);
    assert_eq!(batch.snapshots[0].name, "Loopback");
    for row in &batch.snapshots[1..100] {
        assert!(
            row.last_query_error
                .as_ref()
                .unwrap()
                .contains("Address missing")
        );
    }
    assert_eq!(batch.incomplete.len(), 1);
    assert!(batch.incomplete.contains("127.0.0.1:27115"));
    assert!(
        batch.snapshots[100]
            .last_query_error
            .as_ref()
            .unwrap()
            .contains("HTTP 500")
    );
}

#[tokio::test]
async fn saved_http_all_failed_or_source_changed_returns_error() {
    let (hub, listener) = saved_http_hub().await;
    let (result, ()) = tokio::join!(hub.query_saved(request_for_ports([27015]), None), async {
        let (stream, _) = accept_saved_request(&listener).await;
        respond(stream, 500, String::new()).await;
    });
    assert!(result.unwrap_err().to_string().contains("HTTP 500"));
    let (result, _socket) = tokio::join!(
        hub.query_saved(request_for_ports([27015, 27016]), None),
        async {
            let (first, _) = accept_saved_request(&listener).await;
            respond(first, 200, http_page("127.0.0.1:27015", 1, 2)).await;
            let (second, _) = accept_saved_request(&listener).await;
            hub.update_settings(
                |s| s.server_list_source = ServerListSource::Steam,
                Some("a".repeat(32)),
            )
            .await
            .unwrap();
            second
        }
    );
    assert!(result.unwrap_err().to_string().contains("source changed"));
}

async fn save_in_both_lists(hub: &Hub, row: &ServerSnapshot) -> BackupPayload {
    let input = FavoriteInput {
        address: row.address.clone(),
        server_id: row.server_id.clone(),
        group_id: "default".into(),
        custom_name: None,
        notes: String::new(),
        tags: vec![],
    };
    favorites_store::add_favorite_with_snapshot(hub.pool(), input, Some(row))
        .await
        .unwrap();
    history_store::add_history(hub.pool(), row).await.unwrap();
    import_export::export_data(hub.pool()).await.unwrap()
}

#[tokio::test]
async fn empty_http_names_keep_the_last_server_name_for_favorites_and_details() {
    let (hub, listener) = saved_http_hub().await;
    let row = sample_snapshot("127.0.0.1:27015", "Last known name");
    let mut data = save_in_both_lists(&hub, &row).await;
    data.favorites[0].custom_name = Some("Local alias".into());
    let target = SavedServerSnapshotQueryTarget::from(&data.favorites[0]);
    let server = async {
        for _ in 0..2 {
            let (stream, _) = accept_saved_request(&listener).await;
            let page = http_page(&row.address, 1, 1).replace("Loopback", "  ");
            respond(stream, 200, page).await;
        }
        let (stream, _) = accept_saved_request(&listener).await;
        respond(stream, 200, http_detail(&row.address, "")).await;
    };
    let refresh = async {
        let mut request = request_for_ports([row.port]);
        request.targets[0] = target.clone();
        let rows = hub.query_saved(request, None).await.unwrap();
        assert_eq!(rows[0].name, row.name);
        assert_eq!(hub.details(&target).await.unwrap().snapshot.name, row.name);
    };
    tokio::join!(server, refresh);
}

#[tokio::test]
async fn saved_query_port_survives_http_detail_batch_and_a2s_switch() {
    use std::num::NonZeroU16;
    use tokio::net::UdpSocket;
    let (hub, listener) = saved_http_hub().await;
    let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let query_port = NonZeroU16::new(server.local_addr().unwrap().port());
    let game = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let game_port = game.local_addr().unwrap().port();
    let address = game.local_addr().unwrap().to_string();
    let mut row = sample_snapshot(&address, "Saved");
    row.query_port = query_port;
    let saved = save_in_both_lists(&hub, &row).await;
    let favorite = &saved.favorites[0];
    let history = &saved.history[0];
    let http = async {
        for _ in 0..2 {
            let (stream, body) = accept_saved_request(&listener).await;
            assert_eq!(body.matches(&address).count(), 1);
            respond(stream, 200, http_page(&address, 1, 1)).await;
        }
        let (stream, body) = accept_saved_request(&listener).await;
        assert!(body.contains("get_server_details"));
        respond(stream, 200, http_detail(&address, "Loopback")).await;
    };
    let refresh = async {
        let mut request = request_for_ports([game_port, game_port, game_port]);
        request.targets[0].fallback_snapshot = None;
        request.targets[1].fallback_snapshot =
            Some(sample_snapshot("127.0.0.1:1", "Wrong address"));
        request.targets.push(favorite.into());
        let token = hub.begin_refresh();
        let rows = hub.query_saved(request, None).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].query_port, query_port);
        assert_eq!(
            hub.save_snapshots(token, SavedList::Favorites, &[favorite.into()], &rows)
                .await
                .unwrap(),
            1
        );
        let token = hub.begin_refresh();
        let details = hub.details(&history.into()).await.unwrap();
        assert_eq!(details.snapshot.query_port, query_port);
        assert_eq!(
            hub.save_snapshots(
                token,
                SavedList::History,
                &[history.into()],
                &[details.snapshot]
            )
            .await
            .unwrap(),
            1
        );
    };
    tokio::join!(http, refresh);
    let data = import_export::export_data(hub.pool()).await.unwrap();
    let mut no_port = data.history[0].last_snapshot.clone().unwrap();
    no_port.query_port = None;
    let reconnected = history_store::add_history(hub.pool(), &no_port)
        .await
        .unwrap();
    assert_eq!(
        reconnected.last_snapshot.as_ref().unwrap().query_port,
        query_port
    );
    hub.update_settings(
        |s| s.server_details_query_mode = ServerDetailsQueryMode::A2sUdp,
        None,
    )
    .await
    .unwrap();
    let responder = async {
        for _ in 0..2 {
            let mut buf = [0; 256];
            let (_, peer) =
                tokio::time::timeout(Duration::from_secs(3), server.recv_from(&mut buf))
                    .await
                    .unwrap()
                    .unwrap();
            assert_eq!(buf[4], 0x54);
            let mut info = vec![255, 255, 255, 255, 0x49, 17];
            info.extend_from_slice(b"UDP\0map\0folder\0game\0");
            info.extend_from_slice(&550u16.to_le_bytes());
            info.extend_from_slice(&[1, 4, 0, b'd', b'l', 0, 1, b'1', 0]);
            server.send_to(&info, peer).await.unwrap();
        }
    };
    let queries = async {
        for target in [
            SavedServerSnapshotQueryTarget::from(&data.favorites[0]),
            (&data.history[0]).into(),
        ] {
            assert_eq!(target.matching_snapshot().unwrap().name, "Loopback");
            assert_eq!(target.matching_snapshot().unwrap().query_port, query_port);
            let request = SavedServerSnapshotQueryParams {
                targets: vec![target],
                page: 1,
                page_size: 10,
                request_id: None,
            };
            let rows = hub.query_saved(request, None).await.unwrap();
            assert_eq!(rows[0].address, address);
            assert_eq!(rows[0].query_port, query_port);
            assert_eq!(rows[0].name, "UDP");
            assert!(rows[0].last_query_error.is_none());
        }
    };
    tokio::join!(queries, responder);
    assert!(game.try_recv_from(&mut [0; 256]).is_err());
}

#[tokio::test]
async fn late_http_detail_cannot_overwrite_a_newer_batch_for_either_list() {
    let (hub, listener) = saved_http_hub().await;
    let row = sample_snapshot("127.0.0.1:27015", "Saved");
    let data = save_in_both_lists(&hub, &row).await;
    let target = SavedServerSnapshotQueryTarget::from(&data.favorites[0]);
    let records = [
        (SavedList::Favorites, SavedRecord::from(&data.favorites[0])),
        (SavedList::History, SavedRecord::from(&data.history[0])),
    ];
    let (started, pending) = tokio::sync::oneshot::channel();
    let (committed, release) = tokio::sync::oneshot::channel();
    let server = async {
        let (lookup, _) = accept_saved_request(&listener).await;
        respond(lookup, 200, http_page(&target.address, 1, 1)).await;
        let (detail, body) = accept_saved_request(&listener).await;
        assert!(body.contains("get_server_details"));
        started.send(()).unwrap();
        let (batch, _) = accept_saved_request(&listener).await;
        respond(batch, 200, http_page(&target.address, 1, 1)).await;
        release.await.unwrap();
        respond(detail, 200, http_detail(&target.address, "Late")).await;
    };
    let detail = async {
        let token = hub.begin_refresh();
        let rows = [hub.details(&target).await.unwrap().snapshot];
        assert_eq!(rows[0].name, "Late");
        for (list, record) in &records {
            assert_eq!(
                hub.save_snapshots(token, *list, std::slice::from_ref(record), &rows)
                    .await
                    .unwrap(),
                0
            );
        }
    };
    let batch = async {
        pending.await.unwrap();
        let token = hub.begin_refresh();
        let rows = hub
            .query_saved(request_for_ports([27015]), None)
            .await
            .unwrap();
        for (list, record) in &records {
            assert_eq!(
                hub.save_snapshots(token, *list, std::slice::from_ref(record), &rows)
                    .await
                    .unwrap(),
                1
            );
        }
        committed.send(()).unwrap();
    };
    tokio::join!(server, detail, batch);
    let latest = import_export::export_data(hub.pool()).await.unwrap();
    assert_eq!(
        latest.favorites[0].last_snapshot.as_ref().unwrap().name,
        "Loopback"
    );
    assert_eq!(latest.history[0].server_name, "Loopback");
}
