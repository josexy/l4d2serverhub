mod common;

use common::{default_group, favorite, history_record};
use hub_core::{
    ConnectOutcome, Hub, connect_to_server_with_launcher, create_pool, create_pool_at_path,
    database::BACKUP_FILE_NAME,
    errors::AppError,
    favorites_store as favorites, history_store as history,
    import_export::{BackupPayload, export_data, import_data},
    models::*,
};
use std::{cell::Cell, num::NonZeroU16};

fn sample_backup() -> BackupPayload {
    let group = FavoriteGroup {
        id: "campaign".into(),
        name: "Campaign".into(),
        ..default_group()
    };
    let mut record = history_record("joined");
    record.connection_count = 2;
    record.last_snapshot.as_mut().unwrap().query_port = NonZeroU16::new(27190);
    let mut first = favorite("first", &record.address, "default");
    first.last_snapshot.clone_from(&record.last_snapshot);
    let second = Favorite {
        id: "second".into(),
        group_id: group.id.clone(),
        ..first.clone()
    };
    let mut manual = favorite("manual", "127.0.0.1:27016", &group.id);
    manual.server_id = None;
    manual.last_snapshot = None;
    BackupPayload {
        version: 1,
        settings: AppSettings {
            theme: ThemePreference::Light,
            ..Default::default()
        },
        groups: vec![default_group(), group],
        favorites: vec![first, second, manual],
        history: vec![record],
    }
}

#[tokio::test]
async fn invalid_or_mismatched_snapshots_cannot_be_saved_or_dispatched() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    let mut data = sample_backup();
    let row = data.history[0].last_snapshot.as_mut().unwrap();
    let calls = Cell::new(0);
    let launcher = |_: &str| {
        calls.set(calls.get() + 1);
        Ok(())
    };
    assert!(
        connect_to_server_with_launcher(&db, "127.0.0.1:27016", Some(row), launcher)
            .await
            .is_err()
    );
    for address in ["invalid", "bad host:42", "x:0", "x:65536", "x:42/path"] {
        assert!(
            connect_to_server_with_launcher(&db, address, None, launcher)
                .await
                .is_err()
        );
    }
    row.port = 0;
    row.address = row.canonical_address();
    assert!(row.validate_address_consistency().is_err());
    assert!(history::add_history(&db, row).await.is_err());
    row.port = 27015;
    row.address = "127.0.0.1:27016".into();
    assert!(
        connect_to_server_with_launcher(&db, &row.address, Some(row), launcher)
            .await
            .is_err()
    );
    assert_eq!(calls.get(), 0);
    assert!(history::list_history(&db).await.unwrap().is_empty());
}

#[tokio::test]
async fn bookkeeping_failure_reports_dispatch_once_and_uses_only_game_port() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    sqlx::query("CREATE TRIGGER fail BEFORE INSERT ON history_records BEGIN SELECT RAISE(ABORT, 'disk full'); END").execute(&db).await.unwrap();
    let mut uris = Vec::new();
    let data = sample_backup();
    let row = data.history[0].last_snapshot.as_ref().unwrap();
    let outcome = connect_to_server_with_launcher(&db, &row.address, Some(row), |uri| {
        uris.push(uri.to_owned());
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(uris, ["steam://connect/127.0.0.1:27015"]);
    assert_eq!(outcome, ConnectOutcome::HistoryFailed);
    assert!(history::list_history(&db).await.unwrap().is_empty());
}

#[tokio::test]
async fn edited_game_address_clears_stale_id_and_port_and_rejects_late_results() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    let data = import_data(&db, sample_backup()).await.unwrap();
    let old = &data.favorites[0];
    let snapshot = old.last_snapshot.as_ref().unwrap();
    let updated = favorites::update_favorite(
        &db,
        old.id.clone(),
        FavoriteInput {
            address: " 127.0.0.1:27017 ".into(),
            server_id: old.server_id.clone(),
            group_id: old.group_id.clone(),
            notes: "new".into(),
            tags: vec![],
        },
    )
    .await
    .unwrap();
    assert_eq!(updated.address, "127.0.0.1:27017");
    assert!(updated.server_id.is_none() && updated.last_snapshot.is_none());
    assert!(
        favorites::update_favorite_snapshot(&db, updated.id, snapshot)
            .await
            .is_err()
    );
    let mut wrong = snapshot.clone();
    wrong.port = 27017;
    wrong.address = wrong.canonical_address();
    assert!(
        history::update_history_snapshot(&db, data.history[0].id.clone(), &wrong)
            .await
            .is_err()
    );
    assert_eq!(
        history::list_history(&db).await.unwrap()[0].address,
        old.address
    );
    let target = SavedServerSnapshotQueryTarget {
        address: updated.address,
        server_id: None,
        fallback_name: None,
        fallback_snapshot: Some(snapshot.clone()),
    };
    assert!(target.matching_snapshot().is_none());
}

