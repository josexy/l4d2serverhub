use crate::{errors::AppResult, models::ServerSnapshot};
use chrono::Utc;
use sqlx::{
    Connection, SqliteConnection, SqlitePool,
    sqlite::{SqliteConnectOptions, SqlitePoolOptions},
};
use std::{path::Path, str::FromStr};

pub const BACKUP_FILE_NAME: &str = "l4d2-server-hub.backup.sqlite";

/// Open the existing Hub database without silently creating a replacement.
/// Invoke after obtaining the desktop instance lock and before any user writes.
pub async fn open(directory: &Path) -> AppResult<SqlitePool> {
    use crate::errors::AppError;
    let fail = |_| AppError::Database("Cannot access the application data directory".into());
    tokio::fs::create_dir_all(directory).await.map_err(fail)?;
    let path = directory.join(crate::DATABASE_FILE_NAME);
    match tokio::fs::symlink_metadata(&path).await {
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // Never create an empty database if a backup or SQLite sidecar remains.
            let sidecar = |suffix| directory.join(format!("{}{suffix}", crate::DATABASE_FILE_NAME));
            for previous in [
                directory.join(BACKUP_FILE_NAME),
                sidecar("-wal"),
                sidecar("-shm"),
                sidecar("-journal"),
            ] {
                match tokio::fs::symlink_metadata(previous).await {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(fail(e)),
                    Ok(_) => return Err(AppError::DatabaseMissing),
                }
            }
            return create_pool_at_path(path).await.map_err(database_error);
        }
        Ok(meta) if meta.is_file() && meta.len() != 0 => {}
        _ => {
            return Err(AppError::Database(
                "Existing database is empty or inaccessible".into(),
            ));
        }
    }

    let options = SqliteConnectOptions::new()
        .filename(&path)
        .create_if_missing(false)
        .foreign_keys(true)
        .pragma("trusted_schema", "OFF");
    let pool = SqlitePoolOptions::new()
        .max_connections(5)
        .connect_with(options)
        .await
        .map_err(database_error)?;
    if let Err(error) = verify_and_backup(&pool, directory).await {
        // Dropping a pool closes connections asynchronously. Wait for the SQLite
        // workers so recovery can replace the files immediately on Windows.
        pool.close().await;
        return Err(error);
    }
    Ok(pool)
}

