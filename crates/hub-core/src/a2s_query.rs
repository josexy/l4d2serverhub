use crate::errors::{AppError, AppResult};
use crate::models::{
    SavedServerSnapshotProgressEvent, SavedServerSnapshotQueryParams,
    SavedServerSnapshotQueryResult, SavedServerSnapshotQueryTarget, ServerDetails, ServerPlayer,
    ServerQueryResult, ServerSnapshot, ServerSnapshotInput, format_player_duration,
};
use crate::steam_launcher;
use chrono::{DateTime, Utc};
use std::collections::{HashMap, VecDeque};
use std::io::ErrorKind;
use std::net::SocketAddr;
use std::num::NonZeroU16;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::net::{UdpSocket, lookup_host};
use tokio::time::{self, Instant as TokioInstant};

const SIMPLE_RESPONSE_HEADER: i32 = -1;
const SPLIT_RESPONSE_HEADER: i32 = -2;
const CHALLENGE_RESPONSE: u8 = 0x41;
const INFO_RESPONSE: u8 = 0x49;
const PLAYER_RESPONSE: u8 = 0x44;
const A2S_INFO: u8 = 0x54;
const A2S_PLAYER: u8 = 0x55;
const DEFAULT_CHALLENGE: i32 = -1;
const MAX_PACKET_SIZE: usize = 1400;
const MAX_SPLIT_PACKETS: usize = 15;
pub const DEFAULT_BATCH_CONCURRENCY: usize = 64;

pub type SavedSnapshotProgressCallback =
    Arc<dyn Fn(SavedServerSnapshotProgressEvent) + Send + Sync + 'static>;

#[derive(Debug, Clone, PartialEq)]
struct A2sInfo {
    name: String,
    map: String,
    game_description: String,
    players: u8,
    max_players: u8,
    bots: u8,
    server_type: String,
    environment: String,
    vac_secured: bool,
    version: String,
    keywords: Vec<String>,
}

pub async fn query_server_details(
    address: &str,
    server_id: Option<&str>,
    fallback_name: Option<&str>,
    query_port: Option<NonZeroU16>,
    timeout: Duration,
) -> AppResult<ServerDetails> {
    let parsed = steam_launcher::parse_server_address(address)?;
    let normalized_address = parsed.as_string();
    let socket_address = resolve_query_address(&parsed, query_port, timeout).await?;
    log::debug!(
        "A2S details query starting: address='{}', timeout={}ms",
        normalized_address,
        timeout.as_millis()
    );
    let socket = UdpSocket::bind("0.0.0.0:0").await.map_err(|err| {
        AppError::UpstreamUnavailable(format!("failed to bind UDP socket: {err}"))
    })?;
    log::trace!(
        "A2S details UDP socket bound: local={}",
        socket
            .local_addr()
            .map(|address| address.to_string())
            .unwrap_or_else(|err| format!("unknown ({err})"))
    );
    socket.connect(socket_address).await.map_err(|err| {
        AppError::UpstreamUnavailable(format!("failed to connect UDP socket: {err}"))
    })?;

    let started_at = Instant::now();
    let info = query_info(&socket, timeout).await?;
    let ping_ms = u32::try_from(started_at.elapsed().as_millis()).unwrap_or(u32::MAX);
    let players = query_players(&socket, timeout).await?;
    let mut snapshot = snapshot_from_info(
        parsed,
        normalized_address,
        server_id,
        fallback_name,
        info,
        ping_ms,
    )?;
    snapshot.query_port = query_port;

    log::info!(
        "A2S details query completed: address='{}', players={}, listed_players={}, ping={}ms",
        snapshot.address,
        snapshot.players,
        players.len(),
        ping_ms
    );

    Ok(ServerDetails { snapshot, players })
}

pub async fn query_server_snapshot(
    address: &str,
    server_id: Option<&str>,
    fallback_name: Option<&str>,
    timeout: Duration,
) -> AppResult<ServerSnapshot> {
    let parsed = steam_launcher::parse_server_address(address)?;
    let normalized_address = parsed.as_string();
    let socket_address = resolve_socket_address(&normalized_address, timeout).await?;
    log::debug!(
        "A2S snapshot query starting: address='{}', timeout={}ms",
        normalized_address,
        timeout.as_millis()
    );
    let socket = UdpSocket::bind("0.0.0.0:0").await.map_err(|err| {
        AppError::UpstreamUnavailable(format!("failed to bind UDP socket: {err}"))
    })?;
    socket.connect(socket_address).await.map_err(|err| {
        AppError::UpstreamUnavailable(format!("failed to connect UDP socket: {err}"))
    })?;

    let started_at = Instant::now();
    let info = query_info(&socket, timeout).await?;
    let ping_ms = u32::try_from(started_at.elapsed().as_millis()).unwrap_or(u32::MAX);
    log::debug!(
        "A2S snapshot query completed: address='{}', ping={}ms",
        normalized_address,
        ping_ms
    );
    snapshot_from_info(
        parsed,
        normalized_address,
        server_id,
        fallback_name,
        info,
        ping_ms,
    )
}

pub async fn query_saved_server_snapshots(
    params: SavedServerSnapshotQueryParams,
    timeout: Duration,
    concurrency: usize,
    on_progress: Option<SavedSnapshotProgressCallback>,
) -> AppResult<SavedServerSnapshotQueryResult> {
    let total = params.targets.len();
    let page = params.page.max(1);
    let page_size = params.page_size.max(1);
    let request_id = params
        .request_id
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty());
    let refreshed_at = Utc::now();
    log::info!(
        "A2S saved snapshot batch starting: targets={}, page={}, page_size={}, timeout={}ms, concurrency={}",
        total,
        page,
        page_size,
        timeout.as_millis(),
        concurrency.max(1)
    );
    let worker = SavedSnapshotWorker::new(SavedSnapshotWorkerConfig {
        timeout,
        concurrency,
        refreshed_at,
        page,
        page_size,
        total,
        request_id,
        on_progress,
    })
    .await?;
    let snapshots = worker.query(params.targets).await?;
    let start = (page - 1).saturating_mul(page_size).min(snapshots.len());
    let end = start.saturating_add(page_size).min(snapshots.len());
    let page_items = snapshots[start..end].to_vec();

    let failed = snapshots
        .iter()
        .filter(|snapshot| snapshot.last_query_error.is_some())
        .count();
    log::info!(
        "A2S saved snapshot batch completed: targets={}, snapshots={}, failed={}, page_items={}",
        total,
        snapshots.len(),
        failed,
        page_items.len()
    );

    Ok(SavedServerSnapshotQueryResult {
        page_result: ServerQueryResult {
            possibly_truncated: false,
            items: page_items,
            page,
            page_size,
            total,
            refreshed_at: Some(refreshed_at),
        },
        snapshots,
    })
}

