use crate::errors::{AppError, AppResult};
use crate::models::{HistoryRecord, ServerSnapshot};
use chrono::{DateTime, Utc};
use sqlx::{Row, SqlitePool};
use uuid::Uuid;

pub async fn list_history(pool: &SqlitePool) -> AppResult<Vec<HistoryRecord>> {
    let mut connection = pool.acquire().await.map_err(database_error)?;
    read_history(&mut connection).await
}

pub(crate) async fn read_history(
    connection: &mut sqlx::SqliteConnection,
) -> AppResult<Vec<HistoryRecord>> {
    let rows = sqlx::query(
        "SELECT id, address, server_id, server_name, map, players, max_players,
                connected_at, connection_count, last_snapshot_json
         FROM history_records
         ORDER BY connected_at DESC",
    )
    .fetch_all(connection)
    .await
    .map_err(database_error)?;

    rows.into_iter().map(history_from_row).collect()
}

pub async fn add_history(pool: &SqlitePool, snapshot: &ServerSnapshot) -> AppResult<HistoryRecord> {
    snapshot
        .validate_address_consistency()
        .map_err(AppError::InvalidAddress)?;
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(database_error)?;
    let last_snapshot_json = crate::database::snapshot_json(
        &mut tx,
        snapshot,
        "SELECT last_snapshot_json FROM history_records WHERE address = ?",
        &snapshot.address,
    )
    .await?;

    let saved = sqlx::query(
        "INSERT INTO history_records (
             id, address, server_id, server_name, map, players, max_players,
             connected_at, connection_count, last_snapshot_json
         )
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, 1, ?)
         ON CONFLICT(address) DO UPDATE SET
             server_id = COALESCE(excluded.server_id, history_records.server_id),
             server_name = excluded.server_name,
             map = excluded.map,
             players = excluded.players,
             max_players = excluded.max_players,
             connected_at = excluded.connected_at,
             connection_count = MIN(history_records.connection_count + 1, ?),
             last_snapshot_json = excluded.last_snapshot_json
         WHERE history_records.connection_count BETWEEN 1 AND ?
         RETURNING id, address, server_id, server_name, map, players, max_players,
                   connected_at, connection_count, last_snapshot_json",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(&snapshot.address)
    .bind(&snapshot.server_id)
    .bind(&snapshot.name)
    .bind(&snapshot.map)
    .bind(i64::from(snapshot.players))
    .bind(i64::from(snapshot.max_players))
    .bind(format_time(Utc::now()))
    .bind(last_snapshot_json)
    .bind(i64::from(u32::MAX))
    .bind(i64::from(u32::MAX))
    .fetch_one(&mut *tx)
    .await
    .map_err(database_error)?;
    let saved = history_from_row(saved)?;
    tx.commit().await.map_err(database_error)?;

    log::info!("recorded history for address '{}'", saved.address);

    Ok(saved)
}

pub(crate) async fn write_snapshot(
    connection: &mut sqlx::SqliteConnection,
    id: &str,
    snapshot: &ServerSnapshot,
    expected: Option<&str>,
) -> AppResult<bool> {
    snapshot
        .validate_address_consistency()
        .map_err(AppError::InvalidAddress)?;
    let last_snapshot_json = crate::database::snapshot_json(
        connection,
        snapshot,
        "SELECT last_snapshot_json FROM history_records WHERE id = ?",
        id,
    )
    .await?;
    let result = sqlx::query(
        "UPDATE history_records
         SET server_id = COALESCE(?, server_id),
             server_name = ?,
             map = ?,
             players = ?,
             max_players = ?,
             last_snapshot_json = ?
         WHERE id = ? AND address = ? AND (? IS NULL OR connected_at = ?)",
    )
    .bind(&snapshot.server_id)
    .bind(&snapshot.name)
    .bind(&snapshot.map)
    .bind(i64::from(snapshot.players))
    .bind(i64::from(snapshot.max_players))
    .bind(last_snapshot_json)
    .bind(id)
    .bind(&snapshot.address)
    .bind(expected)
    .bind(expected)
    .execute(connection)
    .await
    .map_err(database_error)?;

    Ok(result.rows_affected() == 1)
}

pub async fn update_history_snapshot(
    pool: &SqlitePool,
    id: String,
    snapshot: &ServerSnapshot,
) -> AppResult<HistoryRecord> {
    let mut tx = pool
        .begin_with("BEGIN IMMEDIATE")
        .await
        .map_err(database_error)?;
    let updated = write_snapshot(&mut tx, &id, snapshot, None).await?;
    tx.commit().await.map_err(database_error)?;
    if !updated {
        return Err(AppError::Unexpected(format!(
            "history record '{}' was not found",
            id
        )));
    }

    log::debug!("updated history snapshot '{}'", id);

    get_history(pool, &id).await
}

pub async fn delete_history(pool: &SqlitePool, id: String) -> AppResult<()> {
    sqlx::query("DELETE FROM history_records WHERE id = ?")
        .bind(&id)
        .execute(pool)
        .await
        .map_err(database_error)?;

    log::info!("deleted history record '{}'", id);

    Ok(())
}

pub async fn clear_history(pool: &SqlitePool) -> AppResult<()> {
    sqlx::query("DELETE FROM history_records")
        .execute(pool)
        .await
        .map_err(database_error)?;

    log::info!("cleared history records");

    Ok(())
}

fn history_from_row(row: sqlx::sqlite::SqliteRow) -> AppResult<HistoryRecord> {
    let last_snapshot_json: Option<String> =
        row.try_get("last_snapshot_json").map_err(database_error)?;
    let address: String = row.try_get("address").map_err(database_error)?;
    crate::steam_launcher::parse_server_address(&address)?;
    let last_snapshot = crate::database::parse_snapshot(last_snapshot_json.as_deref(), &address)?;
    let connection_count = read_u32(&row, "connection_count")?;
    if connection_count == 0 {
        return Err(AppError::Database(
            "Invalid history connection count".into(),
        ));
    }

    Ok(HistoryRecord {
        id: row.try_get("id").map_err(database_error)?,
        address,
        server_id: row.try_get("server_id").map_err(database_error)?,
        server_name: row.try_get("server_name").map_err(database_error)?,
        map: row.try_get("map").map_err(database_error)?,
        players: read_u32(&row, "players")?,
        max_players: read_u32(&row, "max_players")?,
        connected_at: parse_time(
            row.try_get::<String, _>("connected_at")
                .map_err(database_error)?,
        )?,
        connection_count,
        last_snapshot,
    })
}

async fn get_history(pool: &SqlitePool, id: &str) -> AppResult<HistoryRecord> {
    let row = sqlx::query(
        "SELECT id, address, server_id, server_name, map, players, max_players,
                connected_at, connection_count, last_snapshot_json
         FROM history_records
         WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await
    .map_err(database_error)?;

    row.map(history_from_row)
        .transpose()?
        .ok_or_else(|| AppError::Unexpected(format!("history record '{}' was not found", id)))
}

fn read_u32(row: &sqlx::sqlite::SqliteRow, column: &str) -> AppResult<u32> {
    let value: i64 = row.try_get(column).map_err(database_error)?;
    u32::try_from(value).map_err(database_error)
}

fn parse_time(value: String) -> AppResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(&value)
        .map(|parsed| parsed.with_timezone(&Utc))
        .map_err(database_error)
}

fn format_time(value: DateTime<Utc>) -> String {
    value.to_rfc3339()
}

fn database_error(err: impl ToString) -> AppError {
    AppError::Database(err.to_string())
}