async fn verify_and_backup(pool: &SqlitePool, directory: &Path) -> AppResult<()> {
    use crate::errors::AppError;
    let backup = directory.join(BACKUP_FILE_NAME);
    let mut current = pool.acquire().await.map_err(database_error)?;
    match tokio::fs::symlink_metadata(&backup).await {
        Ok(_) => {
            // Wait for both checks even on error so Windows can reopen both files.
            let (current, copy) = tokio::join!(check_existing(&mut current), check_backup(&backup));
            return current.and(copy).map(|_| ());
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(database_error(e)),
    }

    check_existing(&mut current).await?;
    // VACUUM INTO includes committed WAL pages. Verify before publishing the
    // snapshot: a crash or full disk must never leave a final partial backup.
    let temp = tokio::task::spawn_blocking({
        let directory = directory.to_owned();
        move || {
            tempfile::Builder::new()
                .prefix(".hub-backup-")
                .tempfile_in(directory)
        }
    })
    .await
    .map_err(database_error)?
    .map_err(database_error)?;
    let output = temp
        .path()
        .to_str()
        .ok_or_else(|| AppError::Database("Unsupported backup path".into()))?;
    sqlx::query("VACUUM INTO ?")
        .bind(output)
        .execute(&mut *current)
        .await
        .map_err(database_error)?;
    if let Some(url) = check_backup(temp.path()).await? {
        // Sanitize only the verified, unpublished copy. Never rewrite an existing
        // database or recovery file on open, or leave the old URL in free space.
        let options = SqliteConnectOptions::new()
            .filename(temp.path())
            .pragma("trusted_schema", "OFF")
            .pragma("secure_delete", "ON")
            .pragma("journal_mode", "MEMORY");
        let mut copy = SqliteConnection::connect_with(&options)
            .await
            .map_err(database_error)?;
        let updated = sqlx::query(
            "UPDATE settings SET value_json = json_set(value_json, '$.httpProxy.customUrl', ?) WHERE key = 'app'",
        )
        .bind(url)
        .execute(&mut copy)
        .await;
        copy.close().await.map_err(database_error)?;
        updated.map_err(database_error)?;
        if check_backup(temp.path()).await?.is_some() {
            return Err(AppError::Database("Cannot sanitize recovery copy".into()));
        }
    }
    tokio::task::spawn_blocking(move || temp.persist_noclobber(backup))
        .await
        .map_err(database_error)?
        .map_err(database_error)?;
    Ok(())
}

async fn check_backup(path: &Path) -> AppResult<Option<String>> {
    if !tokio::fs::symlink_metadata(path)
        .await
        .map_err(database_error)?
        .is_file()
    {
        return Err(crate::errors::AppError::Database(
            "Invalid database backup".into(),
        ));
    }
    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .pragma("trusted_schema", "OFF");
    let mut copy = SqliteConnection::connect_with(&options)
        .await
        .map_err(database_error)?;
    let result = check_existing(&mut copy).await;
    let closed = copy.close().await.map_err(database_error);
    let redacted_proxy = result?;
    closed?;
    Ok(redacted_proxy)
}

async fn check_existing(connection: &mut SqliteConnection) -> AppResult<Option<String>> {
    use crate::errors::AppError;
    let check: String = sqlx::query_scalar("PRAGMA quick_check")
        .fetch_one(&mut *connection)
        .await
        .map_err(database_error)?;
    let tables: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM sqlite_schema WHERE type = 'table' AND name IN
        ('favorite_groups','favorites','history_records','search_history','settings','app_cache')",
    )
    .fetch_one(&mut *connection)
    .await
    .map_err(database_error)?;
    if check != "ok"
        || tables != 6
        || sqlx::query("PRAGMA foreign_key_check")
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?
            .is_some()
        || sqlx::query("SELECT 1 FROM favorite_groups WHERE id = 'default'")
            .fetch_optional(&mut *connection)
            .await
            .map_err(database_error)?
            .is_none()
    {
        return Err(AppError::Database(
            "Unrecognized or inconsistent L4D2 database".into(),
        ));
    }
    let (settings, redacted) = crate::settings_store::read_for_recovery(connection).await?;
    Ok(redacted.then_some(settings.http_proxy.custom_url))
}

pub(crate) fn parse_snapshot(
    json: Option<&str>,
    address: &str,
) -> AppResult<Option<ServerSnapshot>> {
    json.map(|json| {
        let snapshot: ServerSnapshot = serde_json::from_str(json).map_err(database_error)?;
        snapshot.validate_for(address).map_err(database_error)?;
        Ok(snapshot)
    })
    .transpose()
}

// An edit can change the address while a refresh is in flight. Only reuse
// a port from the same endpoint and let the guarded UPDATE skip stale rows.
pub(crate) async fn snapshot_json(
    connection: &mut SqliteConnection,
    snapshot: &ServerSnapshot,
    previous: &'static str,
    key: &str,
) -> AppResult<String> {
    if snapshot.query_port.is_none() {
        let json = sqlx::query_scalar::<_, Option<String>>(previous)
            .bind(key)
            .fetch_optional(connection)
            .await
            .map_err(database_error)?
            .flatten();
        if let Ok(Some(previous)) = parse_snapshot(json.as_deref(), &snapshot.address)
            && let Some(port) = previous.query_port
        {
            let mut merged = snapshot.clone();
            merged.query_port = Some(port);
            return serde_json::to_string(&merged).map_err(database_error);
        }
    }
    serde_json::to_string(snapshot).map_err(database_error)
}