struct SavedSnapshotWorker {
    socket: UdpSocket,
    timeout: Duration,
    concurrency: usize,
    refreshed_at: DateTime<Utc>,
    page: usize,
    page_size: usize,
    total: usize,
    completed: usize,
    request_id: Option<String>,
    on_progress: Option<SavedSnapshotProgressCallback>,
    queue: VecDeque<SavedSnapshotJob>,
    pending: HashMap<SocketAddr, PendingInfoQuery>,
    snapshots: Vec<Option<ServerSnapshot>>,
}

struct SavedSnapshotWorkerConfig {
    timeout: Duration,
    concurrency: usize,
    refreshed_at: DateTime<Utc>,
    page: usize,
    page_size: usize,
    total: usize,
    request_id: Option<String>,
    on_progress: Option<SavedSnapshotProgressCallback>,
}

struct SavedSnapshotJob {
    index: usize,
    target: SavedServerSnapshotQueryTarget,
    parsed: crate::models::ServerAddress,
    normalized_address: String,
    socket_address: SocketAddr,
}

struct PendingInfoQuery {
    job: SavedSnapshotJob,
    sent_at: Instant,
    deadline: TokioInstant,
    challenged: bool,
    split: Option<SplitAssembly>,
}

struct SplitAssembly {
    id: i32,
    parts: Vec<Option<Vec<u8>>>,
}

impl SavedSnapshotWorker {
    async fn new(config: SavedSnapshotWorkerConfig) -> AppResult<Self> {
        let socket = UdpSocket::bind("0.0.0.0:0").await.map_err(|err| {
            AppError::UpstreamUnavailable(format!("failed to bind UDP socket: {err}"))
        })?;
        log::debug!(
            "A2S saved snapshot worker socket bound: local={}, timeout={}ms, concurrency={}",
            socket
                .local_addr()
                .map(|address| address.to_string())
                .unwrap_or_else(|err| format!("unknown ({err})")),
            config.timeout.as_millis(),
            config.concurrency.max(1)
        );

        Ok(Self {
            socket,
            timeout: config.timeout,
            concurrency: config.concurrency.max(1),
            refreshed_at: config.refreshed_at,
            page: config.page,
            page_size: config.page_size,
            total: config.total,
            completed: 0,
            request_id: config.request_id,
            on_progress: config.on_progress,
            queue: VecDeque::new(),
            pending: HashMap::new(),
            snapshots: Vec::new(),
        })
    }

    async fn query(
        mut self,
        targets: Vec<SavedServerSnapshotQueryTarget>,
    ) -> AppResult<Vec<ServerSnapshot>> {
        self.snapshots = vec![None; targets.len()];
        let mut targets = targets.into_iter().enumerate();
        let mut resolving = tokio::task::JoinSet::new();
        // On Windows a short receive buffer can fail before we even learn
        // the sender. Read the whole datagram, then enforce our protocol cap.
        let mut packet = vec![0; u16::MAX as usize];
        loop {
            self.expire_timed_out_queries()?;
            self.start_available_queries().await?;
            while resolving.len() + self.queue.len() + self.pending.len() < self.concurrency {
                let Some((index, target)) = targets.next() else {
                    break;
                };
                let timeout = self.timeout;
                resolving
                    .spawn(async move { (index, Self::prepare_job(index, target, timeout).await) });
            }
            if resolving.is_empty() && self.pending.is_empty() && self.queue.is_empty() {
                break;
            }
            let deadline = self.next_deadline();
            tokio::select! {
                biased;
                _ = time::sleep_until(deadline.unwrap_or_else(TokioInstant::now)), if deadline.is_some() => {}
                Some(result) = resolving.join_next(), if !resolving.is_empty() => {
                    let (index, result) = result.map_err(|e| AppError::Unexpected(e.to_string()))?;
                    match result {
                        Ok(job) => self.queue.push_back(job),
                        Err(failure) => {
                            let (target, error) = *failure;
                            self.store_snapshot(index, snapshot_from_query_error(target, error, self.refreshed_at)?);
                        }
                    }
                }
                received = self.socket.recv_from(&mut packet), if !self.pending.is_empty() => {
                    let (size, address) = match received {
                        Ok(info) => info,
                        Err(err) if err.kind() == ErrorKind::ConnectionReset => continue,
                        Err(err) => return Err(AppError::UpstreamUnavailable(format!(
                            "failed to receive A2S response: {err}"
                        ))),
                    };
                    if let Err(error) = self.handle_packet(address, &packet[..size]).await {
                        self.finish_with_error(address, error)?;
                    }
                }
            }
        }

        let completed = self
            .snapshots
            .iter()
            .filter(|snapshot| snapshot.is_some())
            .count();
        log::debug!(
            "A2S saved snapshot worker finished: completed={}, pending=0, queued=0",
            completed
        );
        Ok(self.snapshots.into_iter().flatten().collect())
    }

    async fn prepare_job(
        index: usize,
        target: SavedServerSnapshotQueryTarget,
        timeout: Duration,
    ) -> Result<SavedSnapshotJob, Box<(SavedServerSnapshotQueryTarget, AppError)>> {
        let parsed = match steam_launcher::parse_server_address(&target.address) {
            Ok(parsed) => parsed,
            Err(error) => return Err(Box::new((target, error))),
        };
        let normalized_address = parsed.as_string();
        let query_port = target.matching_snapshot().and_then(|s| s.query_port);
        let socket_address = match resolve_query_address(&parsed, query_port, timeout).await {
            Ok(address) => address,
            Err(error) => return Err(Box::new((target, error))),
        };

        Ok(SavedSnapshotJob {
            index,
            target,
            parsed,
            normalized_address,
            socket_address,
        })
    }

    async fn start_available_queries(&mut self) -> AppResult<()> {
        while self.pending.len() < self.concurrency {
            let Some(position) = self
                .queue
                .iter()
                .position(|job| !self.pending.contains_key(&job.socket_address))
            else {
                break;
            };
            let job = self.queue.remove(position).ok_or_else(|| {
                AppError::Unexpected("failed to remove queued A2S job".to_string())
            })?;

            let deadline = TokioInstant::now() + self.timeout;
            if let Err(error) = self
                .send_info_request(job.socket_address, None, deadline)
                .await
            {
                log::warn!(
                    "A2S saved snapshot send failed: index={}, address='{}', error={}",
                    job.index,
                    job.normalized_address,
                    error
                );
                self.store_snapshot(
                    job.index,
                    snapshot_from_query_error(job.target, error, self.refreshed_at)?,
                );
                continue;
            }

            let job_index = job.index;
            let job_address = job.normalized_address.clone();
            let job_socket_address = job.socket_address;
            self.pending.insert(
                job_socket_address,
                PendingInfoQuery {
                    job,
                    sent_at: Instant::now(),
                    deadline,
                    challenged: false,
                    split: None,
                },
            );
            log::trace!(
                "A2S_INFO request sent: index={}, address='{}', socket={}, challenged=false",
                job_index,
                job_address,
                job_socket_address
            );
        }

        Ok(())
    }

