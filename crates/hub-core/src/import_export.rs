use crate::errors::{AppError, AppResult};
use crate::models::{AppSettings, Favorite, FavoriteGroup, HistoryRecord};
use crate::{favorites_store, history_store, settings_store, steam_launcher};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::{Sqlite, SqlitePool, Transaction};
use std::collections::HashSet;

const BACKUP_VERSION: u32 = 1;
const SETTINGS_KEY: &str = "app";
const DEFAULT_GROUP_ID: &str = "default";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BackupPayload {
    pub version: u32,
    #[serde(deserialize_with = "settings_store::deserialize_settings")]
    pub settings: AppSettings,
    pub groups: Vec<FavoriteGroup>,
    pub favorites: Vec<Favorite>,
    pub history: Vec<HistoryRecord>,
}

pub async fn export_data(pool: &SqlitePool) -> AppResult<BackupPayload> {
    let mut tx = pool.begin().await.map_err(database_error)?;
    let payload = read_payload(&mut tx).await?;
    tx.commit().await.map_err(database_error)?;
    Ok(payload)
}

// All four reads must see the same SQLite snapshot, including uncommitted imports.
async fn read_payload(connection: &mut sqlx::SqliteConnection) -> AppResult<BackupPayload> {
    Ok(BackupPayload {
        version: BACKUP_VERSION,
        settings: settings_store::read_settings(connection).await?,
        groups: favorites_store::read_groups(connection).await?,
        favorites: favorites_store::read_favorites(connection).await?,
        history: history_store::read_history(connection).await?,
    })
}

pub async fn import_data(
    pool: &SqlitePool,
    mut payload: BackupPayload,
) -> AppResult<BackupPayload> {
    log::info!(
        "importing local data: groups={}, favorites={}, history={}",
        payload.groups.len(),
        payload.favorites.len(),
        payload.history.len()
    );
    validate_payload(&mut payload)?;

    let mut tx = pool.begin().await.map_err(database_error)?;

    clear_user_tables(&mut tx).await?;
    insert_groups(&mut tx, &payload.groups).await?;
    insert_favorites(&mut tx, &payload.favorites).await?;
    insert_history(&mut tx, &payload.history).await?;
    insert_settings(&mut tx, &payload.settings).await?;

    let imported = read_payload(&mut tx).await?;
    tx.commit().await.map_err(database_error)?;
    log::info!(
        "imported local data: groups={}, favorites={}, history={}",
        imported.groups.len(),
        imported.favorites.len(),
        imported.history.len()
    );
    Ok(imported)
}

fn validate_payload_version(payload: &BackupPayload) -> AppResult<()> {
    if payload.version == BACKUP_VERSION {
        Ok(())
    } else {
        Err(AppError::ImportInvalid(format!(
            "unsupported backup version {}",
            payload.version
        )))
    }
}

fn validate_settings(payload: &BackupPayload) -> AppResult<()> {
    payload
        .settings
        .validate()
        .map_err(AppError::InvalidSettings)
}

fn validate_favorite_snapshots(payload: &BackupPayload) -> AppResult<()> {
    for favorite in &payload.favorites {
        if let Some(snapshot) = &favorite.last_snapshot {
            snapshot
                .validate_for(&favorite.address)
                .map_err(|message| {
                    AppError::ImportInvalid(format!(
                        "favorite '{}' has invalid last snapshot: {}",
                        favorite.id, message
                    ))
                })?;
        }
    }

    Ok(())
}

fn validate_history_snapshots(payload: &BackupPayload) -> AppResult<()> {
    for record in &payload.history {
        if let Some(snapshot) = &record.last_snapshot {
            snapshot.validate_for(&record.address).map_err(|message| {
                AppError::ImportInvalid(format!(
                    "history record '{}' has invalid last snapshot: {}",
                    record.id, message
                ))
            })?;
        }
    }

    Ok(())
}

fn validate_history_records(payload: &BackupPayload) -> AppResult<()> {
    for record in &payload.history {
        if record.connection_count == 0 {
            return Err(AppError::ImportInvalid(format!(
                "history record '{}' has invalid connection count 0",
                record.id
            )));
        }
    }

    Ok(())
}

fn canonical_address(address: &str) -> AppResult<String> {
    steam_launcher::parse_server_address(address)
        .map(|a| a.as_string())
        .map_err(|_| AppError::ImportInvalid("invalid game address".into()))
}

fn validate_favorite_group_refs(payload: &BackupPayload) -> AppResult<()> {
    let group_ids = payload
        .groups
        .iter()
        .map(|group| group.id.as_str())
        .collect::<HashSet<_>>();

    for favorite in &payload.favorites {
        if !group_ids.contains(favorite.group_id.as_str()) {
            return Err(AppError::ImportInvalid(format!(
                "favorite '{}' references missing group '{}'",
                favorite.id, favorite.group_id
            )));
        }
    }

    Ok(())
}

fn validate_duplicate_keys(payload: &BackupPayload) -> AppResult<()> {
    let mut group_ids = HashSet::new();
    let mut group_names = HashSet::new();
    for group in &payload.groups {
        validate_unique_value(&mut group_ids, &group.id, "group id")?;
        validate_unique_value(&mut group_names, &group.name, "group name")?;
    }

    let mut favorite_ids = HashSet::new();
    let mut favorite_group_addresses = HashSet::new();
    for favorite in &payload.favorites {
        validate_unique_value(&mut favorite_ids, &favorite.id, "favorite id")?;
        let favorite_group_address = (favorite.group_id.clone(), favorite.address.clone());
        if !favorite_group_addresses.insert(favorite_group_address) {
            return Err(AppError::ImportInvalid(format!(
                "duplicate favorite address '{}' in group '{}'",
                favorite.address, favorite.group_id
            )));
        }
    }

    let mut history_ids = HashSet::new();
    let mut history_addresses = HashSet::new();
    for record in &payload.history {
        validate_unique_value(&mut history_ids, &record.id, "history id")?;
        validate_unique_value(&mut history_addresses, &record.address, "history address")?;
    }

    Ok(())
}

