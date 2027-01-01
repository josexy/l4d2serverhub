//! The two saved lists use the same network paths. A row's id is never a network identity.
use super::{Hub, Ordering, query_third_party_servers};
use crate::{
    a2s_query::{self, SavedSnapshotProgressCallback},
    errors::{AppError, AppResult},
    favorites_store, history_store,
    models::{
        AppSettings, Favorite, HistoryRecord, SavedServerSnapshotProgressEvent as Progress,
        SavedServerSnapshotQueryParams as Request, SavedServerSnapshotQueryTarget as Target,
        ServerQueryParams, ServerQueryResult, ServerSnapshot, ServerSort,
    },
    steam_launcher::parse_server_address,
};
use chrono::{DateTime, Utc};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

/// Issued at query start, shared by both lists. A late timeout can have a
/// newer wall-clock timestamp than a successful response to a newer query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapshotRefresh {
    epoch: u64,
    sequence: u64,
}

#[derive(Clone, Copy, Debug)]
pub enum DeleteCheck {
    /// A manual selection survives background refreshes, but never an import.
    Content(u64),
    /// A cleanup confirmation also depends on the exact failed recheck.
    Failed(SnapshotRefresh),
}

pub(super) type RefreshOrder = HashMap<(SavedList, String), u64>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SavedList {
    Favorites,
    History,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedRecord {
    pub id: String,
    pub address: String,
    stamp: DateTime<Utc>,
}

impl From<&Favorite> for SavedRecord {
    fn from(row: &Favorite) -> Self {
        Self {
            id: row.id.clone(),
            address: row.address.clone(),
            stamp: row.updated_at,
        }
    }
}

impl From<&HistoryRecord> for SavedRecord {
    fn from(row: &HistoryRecord) -> Self {
        Self {
            id: row.id.clone(),
            address: row.address.clone(),
            stamp: row.connected_at,
        }
    }
}

impl From<&Favorite> for Target {
    fn from(row: &Favorite) -> Self {
        Self {
            address: row.address.clone(),
            server_id: row.server_id.clone(),
            fallback_name: row
                .last_snapshot
                .as_ref()
                .filter(|s| !s.name.trim().is_empty() && s.validate_for(&row.address).is_ok())
                .map(|s| &s.name)
                .or(row.custom_name.as_ref())
                .cloned(),
            fallback_snapshot: row.last_snapshot.clone(),
        }
    }
}

impl From<&HistoryRecord> for Target {
    fn from(row: &HistoryRecord) -> Self {
        Self {
            address: row.address.clone(),
            server_id: row.server_id.clone(),
            fallback_name: Some(row.server_name.clone()),
            fallback_snapshot: row.last_snapshot.clone(),
        }
    }
}

/// Per-request evidence for cleanup. Never infer transport failures from
/// localized strings in saved JSON.
#[derive(Debug, Default)]
pub struct SavedQuery {
    pub snapshots: Vec<ServerSnapshot>,
    pub incomplete: HashSet<String>,
}

impl SavedQuery {
    fn udp(snapshots: Vec<ServerSnapshot>) -> Self {
        // A whole batch without a single reply may be a local network outage.
        let mut incomplete = HashSet::new();
        if snapshots.iter().all(|s| s.last_query_error.is_some()) {
            incomplete.extend(snapshots.iter().map(|s| s.address.clone()));
        }
        Self {
            snapshots,
            incomplete,
        }
    }
}

fn deduplicate(targets: Vec<Target>) -> AppResult<Vec<Target>> {
    let mut indices = HashMap::new();
    let mut unique = Vec::<Target>::new();
    for mut target in targets {
        target.address = parse_server_address(&target.address)?.as_string();
        if target.fallback_snapshot.is_some() && target.matching_snapshot().is_none() {
            target.fallback_snapshot = None;
            target.server_id = None;
        }
        let index = *indices
            .entry(target.address.clone())
            .or_insert(unique.len());
        if index == unique.len() {
            unique.push(target);
        } else {
            // Keep the first progress index, but prefer a validated query port.
            let rank = |t: &Target| {
                t.fallback_snapshot
                    .as_ref()
                    .map(|s| (s.query_port.is_some(), s.last_seen_at))
            };
            if rank(&target) > rank(&unique[index]) {
                unique[index] = target;
            }
        }
    }
    Ok(unique)
}

fn db(error: sqlx::Error) -> AppError {
    AppError::Database(error.to_string())
}

impl Hub {
    pub fn begin_refresh(&self) -> SnapshotRefresh {
        SnapshotRefresh {
            epoch: self.snapshot_epoch(),
            sequence: self.next_refresh.fetch_add(1, Ordering::Relaxed),
        }
    }

    pub fn snapshot_epoch(&self) -> u64 {
        self.snapshot_epoch.load(Ordering::Acquire)
    }

    /// Complete the requested set, independent of the current table page. HTTP misses and
    /// UDP timeouts carry the last matching snapshot forward. No query ever deletes a row.
    pub async fn query_saved(
        &self,
        request: Request,
        progress: Option<SavedSnapshotProgressCallback>,
    ) -> AppResult<Vec<ServerSnapshot>> {
        Ok(self
            .query_saved_with_status(request, progress)
            .await?
            .snapshots)
    }

    pub async fn query_saved_with_status(
        &self,
        mut request: Request,
        progress: Option<SavedSnapshotProgressCallback>,
    ) -> AppResult<SavedQuery> {
        request.targets = deduplicate(request.targets)?;
        if request.targets.is_empty() {
            return Ok(SavedQuery::default());
        }
        let settings = self.settings().await?;
        if settings.use_a2s() && self.offline.is_none() {
            let result = a2s_query::query_saved_server_snapshots(
                request,
                Duration::from_millis(settings.a2s_timeout_ms),
                a2s_query::DEFAULT_BATCH_CONCURRENCY,
                progress,
            )
            .await?;
            return Ok(SavedQuery::udp(result.snapshots));
        }
        let now = Utc::now();
        let mut found = HashMap::new();
        let mut failures = HashMap::new();
        if let Some(offline) = &self.offline {
            let wanted: HashSet<_> = request.targets.iter().map(|t| &t.address).collect();
            for row in &offline.servers {
                if wanted.contains(&row.address) {
                    found.insert(row.address.clone(), row.clone());
                }
            }
        } else {
            // Watch once across every page and chunk. A source switch cancels
            // the entire operation, even after some answers were delivered.
            self.config
                .third_party(async {
                    for chunk in request.targets.chunks(100) {
                        let addresses: Vec<_> = chunk.iter().map(|t| t.address.clone()).collect();
                        if let Err(error) = self
                            .saved_http_chunk(&settings, &addresses, &mut found)
                            .await
                        {
                            for address in addresses {
                                if !found.contains_key(&address) {
                                    failures.insert(address, error.clone());
                                }
                            }
                        }
                    }
                    Ok(())
                })
                .await?;
            if failures.len() == request.targets.len()
                && let Some(error) = failures.remove(&request.targets[0].address)
            {
                return Err(error);
            }
        }
        let total = request.targets.len();
        let mut rows = Vec::with_capacity(total);
        for (index, target) in request.targets.into_iter().enumerate() {
            let row = match found.remove(&target.address) {
                Some(mut snapshot) => {
                    snapshot.query_port = snapshot
                        .query_port
                        .or_else(|| target.matching_snapshot().and_then(|s| s.query_port));
                    if snapshot.name.trim().is_empty()
                        && let Some(name) = target.fallback_name
                    {
                        snapshot.name = name;
                    }
                    snapshot
                }
                None => {
                    let error = failures.get(&target.address).cloned().unwrap_or_else(|| {
                        if settings.use_a2s() {
                            AppError::NetworkTimeout
                        } else {
                            AppError::UpstreamUnavailable("Address missing from server list".into())
                        }
                    });
                    a2s_query::snapshot_from_query_error(target, error, now)?
                }
            };
            if let (Some(emit), Some(id)) = (&progress, &request.request_id) {
                emit(Progress {
                    request_id: id.clone(),
                    index,
                    completed: index + 1,
                    total,
                    page: request.page.max(1),
                    page_size: request.page_size.max(1),
                    refreshed_at: now,
                    snapshot: row.clone(),
                });
            }
            rows.push(row);
        }
        if settings.use_a2s() {
            return Ok(SavedQuery::udp(rows));
        }
        Ok(SavedQuery {
            snapshots: rows,
            incomplete: failures.into_keys().collect(),
        })
    }

    async fn saved_http_chunk(
        &self,
        settings: &AppSettings,
        addresses: &[String],
        found: &mut HashMap<String, ServerSnapshot>,
    ) -> AppResult<()> {
        // Follow the actual page cap. Bound work even if pagination is
        // malformed, without treating an unfinished list as proof of absence.
        let mut pages = 1;
        let before = found.len();
        let mut expected = 0;
        for page in 1..=addresses.len() {
            let result = self.saved_http_page(settings, addresses, page).await?;
            if result.page != page || result.possibly_truncated {
                break;
            }
            if page == 1 {
                expected = result.total;
                pages = expected.div_ceil(result.page_size.max(1)).max(1);
            }
            let empty = result.items.is_empty();
            for row in result.items {
                if addresses.contains(&row.address) {
                    found.insert(row.address.clone(), row);
                }
            }
            let received = found.len() - before;
            if received == addresses.len() || (page == pages && received >= expected) {
                return Ok(());
            }
            if empty || page == pages {
                break;
            }
        }
        Err(AppError::UpstreamUnavailable(
            "Incomplete server list pagination".into(),
        ))
    }

    async fn saved_http_page(
        &self,
        settings: &AppSettings,
        addresses: &[String],
        page: usize,
    ) -> AppResult<ServerQueryResult> {
        let params = ServerQueryParams {
            page,
            page_size: 100,
            filters: Default::default(),
            sort: ServerSort::None,
            addresses: Some(addresses.to_vec()),
        };
        query_third_party_servers(
            &self.pool,
            &self.config,
            &self.clients,
            params,
            settings,
            Instant::now(),
        )
        .await
    }

    /// Only commit the final batch. Serialized with import/source changes and conditional on
    /// the original record, so even an edit back to the same address cannot accept stale work.
    pub async fn save_snapshots(
        &self,
        refresh: SnapshotRefresh,
        list: SavedList,
        records: &[SavedRecord],
        snapshots: &[ServerSnapshot],
    ) -> AppResult<usize> {
        let mut order = self.changes.clone().lock_owned().await;
        if refresh.epoch != self.snapshot_epoch() {
            return Ok(0);
        }
        let mut by_address = HashMap::new();
        for row in snapshots {
            row.validate_address_consistency()
                .map_err(AppError::InvalidAddress)?;
            by_address.entry(&row.address).or_insert(row);
        }
        let mut tx = self.pool.begin_with("BEGIN IMMEDIATE").await.map_err(db)?;
        let mut seen = HashSet::new();
        let mut written = Vec::new();
        for record in records {
            let Some(row) = by_address.get(&record.address) else {
                continue;
            };
            let key = (list, record.id.clone());
            if !seen.insert(&record.id)
                || order
                    .get(&key)
                    .is_some_and(|sequence| *sequence >= refresh.sequence)
            {
                continue;
            }
            let expected = record.stamp.to_rfc3339();
            let changed = match list {
                SavedList::Favorites => {
                    favorites_store::write_snapshot(&mut tx, &record.id, row, Some(&expected))
                        .await?
                }
                SavedList::History => {
                    history_store::write_snapshot(&mut tx, &record.id, row, Some(&expected)).await?
                }
            };
            if changed {
                written.push((key, refresh.sequence));
            }
        }
        // SQLx can finish a submitted COMMIT after cancellation of its
        // caller. Keep the lock until the committed sequence is published,
        // even if the view drops its task during this final await.
        tokio::spawn(async move {
            tx.commit().await.map_err(db)?;
            let saved = written.len();
            order.extend(written);
            Ok(saved)
        })
        .await
        .map_err(|e| AppError::Unexpected(e.to_string()))?
    }

    pub async fn delete_saved(
        &self,
        check: DeleteCheck,
        list: SavedList,
        records: &[SavedRecord],
    ) -> AppResult<()> {
        let mut order = self.changes.lock().await;
        let epoch = match check {
            DeleteCheck::Content(epoch) => epoch,
            DeleteCheck::Failed(refresh) => {
                if records
                    .iter()
                    .any(|row| order.get(&(list, row.id.clone())) != Some(&refresh.sequence))
                {
                    return Err(AppError::SavedDataChanged);
                }
                refresh.epoch
            }
        };
        if epoch != self.snapshot_epoch() {
            return Err(AppError::SavedDataChanged);
        }
        let sql = match list {
            SavedList::Favorites => {
                "DELETE FROM favorites WHERE id = ? AND address = ? AND updated_at = ?
                 AND (NOT ? OR json_type(last_snapshot_json, '$.lastQueryError') = 'text')"
            }
            SavedList::History => {
                "DELETE FROM history_records WHERE id = ? AND address = ? AND connected_at = ?
                 AND (NOT ? OR json_type(last_snapshot_json, '$.lastQueryError') = 'text')"
            }
        };
        let mut tx = self.pool.begin().await.map_err(db)?;
        let mut seen = HashSet::new();
        for row in records {
            if !seen.insert(&row.id) {
                continue;
            }
            let result = sqlx::query(sql)
                .bind(&row.id)
                .bind(&row.address)
                .bind(row.stamp.to_rfc3339())
                .bind(matches!(check, DeleteCheck::Failed(_)))
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            if result.rows_affected() != 1 {
                return Err(AppError::SavedDataChanged);
            }
        }
        tx.commit().await.map_err(db)?;
        for row in records {
            order.remove(&(list, row.id.clone()));
        }
        Ok(())
    }
}
