mod groups;

use super::{client_builder, split_keywords, steam_filters};
use crate::errors::{AppError, AppResult};
use crate::models::{
    AppSettings, ServerQueryParams, ServerQueryResult, ServerSnapshot, ServerSnapshotInput,
};
use crate::{steam_key, steam_launcher};
use chrono::{DateTime, Utc};
use reqwest::{StatusCode, header::HeaderValue, redirect::Policy};
use serde::Deserialize;
use serde_json::Value;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Mutex, OnceCell, watch};

const ENDPOINT: &str = "https://api.steampowered.com/IGameServersService/GetServerList/v1/";
const LIMIT: usize = 10_000;
const MAX_BODY: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub struct SteamListCache {
    state: Mutex<CacheState>,
    invalidated: watch::Sender<()>,
}

type SharedLoad = Arc<OnceCell<AppResult<Arc<SteamList>>>>;

#[derive(Default)]
struct CacheState {
    last_success: Option<Arc<SteamList>>,
    in_flight: Option<SharedLoad>,
}

struct SteamList {
    servers: Vec<ServerSnapshot>,
    refreshed_at: DateTime<Utc>,
    loaded: Instant,
    possibly_truncated: bool,
}

impl SteamListCache {
    pub async fn clear(&self) {
        let mut state = self.state.lock().await;
        *state = CacheState::default();
        self.invalidated.send_replace(());
    }

    pub(crate) async fn query(
        &self,
        settings: &AppSettings,
        params: &ServerQueryParams,
        force_refresh: bool,
        keys: &steam_key::Credentials,
    ) -> AppResult<ServerQueryResult> {
        settings.validate().map_err(AppError::InvalidSettings)?;
        let list = self
            .load(
                Duration::from_secs(settings.steam_cache_seconds),
                force_refresh,
                async {
                    let key = keys.resolve(None).await?;
                    fetch_groups(settings, &key).await
                },
            )
            .await?;
        list.page(params)
    }

    async fn load(
        &self,
        ttl: Duration,
        force_refresh: bool,
        fetch_list: impl std::future::Future<Output = AppResult<SteamList>>,
    ) -> AppResult<Arc<SteamList>> {
        // Hold the lock only while choosing a shared operation, never during HTTP.
        let (flight, mut invalidated) = {
            let mut state = self.state.lock().await;
            if !force_refresh
                && state.in_flight.is_none()
                && let Some(list) = state.last_success.as_ref().filter(|list| {
                    let lifetime = if list.possibly_truncated {
                        ttl.min(Duration::from_secs(10))
                    } else {
                        ttl
                    };
                    list.loaded.elapsed() < lifetime
                })
            {
                return Ok(Arc::clone(list));
            }
            let flight = state.in_flight.get_or_insert_with(SharedLoad::default);
            (Arc::clone(flight), self.invalidated.subscribe())
        };

        // Share failures as well as successes. A subsequent refresh can retry immediately.
        let result = tokio::select! {
            biased;
            _ = invalidated.changed() => return Err(AppError::UpstreamUnavailable(
                "Steam query settings changed".into(),
            )),
            result = flight.get_or_init(|| async { fetch_list.await.map(Arc::new) }) => result.clone(),
        };
        let mut state = self.state.lock().await;
        if state
            .in_flight
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, &flight))
        {
            state.in_flight = None;
            if let Ok(list) = &result {
                state.last_success = Some(Arc::clone(list));
            }
        }
        result
    }
}

impl SteamList {
    fn page(&self, params: &ServerQueryParams) -> AppResult<ServerQueryResult> {
        page(
            &self.servers,
            params,
            self.refreshed_at,
            self.possibly_truncated,
        )
    }
}

pub(crate) fn page(
    servers: &[ServerSnapshot],
    params: &ServerQueryParams,
    refreshed_at: DateTime<Utc>,
    possibly_truncated: bool,
) -> AppResult<ServerQueryResult> {
    let matches = steam_filters::select(servers, params)?;
    let page_size = params.page_size.max(1);
    let page = params
        .page
        .max(1)
        .min(matches.len().div_ceil(page_size).max(1));
    let total = matches.len();
    let items = matches
        .into_iter()
        .skip((page - 1) * page_size)
        .take(page_size)
        .cloned()
        .collect();
    Ok(ServerQueryResult {
        items,
        page,
        page_size,
        total,
        refreshed_at: Some(refreshed_at),
        possibly_truncated,
    })
}

