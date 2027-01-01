use super::*;
use crate::{
    models::{
        SavedServerSnapshotProgressEvent as Progress, SavedServerSnapshotQueryParams as Request,
    },
    session::failed_task,
};
use gpui_kit::{
    Task,
    component::{WindowExt, notification::Notification},
};
use std::{collections::HashMap, sync::Arc};
use tokio_util::task::AbortOnDropHandle;

pub(super) struct Batch {
    id: String,
    addresses: Vec<String>,
    pub total: usize,
    pub received: HashMap<String, ServerSnapshot>,
    _task: Task<()>,
}

impl Batch {
    fn progress(&mut self, event: Progress) -> bool {
        if self.id != event.request_id
            || event.total != self.total
            || self.addresses.get(event.index) != Some(&event.snapshot.address)
            || event.snapshot.validate_address_consistency().is_err()
            || self.received.contains_key(&event.snapshot.address)
        {
            return false;
        }
        self.received
            .insert(event.snapshot.address.clone(), event.snapshot);
        true
    }
}

struct RefreshSummary {
    saved: usize,
    skipped: usize,
    errors: usize,
    incomplete: usize,
    failed: Vec<SavedRecord>,
}

impl RefreshSummary {
    fn from_query(
        query: hub_core::SavedQuery,
        records: Vec<SavedRecord>,
        saved: usize,
        clean: bool,
    ) -> Self {
        let skipped = records.len().saturating_sub(saved);
        let errors = query
            .snapshots
            .iter()
            .filter(|s| s.last_query_error.is_some())
            .count();
        let mut failed = Vec::new();
        // If a row changed, recheck the whole scope again before offering
        // deletion. A count cannot identify which specific rows were skipped.
        if clean && skipped == 0 && errors > 0 {
            let candidates: HashSet<_> = query
                .snapshots
                .iter()
                .filter(|s| s.last_query_error.is_some() && !query.incomplete.contains(&s.address))
                .map(|s| &s.address)
                .collect();
            failed = records
                .into_iter()
                .filter(|r| candidates.contains(&r.address))
                .collect();
        }
        Self {
            saved,
            skipped,
            errors,
            incomplete: query.incomplete.len(),
            failed,
        }
    }

    fn message(&self, l: Locale, total: usize, clean: bool) -> String {
        let Self {
            saved,
            skipped,
            errors,
            incomplete,
            ..
        } = self;
        let result = || match total {
            1 if *errors > 0 => "The query failed.".to_owned(),
            1 => "The query succeeded.".to_owned(),
            _ => format!("{errors} of {total} queries failed."),
        };
        if *skipped > 0 {
            return match l {
                Locale::Zh => format!(
                    "已查询 {total} 个地址，失败 {errors} 个。已写入 {saved} 条，因数据变更跳过 {skipped} 条，请重新刷新。"
                ),
                Locale::En => format!(
                    "{} Saved {saved} and skipped {skipped} due to changes. Refresh again.",
                    result()
                ),
            };
        }
        if clean && *incomplete > 0 {
            return match l {
                Locale::Zh => {
                    format!("有 {incomplete} 条记录无法确认。未删除任何记录，请检查网络后重试。")
                }
                Locale::En if *incomplete == 1 => {
                    "Could not verify one record. Nothing was deleted. Check the network and retry."
                        .into()
                }
                Locale::En => format!(
                    "Could not verify {incomplete} records. Nothing was deleted. Check the network and retry."
                ),
            };
        }
        if clean {
            return l
                .tr("没有需要清理的错误项", "No failed entries to remove")
                .into();
        }
        if *errors > 0 {
            return match l {
                Locale::Zh => format!(
                    "已查询 {total} 个地址，失败 {errors} 个。已写入 {saved} 条快照，原记录均保留。"
                ),
                Locale::En if total == 1 && *saved == 1 => {
                    "Query failed. Saved the error and kept the record.".into()
                }
                Locale::En => {
                    let noun = if *saved == 1 { "snapshot" } else { "snapshots" };
                    format!("{} Saved {saved} {noun} and kept all records.", result())
                }
            };
        }
        match l {
            Locale::Zh => format!("已刷新 {total} 个地址"),
            Locale::En if total == 1 => "Refreshed one address".into(),
            Locale::En => format!("Refreshed {total} addresses"),
        }
    }
}