#[tokio::test]
async fn stored_snapshots_must_match_their_record_before_export() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    for statement in [
        "UPDATE favorites SET address = '127.0.0.1:27018' WHERE id = 'first'",
        "UPDATE history_records SET address = '127.0.0.1:27018' WHERE id = 'joined'",
    ] {
        import_data(&db, sample_backup()).await.unwrap();
        sqlx::query(statement).execute(&db).await.unwrap();
        assert!(matches!(export_data(&db).await, Err(AppError::Database(_))));
    }
}

#[tokio::test]
async fn mismatched_import_and_interrupted_transaction_preserve_every_table() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    import_data(&db, sample_backup()).await.unwrap();
    let saved = serde_json::to_value(export_data(&db).await.unwrap()).unwrap();
    for favorite in [false, true] {
        let mut invalid = sample_backup();
        if favorite {
            invalid.favorites[0].address = "127.0.0.1:27018".into();
        } else {
            invalid.history[0].address = "127.0.0.1:27018".into();
        }
        assert!(matches!(
            import_data(&db, invalid).await,
            Err(AppError::ImportInvalid(_))
        ));
    }
    sqlx::query(
        "CREATE TRIGGER fail BEFORE INSERT ON settings BEGIN SELECT RAISE(ABORT, 'interrupt'); END",
    )
    .execute(&db)
    .await
    .unwrap();
    let mut updated = sample_backup();
    updated.favorites.clear();
    updated.history.clear();
    updated.groups.truncate(1);
    assert!(matches!(
        import_data(&db, updated).await,
        Err(AppError::Database(_))
    ));
    assert_eq!(
        saved,
        serde_json::to_value(export_data(&db).await.unwrap()).unwrap()
    );
}

#[tokio::test]
async fn first_open_includes_uncheckpointed_wal_and_never_overwrites_backup() {
    use hub_core::{DATABASE_FILE_NAME, database::open};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(DATABASE_FILE_NAME);
    let backup = temp.path().join(BACKUP_FILE_NAME);
    let writer = create_pool_at_path(&path).await.unwrap();
    import_data(&writer, sample_backup()).await.unwrap();
    sqlx::query("PRAGMA journal_mode=WAL")
        .execute(&writer)
        .await
        .unwrap();
    favorites::create_group(&writer, "WAL".into())
        .await
        .unwrap();
    let pool = open(temp.path()).await.unwrap();
    writer.close().await;
    let snapshot = std::fs::read(&backup).unwrap();
    let copy = create_pool_at_path(&backup).await.unwrap();
    assert!(
        favorites::list_groups(&copy)
            .await
            .unwrap()
            .iter()
            .any(|g| g.name == "WAL")
    );
    copy.close().await;
    history::clear_history(&pool).await.unwrap();
    pool.close().await;
    let reopened = open(temp.path()).await.unwrap();
    assert!(history::list_history(&reopened).await.unwrap().is_empty());
    assert_eq!(std::fs::read(backup).unwrap(), snapshot);
    reopened.close().await;
}

#[tokio::test]
async fn fresh_install_initializes_but_broken_files_or_backup_never_trigger_reset() {
    use hub_core::{DATABASE_FILE_NAME, database::open};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(DATABASE_FILE_NAME);
    let backup = temp.path().join(BACKUP_FILE_NAME);
    let pool = open(temp.path()).await.unwrap();
    assert_eq!(
        favorites::list_groups(&pool).await.unwrap()[0].id,
        "default"
    );
    assert!(!backup.exists());
    pool.close().await;
    let original = std::fs::read(&path).unwrap();
    for bytes in [b"".as_slice(), b"Not a SQLite file"] {
        std::fs::write(&path, bytes).unwrap();
        assert!(open(temp.path()).await.is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!backup.exists());
    }
    std::fs::write(&path, &original).unwrap();
    std::fs::write(&backup, b"interrupted backup").unwrap();
    assert!(open(temp.path()).await.is_err());
    assert_eq!(std::fs::read(&path).unwrap(), original);
    assert_eq!(std::fs::read(&backup).unwrap(), b"interrupted backup");
    std::fs::remove_file(&path).unwrap();
    assert!(open(temp.path()).await.is_err());
    assert!(!path.exists());
}

