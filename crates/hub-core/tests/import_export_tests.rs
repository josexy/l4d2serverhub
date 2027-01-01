mod common;

use chrono::Utc;
use common::{default_group, favorite, history_record, valid_snapshot};
use hub_core::errors::AppError;
use hub_core::import_export::{BackupPayload, export_data, import_data, parse_backup};
use hub_core::models::{
    AppSettings, Favorite, FavoriteGroup, FavoriteInput, HttpProxyMode, LogLevel,
    ServerDetailsDisplayMode, ServerListSource, ServerSnapshot,
};

async fn memory_pool() -> sqlx::SqlitePool {
    hub_core::create_pool("sqlite::memory:").await.unwrap()
}

async fn seed_existing_data(pool: &sqlx::SqlitePool) -> (FavoriteGroup, Favorite) {
    let mut existing_settings = AppSettings::default();
    existing_settings.server_browser.page_size = 25;
    hub_core::settings_store::save_settings(pool, &existing_settings)
        .await
        .unwrap();

    let existing_group = hub_core::favorites_store::create_group(pool, "Existing".to_string())
        .await
        .unwrap();
    let existing_favorite = hub_core::favorites_store::add_favorite(
        pool,
        FavoriteInput {
            address: "127.0.0.1:27016".to_string(),
            server_id: None,
            group_id: existing_group.id.clone(),
            notes: "Keep me".to_string(),
            tags: Vec::new(),
        },
    )
    .await
    .unwrap();

    (existing_group, existing_favorite)
}

async fn assert_existing_data_unchanged(
    pool: &sqlx::SqlitePool,
    existing_group: &FavoriteGroup,
    existing_favorite: &Favorite,
) {
    let settings = hub_core::settings_store::get_settings(pool).await.unwrap();
    assert_eq!(settings.server_browser.page_size, 25);

    let groups = hub_core::favorites_store::list_groups(pool).await.unwrap();
    assert!(groups.iter().any(|group| group.id == existing_group.id));

    let favorites = hub_core::favorites_store::list_favorites(pool)
        .await
        .unwrap();
    assert_eq!(favorites.len(), 1);
    assert_eq!(favorites[0].id, existing_favorite.id);
}

#[tokio::test]
async fn import_legacy_v1_settings_preserves_preferences_and_exports_current_names() {
    let pool = memory_pool().await;
    let mut backup = serde_json::to_value(export_data(&pool).await.unwrap()).unwrap();
    for (json, display) in common::legacy_settings()
        .into_iter()
        .zip(["sidePanel", "window"])
    {
        backup["settings"] = json;
        let payload = parse_backup(&backup.to_string()).unwrap();
        import_data(&pool, payload).await.unwrap();
        let saved = serde_json::to_value(export_data(&pool).await.unwrap()).unwrap();
        let settings = &saved["settings"];
        assert_eq!(settings["serverListSource"], "thirdParty");
        assert_eq!(settings["steamCacheSeconds"], 60);
        assert_eq!(settings["serverDetailsDisplayMode"], display);
        assert_eq!(settings["httpTimeoutMs"], 4500);
        assert!(settings.get("queryTimeoutMs").is_none());
        assert_eq!(
            settings["serverBrowser"],
            backup["settings"]["serverBrowser"]
        );
    }
}

#[tokio::test]
async fn legacy_settings_still_require_complete_unambiguous_valid_fields() {
    let mut backup =
        serde_json::to_value(export_data(&memory_pool().await).await.unwrap()).unwrap();
    let [v100, v105] = common::legacy_settings();
    for (key, value) in [
        ("httpTimeoutMs", 4500.into()),
        ("httpTimeoutMs", 5000.into()),
        ("steamApiKey", "secret".into()),
        ("serverListSource", "thirdParty".into()),
        ("steamCacheSeconds", 60.into()),
        ("serverDetailsDisplayMode", serde_json::Value::Null),
        ("logging", serde_json::json!({"enabled": true})),
        ("a2sTimeoutMs", 0.into()),
    ] {
        backup["settings"] = v100.clone();
        backup["settings"][key] = value;
        assert!(parse_backup(&backup.to_string()).is_err(), "{key}");
    }
    backup["settings"] = v105;
    backup["settings"]["serverListSource"] = serde_json::Value::Null;
    assert!(parse_backup(&backup.to_string()).is_err());
}