    async fn send_info_request(
        &self,
        address: SocketAddr,
        challenge: Option<i32>,
        deadline: TokioInstant,
    ) -> AppResult<()> {
        time::timeout_at(
            deadline,
            self.socket.send_to(&info_request(challenge), address),
        )
        .await
        .map_err(|_| AppError::NetworkTimeout)?
        .map(|_| ())
        .map_err(|err| AppError::UpstreamUnavailable(format!("failed to send A2S query: {err}")))
    }

    async fn handle_packet(&mut self, address: SocketAddr, packet: &[u8]) -> AppResult<()> {
        let Some(pending) = self.pending.get_mut(&address) else {
            return Ok(());
        };
        let Some(payload) = parse_packet(packet, &mut pending.split)? else {
            return Ok(());
        };
        if payload.first().copied() == Some(CHALLENGE_RESPONSE) {
            let challenge = ByteReader::new(&payload[1..]).read_i32()?;
            if pending.challenged {
                return Err(AppError::UpstreamUnavailable(
                    "A2S_INFO returned repeated challenge".into(),
                ));
            }
            pending.challenged = true;
            pending.split = None;
            let deadline = pending.deadline;
            return self
                .send_info_request(address, Some(challenge), deadline)
                .await;
        }

        self.finish_with_info(address, parse_info_response(&payload)?)
    }

    fn finish_with_info(&mut self, address: SocketAddr, info: A2sInfo) -> AppResult<()> {
        let pending = self
            .pending
            .get(&address)
            .ok_or_else(|| AppError::Unexpected("A2S pending query disappeared".to_string()))?;
        let ping_ms = u32::try_from(pending.sent_at.elapsed().as_millis()).unwrap_or(u32::MAX);
        let mut snapshot = snapshot_from_info(
            pending.job.parsed.clone(),
            pending.job.normalized_address.clone(),
            pending.job.target.server_id.as_deref(),
            pending.job.target.fallback_name.as_deref(),
            info,
            ping_ms,
        )?;
        if address.port() != snapshot.port {
            snapshot.query_port = NonZeroU16::new(address.port());
        }
        log::debug!(
            "A2S saved snapshot query completed: index={}, address='{}', ping={}ms",
            pending.job.index,
            snapshot.address,
            ping_ms
        );
        let index = pending.job.index;
        self.pending.remove(&address);
        self.store_snapshot(index, snapshot);
        Ok(())
    }

    fn finish_with_error(&mut self, address: SocketAddr, error: AppError) -> AppResult<()> {
        let pending = self
            .pending
            .remove(&address)
            .ok_or_else(|| AppError::Unexpected("A2S pending query disappeared".to_string()))?;
        log::warn!(
            "A2S saved snapshot query failed: index={}, address='{}', error={}",
            pending.job.index,
            pending.job.normalized_address,
            error
        );
        let snapshot = snapshot_from_query_error(pending.job.target, error, self.refreshed_at)?;
        self.store_snapshot(pending.job.index, snapshot);
        Ok(())
    }

    fn expire_timed_out_queries(&mut self) -> AppResult<()> {
        let now = TokioInstant::now();
        let expired = self
            .pending
            .iter()
            .filter_map(|(address, pending)| (pending.deadline <= now).then_some(*address))
            .collect::<Vec<_>>();

        for address in expired {
            if let Some(pending) = self.pending.get(&address) {
                log::warn!(
                    "A2S saved snapshot query timed out: index={}, address='{}', timeout={}ms",
                    pending.job.index,
                    pending.job.normalized_address,
                    self.timeout.as_millis()
                );
            }
            self.finish_with_error(address, AppError::NetworkTimeout)?;
        }

        Ok(())
    }

    fn next_deadline(&self) -> Option<TokioInstant> {
        self.pending.values().map(|pending| pending.deadline).min()
    }

    fn store_snapshot(&mut self, index: usize, snapshot: ServerSnapshot) {
        if let Some(slot) = self.snapshots.get_mut(index) {
            if slot.is_none() {
                self.completed += 1;
            }
            *slot = Some(snapshot);
            self.emit_progress(index);
        }
    }

    fn emit_progress(&self, index: usize) {
        let (Some(request_id), Some(on_progress), Some(snapshot)) = (
            self.request_id.as_ref(),
            self.on_progress.as_ref(),
            self.snapshots
                .get(index)
                .and_then(|snapshot| snapshot.as_ref()),
        ) else {
            return;
        };

        on_progress(SavedServerSnapshotProgressEvent {
            request_id: request_id.clone(),
            index,
            completed: self.completed,
            total: self.total,
            page: self.page,
            page_size: self.page_size,
            refreshed_at: self.refreshed_at,
            snapshot: snapshot.clone(),
        });
    }
}

impl SplitAssembly {
    fn push(state: &mut Option<Self>, part: SplitPacket) -> AppResult<Option<Vec<u8>>> {
        let assembly = state.get_or_insert_with(|| Self {
            id: part.id,
            parts: vec![None; usize::from(part.total)],
        });
        if assembly.id != part.id {
            return Err(AppError::UpstreamUnavailable(
                "A2S split response changed split_id".into(),
            ));
        }
        if assembly.parts.len() != usize::from(part.total) {
            return Err(AppError::UpstreamUnavailable(
                "A2S split response changed packet count".into(),
            ));
        }
        insert_split_part(&mut assembly.parts, part)?;
        if assembly.parts.iter().any(Option::is_none) {
            return Ok(None);
        }
        let mut payload: Vec<u8> = assembly.parts.iter().flatten().flatten().copied().collect();
        let header = SIMPLE_RESPONSE_HEADER.to_le_bytes();
        if payload.starts_with(&header) {
            payload.drain(..header.len());
        }
        Ok(Some(payload))
    }
}

fn parse_packet(packet: &[u8], split: &mut Option<SplitAssembly>) -> AppResult<Option<Vec<u8>>> {
    if packet.len() > MAX_PACKET_SIZE {
        return Err(AppError::UpstreamUnavailable("Oversized A2S packet".into()));
    }
    match ByteReader::new(packet).read_i32()? {
        SIMPLE_RESPONSE_HEADER if split.is_none() => Ok(Some(packet[4..].to_vec())),
        SIMPLE_RESPONSE_HEADER => Err(AppError::UpstreamUnavailable(
            "A2S split response contained a non-split packet".into(),
        )),
        SPLIT_RESPONSE_HEADER => SplitAssembly::push(split, parse_split_packet(packet)?),
        value => Err(AppError::UpstreamUnavailable(format!(
            "A2S response had unsupported header {value}"
        ))),
    }
}