#[tokio::test]
async fn duplicate_progress_edit_import_and_source_switch_cannot_overwrite_saved_data() {
    use hub_core::{SavedList, SavedRecord};
    let hub = Hub::isolated(create_pool("sqlite::memory:").await.unwrap(), vec![])
        .await
        .unwrap();
    hub.import(sample_backup()).await.unwrap();
    let db = hub.pool();
    let original = favorites::list_favorites(db).await.unwrap();
    let mut snapshot = original[0].last_snapshot.clone().unwrap();
    snapshot.name = "Refreshed".into();
    let records = vec![
        SavedRecord::from(&original[0]),
        SavedRecord::from(&original[1]),
        SavedRecord::from(&original[1]),
    ];
    let refresh = hub.begin_refresh();
    let input = |addr: String| FavoriteInput {
        address: addr,
        server_id: None,
        group_id: original[0].group_id.clone(),
        notes: "Keep".into(),
        tags: vec![],
    };
    for address in ["127.0.0.1:27188", &original[0].address] {
        favorites::update_favorite(db, original[0].id.clone(), input(address.into()))
            .await
            .unwrap();
    }
    let rows = [snapshot.clone(), snapshot.clone()];
    let count = hub
        .save_snapshots(refresh, SavedList::Favorites, &records, &rows)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let updated = favorites::list_favorites(db).await.unwrap();
    let first = updated.iter().find(|row| row.id == original[0].id).unwrap();
    assert!(first.last_snapshot.is_none());
    let other = updated.iter().find(|row| row.id == original[1].id).unwrap();
    assert_eq!(other.last_snapshot.as_ref().unwrap().name, "Refreshed");
    let mut stale = vec![SavedRecord::from(other)];
    stale.push(records[0].clone());
    assert!(
        hub.delete_saved(
            hub_core::DeleteCheck::Content(hub.snapshot_epoch()),
            SavedList::Favorites,
            &stale
        )
        .await
        .is_err()
    );
    assert_eq!(favorites::list_favorites(db).await.unwrap().len(), 3);
    hub.import(sample_backup()).await.unwrap();
    assert_eq!(
        hub.save_snapshots(refresh, SavedList::Favorites, &records, &rows)
            .await
            .unwrap(),
        0
    );
    let refresh = hub.begin_refresh();
    hub.update_settings(
        |s| s.server_list_source = ServerListSource::Steam,
        Some("a".repeat(32)),
    )
    .await
    .unwrap();
    assert_eq!(
        hub.save_snapshots(refresh, SavedList::Favorites, &records, &rows)
            .await
            .unwrap(),
        0
    );
    let history = history::list_history(db).await.unwrap();
    let record = SavedRecord::from(&history[0]);
    let count = hub
        .save_snapshots(
            hub.begin_refresh(),
            SavedList::History,
            &[record.clone(), record],
            &rows,
        )
        .await
        .unwrap();
    assert_eq!(count, 1);
    let now = history::list_history(db).await.unwrap();
    assert_eq!(now[0].connection_count, 2);
    assert_eq!(now[0].connected_at, history[0].connected_at);
    assert_eq!(now[0].server_name, "Refreshed");
}

#[tokio::test]
async fn group_confirmation_rolls_back_when_members_change_without_a_count_change() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    let group = favorites::create_group(&db, "Review".into()).await.unwrap();
    let make = |address: &str| FavoriteInput {
        address: address.to_owned(),
        group_id: group.id.clone(),
        server_id: None,
        notes: String::new(),
        tags: vec![],
    };
    let old = favorites::add_favorite(&db, make("127.0.0.1:27015"))
        .await
        .unwrap();
    let expected = [old.id.clone()].into_iter().collect();
    favorites::move_favorites_to_group(&db, vec![old.id], "default".to_owned())
        .await
        .unwrap();
    let new = favorites::add_favorite(&db, make("127.0.0.1:27016"))
        .await
        .unwrap();
    assert!(matches!(
        favorites::delete_group_if_unchanged(&db, group.id.clone(), Some(&expected)).await,
        Err(AppError::SavedDataChanged)
    ));
    assert_eq!(favorites::list_groups(&db).await.unwrap().len(), 2);
    assert_eq!(favorites::list_favorites(&db).await.unwrap().len(), 2);
    let confirmed = [new.id].into_iter().collect();
    favorites::delete_group_if_unchanged(&db, group.id, Some(&confirmed))
        .await
        .unwrap();
    assert_eq!(favorites::list_favorites(&db).await.unwrap().len(), 1);
}