pub(crate) async fn test_connection(settings: &AppSettings, key: &str) -> AppResult<()> {
    settings.validate().map_err(AppError::InvalidSettings)?;
    let sample = SteamClient::new(settings, key)?
        .fetch(r"\appid\550", 1)
        .await?;
    if sample.servers.is_empty() {
        return Err(AppError::UpstreamUnavailable(
            "Steam returned no L4D2 servers".into(),
        ));
    }
    Ok(())
}

#[derive(Clone)]
struct SteamClient {
    http: reqwest::Client,
    key: HeaderValue,
}

impl SteamClient {
    fn new(settings: &AppSettings, key: &str) -> AppResult<Self> {
        steam_key::validate(key)?;
        let mut key = HeaderValue::from_str(key)
            .map_err(|_| AppError::InvalidSettings("Invalid Steam Web API Key".into()))?;
        key.set_sensitive(true);
        let http = client_builder(
            Duration::from_millis(settings.http_timeout_ms),
            &settings.http_proxy,
        )?
        .gzip(true)
        .redirect(Policy::none())
        .build()
        .map_err(http_error)?;
        Ok(Self { http, key })
    }

    fn request(&self, filter: &str, limit: usize) -> reqwest::RequestBuilder {
        self.http
            .get(ENDPOINT)
            .header("x-webapi-key", self.key.clone())
            .query(&[("filter", filter), ("limit", &limit.to_string())])
    }

    async fn fetch(&self, filter: &str, limit: usize) -> AppResult<SteamList> {
        let mut response = self
            .request(filter, limit)
            .send()
            .await
            .map_err(http_error)?;
        check_status(response.status())?;
        // Cap the decoded body, including compressed Steam responses.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(http_error)? {
            if bytes.len().saturating_add(chunk.len()) > MAX_BODY {
                return Err(AppError::UpstreamUnavailable(
                    "Steam server list is too large".into(),
                ));
            }
            bytes.extend_from_slice(&chunk);
        }
        tokio::task::spawn_blocking(move || parse_list(&bytes, limit))
            .await
            .map_err(|_| AppError::Unexpected("Steam list parser stopped".into()))?
    }
}

async fn fetch_groups(settings: &AppSettings, key: &str) -> AppResult<SteamList> {
    let started_at = Instant::now();
    let client = SteamClient::new(settings, key)?;
    let list = groups::collect(|filter| {
        let client = client.clone();
        async move { client.fetch(&filter, LIMIT).await }
    })
    .await?;
    log::info!(
        "Steam server list fetched: proxy={:?}, servers={}, partial={}, elapsed={}ms",
        settings.http_proxy.mode,
        list.servers.len(),
        list.possibly_truncated,
        started_at.elapsed().as_millis()
    );
    Ok(list)
}

fn http_error(error: reqwest::Error) -> AppError {
    if error.is_timeout() {
        AppError::NetworkTimeout
    } else {
        AppError::SteamUnavailable
    }
}

fn check_status(status: StatusCode) -> AppResult<()> {
    match status {
        StatusCode::OK => Ok(()),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(AppError::SteamKeyRejected),
        StatusCode::TOO_MANY_REQUESTS => Err(AppError::SteamRateLimited),
        _ => Err(AppError::UpstreamUnavailable(format!(
            "Steam returned HTTP {status}"
        ))),
    }
}

#[derive(Deserialize)]
struct SteamServer {
    addr: String,
    #[serde(default)]
    gameport: Option<NonZeroU16>,
    #[serde(default)]
    appid: Option<u32>,
    steamid: Option<String>,
    name: String,
    #[serde(default)]
    map: String,
    players: u32,
    max_players: u32,
    #[serde(default)]
    bots: u32,
    #[serde(default)]
    secure: bool,
    dedicated: Option<bool>,
    os: Option<String>,
    version: Option<String>,
    #[serde(default)]
    gametype: String,
}

impl SteamServer {
    fn from_row(mut row: Value) -> Option<Self> {
        // Steam can encode the same numeric fields as numbers or decimal strings.
        let fields = row.as_object_mut()?;
        for name in ["appid", "gameport", "players", "max_players", "bots"] {
            if let Some(field @ Value::String(_)) = fields.get_mut(name) {
                *field = Value::from(field.as_str()?.parse::<u32>().ok()?);
            }
        }
        for name in ["steamid", "version"] {
            if let Some(field @ Value::Number(_)) = fields.get_mut(name) {
                *field = Value::String(field.as_u64()?.to_string());
            }
        }
        for name in ["secure", "dedicated"] {
            if let Some(field) = fields.get_mut(name) {
                match field {
                    Value::String(s) if s == "1" || s == "true" => *field = Value::Bool(true),
                    Value::String(s) if s == "0" || s == "false" => *field = Value::Bool(false),
                    Value::Number(n) if n.as_u64().is_some_and(|n| n <= 1) => {
                        *field = Value::Bool(n.as_u64() == Some(1))
                    }
                    _ => {}
                }
            }
        }
        serde_json::from_value(row).ok()
    }