fn snapshot_from_info(
    parsed: crate::models::ServerAddress,
    normalized_address: String,
    server_id: Option<&str>,
    fallback_name: Option<&str>,
    info: A2sInfo,
    ping_ms: u32,
) -> AppResult<ServerSnapshot> {
    let name = if info.name.trim().is_empty() {
        fallback_name
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or("")
            .to_string()
    } else {
        info.name.clone()
    };

    ServerSnapshot::try_new(ServerSnapshotInput {
        server_id: server_id
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_string),
        address: normalized_address,
        ip: parsed.ip,
        port: parsed.port,
        name,
        map: info.map,
        mode_tags: info.keywords,
        game_description: Some(info.game_description),
        server_type: Some(info.server_type),
        environment: Some(info.environment),
        version: Some(info.version),
        players: u32::from(info.players),
        max_players: u32::from(info.max_players),
        bots: u32::from(info.bots),
        ping_ms: Some(ping_ms),
        vac_secured: info.vac_secured,
        last_seen_at: Utc::now(),
        last_query_error: None,
    })
    .map_err(AppError::Unexpected)
}

pub(crate) fn snapshot_from_query_error(
    target: SavedServerSnapshotQueryTarget,
    error: AppError,
    refreshed_at: chrono::DateTime<Utc>,
) -> AppResult<ServerSnapshot> {
    let message = crate::errors::query_error_summary(&error.to_string());
    if let Some(mut snapshot) = target.matching_snapshot().cloned() {
        if target
            .server_id
            .as_deref()
            .is_some_and(|value| !value.trim().is_empty())
        {
            snapshot.server_id = target.server_id;
        }
        snapshot.last_seen_at = refreshed_at;
        snapshot.last_query_error = Some(message);
        return Ok(snapshot);
    }

    let parsed = steam_launcher::parse_server_address(&target.address)?;
    let normalized_address = parsed.as_string();
    ServerSnapshot::try_new(ServerSnapshotInput {
        server_id: target
            .server_id
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty()),
        address: normalized_address,
        ip: parsed.ip,
        port: parsed.port,
        name: target
            .fallback_name
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| target.address.trim().to_string()),
        map: String::new(),
        mode_tags: Vec::new(),
        game_description: None,
        server_type: None,
        environment: None,
        version: None,
        players: 0,
        max_players: 0,
        bots: 0,
        ping_ms: None,
        vac_secured: false,
        last_seen_at: refreshed_at,
        last_query_error: Some(message),
    })
    .map_err(AppError::Unexpected)
}

async fn resolve_query_address(
    parsed: &crate::models::ServerAddress,
    query_port: Option<NonZeroU16>,
    timeout: Duration,
) -> AppResult<SocketAddr> {
    let port = query_port.map_or(parsed.port, NonZeroU16::get);
    resolve_socket_address(&format!("{}:{port}", parsed.ip), timeout).await
}

async fn resolve_socket_address(address: &str, timeout: Duration) -> AppResult<SocketAddr> {
    resolve_ipv4(address, timeout, lookup_host(address)).await
}

async fn resolve_ipv4<I: Iterator<Item = SocketAddr>>(
    address: &str,
    timeout: Duration,
    lookup: impl Future<Output = std::io::Result<I>>,
) -> AppResult<SocketAddr> {
    time::timeout(timeout, lookup)
        .await
        .map_err(|_| AppError::NetworkTimeout)?
        .map_err(|err| AppError::InvalidAddress(format!("{address}: {err}")))?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| AppError::InvalidAddress(format!("No IPv4 address for {address}")))
}

async fn query_info(socket: &UdpSocket, timeout: Duration) -> AppResult<A2sInfo> {
    let deadline = TokioInstant::now() + timeout;
    let request = info_request(None);
    match send_query(socket, &request, deadline).await? {
        QueryResponse::Payload(payload) => parse_info_response(&payload),
        QueryResponse::Challenge(challenge) => {
            let request = info_request(Some(challenge));
            match send_query(socket, &request, deadline).await? {
                QueryResponse::Payload(payload) => parse_info_response(&payload),
                QueryResponse::Challenge(_) => Err(AppError::UpstreamUnavailable(
                    "A2S_INFO returned repeated challenge".to_string(),
                )),
            }
        }
    }
}

async fn query_players(socket: &UdpSocket, timeout: Duration) -> AppResult<Vec<ServerPlayer>> {
    let deadline = TokioInstant::now() + timeout;
    let request = player_request(DEFAULT_CHALLENGE);
    match send_query(socket, &request, deadline).await? {
        QueryResponse::Payload(payload) => parse_player_response(&payload),
        QueryResponse::Challenge(challenge) => {
            let request = player_request(challenge);
            match send_query(socket, &request, deadline).await? {
                QueryResponse::Payload(payload) => parse_player_response(&payload),
                QueryResponse::Challenge(_) => Err(AppError::UpstreamUnavailable(
                    "A2S_PLAYER returned repeated challenge".to_string(),
                )),
            }
        }
    }
}

fn info_request(challenge: Option<i32>) -> Vec<u8> {
    let mut request = Vec::from(SIMPLE_RESPONSE_HEADER.to_le_bytes());
    request.push(A2S_INFO);
    request.extend_from_slice(b"Source Engine Query\0");
    if let Some(challenge) = challenge {
        request.extend_from_slice(&challenge.to_le_bytes());
    }
    request
}

fn player_request(challenge: i32) -> Vec<u8> {
    let mut request = Vec::from(SIMPLE_RESPONSE_HEADER.to_le_bytes());
    request.push(A2S_PLAYER);
    request.extend_from_slice(&challenge.to_le_bytes());
    request
}

enum QueryResponse {
    Payload(Vec<u8>),
    Challenge(i32),
}

async fn send_query(
    socket: &UdpSocket,
    request: &[u8],
    deadline: TokioInstant,
) -> AppResult<QueryResponse> {
    time::timeout_at(deadline, socket.send(request))
        .await
        .map_err(|_| AppError::NetworkTimeout)?
        .map_err(|err| AppError::UpstreamUnavailable(format!("failed to send A2S query: {err}")))?;
    let payload = receive_payload(socket, deadline).await?;
    if payload.first().copied() == Some(CHALLENGE_RESPONSE) {
        let mut reader = ByteReader::new(&payload[1..]);
        let challenge = reader.read_i32()?;
        log::debug!("A2S query challenge received: challenge={challenge}");
        return Ok(QueryResponse::Challenge(challenge));
    }

    Ok(QueryResponse::Payload(payload))
}

async fn receive_payload(socket: &UdpSocket, deadline: TokioInstant) -> AppResult<Vec<u8>> {
    let mut packet = [0; MAX_PACKET_SIZE + 1];
    let mut split = None;
    loop {
        let size = receive_packet(socket, &mut packet, deadline).await?;
        if let Some(payload) = parse_packet(&packet[..size], &mut split)? {
            return Ok(payload);
        }
    }
}