#[tokio::test]
async fn orphaned_sqlite_sidecars_prevent_silent_reinitialization() {
    for suffix in ["-wal", "-shm", "-journal"] {
        let temp = tempfile::tempdir().unwrap();
        let sidecar = temp
            .path()
            .join(format!("{}{suffix}", hub_core::DATABASE_FILE_NAME));
        std::fs::write(&sidecar, b"preserve for recovery").unwrap();
        assert!(matches!(
            hub_core::database::open(temp.path()).await,
            Err(AppError::DatabaseMissing)
        ));
        assert!(!temp.path().join(hub_core::DATABASE_FILE_NAME).exists());
        assert_eq!(std::fs::read(sidecar).unwrap(), b"preserve for recovery");
    }
}

#[tokio::test]
async fn either_failed_check_releases_both_database_files_for_recovery() {
    use hub_core::{DATABASE_FILE_NAME, database::open};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join(DATABASE_FILE_NAME);
    let backup = temp.path().join(BACKUP_FILE_NAME);
    let template = temp.path().join("template.sqlite");
    create_pool_at_path(&template).await.unwrap().close().await;
    for broken in [&path, &backup] {
        std::fs::copy(&template, &path).unwrap();
        std::fs::copy(&template, &backup).unwrap();
        let pool = create_pool_at_path(broken).await.unwrap();
        sqlx::query("DROP TABLE app_cache")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        assert!(open(temp.path()).await.is_err());
        for file in [&path, &backup] {
            let kept = file.with_extension("keep");
            std::fs::rename(file, &kept).unwrap();
            std::fs::rename(kept, file).unwrap();
        }
    }
}

#[tokio::test]
async fn imported_max_count_survives_reconnect_overflow_and_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history.sqlite");
    let db = create_pool_at_path(&path).await.unwrap();
    let mut payload = sample_backup();
    payload.history[0].connection_count = u32::MAX;
    let imported = import_data(&db, payload).await.unwrap();
    let snapshot = imported.history[0].last_snapshot.as_ref().unwrap();
    let latest = history::add_history(&db, snapshot).await.unwrap();
    assert_eq!(latest.connection_count, u32::MAX);
    let stored = sqlx::query_scalar::<_, i64>(
        "SELECT connection_count FROM history_records WHERE address = ?",
    )
    .bind(&snapshot.address)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(stored, i64::from(u32::MAX));
    db.close().await;

    let db = create_pool_at_path(&path).await.unwrap();
    assert_eq!(
        export_data(&db).await.unwrap().history[0].connection_count,
        u32::MAX
    );
    db.close().await;
}

#[tokio::test]
async fn invalid_history_counts_block_reads_and_reconnects_without_rewriting_data() {
    let db = create_pool("sqlite::memory:").await.unwrap();
    let data = import_data(&db, sample_backup()).await.unwrap();
    let snapshot = data.history[0].last_snapshot.as_ref().unwrap();
    for count in [-1, 0, i64::from(u32::MAX) + 1] {
        sqlx::query("UPDATE history_records SET connection_count = ?")
            .bind(count)
            .execute(&db)
            .await
            .unwrap();
        assert!(history::list_history(&db).await.is_err());
        assert!(history::add_history(&db, snapshot).await.is_err());
        let stored: i64 = sqlx::query_scalar("SELECT connection_count FROM history_records")
            .fetch_one(&db)
            .await
            .unwrap();
        assert_eq!(stored, count);
    }
}

async fn database_with_settings(settings: &serde_json::Value) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let db = create_pool_at_path(dir.path().join(hub_core::DATABASE_FILE_NAME))
        .await
        .unwrap();
    sqlx::query("INSERT INTO settings(key, value_json) VALUES ('app', ?)")
        .bind(settings.to_string())
        .execute(&db)
        .await
        .unwrap();
    db.close().await;
    dir
}