impl Saved {
    pub(super) fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.batch.take().is_none() {
            return;
        }
        self.revision += 1;
        self.table
            .update(cx, |t, _| t.delegate_mut().pending.clear());
        self.rebuild(false, cx);
    }

    pub(super) fn refresh(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.start_refresh(None, false, w, cx);
    }

    pub(super) fn start_refresh(
        &mut self,
        only: Option<&String>,
        clean: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let s = self.session.read(cx);
        if self.batch.is_some() || s.importing || s.editing {
            return;
        }
        let mut records = Vec::new();
        let mut targets = Vec::new();
        let mut seen = HashSet::new();
        let mut addresses = Vec::new();
        let mut add = |record: SavedRecord, target: Target| {
            // Preserve progress indices, but let the core choose the best fallback.
            if seen.insert(target.address.clone()) {
                addresses.push(target.address.clone());
            }
            targets.push(target);
            records.push(record);
        };
        if self.favorites() {
            for f in s
                .library
                .favorites
                .iter()
                .filter(|f| f.group_id == self.group && only.is_none_or(|id| id == &f.id))
            {
                add(f.into(), f.into());
            }
        } else {
            for h in &s.library.history {
                add(h.into(), h.into());
            }
        }
        if targets.is_empty() {
            return;
        }
        let list = self.list;
        let runtime = s.runtime.clone();
        let refresh = s.hub.begin_refresh();
        let generation = s.generation;
        let core = s.hub.clone();
        let single = only.is_some();
        let total = addresses.len();
        let checked = records.len();
        self.revision += 1;
        let revision = self.revision;
        let id = format!("{list:?}-{revision}");
        let request = Request {
            targets,
            page: self.page,
            page_size: self.page_size,
            request_id: Some(id.clone()),
        };
        // Progress is advisory. If rendering falls behind, the final vector still supplies every address.
        let (send, mut receive) = tokio::sync::mpsc::channel(128);
        let job = AbortOnDropHandle::new(runtime.spawn({
            let core = core.clone();
            async move {
                core.query_saved_with_status(
                    request,
                    Some(Arc::new(move |event| {
                        let _ = send.try_send(event);
                    })),
                )
                .await
            }
        }));
        self.table.update(cx, |t, cx| {
            t.delegate_mut().pending = seen;
            cx.notify();
        });
        let task = cx.spawn_in(w, async move |this, cx| {
            let mut updates = Vec::with_capacity(64);
            while receive.recv_many(&mut updates, 64).await != 0 {
                if !this
                    .update(cx, |view, cx| {
                        if view.revision != revision
                            || view.session.read(cx).generation != generation
                        {
                            return false;
                        }
                        let Some(batch) = view.batch.as_mut() else {
                            return false;
                        };
                        view.table.update(cx, |t, cx| {
                            let grid = t.delegate_mut();
                            for event in updates.drain(..) {
                                let address = event.snapshot.address.clone();
                                if batch.progress(event) {
                                    grid.pending.remove(&address);
                                    for row in
                                        grid.rows.iter_mut().filter(|r| r.target.address == address)
                                    {
                                        row.apply(&batch.received[&address]);
                                    }
                                }
                            }
                            cx.notify();
                        });
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    return;
                }
            }
            let result = job.await.map_err(failed_task).and_then(|v| v);
            if !this
                .read_with(cx, |view, cx| {
                    let s = view.session.read(cx);
                    view.revision == revision && s.generation == generation && !s.importing
                })
                .unwrap_or(false)
            {
                return;
            }
            let result = match result {
                Ok(query) => {
                    // One transaction after final delivery. Repeated callbacks never cause writes.
                    AbortOnDropHandle::new(runtime.spawn(async move {
                        let saved = core
                            .save_snapshots(refresh, list, &records, &query.snapshots)
                            .await?;
                        Ok(RefreshSummary::from_query(query, records, saved, clean))
                    }))
                    .await
                    .map_err(failed_task)
                    .and_then(|v| v)
                }
                Err(e) => Err(e),
            };
            let _ = this.update_in(cx, |view, w, cx| {
                if view.revision != revision || view.session.read(cx).generation != generation {
                    return;
                }
                view.batch.take();
                view.table
                    .update(cx, |t, _| t.delegate_mut().pending.clear());
                let l = view.session.read(cx).locale;
                match result {
                    Ok(summary) => {
                        if !summary.failed.is_empty() {
                            let visible: HashSet<_> = view
                                .rows
                                .iter()
                                .flat_map(|r| r.records.iter())
                                .map(|r| &r.id)
                                .collect();
                            let outside = summary
                                .failed
                                .iter()
                                .filter(|r| !visible.contains(&r.id))
                                .count();
                            view.edit(
                                Intent::Clean {
                                    list,
                                    rows: summary.failed,
                                    refresh,
                                    checked,
                                    outside,
                                    incomplete: summary.incomplete,
                                },
                                w,
                                cx,
                            );
                        } else if !single || summary.errors != 0 || summary.skipped != 0 {
                            let message = summary.message(l, total, clean);
                            let note = if summary.errors > 0 || summary.skipped > 0 {
                                Notification::warning(message)
                            } else if clean {
                                Notification::info(message)
                            } else {
                                Notification::success(message)
                            };
                            w.push_notification(note, cx);
                        }
                        view.session
                            .update(cx, |s, cx| s.reload(w.window_handle(), cx));
                    }
                    Err(err) => {
                        w.push_notification(Notification::error(l.error(&err)), cx);
                        view.rebuild(false, cx);
                    }
                }
                cx.notify();
            });
        });
        self.batch = Some(Batch {
            id,
            addresses,
            total,
            received: HashMap::new(),
            _task: task,
        });
        cx.notify();
    }

    pub(super) fn detail_snapshot(
        &mut self,
        event: &SnapshotChanged,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let state = self.session.read(cx);
        if state.importing || state.editing {
            return;
        }
        let records = if self.favorites() {
            event.1.favorites.clone()
        } else {
            event.1.history.clone()
        };
        if records.is_empty() {
            return;
        }
        let list = self.list;
        let core = state.hub.clone();
        let refresh = event.1.refresh;
        let snapshot = event.0.clone();
        let handle = w.window_handle();
        let session = self.session.downgrade();
        let job = state.runtime.spawn(async move {
            core.save_snapshots(refresh, list, &records, &[snapshot])
                .await
        });
        cx.spawn(async move |_, cx| {
            let result = job.await.map_err(failed_task).and_then(|v| v);
            let _ = session.update(cx, |s, cx| match result {
                Ok(0) => {}
                Ok(_) => s.reload(handle, cx),
                Err(e) => {
                    crate::session::alert(handle, Notification::error(s.locale.error(&e)), cx)
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox;
    use hub_core::{SavedQuery, history_store};

    #[test]
    fn single_address_refresh_uses_singular_english() {
        let mut summary = RefreshSummary {
            saved: 1,
            skipped: 0,
            errors: 0,
            incomplete: 0,
            failed: vec![],
        };
        assert_eq!(
            summary.message(Locale::En, 1, false),
            "Refreshed one address"
        );
        summary.errors = 1;
        assert_eq!(
            summary.message(Locale::En, 1, false),
            "Query failed. Saved the error and kept the record."
        );
        summary.skipped = 1;
        let message = summary.message(Locale::En, 1, false);
        assert!(message.starts_with("The query failed."));
    }

    #[tokio::test]
    async fn refresh_summary_counts_skipped_writes_and_excludes_incomplete_http_queries() {
        let pool = hub_core::create_pool("sqlite::memory:").await.unwrap();
        let mut confirmed = sandbox::sample(0);
        confirmed.last_query_error = Some("Address missing from server list".into());
        let mut interrupted = sandbox::sample(1);
        interrupted.last_query_error = Some("HTTP 500".into());
        let mut records = Vec::new();
        for row in [&confirmed, &interrupted] {
            records.push(SavedRecord::from(
                &history_store::add_history(&pool, row).await.unwrap(),
            ));
        }
        let query = || SavedQuery {
            snapshots: vec![confirmed.clone(), interrupted.clone()],
            incomplete: HashSet::from([interrupted.address.clone()]),
        };
        let summary = RefreshSummary::from_query(query(), records.clone(), 2, true);
        assert_eq!(summary.failed, records[..1]);
        assert_eq!(summary.incomplete, 1);
        for saved in [0, 1] {
            let summary = RefreshSummary::from_query(query(), records.clone(), saved, true);
            let skipped = 2 - saved;
            assert!(summary.failed.is_empty());
            assert!(
                summary
                    .message(Locale::Zh, 2, true)
                    .contains(&format!("已写入 {saved} 条，因数据变更跳过 {skipped} 条"))
            );
            assert!(
                summary
                    .message(Locale::En, 2, false)
                    .contains(&format!("Saved {saved} and skipped {skipped}"))
            );
        }
    }
}