async fn receive_packet(
    socket: &UdpSocket,
    buffer: &mut [u8],
    deadline: TokioInstant,
) -> AppResult<usize> {
    if TokioInstant::now() >= deadline {
        return Err(AppError::NetworkTimeout);
    }
    time::timeout_at(deadline, socket.recv(buffer))
        .await
        .map_err(|_| AppError::NetworkTimeout)?
        .map_err(|err| {
            AppError::UpstreamUnavailable(format!("failed to receive A2S response: {err}"))
        })
}

#[derive(Debug)]
struct SplitPacket {
    id: i32,
    total: u8,
    number: u8,
    payload: Vec<u8>,
}

fn parse_split_packet(packet: &[u8]) -> AppResult<SplitPacket> {
    let mut reader = ByteReader::new(packet);
    let header = reader.read_i32()?;
    if header != SPLIT_RESPONSE_HEADER {
        return Err(AppError::UpstreamUnavailable(
            "A2S split response contained a non-split packet".to_string(),
        ));
    }

    let id = reader.read_i32()?;
    if (id as u32 & 0x8000_0000) != 0 {
        return Err(AppError::UpstreamUnavailable(
            "compressed A2S split packets are not supported".to_string(),
        ));
    }

    let total = reader.read_u8()?;
    let number = reader.read_u8()?;
    let _size = reader.read_u16()?;
    if total == 0 || usize::from(total) > MAX_SPLIT_PACKETS || number >= total {
        return Err(AppError::UpstreamUnavailable(
            "A2S split response had invalid packet numbering".to_string(),
        ));
    }

    Ok(SplitPacket {
        id,
        total,
        number,
        payload: reader.remaining().to_vec(),
    })
}

fn insert_split_part(parts: &mut [Option<Vec<u8>>], part: SplitPacket) -> AppResult<()> {
    let slot = parts.get_mut(usize::from(part.number)).ok_or_else(|| {
        AppError::UpstreamUnavailable("A2S split packet index out of range".to_string())
    })?;
    if slot.is_some() {
        return Err(AppError::UpstreamUnavailable(
            "A2S split response repeated a packet".to_string(),
        ));
    }
    *slot = Some(part.payload);
    Ok(())
}

fn parse_info_response(payload: &[u8]) -> AppResult<A2sInfo> {
    let mut reader = ByteReader::new(payload);
    let response_type = reader.read_u8()?;
    if response_type != INFO_RESPONSE {
        return Err(AppError::UpstreamUnavailable(format!(
            "A2S_INFO returned unexpected response type 0x{response_type:02x}"
        )));
    }

    let _protocol = reader.read_u8()?;
    let name = reader.read_cstring()?;
    let map = reader.read_cstring()?;
    let _folder = reader.read_cstring()?;
    let game_description = reader.read_cstring()?;
    let _app_id = reader.read_u16()?;
    let players = reader.read_u8()?;
    let max_players = reader.read_u8()?;
    let bots = reader.read_u8()?;
    let server_type = describe_server_type(reader.read_u8()?);
    let environment = describe_environment(reader.read_u8()?);
    let _visibility = reader.read_u8()?;
    let vac_secured = reader.read_u8()? != 0;
    let version = reader.read_cstring()?;
    let mut keywords = Vec::new();

    if !reader.is_empty() {
        let edf = reader.read_u8()?;
        if edf & 0x80 != 0 {
            let _port = reader.read_u16()?;
        }
        if edf & 0x10 != 0 {
            let _steam_id = reader.read_u64()?;
        }
        if edf & 0x40 != 0 {
            let _spectator_port = reader.read_u16()?;
            let _spectator_name = reader.read_cstring()?;
        }
        if edf & 0x20 != 0 {
            keywords = split_keywords(&reader.read_cstring()?);
        }
        if edf & 0x01 != 0 {
            let _game_id = reader.read_u64()?;
        }
    }

    Ok(A2sInfo {
        name,
        map,
        game_description,
        players,
        max_players,
        bots,
        server_type,
        environment,
        vac_secured,
        version,
        keywords,
    })
}

fn parse_player_response(payload: &[u8]) -> AppResult<Vec<ServerPlayer>> {
    let mut reader = ByteReader::new(payload);
    let response_type = reader.read_u8()?;
    if response_type != PLAYER_RESPONSE {
        return Err(AppError::UpstreamUnavailable(format!(
            "A2S_PLAYER returned unexpected response type 0x{response_type:02x}"
        )));
    }

    let count = reader.read_u8()?;
    let mut players = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let _index = reader.read_u8()?;
        let name = reader.read_cstring()?;
        let score = reader.read_i32()?;
        let duration_sec = reader.read_f32()?;
        players.push(ServerPlayer {
            name,
            score,
            duration_sec,
            duration_formatted: format_player_duration(f64::from(duration_sec)),
        });
    }

    Ok(players)
}

fn describe_server_type(value: u8) -> String {
    match value as char {
        'd' => "Dedicated".to_string(),
        'l' => "Listen".to_string(),
        'p' => "SourceTV".to_string(),
        other => other.to_string(),
    }
}

fn describe_environment(value: u8) -> String {
    match value as char {
        'l' => "Linux".to_string(),
        'w' => "Windows".to_string(),
        'm' | 'o' => "Mac".to_string(),
        other => other.to_string(),
    }
}

fn split_keywords(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|tag| !tag.is_empty())
        .map(str::to_string)
        .collect()
}

struct ByteReader<'a> {
    bytes: &'a [u8],
    index: usize,
}

impl<'a> ByteReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, index: 0 }
    }

    fn is_empty(&self) -> bool {
        self.index >= self.bytes.len()
    }

    fn remaining(&self) -> &'a [u8] {
        &self.bytes[self.index..]
    }

    fn read_u8(&mut self) -> AppResult<u8> {
        let value = *self.bytes.get(self.index).ok_or_else(truncated_response)?;
        self.index += 1;
        Ok(value)
    }

    fn read_u16(&mut self) -> AppResult<u16> {
        let bytes = self.read_array::<2>()?;
        Ok(u16::from_le_bytes(bytes))
    }

    fn read_i32(&mut self) -> AppResult<i32> {
        let bytes = self.read_array::<4>()?;
        Ok(i32::from_le_bytes(bytes))
    }

    fn read_u64(&mut self) -> AppResult<u64> {
        let bytes = self.read_array::<8>()?;
        Ok(u64::from_le_bytes(bytes))
    }

    fn read_f32(&mut self) -> AppResult<f32> {
        let bytes = self.read_array::<4>()?;
        Ok(f32::from_le_bytes(bytes))
    }

    fn read_cstring(&mut self) -> AppResult<String> {
        let Some(offset) = self.bytes[self.index..]
            .iter()
            .position(|value| *value == 0)
        else {
            return Err(truncated_response());
        };
        let end = self.index + offset;
        let value = String::from_utf8_lossy(&self.bytes[self.index..end]).into_owned();
        self.index = end + 1;
        Ok(value)
    }

    fn read_array<const N: usize>(&mut self) -> AppResult<[u8; N]> {
        let end = self.index + N;
        let slice = self
            .bytes
            .get(self.index..end)
            .ok_or_else(truncated_response)?;
        self.index = end;
        slice
            .try_into()
            .map_err(|_| AppError::Unexpected("failed to copy A2S response bytes".to_string()))
    }
}