#[tokio::test]
async fn legacy_settings_open_with_new_and_existing_recovery_copies_without_rewriting() {
    use hub_core::{database::open, settings_store::get_settings};
    for (json, mode) in common::legacy_settings().into_iter().zip([
        ServerDetailsDisplayMode::SidePanel,
        ServerDetailsDisplayMode::Window,
    ]) {
        let dir = database_with_settings(&json).await;
        for _ in 0..2 {
            let db = open(dir.path()).await.unwrap();
            let settings = get_settings(&db).await.unwrap();
            assert_eq!(settings.server_list_source, ServerListSource::ThirdParty);
            assert_eq!(settings.steam_cache_seconds, 60);
            assert_eq!(settings.server_details_display_mode, mode);
            assert_eq!(settings.http_timeout_ms, 4500);
            assert_eq!(settings.server_browser.filters.query, "coop");
            let stored: String =
                sqlx::query_scalar("SELECT value_json FROM settings WHERE key='app'")
                    .fetch_one(&db)
                    .await
                    .unwrap();
            assert_eq!(stored, json.to_string());
            assert!(dir.path().join(BACKUP_FILE_NAME).is_file());
            db.close().await;
        }
    }
}

#[tokio::test]
async fn old_proxy_credentials_are_excluded_from_exports_and_new_recovery_copies() {
    use hub_core::{database::open, settings_store::get_settings};
    for mode in ["custom", "system", "none"] {
        let mut json = common::legacy_settings()[1].clone();
        json["httpProxy"] = serde_json::json!({
            "mode": mode, "customUrl": "http://old-user:old-secret@localhost:3128"
        });
        let dir = database_with_settings(&json).await;
        let db = open(dir.path()).await.unwrap();
        let settings = get_settings(&db).await.unwrap();
        settings.validate().unwrap();
        assert_eq!(settings.http_proxy.custom_url, "http://localhost:3128");
        assert_eq!(settings.http_timeout_ms, 4500);
        let exported = serde_json::to_string(&export_data(&db).await.unwrap()).unwrap();
        assert_eq!(
            hub_core::import_export::parse_backup(&exported)
                .unwrap()
                .settings,
            settings
        );
        db.close().await;
        let copy = std::fs::read(dir.path().join(BACKUP_FILE_NAME)).unwrap();
        for secret in ["old-user", "old-secret"] {
            assert!(!exported.contains(secret));
            assert!(
                !copy
                    .windows(secret.len())
                    .any(|part| part == secret.as_bytes())
            );
        }
        open(dir.path()).await.unwrap().close().await;
    }
}

#[tokio::test]
async fn incomplete_settings_block_open_before_creating_a_recovery_copy() {
    for missing in [
        "serverListSource",
        "steamCacheSeconds",
        "serverDetailsDisplayMode",
    ] {
        let mut settings = serde_json::to_value(AppSettings::default()).unwrap();
        settings.as_object_mut().unwrap().remove(missing);
        let dir = database_with_settings(&settings).await;
        let path = dir.path().join(hub_core::DATABASE_FILE_NAME);
        let before = std::fs::read(&path).unwrap();
        assert!(hub_core::database::open(dir.path()).await.is_err());
        assert!(!dir.path().join(BACKUP_FILE_NAME).exists());
        assert_eq!(std::fs::read(path).unwrap(), before);
    }
}

#[tokio::test]
async fn import_readback_failure_rolls_back_data_settings_and_epoch() {
    let hub = Hub::isolated(create_pool("sqlite::memory:").await.unwrap(), vec![])
        .await
        .unwrap();
    let before = hub.import(sample_backup()).await.unwrap();
    let epoch = hub.snapshot_epoch();
    let mut replacement = before.clone();
    replacement.settings.logging.enabled = true;
    replacement.settings.server_list_source = ServerListSource::Steam;
    replacement.favorites.clear();
    // All inserts succeed. Only deserializing the just-written rows will fail.
    sqlx::query(
        "CREATE TRIGGER corrupt_readback AFTER INSERT ON settings BEGIN
        UPDATE history_records SET last_snapshot_json = '{'; END",
    )
    .execute(hub.pool())
    .await
    .unwrap();
    assert!(matches!(
        hub.import(replacement.clone()).await,
        Err(AppError::Database(_))
    ));
    assert_eq!(hub.snapshot_epoch(), epoch);
    assert!(!hub.log_state().enabled());
    assert_eq!(
        serde_json::to_value(export_data(hub.pool()).await.unwrap()).unwrap(),
        serde_json::to_value(before).unwrap()
    );
    sqlx::query("DROP TRIGGER corrupt_readback")
        .execute(hub.pool())
        .await
        .unwrap();
    let imported = hub.import(replacement).await.unwrap();
    assert_eq!(hub.snapshot_epoch(), epoch + 1);
    assert!(hub.log_state().enabled());
    assert_eq!(
        serde_json::to_value(imported).unwrap(),
        serde_json::to_value(export_data(hub.pool()).await.unwrap()).unwrap()
    );
}