#[tokio::test]
async fn proxy_credentials_are_rejected_without_echoing_or_replacing_data() {
    let pool = memory_pool().await;
    let (group, favorite) = seed_existing_data(&pool).await;
    let mut payload = export_data(&memory_pool().await).await.unwrap();
    for mode in [
        HttpProxyMode::Custom,
        HttpProxyMode::System,
        HttpProxyMode::None,
    ] {
        for url in [
            "http://private-user@localhost",
            "https://:private-pass@localhost",
            "http://private-user:private-pass@localhost:8080",
        ] {
            payload.settings.http_proxy.mode = mode;
            payload.settings.http_proxy.custom_url = url.into();
            let json = serde_json::to_string(&payload).unwrap();
            for message in [
                payload.settings.validate().unwrap_err(),
                hub_core::settings_store::save_settings(&pool, &payload.settings)
                    .await
                    .unwrap_err()
                    .to_string(),
                parse_backup(&json).unwrap_err().to_string(),
                import_data(&pool, payload.clone())
                    .await
                    .unwrap_err()
                    .to_string(),
            ] {
                assert!(!message.contains("private-") && !message.contains("localhost"));
            }
        }
    }
    assert_existing_data_unchanged(&pool, &group, &favorite).await;
}

#[tokio::test]
async fn steam_preferences_and_query_port_round_trip_without_credentials() {
    let source = memory_pool().await;
    let settings = AppSettings {
        server_list_source: ServerListSource::Steam,
        steam_cache_seconds: 180,
        ..Default::default()
    };
    hub_core::settings_store::save_settings(&source, &settings)
        .await
        .unwrap();
    let mut snapshot = valid_snapshot();
    snapshot.query_port = std::num::NonZeroU16::new(27020);
    let input = FavoriteInput {
        address: snapshot.address.clone(),
        server_id: None,
        group_id: "default".into(),
        notes: String::new(),
        tags: vec![],
    };
    let mut wrong = input.clone();
    wrong.address = "127.0.0.1:27016".into();
    assert!(
        hub_core::favorites_store::add_favorite_with_snapshot(&source, wrong, Some(&snapshot))
            .await
            .is_err()
    );
    hub_core::favorites_store::add_favorite_with_snapshot(&source, input, Some(&snapshot))
        .await
        .unwrap();
    let mut json = serde_json::to_value(export_data(&source).await.unwrap()).unwrap();
    assert!(json["settings"].get("steamApiKey").is_none());
    let target = memory_pool().await;
    let imported = import_data(&target, serde_json::from_value(json.clone()).unwrap())
        .await
        .unwrap();
    assert_eq!(
        imported.settings.server_list_source,
        ServerListSource::Steam
    );
    assert_eq!(imported.settings.steam_cache_seconds, 180);
    assert_eq!(
        imported.favorites[0]
            .last_snapshot
            .as_ref()
            .unwrap()
            .query_port,
        snapshot.query_port
    );
    json["settings"]["steamApiKey"] = "secret".into();
    assert!(serde_json::from_value::<BackupPayload>(json).is_err());
}