fn truncated_response() -> AppError {
    AppError::UpstreamUnavailable("A2S response was truncated".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::UdpSocket;

    fn push_cstring(bytes: &mut Vec<u8>, value: &str) {
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
    }

    fn sample_info_payload() -> Vec<u8> {
        let mut payload = vec![INFO_RESPONSE, 17];
        push_cstring(&mut payload, "Valve Left4Dead 2 Hong Kong Server");
        push_cstring(&mut payload, "c12m4_barn");
        push_cstring(&mut payload, "left4dead2");
        push_cstring(&mut payload, "Left 4 Dead 2");
        payload.extend_from_slice(&550u16.to_le_bytes());
        payload.extend_from_slice(&[3, 4, 1, b'd', b'l', 0, 1]);
        push_cstring(&mut payload, "2.2.4.3");
        payload.push(0x20);
        push_cstring(&mut payload, "coop,secure");
        payload
    }

    fn sample_player_payload() -> Vec<u8> {
        let mut payload = vec![PLAYER_RESPONSE, 1, 0];
        push_cstring(&mut payload, "Alice");
        payload.extend_from_slice(&15i32.to_le_bytes());
        payload.extend_from_slice(&1524.47f32.to_le_bytes());
        payload
    }

    fn sample_snapshot(address: &str) -> ServerSnapshot {
        let parsed = steam_launcher::parse_server_address(address).unwrap();
        ServerSnapshot::try_new(ServerSnapshotInput {
            server_id: Some("server-test".to_string()),
            address: parsed.as_string(),
            ip: parsed.ip,
            port: parsed.port,
            name: "Cached Server".to_string(),
            map: "c1m1_hotel".to_string(),
            mode_tags: vec!["coop".to_string()],
            game_description: Some("Left 4 Dead 2".to_string()),
            server_type: Some("Dedicated".to_string()),
            environment: Some("Linux".to_string()),
            version: Some("2.2.4.3".to_string()),
            players: 1,
            max_players: 4,
            bots: 0,
            ping_ms: Some(42),
            vac_secured: true,
            last_seen_at: Utc::now(),
            last_query_error: None,
        })
        .unwrap()
    }

    #[test]
    fn parses_info_response_into_snapshot_fields() {
        let info = parse_info_response(&sample_info_payload()).unwrap();

        assert_eq!(info.name, "Valve Left4Dead 2 Hong Kong Server");
        assert_eq!(info.map, "c12m4_barn");
        assert_eq!(info.game_description, "Left 4 Dead 2");
        assert_eq!(info.players, 3);
        assert_eq!(info.max_players, 4);
        assert_eq!(info.bots, 1);
        assert_eq!(info.server_type, "Dedicated");
        assert_eq!(info.environment, "Linux");
        assert!(info.vac_secured);
        assert_eq!(info.version, "2.2.4.3");
        assert_eq!(
            info.keywords,
            vec!["coop".to_string(), "secure".to_string()]
        );
    }

    #[test]
    fn parses_player_response_into_players() {
        let players = parse_player_response(&sample_player_payload()).unwrap();

        assert_eq!(players.len(), 1);
        assert_eq!(players[0].name, "Alice");
        assert_eq!(players[0].score, 15);
        assert!((players[0].duration_sec - 1524.47).abs() < 0.01);
        assert_eq!(players[0].duration_formatted, "25m24s");
    }

    #[test]
    fn parses_uncompressed_split_packets() {
        let mut first = Vec::new();
        first.extend_from_slice(&SPLIT_RESPONSE_HEADER.to_le_bytes());
        first.extend_from_slice(&123i32.to_le_bytes());
        first.extend_from_slice(&[2, 0]);
        first.extend_from_slice(&12u16.to_le_bytes());
        first.extend_from_slice(b"hello ");

        let mut second = Vec::new();
        second.extend_from_slice(&SPLIT_RESPONSE_HEADER.to_le_bytes());
        second.extend_from_slice(&123i32.to_le_bytes());
        second.extend_from_slice(&[2, 1]);
        second.extend_from_slice(&12u16.to_le_bytes());
        second.extend_from_slice(b"world");

        let part_a = parse_split_packet(&first).unwrap();
        let part_b = parse_split_packet(&second).unwrap();
        let mut parts: Vec<Option<Vec<u8>>> = vec![None; usize::from(part_a.total)];
        insert_split_part(&mut parts, part_a).unwrap();
        insert_split_part(&mut parts, part_b).unwrap();
        let payload = parts.into_iter().flatten().flatten().collect::<Vec<_>>();

        assert_eq!(payload, b"hello world");
    }

    #[test]
    fn rejects_compressed_split_packets() {
        let mut packet = Vec::new();
        packet.extend_from_slice(&SPLIT_RESPONSE_HEADER.to_le_bytes());
        packet.extend_from_slice(&i32::MIN.to_le_bytes());
        packet.extend_from_slice(&[1, 0]);
        packet.extend_from_slice(&12u16.to_le_bytes());

        let error = parse_split_packet(&packet).unwrap_err();
        assert!(error.to_string().contains("compressed"));
    }

    #[tokio::test]
    async fn info_query_retries_once_after_challenge() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let server_addr = server.local_addr().unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        client.connect(server_addr).await.unwrap();

        let server_task = tokio::spawn(async move {
            let mut buffer = [0; MAX_PACKET_SIZE];
            let (first_size, peer) = server.recv_from(&mut buffer).await.unwrap();
            assert_eq!(buffer[4], A2S_INFO);
            assert_eq!(&buffer[first_size - 1..first_size], &[0]);

            let mut challenge = Vec::from(SIMPLE_RESPONSE_HEADER.to_le_bytes());
            challenge.push(CHALLENGE_RESPONSE);
            challenge.extend_from_slice(&42i32.to_le_bytes());
            server.send_to(&challenge, peer).await.unwrap();

            let (second_size, peer) = server.recv_from(&mut buffer).await.unwrap();
            assert_eq!(buffer[4], A2S_INFO);
            assert_eq!(&buffer[second_size - 4..second_size], &42i32.to_le_bytes());

            let mut response = Vec::from(SIMPLE_RESPONSE_HEADER.to_le_bytes());
            response.extend_from_slice(&sample_info_payload());
            server.send_to(&response, peer).await.unwrap();
        });

        let info = query_info(&client, Duration::from_secs(1)).await.unwrap();
        server_task.await.unwrap();

        assert_eq!(info.map, "c12m4_barn");
    }

    #[tokio::test]
    async fn receive_packet_times_out() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        socket.connect(peer.local_addr().unwrap()).await.unwrap();
        let mut buffer = [0; MAX_PACKET_SIZE];

        let error = receive_packet(
            &socket,
            &mut buffer,
            TokioInstant::now() + Duration::from_millis(10),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, AppError::NetworkTimeout));
    }

    #[tokio::test]
    async fn query_details_rejects_invalid_address_before_udp_query() {
        let error = query_server_details(
            "https://1.2.3.4:27015",
            None,
            None,
            None,
            Duration::from_millis(10),
        )
        .await
        .unwrap_err();

        assert!(matches!(error, AppError::InvalidAddress(_)));
    }

    #[tokio::test]
    async fn saved_snapshot_batch_returns_error_snapshot_for_failed_query() {
        let target = SavedServerSnapshotQueryTarget {
            address: "127.0.0.1:9".to_string(),
            server_id: Some("server-test".to_string()),
            fallback_name: Some("Cached Server".to_string()),
            fallback_snapshot: Some(sample_snapshot("127.0.0.1:9")),
        };
        let progress_events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<
            SavedServerSnapshotProgressEvent,
        >::new()));
        let captured_progress_events = progress_events.clone();
        let result = query_saved_server_snapshots(
            SavedServerSnapshotQueryParams {
                targets: vec![target],
                page: 1,
                page_size: 25,
                request_id: Some("progress-error".to_string()),
            },
            Duration::from_millis(1),
            4,
            Some(std::sync::Arc::new(move |event| {
                captured_progress_events.lock().unwrap().push(event);
            })),
        )
        .await
        .unwrap();

        assert_eq!(result.snapshots.len(), 1);
        assert_eq!(result.page_result.items.len(), 1);
        assert_eq!(result.snapshots[0].address, "127.0.0.1:9");
        assert_eq!(result.snapshots[0].name, "Cached Server");
        assert!(result.snapshots[0].last_query_error.is_some());

        let progress_events = progress_events.lock().unwrap();
        assert_eq!(progress_events.len(), 1);
        assert_eq!(progress_events[0].request_id, "progress-error");
        assert_eq!(progress_events[0].index, 0);
        assert_eq!(progress_events[0].completed, 1);
        assert_eq!(progress_events[0].total, 1);
        assert!(progress_events[0].snapshot.last_query_error.is_some());
    }

    #[tokio::test]
    async fn details_and_saved_refresh_use_the_query_port_but_keep_the_game_address() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let port = NonZeroU16::new(server.local_addr().unwrap().port());
        let game = "127.0.0.1:27015";
        let service = tokio::spawn(async move {
            for (expected, payload) in [
                (A2S_INFO, sample_info_payload()),
                (A2S_PLAYER, sample_player_payload()),
                (A2S_INFO, sample_info_payload()),
            ] {
                let mut buffer = [0; MAX_PACKET_SIZE];
                let (_, peer) = server.recv_from(&mut buffer).await.unwrap();
                assert_eq!(buffer[4], expected);
                let mut response = SIMPLE_RESPONSE_HEADER.to_le_bytes().to_vec();
                response.extend_from_slice(&payload);
                server.send_to(&response, peer).await.unwrap();
            }
        });
        let timeout = Duration::from_secs(2);
        let details = query_server_details(game, None, None, port, timeout)
            .await
            .unwrap();
        assert_eq!(details.snapshot.address, game);
        assert_eq!(details.snapshot.query_port, port);
        assert_eq!(details.players.len(), 1);
        let saved = query_saved_server_snapshots(
            SavedServerSnapshotQueryParams {
                targets: vec![SavedServerSnapshotQueryTarget {
                    address: game.into(),
                    server_id: None,
                    fallback_name: None,
                    fallback_snapshot: Some(details.snapshot),
                }],
                page: 1,
                page_size: 1,
                request_id: None,
            },
            timeout,
            1,
            None,
        )
        .await
        .unwrap();
        assert!(saved.snapshots[0].last_query_error.is_none());
        assert_eq!(saved.snapshots[0].address, game);
        assert_eq!(saved.snapshots[0].query_port, port);
        service.await.unwrap();
    }

    fn split_packet(id: i32, number: u8, payload: &[u8]) -> Vec<u8> {
        let mut packet = Vec::from(SPLIT_RESPONSE_HEADER.to_le_bytes());
        packet.extend_from_slice(&id.to_le_bytes());
        packet.extend_from_slice(&[2, number]);
        packet.extend_from_slice(&1400u16.to_le_bytes());
        packet.extend_from_slice(payload);
        packet
    }

    #[test]
    fn split_info_and_player_accept_an_optional_simple_header_in_either_order() {
        for prefixed in [false, true] {
            for first in [0, 1] {
                let reassemble = |payload: Vec<u8>| {
                    let mut body = Vec::new();
                    if prefixed {
                        body.extend_from_slice(&SIMPLE_RESPONSE_HEADER.to_le_bytes());
                    }
                    body.extend_from_slice(&payload);
                    let (a, b) = body.split_at(body.len() / 2);
                    let packets = [split_packet(7, 0, a), split_packet(7, 1, b)];
                    let mut split = None;
                    assert!(parse_packet(&packets[first], &mut split).unwrap().is_none());
                    let result = parse_packet(&packets[1 - first], &mut split)
                        .unwrap()
                        .unwrap();
                    assert_eq!(result, payload);
                    result
                };
                let info = parse_info_response(&reassemble(sample_info_payload())).unwrap();
                assert_eq!(info.map, "c12m4_barn");
                let players = parse_player_response(&reassemble(sample_player_payload())).unwrap();
                assert_eq!(players[0].name, "Alice");
            }
        }
    }

    #[tokio::test]
    async fn mixed_udp_batch_isolates_bad_packets_and_ignores_stray_senders() {
        let mut targets = Vec::new();
        let mut responders = tokio::task::JoinSet::new();
        let errors = [
            None,
            Some("truncated"),
            Some("truncated"),
            Some("compressed"),
            Some("numbering"),
            Some("split_id"),
            Some("repeated"),
            Some("header"),
            None,
        ];
        for index in 0..errors.len() {
            let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let address = server.local_addr().unwrap().to_string();
            targets.push(SavedServerSnapshotQueryTarget {
                fallback_snapshot: Some(sample_snapshot(&address)),
                address,
                server_id: None,
                fallback_name: None,
            });
            responders.spawn(async move {
                let mut buffer = [0; MAX_PACKET_SIZE];
                let (_, peer) = server.recv_from(&mut buffer).await.unwrap();
                let payload = sample_info_payload();
                let mut simple = Vec::from(SIMPLE_RESPONSE_HEADER.to_le_bytes());
                let packets = match index {
                    0 => {
                        let stray = UdpSocket::bind("127.0.0.1:0").await.unwrap();
                        stray.send_to(&[1], peer).await.unwrap();
                        stray
                            .send_to(&[0; MAX_PACKET_SIZE + 1], peer)
                            .await
                            .unwrap();
                        let mut challenge = simple.clone();
                        challenge.push(CHALLENGE_RESPONSE);
                        challenge.extend_from_slice(&42i32.to_le_bytes());
                        server.send_to(&challenge, peer).await.unwrap();
                        let (n, retry) = server.recv_from(&mut buffer).await.unwrap();
                        assert_eq!(retry, peer);
                        assert_eq!(&buffer[..n], info_request(Some(42)));
                        simple.extend_from_slice(&payload);
                        vec![simple]
                    }
                    1 => vec![vec![1, 2]],
                    2 => {
                        simple.extend_from_slice(&[CHALLENGE_RESPONSE, 0]);
                        vec![simple]
                    }
                    3 => vec![split_packet(i32::MIN, 0, &[])],
                    4 => vec![split_packet(7, 2, &[])],
                    5 => vec![
                        split_packet(7, 0, &payload[..4]),
                        split_packet(8, 1, &payload[4..]),
                    ],
                    6 => vec![split_packet(7, 0, &[]), split_packet(7, 0, &[])],
                    7 => vec![vec![0; 5]],
                    _ => vec![
                        split_packet(10, 1, &payload[4..]),
                        split_packet(10, 0, &payload[..4]),
                    ],
                };
                for packet in packets {
                    server.send_to(&packet, peer).await.unwrap();
                }
            });
        }
        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log = events.clone();
        let rows = query_saved_server_snapshots(
            SavedServerSnapshotQueryParams {
                targets,
                page: 1,
                page_size: 10,
                request_id: Some("mixed".into()),
            },
            Duration::from_secs(2),
            4,
            Some(Arc::new(move |event| {
                log.lock().unwrap().push(event.index);
            })),
        )
        .await
        .unwrap()
        .snapshots;
        assert_eq!(rows.len(), errors.len());
        for (row, expected) in rows.iter().zip(errors) {
            if let Some(message) = expected {
                assert!(
                    row.last_query_error.as_deref().unwrap().contains(message),
                    "{row:?}"
                );
                assert_eq!(row.name, "Cached Server");
            } else {
                assert!(row.last_query_error.is_none(), "{row:?}");
                assert_eq!(row.map, "c12m4_barn");
            }
        }
        while let Some(result) = responders.join_next().await {
            result.unwrap();
        }
        let mut indexes = events.lock().unwrap().clone();
        indexes.sort_unstable();
        assert_eq!(indexes, (0..rows.len()).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn single_query_rejects_mixed_split_ids_and_shares_one_deadline() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer = client.local_addr().unwrap();
        client.connect(server.local_addr().unwrap()).await.unwrap();
        for (id, number) in [(1, 0), (2, 1)] {
            server
                .send_to(&split_packet(id, number, b"part"), peer)
                .await
                .unwrap();
        }
        let error = receive_payload(&client, TokioInstant::now() + Duration::from_secs(2))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("split_id"));

        server
            .send_to(&split_packet(3, 0, b"first"), peer)
            .await
            .unwrap();
        client.readable().await.unwrap();
        time::pause();
        let deadline = TokioInstant::now() + Duration::from_secs(10);
        time::advance(Duration::from_secs(9)).await;
        assert!(matches!(
            receive_payload(&client, deadline).await,
            Err(AppError::NetworkTimeout)
        ));
        assert!(TokioInstant::now() < deadline + Duration::from_millis(10));
    }

    #[tokio::test(start_paused = true)]
    async fn resolver_selects_ipv4_and_bounds_stalled_lookups() {
        let v6: SocketAddr = "[::1]:27015".parse().unwrap();
        let v4: SocketAddr = "127.0.0.1:27015".parse().unwrap();
        let timeout = Duration::from_millis(500);
        let address = "localhost:27015";
        assert_eq!(
            resolve_ipv4(address, timeout, async { Ok([v6, v4].into_iter()) })
                .await
                .unwrap(),
            v4
        );
        assert!(matches!(
            resolve_ipv4(address, timeout, async { Ok([v6].into_iter()) }).await,
            Err(AppError::InvalidAddress(_))
        ));
        let stalled = std::future::pending::<std::io::Result<std::vec::IntoIter<SocketAddr>>>();
        assert!(matches!(
            resolve_ipv4(address, timeout, stalled).await,
            Err(AppError::NetworkTimeout)
        ));
    }

    #[tokio::test]
    async fn saved_snapshot_batch_reuses_one_udp_socket() {
        async fn serve_one_info_response() -> (String, tokio::task::JoinHandle<SocketAddr>) {
            let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let address = server.local_addr().unwrap();
            let handle = tokio::spawn(async move {
                let mut buffer = [0; MAX_PACKET_SIZE];
                let (_size, peer) = server.recv_from(&mut buffer).await.unwrap();
                let mut response = Vec::from(SIMPLE_RESPONSE_HEADER.to_le_bytes());
                response.extend_from_slice(&sample_info_payload());
                server.send_to(&response, peer).await.unwrap();
                peer
            });

            (address.to_string(), handle)
        }

        let (address_a, server_a) = serve_one_info_response().await;
        let (address_b, server_b) = serve_one_info_response().await;
        let progress_events = std::sync::Arc::new(std::sync::Mutex::new(Vec::<
            SavedServerSnapshotProgressEvent,
        >::new()));
        let captured_progress_events = progress_events.clone();
        let result = query_saved_server_snapshots(
            SavedServerSnapshotQueryParams {
                targets: vec![
                    SavedServerSnapshotQueryTarget {
                        address: address_a,
                        server_id: Some("server-a".to_string()),
                        fallback_name: None,
                        fallback_snapshot: None,
                    },
                    SavedServerSnapshotQueryTarget {
                        address: address_b,
                        server_id: Some("server-b".to_string()),
                        fallback_name: None,
                        fallback_snapshot: None,
                    },
                ],
                page: 1,
                page_size: 25,
                request_id: Some("progress-success".to_string()),
            },
            Duration::from_secs(1),
            2,
            Some(std::sync::Arc::new(move |event| {
                captured_progress_events.lock().unwrap().push(event);
            })),
        )
        .await
        .unwrap();

        let peer_a = server_a.await.unwrap();
        let peer_b = server_b.await.unwrap();

        assert_eq!(peer_a, peer_b);
        assert_eq!(result.snapshots.len(), 2);
        assert!(
            result
                .snapshots
                .iter()
                .all(|snapshot| snapshot.last_query_error.is_none())
        );

        let progress_events = progress_events.lock().unwrap();
        assert_eq!(progress_events.len(), 2);
        assert!(
            progress_events
                .iter()
                .all(|event| event.request_id == "progress-success")
        );
        assert_eq!(progress_events.last().map(|event| event.completed), Some(2));
        assert!(
            progress_events
                .iter()
                .all(|event| event.total == 2 && event.page == 1 && event.page_size == 25)
        );
    }
}
