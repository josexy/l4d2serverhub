use super::SteamList;
use crate::errors::{AppError, AppResult};
use crate::models::ServerSnapshot;
use chrono::Utc;
use std::collections::{hash_map::Entry, HashMap, VecDeque};
use std::future::Future;
use std::time::Instant;
use tokio::task::JoinSet;

// These complementary filters cover occupied servers and all empty servers,
// including custom maps and servers without a recognized game mode.
const FILTERS: [&str; 4] = [
    r"\appid\550\empty\1",
    r"\appid\550\noplayers\1\ngametype\coop",
    r"\appid\550\noplayers\1\gametype\coop\map\c1m1_hotel",
    r"\appid\550\noplayers\1\gametype\coop\nor\1\map\c1m1_hotel",
];
const MAX_CONCURRENT: usize = 4;

#[derive(Default)]
struct Group {
    primary: Option<SteamList>,
    children: [Option<SteamList>; 2],
}

impl Group {
    fn incomplete(&self) -> bool {
        let Some(primary) = &self.primary else {
            return true;
        };
        if !primary.possibly_truncated {
            return false;
        }
        // If the split failed or remained capped, keep the parent's rows and warn.
        let [Some(left), Some(right)] = &self.children else {
            return true;
        };
        left.possibly_truncated
            || right.possibly_truncated
            || left.servers.len() + right.servers.len() < primary.servers.len()
    }
}

// The connection address is also the identity used by favorites and history.
// Keep the entire winning snapshot, including its separate A2S query port.
pub(super) fn deduplicate(
    rows: impl Iterator<Item = ServerSnapshot>,
    capacity: usize,
) -> Vec<ServerSnapshot> {
    let mut servers: Vec<ServerSnapshot> = Vec::with_capacity(capacity);
    let mut positions = HashMap::with_capacity(capacity);
    for server in rows {
        match positions.entry(server.address.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(servers.len());
                servers.push(server);
            }
            Entry::Occupied(slot) => {
                let current = &mut servers[*slot.get()];
                if current.players == 0 && server.players > 0 {
                    *current = server;
                }
            }
        }
    }
    servers
}

// Split a saturated bucket once more. Only allow plain map identifiers in the
// filter, never Steam's backslash separator or a wildcard from a server.
fn split_filters(base: &str, servers: &[ServerSnapshot]) -> [String; 2] {
    let mut counts = HashMap::new();
    for server in servers {
        let map = server.map.as_str();
        if (1..=64).contains(&map.len())
            && map
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        {
            *counts.entry(map).or_insert(0usize) += 1;
        }
    }
    let predicate = match counts.into_iter().max_by_key(|&(map, count)| (count, map)) {
        Some((map, count)) if count < servers.len() => format!(r"\map\{map}"),
        // A single-map bucket cannot be refined by map.
        _ => r"\secure\1".to_string(),
    };
    [
        format!("{base}{predicate}"),
        format!(r"{base}\nor\1{predicate}"),
    ]
}