#[tokio::test]
async fn legacy_favorite_names_survive_edits_but_never_supply_query_names() {
    use hub_core::models::SavedServerSnapshotQueryTarget;
    let pool = memory_pool().await;
    let mut backup = export_data(&pool).await.unwrap();
    let mut old = favorite("legacy", "127.0.0.1:27015", "default");
    old.last_snapshot = None;
    backup.favorites.push(old);
    let data = import_data(&pool, backup).await.unwrap();
    let entry = &data.favorites[0];
    let target = SavedServerSnapshotQueryTarget::from(entry);
    assert!(target.fallback_name.is_none());
    hub_core::favorites_store::update_favorite(
        &pool,
        entry.id.clone(),
        FavoriteInput {
            address: entry.address.clone(),
            group_id: entry.group_id.clone(),
            server_id: None,
            notes: "New notes".into(),
            tags: vec![],
        },
    )
    .await
    .unwrap();
    let json = serde_json::to_value(export_data(&pool).await.unwrap()).unwrap();
    assert_eq!(json["favorites"][0]["customName"], "Imported favorite");
    assert_eq!(json["favorites"][0]["notes"], "New notes");
}

#[tokio::test]
async fn invalid_cache_duration_does_not_replace_data() {
    let pool = memory_pool().await;
    let (group, favorite) = seed_existing_data(&pool).await;
    let mut payload = export_data(&pool).await.unwrap();
    payload.settings.steam_cache_seconds = 0;
    payload.favorites.clear();
    assert!(import_data(&pool, payload).await.is_err());
    assert_existing_data_unchanged(&pool, &group, &favorite).await;
}

#[tokio::test]
async fn backup_payload_round_trips_between_databases() {
    let source = memory_pool().await;
    let target = memory_pool().await;

    let mut settings = AppSettings::default();
    settings.server_browser.page_size = 25;
    settings.server_details_display_mode = ServerDetailsDisplayMode::Window;
    hub_core::settings_store::save_settings(&source, &settings)
        .await
        .unwrap();

    let group = hub_core::favorites_store::create_group(&source, "Campaign Crew".to_string())
        .await
        .unwrap();
    let favorite_input = FavoriteInput {
        address: "127.0.0.1:27015".to_string(),
        server_id: Some("server-test".to_string()),
        group_id: group.id.clone(),
        notes: "Good config".to_string(),
        tags: vec!["coop".to_string(), "friends".to_string()],
    };
    let favorite = hub_core::favorites_store::add_favorite(&source, favorite_input)
        .await
        .unwrap();

    let history = hub_core::history_store::add_history(&source, &valid_snapshot())
        .await
        .unwrap();

    let exported = export_data(&source).await.unwrap();
    let exported_value = serde_json::to_value(&exported).unwrap();
    let exported_settings = exported_value["settings"]
        .as_object()
        .expect("settings should be an object");
    assert!(exported_settings.contains_key("httpProxy"));
    assert!(exported_settings.contains_key("logging"));
    assert!(exported_settings.contains_key("serverDetailsDisplayMode"));

    let imported = import_data(&target, serde_json::from_value(exported_value).unwrap())
        .await
        .unwrap();

    assert_eq!(imported.version, 1);
    assert_eq!(imported.settings.server_browser.page_size, 25);
    assert!(matches!(
        imported.settings.server_details_display_mode,
        ServerDetailsDisplayMode::Window
    ));
    assert!(matches!(
        imported.settings.http_proxy.mode,
        HttpProxyMode::System
    ));
    assert!(!imported.settings.logging.enabled);
    assert!(matches!(imported.settings.logging.level, LogLevel::Info));
    assert_eq!(imported.groups.len(), exported.groups.len());
    assert!(
        imported
            .groups
            .iter()
            .any(|imported_group| imported_group.id == group.id
                && imported_group.name == "Campaign Crew")
    );
    assert!(
        imported
            .groups
            .iter()
            .any(|imported_group| imported_group.id == "default")
    );

    let imported_favorites = hub_core::favorites_store::list_favorites(&target)
        .await
        .unwrap();
    assert_eq!(imported_favorites.len(), 1);
    assert_eq!(imported_favorites[0].id, favorite.id);
    assert_eq!(imported_favorites[0].address, favorite.address);
    assert_eq!(imported_favorites[0].server_id, favorite.server_id);
    assert_eq!(imported_favorites[0].group_id, group.id);
    assert_eq!(imported_favorites[0].tags, favorite.tags);

    let imported_history = hub_core::history_store::list_history(&target)
        .await
        .unwrap();
    assert_eq!(imported_history.len(), 1);
    assert_eq!(imported_history[0].id, history.id);
    assert_eq!(imported_history[0].address, history.address);
    assert_eq!(imported_history[0].server_id, history.server_id);
    assert_eq!(imported_history[0].server_name, history.server_name);
    assert_eq!(imported_history[0].connection_count, 1);
    assert_eq!(
        imported_history[0]
            .last_snapshot
            .as_ref()
            .map(|snapshot| snapshot.address.as_str()),
        Some(history.address.as_str())
    );

    let imported_settings = hub_core::settings_store::get_settings(&target)
        .await
        .unwrap();
    assert_eq!(imported_settings.server_browser.page_size, 25);
    assert!(matches!(
        imported_settings.http_proxy.mode,
        HttpProxyMode::System
    ));
}