#[tokio::test]
async fn export_holds_one_connection_across_settings_groups_and_records() {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("library.sqlite");
    let writer = create_pool_at_path(&path).await.unwrap();
    let original = import_data(&writer, sample_backup()).await.unwrap();
    let mut other = original.clone();
    other.settings.theme = ThemePreference::Dark;
    other.favorites.clear();
    other.history.clear();
    other.groups.truncate(1);
    // Interleave a complete replacement exactly when the reader first
    // releases its sole connection. Separate pool reads would mix versions.
    let replaced = Arc::new(AtomicBool::new(false));
    let reader = SqlitePoolOptions::new()
        .max_connections(1)
        .after_release({
            let replaced = replaced.clone();
            let writer = writer.clone();
            let other = other.clone();
            move |_, _| {
                let writer = writer.clone();
                let other = other.clone();
                let replaced = replaced.clone();
                Box::pin(async move {
                    if !replaced.swap(true, Ordering::SeqCst) {
                        import_data(&writer, other).await.unwrap();
                    }
                    Ok(true)
                })
            }
        })
        .connect_lazy_with(SqliteConnectOptions::new().filename(&path));
    let first = export_data(&reader).await.unwrap();
    let second = export_data(&reader).await.unwrap();
    assert!(replaced.load(Ordering::SeqCst));
    assert_eq!(
        serde_json::to_value(first).unwrap(),
        serde_json::to_value(original).unwrap()
    );
    assert_eq!(
        serde_json::to_value(second).unwrap(),
        serde_json::to_value(other).unwrap()
    );
    reader.close().await;
    writer.close().await;
}

#[tokio::test]
async fn export_replaces_atomically_and_cleans_up_on_persist_failure() {
    use hub_core::write_export_file;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("备份.json");
    std::fs::write(&path, "original").unwrap();
    let alias = dir.path().join("original.json");
    std::fs::hard_link(&path, &alias).unwrap();
    write_export_file(&path, "replacement").await.unwrap();
    assert_eq!(std::fs::read_to_string(&alias).unwrap(), "original");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "replacement");
    let blocked = dir.path().join("directory");
    std::fs::create_dir(&blocked).unwrap();
    assert!(matches!(
        write_export_file(&blocked, "no").await,
        Err(AppError::ExportFailed(_))
    ));
    assert!(blocked.is_dir());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
}

#[tokio::test]
async fn reversed_refreshes_respect_start_order_for_both_saved_lists() {
    use hub_core::{SavedList, SavedRecord};
    let hub = Hub::isolated(create_pool("sqlite::memory:").await.unwrap(), vec![])
        .await
        .unwrap();
    let data = hub.import(sample_backup()).await.unwrap();
    let mut success = data.history[0].last_snapshot.clone().unwrap();
    success.name = "latest success".into();
    success.query_port = None;
    let mut timeout = success.clone();
    timeout.name = "late timeout".into();
    timeout.last_query_error = Some("timeout".into());
    timeout.last_seen_at += chrono::Duration::days(2);
    let mut old = success.clone();
    old.name = "stale success".into();
    old.last_seen_at += chrono::Duration::days(3);
    let first = hub.begin_refresh();
    let second = hub.begin_refresh();
    let third = hub.begin_refresh();
    let fourth = hub.begin_refresh();
    for (list, record) in [
        (SavedList::Favorites, SavedRecord::from(&data.favorites[0])),
        (SavedList::History, SavedRecord::from(&data.history[0])),
    ] {
        let records = [record];
        let write = async |token, row: &ServerSnapshot| {
            hub.save_snapshots(token, list, &records, std::slice::from_ref(row))
                .await
                .unwrap()
        };
        assert_eq!(write(second, &success).await, 1);
        assert_eq!(write(first, &timeout).await, 0);
        assert_eq!(write(third, &timeout).await, 1);
        assert_eq!(write(second, &old).await, 0);
        let read = || async {
            let data = export_data(hub.pool()).await.unwrap();
            match list {
                SavedList::Favorites => data.favorites[0].last_snapshot.clone().unwrap(),
                SavedList::History => data.history[0].last_snapshot.clone().unwrap(),
            }
        };
        assert!(read().await.last_query_error.is_some());
        assert_eq!(write(fourth, &success).await, 1);
        assert_eq!(write(third, &timeout).await, 0);
        let latest = read().await;
        assert_eq!(latest.name, success.name);
        assert_eq!(latest.query_port, NonZeroU16::new(27190));
        assert!(latest.last_query_error.is_none());
    }
    // A different group with the same address was not refreshed by the newer query.
    assert_eq!(
        hub.save_snapshots(
            first,
            SavedList::Favorites,
            &[SavedRecord::from(&data.favorites[1])],
            &[old]
        )
        .await
        .unwrap(),
        1
    );
}