    fn snapshot(self, now: DateTime<Utc>) -> Option<ServerSnapshot> {
        if self.appid.is_some_and(|id| id != 550) {
            return None;
        }
        let mut address = steam_launcher::parse_server_address(&self.addr).ok()?;
        let ip = address.ip.parse::<std::net::Ipv4Addr>().ok()?;
        if ip.is_unspecified()
            || ip.is_multicast()
            || ip.is_broadcast()
            || ip.is_loopback()
            || ip.is_private()
            || ip.is_link_local()
        {
            return None;
        }
        let query_port = address.port;
        if let Some(gameport) = self.gameport {
            address.port = gameport.get();
        }
        let mut snapshot = ServerSnapshot::try_new(ServerSnapshotInput {
            server_id: self.steamid,
            address: address.as_string(),
            ip: address.ip,
            port: address.port,
            name: self.name,
            map: self.map,
            mode_tags: split_keywords(&self.gametype),
            game_description: Some("Left 4 Dead 2".into()),
            server_type: self
                .dedicated
                .map(|d| if d { "Dedicated" } else { "Listen" }.into()),
            environment: self.os,
            version: self.version,
            players: self.players,
            max_players: self.max_players,
            bots: self.bots,
            ping_ms: None,
            vac_secured: self.secure,
            last_seen_at: now,
            last_query_error: None,
        })
        .ok()?;
        if query_port != address.port {
            snapshot.query_port = NonZeroU16::new(query_port);
        }
        Some(snapshot)
    }
}