#[tokio::test]
async fn import_rejects_duplicate_history_addresses_before_replacing_data() {
    let pool = memory_pool().await;
    let (group, favorite) = seed_existing_data(&pool).await;
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: Vec::new(),
        history: vec![history_record("first"), history_record("second")],
    };

    assert!(matches!(
        import_data(&pool, payload).await,
        Err(AppError::ImportInvalid(_))
    ));
    assert_existing_data_unchanged(&pool, &group, &favorite).await;
}

#[tokio::test]
async fn import_rejects_unsupported_version() {
    let pool = memory_pool().await;
    let payload = BackupPayload {
        version: 2,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: Vec::new(),
        history: Vec::new(),
    };

    let error = import_data(&pool, payload)
        .await
        .expect_err("unsupported backup version should fail");

    assert!(matches!(error, AppError::ImportInvalid(_)));
}

#[tokio::test]
async fn import_rejects_invalid_custom_proxy_before_replacing_data() {
    let pool = memory_pool().await;
    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;
    let mut settings = AppSettings::default();
    settings.http_proxy.mode = HttpProxyMode::Custom;
    settings.http_proxy.custom_url = "socks5://127.0.0.1:1080".to_string();

    let payload = BackupPayload {
        version: 1,
        settings,
        groups: vec![default_group()],
        favorites: Vec::new(),
        history: Vec::new(),
    };

    let result = import_data(&pool, payload).await;

    assert!(matches!(result, Err(AppError::InvalidSettings(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;
}

#[tokio::test]
async fn import_rejects_missing_group_before_replacing_data() {
    let pool = memory_pool().await;

    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;

    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: vec![favorite("bad-favorite", "127.0.0.1:27017", "missing-group")],
        history: vec![history_record("new-history")],
    };

    let result = import_data(&pool, payload).await;
    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;

    let history = hub_core::history_store::list_history(&pool).await.unwrap();
    assert!(history.is_empty());
}

#[tokio::test]
async fn import_rejects_invalid_favorite_address_before_replacing_data() {
    let pool = memory_pool().await;
    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;

    let mut bad_favorite = favorite("bad-address", "bad host:27015", "default");
    bad_favorite.last_snapshot = None;
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: vec![bad_favorite],
        history: Vec::new(),
    };

    let result = import_data(&pool, payload).await;

    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;
}

#[tokio::test]
async fn import_rejects_inconsistent_last_snapshot_before_replacing_data() {
    let pool = memory_pool().await;

    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;

    let now = Utc::now();
    let inconsistent_snapshot = ServerSnapshot {
        query_port: None,
        server_id: None,
        address: "10.0.0.1:27015".to_string(),
        ip: "127.0.0.1".to_string(),
        port: 27015,
        name: "Invalid Snapshot Server".to_string(),
        map: "c1m1_hotel".to_string(),
        mode_tags: vec!["coop".to_string()],
        game_description: None,
        server_type: None,
        environment: None,
        version: None,
        players: 4,
        max_players: 8,
        bots: 0,
        ping_ms: Some(42),
        vac_secured: true,
        last_seen_at: now,
        last_query_error: None,
    };

    let mut bad_favorite = favorite("bad-snapshot", "127.0.0.1:27017", "default");
    bad_favorite.last_snapshot = Some(inconsistent_snapshot);

    let result = import_data(
        &pool,
        BackupPayload {
            version: 1,
            settings: AppSettings::default(),
            groups: vec![default_group()],
            favorites: vec![bad_favorite],
            history: Vec::new(),
        },
    )
    .await;

    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;
}

#[tokio::test]
async fn import_rejects_inconsistent_history_snapshot_before_replacing_data() {
    let pool = memory_pool().await;

    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;

    let now = Utc::now();
    let inconsistent_snapshot = ServerSnapshot {
        query_port: None,
        server_id: Some("bad-history-server".to_string()),
        address: "10.0.0.1:27015".to_string(),
        ip: "127.0.0.1".to_string(),
        port: 27015,
        name: "Invalid History Snapshot".to_string(),
        map: "c1m1_hotel".to_string(),
        mode_tags: vec!["coop".to_string()],
        game_description: None,
        server_type: None,
        environment: None,
        version: None,
        players: 4,
        max_players: 8,
        bots: 0,
        ping_ms: Some(42),
        vac_secured: true,
        last_seen_at: now,
        last_query_error: None,
    };
    let mut bad_history = history_record("bad-history-snapshot");
    bad_history.last_snapshot = Some(inconsistent_snapshot);

    let result = import_data(
        &pool,
        BackupPayload {
            version: 1,
            settings: AppSettings::default(),
            groups: vec![default_group()],
            favorites: Vec::new(),
            history: vec![bad_history],
        },
    )
    .await;

    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;
}

#[tokio::test]
async fn import_rejects_duplicate_favorite_address_in_same_group_before_replacing_data() {
    let pool = memory_pool().await;
    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;

    let duplicate_address = "127.0.0.1:27017";
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: vec![
            favorite("first", duplicate_address, "default"),
            favorite("second", duplicate_address, "default"),
        ],
        history: Vec::new(),
    };

    let result = import_data(&pool, payload).await;

    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;
}

#[tokio::test]
async fn import_allows_duplicate_favorite_address_in_different_groups() {
    let pool = memory_pool().await;
    let duplicate_address = "127.0.0.1:27017";
    let other_group = FavoriteGroup {
        id: "other".to_string(),
        name: "Other".to_string(),
        created_at: Utc::now(),
        updated_at: Utc::now(),
    };
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group(), other_group.clone()],
        favorites: vec![
            favorite("first", duplicate_address, "default"),
            favorite("second", duplicate_address, &other_group.id),
        ],
        history: Vec::new(),
    };

    import_data(&pool, payload).await.unwrap();

    let favorites = hub_core::favorites_store::list_favorites(&pool)
        .await
        .unwrap();
    assert_eq!(favorites.len(), 2);
    assert!(favorites
        .iter()
        .any(|favorite| favorite.address == duplicate_address && favorite.group_id == "default"));
    assert!(favorites.iter().any(
        |favorite| favorite.address == duplicate_address && favorite.group_id == other_group.id
    ));
}