#[tokio::test]
async fn favorite_confirmation_survives_snapshot_but_rejects_content_edits() {
    use hub_core::{SavedList, SavedRecord};
    let hub = Hub::isolated(create_pool("sqlite::memory:").await.unwrap(), vec![])
        .await
        .unwrap();
    let data = hub.import(sample_backup()).await.unwrap();
    let favorite = &data.favorites[0];
    let confirmation = [SavedRecord::from(favorite)];
    let check = hub_core::DeleteCheck::Content(hub.snapshot_epoch());
    let mut row = favorite.last_snapshot.clone().unwrap();
    row.server_id = Some("new-id".into());
    row.query_port = None;
    let saved = favorites::update_favorite_snapshot(hub.pool(), favorite.id.clone(), &row)
        .await
        .unwrap();
    assert_eq!(saved.updated_at, favorite.updated_at);
    assert_eq!(
        saved.last_snapshot.unwrap().query_port,
        NonZeroU16::new(27190)
    );
    hub.delete_saved(check, SavedList::Favorites, &confirmation)
        .await
        .unwrap();
    let other = &data.favorites[1];
    let stale = [SavedRecord::from(other)];
    favorites::update_favorite(
        hub.pool(),
        other.id.clone(),
        FavoriteInput {
            address: other.address.clone(),
            group_id: other.group_id.clone(),
            server_id: None,
            notes: "Updated notes".into(),
            tags: vec![],
        },
    )
    .await
    .unwrap();
    assert!(matches!(
        hub.delete_saved(check, SavedList::Favorites, &stale).await,
        Err(AppError::SavedDataChanged)
    ));
    // A v1 import may restore even the same ids, addresses and timestamps.
    hub.import(data).await.unwrap();
    assert!(matches!(
        hub.delete_saved(check, SavedList::Favorites, &confirmation)
            .await,
        Err(AppError::SavedDataChanged)
    ));
}

#[tokio::test]
async fn rolled_back_refresh_does_not_block_an_earlier_valid_result() {
    use hub_core::{SavedList, SavedRecord};
    let hub = Hub::isolated(create_pool("sqlite::memory:").await.unwrap(), vec![])
        .await
        .unwrap();
    let data = hub.import(sample_backup()).await.unwrap();
    let records: Vec<_> = data.favorites[..2].iter().map(SavedRecord::from).collect();
    let mut row = data.favorites[0].last_snapshot.clone().unwrap();
    row.name = "new snapshot".into();
    let rows = [row];
    let early = hub.begin_refresh();
    let late = hub.begin_refresh();
    sqlx::query(
        "CREATE TRIGGER fail_second BEFORE UPDATE ON favorites
        WHEN OLD.group_id != 'default' BEGIN SELECT RAISE(ABORT,'fail'); END",
    )
    .execute(hub.pool())
    .await
    .unwrap();
    assert!(
        hub.save_snapshots(late, SavedList::Favorites, &records, &rows)
            .await
            .is_err()
    );
    assert_eq!(
        serde_json::to_value(export_data(hub.pool()).await.unwrap()).unwrap(),
        serde_json::to_value(data).unwrap()
    );
    sqlx::query("DROP TRIGGER fail_second")
        .execute(hub.pool())
        .await
        .unwrap();
    assert_eq!(
        hub.save_snapshots(early, SavedList::Favorites, &records, &rows)
            .await
            .unwrap(),
        2
    );
}