fn validate_default_group_present(payload: &BackupPayload) -> AppResult<()> {
    if payload
        .groups
        .iter()
        .any(|group| group.id == DEFAULT_GROUP_ID)
    {
        Ok(())
    } else {
        Err(AppError::ImportInvalid(format!(
            "backup is missing required group '{}'",
            DEFAULT_GROUP_ID
        )))
    }
}

fn validate_unique_value(seen: &mut HashSet<String>, value: &str, label: &str) -> AppResult<()> {
    if seen.insert(value.to_string()) {
        Ok(())
    } else {
        Err(AppError::ImportInvalid(format!(
            "duplicate {} '{}'",
            label, value
        )))
    }
}

/// Validate the complete v1 object before showing a replacement confirmation.
pub fn parse_backup(contents: &str) -> AppResult<BackupPayload> {
    let mut payload: BackupPayload = serde_json::from_str(contents.trim_start_matches('\u{feff}'))
        .map_err(|_| AppError::ImportInvalid("Invalid v1 JSON".into()))?;
    validate_payload(&mut payload)?;
    Ok(payload)
}

fn validate_payload(payload: &mut BackupPayload) -> AppResult<()> {
    validate_payload_version(payload)?;
    for item in &mut payload.favorites {
        item.address = canonical_address(&item.address)?;
    }
    for item in &mut payload.history {
        item.address = canonical_address(&item.address)?;
    }
    validate_favorite_snapshots(payload)?;
    validate_history_snapshots(payload)?;
    validate_history_records(payload)?;
    validate_duplicate_keys(payload)?;
    validate_default_group_present(payload)?;
    validate_favorite_group_refs(payload)?;
    validate_settings(payload)?;

    Ok(())
}

async fn clear_user_tables(tx: &mut Transaction<'_, Sqlite>) -> AppResult<()> {
    sqlx::query("DELETE FROM favorites")
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    sqlx::query("DELETE FROM favorite_groups")
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    sqlx::query("DELETE FROM history_records")
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    sqlx::query("DELETE FROM settings")
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;

    Ok(())
}

async fn insert_groups(
    tx: &mut Transaction<'_, Sqlite>,
    groups: &[FavoriteGroup],
) -> AppResult<()> {
    for group in groups {
        sqlx::query(
            "INSERT INTO favorite_groups (id, name, created_at, updated_at)
             VALUES (?, ?, ?, ?)",
        )
        .bind(&group.id)
        .bind(&group.name)
        .bind(format_time(group.created_at))
        .bind(format_time(group.updated_at))
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    }

    Ok(())
}

#[expect(
    deprecated,
    reason = "Restore the legacy customName field from JSON v1"
)]
async fn insert_favorites(
    tx: &mut Transaction<'_, Sqlite>,
    favorites: &[Favorite],
) -> AppResult<()> {
    for favorite in favorites {
        let tags_json = serde_json::to_string(&favorite.tags).map_err(database_error)?;
        let last_snapshot_json = favorite
            .last_snapshot
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(database_error)?;

        sqlx::query(
            "INSERT INTO favorites (
                 id, address, server_id, group_id, custom_name, notes, tags_json,
                 last_snapshot_json, created_at, updated_at, last_connected_at
             )
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&favorite.id)
        .bind(&favorite.address)
        .bind(&favorite.server_id)
        .bind(&favorite.group_id)
        .bind(&favorite.custom_name)
        .bind(&favorite.notes)
        .bind(tags_json)
        .bind(last_snapshot_json)
        .bind(format_time(favorite.created_at))
        .bind(format_time(favorite.updated_at))
        .bind(favorite.last_connected_at.map(format_time))
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    }

    Ok(())
}

async fn insert_history(
    tx: &mut Transaction<'_, Sqlite>,
    history: &[HistoryRecord],
) -> AppResult<()> {
    for record in history {
        let last_snapshot_json = record
            .last_snapshot
            .as_ref()
            .map(serde_json::to_string)
            .transpose()
            .map_err(database_error)?;

        sqlx::query(
            "INSERT INTO history_records (
                 id, address, server_id, server_name, map, players, max_players,
                 connected_at, connection_count, last_snapshot_json
             )
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )
        .bind(&record.id)
        .bind(&record.address)
        .bind(&record.server_id)
        .bind(&record.server_name)
        .bind(&record.map)
        .bind(i64::from(record.players))
        .bind(i64::from(record.max_players))
        .bind(format_time(record.connected_at))
        .bind(i64::from(record.connection_count))
        .bind(last_snapshot_json)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;
    }

    Ok(())
}

async fn insert_settings(
    tx: &mut Transaction<'_, Sqlite>,
    settings: &AppSettings,
) -> AppResult<()> {
    let json = serde_json::to_string(settings).map_err(database_error)?;

    sqlx::query("INSERT INTO settings (key, value_json) VALUES (?, ?)")
        .bind(SETTINGS_KEY)
        .bind(json)
        .execute(&mut **tx)
        .await
        .map_err(database_error)?;

    Ok(())
}

fn format_time(value: DateTime<Utc>) -> String {
    value.to_rfc3339()
}

fn database_error(err: impl ToString) -> AppError {
    AppError::Database(err.to_string())
}