#[tokio::test]
async fn import_rejects_duplicate_group_id_or_name() {
    let pool = memory_pool().await;
    let now = Utc::now();

    let duplicate_id = import_data(
        &pool,
        BackupPayload {
            version: 1,
            settings: AppSettings::default(),
            groups: vec![
                default_group(),
                FavoriteGroup {
                    id: "default".to_string(),
                    name: "Other".to_string(),
                    created_at: now,
                    updated_at: now,
                },
            ],
            favorites: Vec::new(),
            history: Vec::new(),
        },
    )
    .await;
    assert!(matches!(duplicate_id, Err(AppError::ImportInvalid(_))));

    let duplicate_name = import_data(
        &pool,
        BackupPayload {
            version: 1,
            settings: AppSettings::default(),
            groups: vec![
                default_group(),
                FavoriteGroup {
                    id: "other".to_string(),
                    name: "Default".to_string(),
                    created_at: now,
                    updated_at: now,
                },
            ],
            favorites: Vec::new(),
            history: Vec::new(),
        },
    )
    .await;
    assert!(matches!(duplicate_name, Err(AppError::ImportInvalid(_))));
}

#[tokio::test]
async fn import_rejects_duplicate_history_id() {
    let pool = memory_pool().await;

    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: Vec::new(),
        history: vec![history_record("history"), history_record("history")],
    };

    let result = import_data(&pool, payload).await;

    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
}