fn database_error(err: impl ToString) -> crate::errors::AppError {
    crate::errors::AppError::Database(err.to_string())
}
pub async fn create_pool(database_url: &str) -> Result<SqlitePool, sqlx::Error> {
    let max_connections = if is_in_memory_sqlite_url(database_url) {
        1
    } else {
        5
    };
    let connect_options = SqliteConnectOptions::from_str(database_url)?
        .create_if_missing(true)
        .foreign_keys(true);

    create_pool_with_options(connect_options, max_connections).await
}

pub async fn create_pool_at_path(
    database_path: impl AsRef<Path>,
) -> Result<SqlitePool, sqlx::Error> {
    let connect_options = SqliteConnectOptions::new()
        .filename(database_path.as_ref())
        .create_if_missing(true)
        .foreign_keys(true);

    create_pool_with_options(connect_options, 5).await
}

async fn create_pool_with_options(
    connect_options: SqliteConnectOptions,
    max_connections: u32,
) -> Result<SqlitePool, sqlx::Error> {
    let pool = SqlitePoolOptions::new()
        .max_connections(max_connections)
        .connect_with(connect_options)
        .await?;
    if let Err(error) = initialize_schema(&pool).await {
        pool.close().await;
        return Err(error);
    }
    Ok(pool)
}

async fn initialize_schema(pool: &SqlitePool) -> Result<(), sqlx::Error> {
    let schema_statements = [
        "CREATE TABLE IF NOT EXISTS favorite_groups (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS favorites (
            id TEXT PRIMARY KEY NOT NULL,
            address TEXT NOT NULL,
            server_id TEXT,
            group_id TEXT NOT NULL,
            custom_name TEXT,
            notes TEXT NOT NULL DEFAULT '',
            tags_json TEXT NOT NULL DEFAULT '[]',
            last_snapshot_json TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL,
            last_connected_at TEXT,
            FOREIGN KEY(group_id) REFERENCES favorite_groups(id)
        )",
        "CREATE TABLE IF NOT EXISTS history_records (
            id TEXT PRIMARY KEY NOT NULL,
            address TEXT NOT NULL UNIQUE,
            server_id TEXT,
            server_name TEXT NOT NULL,
            map TEXT NOT NULL,
            players INTEGER NOT NULL,
            max_players INTEGER NOT NULL,
            connected_at TEXT NOT NULL,
            connection_count INTEGER NOT NULL DEFAULT 1,
            last_snapshot_json TEXT
        )",
        "CREATE INDEX IF NOT EXISTS idx_history_connected_at
            ON history_records(connected_at DESC)",
        "CREATE UNIQUE INDEX IF NOT EXISTS idx_favorites_group_address
            ON favorites(group_id, address)",
        "CREATE TABLE IF NOT EXISTS search_history (
            id TEXT PRIMARY KEY NOT NULL,
            query TEXT NOT NULL UNIQUE,
            created_at TEXT NOT NULL,
            last_used_at TEXT NOT NULL
        )",
        "CREATE INDEX IF NOT EXISTS idx_search_history_last_used_at
            ON search_history(last_used_at DESC)",
        "CREATE TABLE IF NOT EXISTS settings (
            key TEXT PRIMARY KEY NOT NULL,
            value_json TEXT NOT NULL
        )",
        "CREATE TABLE IF NOT EXISTS app_cache (
            key TEXT PRIMARY KEY NOT NULL,
            value_json TEXT NOT NULL,
            updated_at TEXT NOT NULL
        )",
    ];

    let mut tx = pool.begin().await?;
    for statement in schema_statements {
        sqlx::query(statement).execute(&mut *tx).await?;
    }

    let now = Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT OR IGNORE INTO favorite_groups (id, name, created_at, updated_at)
         VALUES ('default', 'Default', ?, ?)",
    )
    .bind(&now)
    .bind(&now)
    .execute(&mut *tx)
    .await?;

    tx.commit().await
}

fn is_in_memory_sqlite_url(database_url: &str) -> bool {
    database_url.contains(":memory:") || database_url.contains("mode=memory")
}