pub(super) async fn collect<F, Fut>(fetch: F) -> AppResult<SteamList>
where
    F: Fn(String) -> Fut,
    Fut: Future<Output = AppResult<SteamList>> + Send + 'static,
{
    let mut pending: VecDeque<_> = FILTERS
        .iter()
        .enumerate()
        .map(|(index, filter)| (index, None, filter.to_string()))
        .collect();
    let mut groups: [Group; FILTERS.len()] = std::array::from_fn(|_| Group::default());
    let mut running = JoinSet::new();
    let mut first_error = None;
    let mut rate_limited = false;
    let mut requests = 0;
    loop {
        while running.len() < MAX_CONCURRENT {
            let Some((index, child, filter)) = pending.pop_front() else {
                break;
            };
            let request = fetch(filter);
            requests += 1;
            running.spawn(async move {
                let start = Instant::now();
                let result = request.await;
                log::debug!(
                    "Steam group {index} part {child:?}: servers={}, elapsed={}ms",
                    result.as_ref().map_or(0, |list| list.servers.len()),
                    start.elapsed().as_millis()
                );
                (index, child, result)
            });
        }
        let Some(completed) = running.join_next().await else {
            break;
        };
        let (index, child, result) =
            completed.map_err(|_| AppError::Unexpected("Steam group task stopped".into()))?;
        let list = match result {
            Ok(list) => list,
            Err(AppError::SteamKeyRejected) => return Err(AppError::SteamKeyRejected),
            Err(error) => {
                log::warn!("Steam group {index} part {child:?} failed: {error}");
                if matches!(error, AppError::SteamRateLimited) {
                    pending.clear();
                    rate_limited = true;
                }
                first_error.get_or_insert(error);
                continue;
            }
        };
        if let Some(part) = child {
            groups[index].children[part] = Some(list);
        } else {
            if list.possibly_truncated && !rate_limited {
                for (part, filter) in split_filters(FILTERS[index], &list.servers)
                    .into_iter()
                    .enumerate()
                {
                    pending.push_back((index, Some(part), filter));
                }
            }
            groups[index].primary = Some(list);
        }
    }

    let possibly_truncated = groups.iter().any(Group::incomplete);
    // Merge in filter order so completion order never affects sorting or paging.
    // A server can move between buckets while Steam handles the requests.
    let lists: Vec<_> = groups
        .into_iter()
        .flat_map(|group| {
            group
                .primary
                .into_iter()
                .chain(group.children.into_iter().flatten())
        })
        .collect();
    let count = lists.iter().map(|list| list.servers.len()).sum::<usize>();
    let servers = deduplicate(lists.into_iter().flat_map(|list| list.servers), count);
    let duplicates = count - servers.len();
    if servers.is_empty() {
        if rate_limited {
            return Err(AppError::SteamRateLimited);
        }
        if let Some(error) = first_error {
            return Err(error);
        }
    }
    log::info!(
        "Steam groups merged: requests={requests}, duplicates={duplicates}, unique={}",
        servers.len()
    );
    Ok(SteamList {
        servers,
        refreshed_at: Utc::now(),
        loaded: Instant::now(),
        possibly_truncated,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{parse_list, SteamListCache, LIMIT};
    use super::*;
    use crate::models::{ServerFilters, ServerQueryParams, ServerSort};
    use serde_json::json;
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    use std::time::Duration;
    use tokio::sync::Barrier;

    fn batch(rows: &[(u16, u32, &str)]) -> SteamList {
        let servers = rows
            .iter()
            .map(|(port, players, map)| {
                json!({
                    "addr": format!("203.0.113.5:{}", port+1), "gameport": port,
                    "players": players, "max_players": 8, "map": map, "name": "L4D2"
                })
            })
            .collect::<Vec<_>>();
        let body = json!({"response":{"servers":servers}});
        parse_list(body.to_string().as_bytes(), LIMIT).unwrap()
    }

    #[tokio::test]
    async fn four_requests_run_together_merge_in_filter_order_and_share_one_cache() {
        let gate = Arc::new(Barrier::new(4));
        let calls = AtomicUsize::new(0);
        let cache = SteamListCache::default();
        let ttl = Duration::from_secs(60);
        let fetch = |filter: String| {
            let gate = gate.clone();
            calls.fetch_add(1, Ordering::Relaxed);
            async move {
                gate.wait().await;
                let rows: &[(u16, u32, &str)] = match filter.as_str() {
                    r"\appid\550\empty\1" => {
                        tokio::task::yield_now().await;
                        &[(27015, 4, "active"), (27016, 7, "versus")]
                    }
                    r"\appid\550\noplayers\1\ngametype\coop" => {
                        &[(27015, 0, "same"), (27017, 0, "custom")]
                    }
                    r"\appid\550\noplayers\1\gametype\coop\map\c1m1_hotel" => {
                        &[(27018, 0, "c1m1_hotel")]
                    }
                    r"\appid\550\noplayers\1\gametype\coop\nor\1\map\c1m1_hotel" => {
                        &[(27019, 0, "c2m1_highway")]
                    }
                    _ => panic!("unexpected query {filter}"),
                };
                Ok(batch(rows))
            }
        };
        let (first, second) = tokio::time::timeout(Duration::from_secs(3), async {
            tokio::join!(
                cache.load(ttl, true, collect(fetch)),
                cache.load(ttl, false, collect(fetch))
            )
        })
        .await
        .expect("the initial requests must run concurrently");
        let result = first.unwrap();
        assert!(Arc::ptr_eq(&result, &second.unwrap()));
        assert!(!result.possibly_truncated);
        assert_eq!(
            result.servers.iter().map(|s| s.port).collect::<Vec<_>>(),
            [27015, 27016, 27017, 27018, 27019]
        );
        assert_eq!(result.servers[0].players, 4);
        assert_eq!(result.servers[0].query_port.unwrap().get(), 27016);
        let cached = cache.load(ttl, false, collect(fetch)).await.unwrap();
        assert!(Arc::ptr_eq(&result, &cached));
        assert_eq!(calls.load(Ordering::Relaxed), 4);
        let page = cached
            .page(&ServerQueryParams {
                page: 2,
                page_size: 1,
                sort: ServerSort::PlayersDesc,
                addresses: None,
                filters: ServerFilters {
                    show_empty: false,
                    ..Default::default()
                },
            })
            .unwrap();
        assert_eq!(page.total, 2);
        assert_eq!(page.items[0].players, 4);
    }

    #[tokio::test]
    async fn saturated_bucket_is_refined_once_and_preserves_all_unique_rows() {
        let calls = AtomicUsize::new(0);
        let list = collect(|filter| {
            calls.fetch_add(1, Ordering::Relaxed);
            async move {
                let mut result = batch(&[]);
                if filter == FILTERS[0] {
                    result = batch(&[(27015, 1, "hotel"), (27016, 2, "hotel"), (27017, 3, "mall")]);
                    result.possibly_truncated = true;
                } else if filter == format!(r"{}\map\hotel", FILTERS[0]) {
                    result = batch(&[
                        (27015, 1, "hotel"),
                        (27016, 2, "hotel"),
                        (27018, 1, "hotel"),
                    ]);
                } else if filter == format!(r"{}\nor\1\map\hotel", FILTERS[0]) {
                    result = batch(&[(27017, 3, "mall"), (27019, 4, "bridge")]);
                } else {
                    assert!(FILTERS.contains(&filter.as_str()));
                }
                Ok(result)
            }
        })
        .await
        .unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), 6);
        assert_eq!(list.servers.len(), 5);
        assert!(!list.possibly_truncated);
    }

    #[tokio::test]
    async fn bounded_splits_do_not_inject_untrusted_filter_syntax() {
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let calls = AtomicUsize::new(0);
        let list = collect(|filter| {
            let active = active.clone();
            let peak = peak.clone();
            calls.fetch_add(1, Ordering::Relaxed);
            async move {
                assert!(!filter.contains("injected"));
                let count = active.fetch_add(1, Ordering::Relaxed) + 1;
                peak.fetch_max(count, Ordering::Relaxed);
                tokio::task::yield_now().await;
                active.fetch_sub(1, Ordering::Relaxed);
                let mut group = batch(&[(27015, 0, r"injected\appid\999"), (27016, 0, "*")]);
                group.possibly_truncated = true;
                Ok(group)
            }
        })
        .await
        .unwrap();
        assert!(list.possibly_truncated);
        assert_eq!(calls.load(Ordering::Relaxed), FILTERS.len() * 3);
        assert!(peak.load(Ordering::Relaxed) <= MAX_CONCURRENT);
        assert_eq!(list.servers.len(), 2);
    }

    #[tokio::test]
    async fn duplicate_game_addresses_prefer_occupied_snapshot_and_its_query_port() {
        let list = collect(|filter| async move {
            if filter == FILTERS[0] {
                return Ok(batch(&[(27015, 0, "old"), (27016, 2, "other")]));
            }
            let mut changed = batch(&[(27015, 3, "new")]);
            changed.servers[0].query_port = std::num::NonZeroU16::new(27111);
            Ok(changed)
        })
        .await
        .unwrap();
        assert_eq!(list.servers.len(), 2);
        assert_eq!(list.servers[0].map, "new");
        assert_eq!(list.servers[0].query_port.unwrap().get(), 27111);
        assert_eq!(list.servers[1].port, 27016);
    }

    #[tokio::test]
    async fn partial_list_expires_early_even_with_a_long_cache_lifetime() {
        let cache = SteamListCache::default();
        let ttl = Duration::from_secs(60);
        let mut partial = batch(&[(27015, 1, "old")]);
        partial.possibly_truncated = true;
        partial.loaded = Instant::now() - Duration::from_secs(12);
        cache.load(ttl, false, async { Ok(partial) }).await.unwrap();
        let retry = cache
            .load(ttl, false, async { Ok(batch(&[(27015, 2, "new")])) })
            .await
            .unwrap();
        assert_eq!(retry.servers[0].map, "new");
        assert!(!retry.possibly_truncated);
    }

    #[tokio::test]
    async fn partial_outages_are_visible_and_total_failure_is_not_cached_as_empty() {
        let partial = collect(|filter| async move {
            if filter == FILTERS[2] {
                Err(AppError::NetworkTimeout)
            } else {
                Ok(batch(&[(27015, 2, "hotel")]))
            }
        })
        .await
        .unwrap();
        assert!(partial.possibly_truncated);
        assert_eq!(partial.servers.len(), 1);
        let failed = collect(|_| async { Err(AppError::NetworkTimeout) }).await;
        assert!(matches!(failed, Err(AppError::NetworkTimeout)));
        let rejected = collect(|filter| async move {
            if filter == FILTERS[2] {
                Err(AppError::SteamKeyRejected)
            } else {
                Ok(batch(&[(27016, 0, "hotel")]))
            }
        })
        .await;
        assert!(matches!(rejected, Err(AppError::SteamKeyRejected)));
        assert!(matches!(
            collect(|_| async { Err(AppError::SteamRateLimited) }).await,
            Err(AppError::SteamRateLimited)
        ));
    }
}
