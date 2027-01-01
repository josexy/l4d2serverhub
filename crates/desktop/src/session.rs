use crate::{
    locale::{Locale, Msg},
    models::*,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Context, Entity, EventEmitter, Task, Window,
    component::{WindowExt, notification::Notification},
};
use hub_core::{
    ConnectOutcome, Hub, connect_to_server_with_launcher,
    errors::{AppError, AppResult},
    import_export::{BackupPayload, export_data},
    search_history_store,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::runtime::Handle;

/// Preferences and saved data shared by the main window and all inspectors.
pub(crate) struct Session {
    pub(crate) hub: Arc<Hub>,
    pub(crate) files: AppFiles,
    pub(crate) runtime: Handle,
    pub(crate) settings: AppSettings,
    pub(crate) locale: Locale,
    pub(crate) library: Library,
    pub(crate) searches: Vec<SearchHistoryRecord>,
    pub(crate) generation: u64,
    pub(crate) joining: HashSet<String>,
    resolving: HashMap<String, Task<()>>,
    pub(crate) starring: HashSet<String>,
    pub(crate) details: HashMap<String, Option<AnyWindowHandle>>,
    pub(crate) editing: bool,
    pub(crate) saving: bool,
    pub(crate) importing: bool,
    pub(crate) reload: Option<Task<()>>,
    #[cfg(test)]
    pub(crate) dispatches: usize,
}

pub(crate) struct PreferencesChanged {
    pub(crate) network: bool,
    pub(crate) imported: bool,
}
pub(crate) struct LibraryChanged;
pub(crate) struct JoinStarted(pub(crate) String);
pub(crate) struct SnapshotChanged(pub(crate) ServerSnapshot, pub(crate) DetailRefresh);

// Capture membership and edit versions before awaiting the network. An address
// may be edited away and back, or added to another group while a query runs.
pub(crate) struct DetailRefresh {
    pub(crate) refresh: hub_core::SnapshotRefresh,
    pub(crate) favorites: Vec<hub_core::SavedRecord>,
    pub(crate) history: Vec<hub_core::SavedRecord>,
}

impl EventEmitter<PreferencesChanged> for Session {}
impl EventEmitter<LibraryChanged> for Session {}
impl EventEmitter<JoinStarted> for Session {}
impl EventEmitter<SnapshotChanged> for Session {}

#[derive(Default, Clone, Copy)]
pub(crate) struct RecordCounts {
    pub(crate) total: usize,
    pub(crate) errors: usize,
}

impl RecordCounts {
    fn record(&mut self, snapshot: Option<&ServerSnapshot>) {
        self.total += 1;
        self.errors += usize::from(snapshot.is_some_and(|row| row.last_query_error.is_some()));
    }
}

pub(crate) struct Library {
    pub(crate) groups: Vec<FavoriteGroup>,
    pub(crate) favorites: Vec<Favorite>,
    favorite_index: HashMap<String, usize>,
    group_counts: HashMap<String, RecordCounts>,
    pub(crate) history_counts: RecordCounts,
    pub(crate) history: Vec<HistoryRecord>,
}

impl From<BackupPayload> for Library {
    fn from(data: BackupPayload) -> Self {
        // Build once per library load, off the render path. Prefer the default
        // group when the same address is saved in more than one group.
        let mut favorite_index = HashMap::new();
        let mut group_counts = HashMap::<String, RecordCounts>::new();
        for (ix, favorite) in data.favorites.iter().enumerate() {
            group_counts
                .entry(favorite.group_id.clone())
                .or_default()
                .record(favorite.last_snapshot.as_ref());
            let entry = favorite_index.entry(favorite.address.clone()).or_insert(ix);
            if favorite.group_id == "default" {
                *entry = ix;
            }
        }
        let mut history_counts = RecordCounts::default();
        for record in &data.history {
            history_counts.record(record.last_snapshot.as_ref());
        }
        Self {
            favorite_index,
            group_counts,
            history_counts,
            groups: data.groups,
            favorites: data.favorites,
            history: data.history,
        }
    }
}

impl Library {
    pub(crate) async fn load(hub: &Hub) -> AppResult<Self> {
        Ok(export_data(hub.pool()).await?.into())
    }

    pub(crate) fn group_counts(&self, id: &str) -> RecordCounts {
        self.group_counts.get(id).copied().unwrap_or_default()
    }

    pub(crate) fn favorite(&self, address: &str) -> Option<&Favorite> {
        self.favorite_index
            .get(address)
            .map(|&ix| &self.favorites[ix])
    }
}

pub(crate) fn failed_task(_: tokio::task::JoinError) -> AppError {
    AppError::Unexpected("Background operation interrupted".into())
}

pub(crate) fn alert(handle: AnyWindowHandle, note: Notification, cx: &mut App) {
    let _ = handle.update(cx, |_, window, cx| window.push_notification(note, cx));
}

pub(crate) struct AppFiles {
    pub(crate) logs: std::path::PathBuf,
    pub(crate) config: Option<std::path::PathBuf>,
    pub(crate) sandbox: Option<tempfile::TempDir>,
}

pub(crate) struct Loaded {
    pub(crate) files: AppFiles,
    runtime: Handle,
    hub: Arc<Hub>,
    settings: AppSettings,
    library: Library,
    searches: Vec<SearchHistoryRecord>,
}

impl Loaded {
    pub(crate) async fn load(hub: Hub, files: AppFiles) -> AppResult<Self> {
        let (data, searches) = tokio::try_join!(
            export_data(hub.pool()),
            search_history_store::list_search_history(hub.pool())
        )?;
        Ok(Self {
            files,
            runtime: Handle::current(),
            hub: Arc::new(hub),
            settings: data.settings.clone(),
            library: data.into(),
            searches,
        })
    }
}

impl Session {
    pub(crate) fn attach(data: Loaded, cx: &mut App) -> Entity<Self> {
        let session = cx.new(|_| Session::new(data));
        let owner = session.downgrade();
        cx.on_window_closed(move |cx, id| {
            let _ = owner.update(cx, |state, _| {
                state
                    .details
                    .retain(|_, entry| entry.is_none_or(|h| h.window_id() != id));
            });
        })
        .detach();
        session.read(cx).refresh_nonce();
        session
    }

    fn new(loaded: Loaded) -> Self {
        let Loaded {
            runtime,
            hub,
            files,
            settings,
            library,
            searches,
        } = loaded;
        let locale = Locale::from_preference(&settings.language);
        Self {
            hub,
            runtime,
            files,
            settings,
            locale,
            library,
            searches,
            generation: 0,
            joining: HashSet::new(),
            resolving: HashMap::new(),
            starring: HashSet::new(),
            details: HashMap::new(),
            editing: false,
            saving: false,
            importing: false,
            reload: None,
            #[cfg(test)]
            dispatches: 0,
        }
    }

    pub(crate) fn refresh_nonce(&self) {
        if self.settings.server_list_source == ServerListSource::ThirdParty
            && !self.hub.is_isolated()
        {
            let hub = self.hub.clone();
            self.runtime.spawn(async move {
                hub.refresh_nonce().await;
            });
        }
    }

    pub(crate) fn sync_settings(
        &mut self,
        settings: AppSettings,
        imported: bool,
        key_changed: bool,
        cx: &mut Context<Self>,
    ) {
        let previous = &self.settings;
        let network = imported
            || key_changed
            || previous.server_list_source != settings.server_list_source
            || previous.http_proxy != settings.http_proxy
            || previous.http_timeout_ms != settings.http_timeout_ms
            || previous.a2s_timeout_ms != settings.a2s_timeout_ms
            || previous.server_details_query_mode != settings.server_details_query_mode;
        let locale = Locale::from_preference(&settings.language);
        let appearance = self.locale != locale || previous.theme != settings.theme;
        self.locale = locale;
        self.settings = settings;
        if network {
            self.cancel_pending_joins();
            self.generation += 1;
            self.refresh_nonce();
        }
        if network || appearance {
            cx.emit(PreferencesChanged { network, imported });
        }
        cx.notify();
    }

    pub(crate) fn reload(&mut self, handle: AnyWindowHandle, cx: &mut Context<Self>) {
        let core = self.hub.clone();
        let task = self
            .runtime
            .spawn(async move { Library::load(&core).await });
        self.reload = Some(cx.spawn(async move |this, cx| {
            let result = task.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.reload.take();
                match result {
                    Ok(library) => {
                        this.library = library;
                        cx.emit(LibraryChanged);
                        cx.notify();
                    }
                    Err(err) => alert(handle, Notification::error(this.locale.error(&err)), cx),
                }
            });
        }));
    }

    pub(crate) fn cancel_pending_joins(&mut self) {
        for (address, _) in self.resolving.drain() {
            self.joining.remove(&address);
        }
    }

    pub(crate) fn begin_detail(&self, address: &str) -> DetailRefresh {
        DetailRefresh {
            refresh: self.hub.begin_refresh(),
            favorites: self
                .library
                .favorites
                .iter()
                .filter(|r| r.address == address)
                .map(Into::into)
                .collect(),
            history: self
                .library
                .history
                .iter()
                .filter(|r| r.address == address)
                .map(Into::into)
                .collect(),
        }
    }

    pub(crate) fn join_saved(
        &mut self,
        target: SavedServerSnapshotQueryTarget,
        record: hub_core::SavedRecord,
        list: hub_core::SavedList,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(row) = target.matching_snapshot() {
            self.join(target.address.clone(), Some(row.clone()), window, cx);
            return;
        }
        let address = target.address.clone();
        if self.importing || self.editing || !self.joining.insert(address.clone()) {
            return;
        }
        cx.emit(JoinStarted(address.clone()));
        cx.notify();
        let core = self.hub.clone();
        let epoch = core.snapshot_epoch();
        let refresh = self.begin_detail(&address);
        let task = tokio_util::task::AbortOnDropHandle::new(
            self.runtime
                .spawn(async move { core.details(&target).await }),
        );
        self.resolving.insert(
            address.clone(),
            cx.spawn_in(window, async move |this, cx| {
                let result = task.await.map_err(failed_task).and_then(|v| v);
                let _ = this.update_in(cx, |state, window, cx| {
                    state.resolving.remove(&address);
                    state.joining.remove(&address);
                    cx.notify();
                    if state.hub.snapshot_epoch() != epoch || state.importing || state.editing {
                        return;
                    }
                    let current = match list {
                        hub_core::SavedList::History => state.library.history.iter().any(|row| {
                            row.id == record.id && hub_core::SavedRecord::from(row) == record
                        }),
                        hub_core::SavedList::Favorites => {
                            state.library.favorites.iter().any(|row| {
                                row.id == record.id && hub_core::SavedRecord::from(row) == record
                            })
                        }
                    };
                    if !current {
                        return;
                    }
                    match result {
                        Ok(data) if data.snapshot.validate_for(&address).is_ok() => {
                            cx.emit(SnapshotChanged(data.snapshot.clone(), refresh));
                            state.join(address, Some(data.snapshot), window, cx);
                        }
                        _ => {
                            window.push_notification(
                                Notification::error(state.locale.tr(Msg::MissingSnapshot)),
                                cx,
                            );
                        }
                    }
                });
            }),
        );
    }

    /// This is the only dispatch gate, shared across list, saved rows, manual and automatic joins.
    pub(crate) fn join(
        &mut self,
        address: String,
        snapshot: Option<ServerSnapshot>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.importing || !self.joining.insert(address.clone()) {
            return;
        }
        cx.emit(JoinStarted(address.clone()));
        cx.notify();
        let handle = window.window_handle();
        let hub = self.hub.clone();
        let sandbox = hub.is_isolated();
        let target = address.clone();
        let task = self.runtime.spawn(async move {
            connect_to_server_with_launcher(hub.pool(), &target, snapshot.as_ref(), |url| {
                if sandbox {
                    return Ok(());
                }
                open::that_detached(url).map_err(|_| AppError::LaunchFailed("Steam".into()))
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            let outcome = task.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.joining.remove(&address);
                let l = this.locale;
                #[cfg(test)]
                if outcome.is_ok() {
                    this.dispatches += 1;
                }
                let message = match outcome {
                    Ok(ConnectOutcome::HistoryFailed) => {
                        Notification::warning(l.tr(Msg::HistoryWriteFailed))
                    }
                    Ok(result) => {
                        if result == ConnectOutcome::Recorded {
                            this.reload(handle, cx);
                        }
                        if sandbox {
                            Notification::info(format!("{} {address}", l.tr(Msg::SimulatedJoin)))
                        } else {
                            Notification::success(l.tr(Msg::JoinSent))
                        }
                    }
                    Err(err) => Notification::error(l.error(&err)),
                };
                alert(handle, message, cx);
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn toggle_favorite(
        &mut self,
        row: ServerSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_target(crate::detail::target(row), window, cx);
    }

    pub(crate) fn toggle_target(
        &mut self,
        target: SavedServerSnapshotQueryTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let address = target.address.clone();
        if self.importing || self.editing || self.starring.contains(&address) {
            return;
        }
        let Some(existing) = self.library.favorite(&address) else {
            let session = cx.entity();
            window.defer(cx, move |window, cx| {
                crate::saved::pick_group(&session, target, window, cx)
            });
            return;
        };
        let record = hub_core::SavedRecord::from(existing);
        self.starring.insert(address.clone());
        let core = self.hub.clone();
        let handle = window.window_handle();
        let check = hub_core::DeleteCheck::Content(core.snapshot_epoch());
        let task = self.runtime.spawn(async move {
            core.delete_saved(check, hub_core::SavedList::Favorites, &[record])
                .await
        });
        cx.spawn(async move |this, cx| {
            let result = task.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.starring.remove(&address);
                if let Err(err) = result {
                    alert(handle, Notification::error(this.locale.error(&err)), cx);
                }
                this.reload(handle, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