fn parse_list(body: &[u8], limit: usize) -> AppResult<SteamList> {
    let invalid = || AppError::UpstreamUnavailable("Invalid Steam server list response".into());
    let mut envelope: Value = serde_json::from_slice(body).map_err(|_| invalid())?;
    let response = envelope
        .get_mut("response")
        .and_then(Value::as_object_mut)
        .ok_or_else(invalid)?;
    let rows = match response.remove("servers") {
        Some(Value::Array(rows)) => rows,
        None if response.is_empty() => Vec::new(),
        _ => return Err(invalid()),
    };
    let count = rows.len();
    let refreshed_at = Utc::now();
    let snapshots = rows
        .into_iter()
        .take(limit)
        .filter_map(SteamServer::from_row)
        .filter_map(|server| server.snapshot(refreshed_at));
    let servers = groups::deduplicate(snapshots, count.min(limit));
    if count > 0 && servers.is_empty() {
        return Err(invalid());
    }
    Ok(SteamList {
        servers,
        refreshed_at,
        loaded: Instant::now(),
        // Steam also returned 9,999 rows for saturated 10,000-result queries.
        possibly_truncated: count >= limit || (limit == LIMIT && count == LIMIT - 1),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{CustomRulePriority, ServerFilters, ServerSort};

    const SERVERS: &str = r#"{"response":{"servers":[
        {"addr":"203.0.113.1:27016","gameport":27015,"appid":550,"steamid":"90123456789012345",
         "name":"广州 Alpha","players":3,"max_players":4,"map":"c1m1_hotel",
         "gametype":"Coop, secure","secure":true,"dedicated":true,"bots":1},
        {"addr":"203.0.113.2:27015","name":"上海 BETA","players":0,"max_players":8,
         "map":"c1m1_custom","gametype":"supercoop,empty"},
        {"addr":"203.0.113.3:27030","name":"广州 Versus","players":8,"max_players":8,
         "map":"C14M2_LIGHTHOUSE","gametype":"versus"}
    ]}}"#;

    fn params() -> ServerQueryParams {
        ServerQueryParams {
            page: 1,
            page_size: 25,
            filters: ServerFilters::default(),
            sort: ServerSort::None,
            addresses: None,
        }
    }

    #[test]
    fn request_is_steam_only_and_keeps_the_key_out_of_urls_and_debug_output() {
        let key = "ABCD1234ABCD1234ABCD1234ABCD1234";
        let request = SteamClient::new(&AppSettings::default(), key)
            .unwrap()
            .request(r"\appid\550", LIMIT)
            .build()
            .unwrap();
        assert_eq!(request.url().scheme(), "https");
        assert_eq!(request.url().host_str(), Some("api.steampowered.com"));
        assert_eq!(
            request.url().path(),
            "/IGameServersService/GetServerList/v1/"
        );
        let query = request
            .url()
            .query_pairs()
            .collect::<std::collections::HashMap<_, _>>();
        assert_eq!(query["filter"], r"\appid\550");
        assert_eq!(query["limit"], LIMIT.to_string());
        assert!(!query.contains_key("key"));
        let header = &request.headers()["x-webapi-key"];
        assert!(header.is_sensitive());
        assert_eq!(header, key);
        assert!(!format!("{request:?}").contains(key));
        assert!(matches!(
            check_status(StatusCode::FORBIDDEN),
            Err(AppError::SteamKeyRejected)
        ));
        assert!(matches!(
            check_status(StatusCode::TOO_MANY_REQUESTS),
            Err(AppError::SteamRateLimited)
        ));
        assert!(check_status(StatusCode::FOUND).is_err());
    }

    #[test]
    fn preserves_separate_ports_and_detects_partial_lists() {
        let list = parse_list(SERVERS.as_bytes(), 3).unwrap();
        let result = list.page(&params()).unwrap();
        assert!(result.possibly_truncated);
        assert_eq!(result.total, 3);
        let server = &result.items[0];
        assert_eq!(server.address, "203.0.113.1:27015");
        assert_eq!(server.query_port.unwrap().get(), 27016);
        assert_eq!(server.server_id.as_deref(), Some("90123456789012345"));
        assert_eq!(server.mode_tags, ["Coop", "secure"]);
        assert!(server.vac_secured);
        assert_eq!(server.ping_ms, None);
        assert_eq!(result.items[1].query_port, None);
        assert_eq!(result.refreshed_at, Some(server.last_seen_at));
    }

    #[test]
    fn accepts_alternate_steam_scalar_encodings() {
        let row = serde_json::json!({
            "appid":"550", "name":"L4D2", "addr":"203.0.113.1:27016",
            "steamid":90123456789012345_u64, "gameport":"27015",
            "players":"4", "max_players":"8", "bots":"1", "secure":1, "dedicated":"true",
        });
        let server = SteamServer::from_row(row)
            .unwrap()
            .snapshot(Utc::now())
            .unwrap();
        assert_eq!(server.server_id.as_deref(), Some("90123456789012345"));
        assert_eq!(server.players, 4);
        assert!(server.vac_secured);
        assert_eq!(server.port, 27015);
    }

    #[test]
    fn skips_bad_rows_and_duplicates_but_rejects_an_unusable_response() {
        let mut value: Value = serde_json::from_str(SERVERS).unwrap();
        let rows = value["response"]["servers"].as_array_mut().unwrap();
        let valid = rows[0].clone();
        rows.push(valid.clone());
        for (field, bad) in [
            ("addr", serde_json::json!("http://1.2.3.4:21")),
            ("addr", serde_json::json!("127.0.0.1:27015")),
            ("gameport", serde_json::json!(65536)),
            ("gameport", serde_json::json!(0)),
            ("appid", serde_json::json!(730)),
            ("players", serde_json::json!(-1)),
        ] {
            let mut invalid = valid.clone();
            invalid[field] = bad;
            let body = serde_json::json!({"response":{"servers":[invalid]}});
            assert!(parse_list(body.to_string().as_bytes(), LIMIT).is_err());
            rows.push(invalid);
        }
        assert_eq!(
            parse_list(value.to_string().as_bytes(), LIMIT)
                .unwrap()
                .servers
                .len(),
            3
        );
        for body in [
            "<html>",
            "{}",
            r#"{"response":{"servers":{}}}"#,
            r#"{"response":{"error":"bad"}}"#,
        ] {
            assert!(parse_list(body.as_bytes(), LIMIT).is_err());
        }
        assert!(
            parse_list(br#"{"response":{}}"#, LIMIT)
                .unwrap()
                .servers
                .is_empty()
        );
    }

    #[test]
    fn filters_and_sorts_before_paging() {
        let list = parse_list(SERVERS.as_bytes(), LIMIT).unwrap();
        let mut p = params();
        p.page_size = 1;
        p.sort = ServerSort::PlayersDesc;
        p.filters.query = " 广州 ".into();
        let first = list.page(&p).unwrap();
        assert_eq!(first.total, 2);
        assert_eq!(first.items[0].players, 8);
        p.page = 2;
        assert_eq!(list.page(&p).unwrap().items[0].players, 3);
        p.filters.query = "alpha".into();
        p.filters.show_third = false;
        p.filters.mode_selections = vec!["coop".into()];
        assert_eq!(list.page(&p).unwrap().page, 1);
        p.filters.show_online = false;
        assert_eq!(list.page(&p).unwrap().total, 0);
        p.filters = ServerFilters::default();
        p.filters.mode_selections = vec!["unknown".into()];
        p.filters.show_official = false;
        assert_eq!(list.page(&p).unwrap().items[0].name, "上海 BETA");
        p.filters.show_empty = false;
        assert_eq!(list.page(&p).unwrap().total, 0);
        p.filters = ServerFilters::default();
        p.addresses = Some(vec!["203.0.113.3:27030".into()]);
        assert_eq!(list.page(&p).unwrap().items[0].players, 8);
    }

    #[test]
    fn applies_ip_ranges_and_text_rules_with_configured_priority() {
        let list = parse_list(SERVERS.as_bytes(), LIMIT).unwrap();
        let mut p = params();
        p.filters.custom_rules.whitelist.ip = "203.0.113.1:27010-27015,27030".into();
        p.filters.custom_rules.blacklist.text = "/alpha|beta/i".into();
        assert_eq!(list.page(&p).unwrap().total, 0);
        p.filters.custom_rules.priority = CustomRulePriority::Whitelist;
        assert_eq!(list.page(&p).unwrap().total, 1);
        p.filters.custom_rules.whitelist.text = "广州".into();
        assert_eq!(list.page(&p).unwrap().total, 2);
        p.filters.custom_rules.blacklist.text = "/[/".into();
        assert!(list.page(&p).is_err());
        p.filters.custom_rules.blacklist.text.clear();
        p.filters.custom_rules.whitelist.ip = "203.0.113.1:27020-27010".into();
        assert!(list.page(&p).is_err());
    }

    #[tokio::test]
    async fn concurrent_reads_share_one_failure_and_next_request_can_retry() {
        let cache = SteamListCache::default();
        let ttl = Duration::from_secs(60);
        let fetch = || async { panic!("queued reads must not retry the same failed request") };
        let (first, search, refresh) = tokio::join!(
            biased;
            cache.load(ttl, false, async {
                tokio::task::yield_now().await;
                Err(AppError::NetworkTimeout)
            }),
            cache.load(ttl, false, fetch()),
            cache.load(ttl, true, fetch()),
        );
        for result in [first, search, refresh] {
            assert!(matches!(result, Err(AppError::NetworkTimeout)));
        }
        let next = cache
            .load(ttl, false, async { parse_list(SERVERS.as_bytes(), LIMIT) })
            .await
            .unwrap();
        assert_eq!(next.servers.len(), 3);
    }

    #[tokio::test]
    async fn settings_change_drops_outstanding_fetch_and_waiters_before_new_request() {
        let cache = SteamListCache::default();
        let ttl = Duration::from_secs(60);
        let (old, queued, current) = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::join!(
                biased;
                cache.load(ttl, false, std::future::pending()),
                cache.load(ttl, true, async { panic!("old waiter should be cancelled") }),
                async {
                    cache.clear().await;
                    cache.load(ttl, false, async { parse_list(SERVERS.as_bytes(), LIMIT) }).await.unwrap()
                },
            )
        }).await.expect("changing the proxy must not wait for the old network timeout");
        assert!(old.is_err() && queued.is_err());
        let cached = cache
            .load(ttl, false, async {
                panic!("new result should stay cached")
            })
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&current, &cached));
    }

    #[tokio::test]
    async fn cache_coalesces_requests_expires_and_honors_manual_refresh() {
        let cache = SteamListCache::default();
        let ttl = Duration::from_secs(60);
        let load = || async { parse_list(SERVERS.as_bytes(), LIMIT) };
        let (a, b) = tokio::join!(
            cache.load(ttl, false, async {
                tokio::task::yield_now().await;
                load().await
            }),
            cache.load(ttl, false, load())
        );
        let first = a.unwrap();
        assert!(Arc::ptr_eq(&first, &b.unwrap()));
        let manual = cache.load(ttl, true, load()).await.unwrap();
        assert!(!Arc::ptr_eq(&first, &manual));
        let expired = cache.load(Duration::ZERO, false, load()).await.unwrap();
        assert!(!Arc::ptr_eq(&manual, &expired));
        assert!(
            cache
                .load(ttl, true, async { Err(AppError::NetworkTimeout) })
                .await
                .is_err()
        );
        assert!(Arc::ptr_eq(
            &expired,
            &cache.load(ttl, false, load()).await.unwrap()
        ));
        cache.clear().await;
        assert!(!Arc::ptr_eq(
            &expired,
            &cache.load(ttl, false, load()).await.unwrap()
        ));
    }
}