#[tokio::test]
async fn import_rejects_payload_that_lacks_default_group() {
    let pool = memory_pool().await;
    let now = Utc::now();
    let (existing_group, existing_favorite) = seed_existing_data(&pool).await;
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![FavoriteGroup {
            id: "custom".to_string(),
            name: "Default".to_string(),
            created_at: now,
            updated_at: now,
        }],
        favorites: Vec::new(),
        history: Vec::new(),
    };

    let result = import_data(&pool, payload).await;

    assert!(matches!(result, Err(AppError::ImportInvalid(_))));
    assert_existing_data_unchanged(&pool, &existing_group, &existing_favorite).await;
}

#[test]
fn backup_requires_complete_settings_and_records() {
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: vec![favorite("favorite", "127.0.0.1:27015", "default")],
        history: vec![history_record("history")],
    };
    let backup = serde_json::to_value(payload).unwrap();
    serde_json::from_value::<BackupPayload>(backup.clone()).unwrap();
    for path in [
        "/settings",
        "/settings/httpProxy",
        "/settings/logging",
        "/settings/serverBrowser",
        "/settings/serverBrowser/filters",
        "/settings/serverBrowser/filters/customRules",
        "/settings/serverBrowser/filters/customRules/whitelist",
        "/settings/serverBrowser/filters/customRules/blacklist",
        "/groups/0",
        "/favorites/0",
        "/history/0",
    ] {
        let fields = backup.pointer(path).unwrap().as_object().unwrap();
        for key in fields.keys() {
            let mut partial = backup.clone();
            partial
                .pointer_mut(path)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .remove(key);
            assert!(
                serde_json::from_value::<BackupPayload>(partial).is_err(),
                "accepted missing {path}/{key}"
            );
        }
        let mut extra = backup.clone();
        extra.pointer_mut(path).unwrap()["unexpected"] = true.into();
        assert!(
            serde_json::from_value::<BackupPayload>(extra).is_err(),
            "accepted extra field in {path}"
        );
    }
}

#[test]
fn backup_payload_deserialization_rejects_invalid_logging_level() {
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: Vec::new(),
        history: Vec::new(),
    };
    let mut value = serde_json::to_value(payload).unwrap();
    value["settings"]["logging"]["level"] = serde_json::json!("verbose");

    let error = serde_json::from_value::<BackupPayload>(value)
        .expect_err("invalid logging level should be rejected");

    assert!(error.to_string().contains("verbose"));
}

#[test]
fn backup_payload_deserialization_rejects_invalid_server_snapshot() {
    let payload = BackupPayload {
        version: 1,
        settings: AppSettings::default(),
        groups: vec![default_group()],
        favorites: vec![favorite("favorite", "127.0.0.1:27015", "default")],
        history: Vec::new(),
    };
    let mut value = serde_json::to_value(payload).unwrap();
    value["favorites"][0]["lastSnapshot"]["address"] =
        serde_json::Value::String("10.0.0.1:27015".to_string());

    let error = serde_json::from_value::<BackupPayload>(value)
        .expect_err("invalid snapshot should fail checked deserialization");

    assert!(error.to_string().contains("10.0.0.1:27015"));
    assert!(error.to_string().contains("127.0.0.1:27015"));
}
