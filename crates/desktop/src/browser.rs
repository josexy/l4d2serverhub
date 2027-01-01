mod filters;
#[cfg(test)]
mod tests;

use crate::{
    detail,
    locale::Locale,
    models::{ServerBrowserSettings, ServerQueryParams, ServerQueryResult, ServerSnapshot},
    session::{PreferencesChanged, Session, SnapshotChanged, failed_task},
    table::{self, RowAction, Servers},
    theme,
};
use chrono::{DateTime, Utc};
use gpui_kit::{
    AnyWindowHandle, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement,
    IntoElement, ParentElement, Render, Styled, Subscription, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, WindowExt,
        button::Button,
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        table::{TableEvent, TableState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use hub_core::{errors::AppError, search_history_store};
use std::time::Duration;
use tokio_util::task::AbortOnDropHandle;

gpui_kit::actions!(hub, [Find, Refresh]);

pub(crate) struct Browser {
    session: Entity<Session>,
    window: AnyWindowHandle,
    focus: FocusHandle,
    locale: Locale,
    search: Entity<InputState>,
    table: Entity<TableState<Servers>>,
    params: ServerQueryParams,
    total: usize,
    displayed: (usize, usize, usize),
    refreshed: Option<DateTime<Utc>>,
    partial: bool,
    error: Option<AppError>,
    request: Option<Task<()>>,
    revision: u64,
    debounce: Option<Task<()>>,
    remember: Option<Task<()>>,
    preferences: Option<Task<()>>,
    history_open: bool,
    history_job: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

fn params(saved: &ServerBrowserSettings) -> ServerQueryParams {
    ServerQueryParams {
        filters: saved.filters.clone(),
        sort: saved.sort.clone(),
        page: 1,
        page_size: saved.page_size,
        addresses: None,
    }
}

impl Browser {
    #[cfg(test)]
    pub(crate) fn loaded_page(&self, total: usize, cx: &gpui_kit::App) -> Option<(String, String)> {
        if self.request.is_some() || self.total != total || self.displayed.2 == 0 {
            return None;
        }
        let rows = self.table.read(cx).delegate();
        Some((
            rows.row(0).address.clone(),
            rows.row(self.displayed.2 - 1).address.clone(),
        ))
    }

    pub(crate) fn new(
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = session.read(cx);
        let locale = state.locale;
        let params = params(&state.settings.server_browser);
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(locale.tr("搜索服务器名称", "Search server names"))
                .default_value(params.filters.query.clone())
        });
        let table = cx.new(|cx| {
            let mut servers = Servers::new(locale);
            servers.sync(session.read(cx));
            TableState::new(servers, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .loop_selection(false)
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &search,
                window,
                |this, input, ev: &InputEvent, window, cx| {
                    let input = input.read(cx);
                    if input.is_composing() {
                        return;
                    }
                    match ev {
                        InputEvent::Change => {
                            let value = input.value().to_string();
                            if this.params.filters.query != value {
                                this.params.filters.query = value;
                                this.changed(true, cx);
                                this.schedule_history(cx);
                            }
                        }
                        InputEvent::PressEnter { .. } => {
                            this.remember_now(cx);
                            this.query(false, cx);
                            cx.focus_view(&this.table, window);
                        }
                        _ => {}
                    }
                },
            ),
            cx.subscribe_in(&table, window, |this, _, action: &RowAction, window, cx| {
                this.handle_row(action, window, cx)
            }),
            cx.subscribe(&table, |_, table, ev: &TableEvent, cx| {
                if let TableEvent::ColumnWidthsChanged(widths) = ev {
                    table.update(cx, |t, _| t.delegate_mut().keep_widths(widths));
                }
            }),
            cx.observe(&session, |this, session, cx| {
                this.table.update(cx, |t, cx| {
                    t.delegate_mut().sync(session.read(cx));
                    cx.notify();
                });
                cx.notify();
            }),
            cx.subscribe_in(
                &session,
                window,
                |this, _, ev: &PreferencesChanged, w, cx| this.on_settings(ev, w, cx),
            ),
            cx.subscribe(&session, |this, _, ev: &SnapshotChanged, cx| {
                this.table.update(cx, |table, cx| {
                    table.delegate_mut().replace(&ev.0);
                    table.refresh(cx);
                });
            }),
        ];
        let mut this = Self {
            session,
            window: window.window_handle(),
            focus: cx.focus_handle(),
            locale,
            search,
            table,
            params,
            total: 0,
            displayed: (1, 50, 0),
            refreshed: None,
            partial: false,
            error: None,
            request: None,
            revision: 0,
            debounce: None,
            remember: None,
            preferences: None,
            history_job: None,
            history_open: false,
            _subscriptions: subscriptions,
        };
        this.query(false, cx);
        this
    }

    fn on_settings(
        &mut self,
        event: &PreferencesChanged,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = self.session.read(cx);
        self.locale = session.locale;
        if session.importing {
            self.preferences.take();
            self.remember.take();
        }
        if event.imported {
            self.preferences.take();
            self.remember.take();
            self.params = params(&session.settings.server_browser);
        }
        self.search.update(cx, |state, cx| {
            state.set_placeholder(
                self.locale.tr("搜索服务器名称", "Search server names"),
                window,
                cx,
            );
            if event.imported {
                state.set_value(self.params.filters.query.clone(), window, cx);
            }
        });
        self.table.update(cx, |t, cx| {
            let delegate = t.delegate_mut();
            delegate.sync(self.session.read(cx));
            if event.network {
                delegate.set_rows(Vec::new());
            }
            t.refresh(cx);
        });
        if event.network {
            self.total = 0;
            self.displayed = (1, self.params.page_size, 0);
            self.refreshed = None;
            self.partial = false;
            self.params.page = 1;
            self.query(false, cx);
        }
        cx.notify();
    }

    fn changed(&mut self, debounce: bool, cx: &mut Context<Self>) {
        self.params.page = 1;
        self.revision += 1;
        self.request.take();
        self.preferences = Some(cx.spawn(async |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(500))
                .await;
            let Ok((hub, runtime, settings, generation)) = this.read_with(cx, |this, cx| {
                let s = this.session.read(cx);
                (
                    s.hub.clone(),
                    s.runtime.clone(),
                    ServerBrowserSettings {
                        filters: this.params.filters.clone(),
                        sort: this.params.sort.clone(),
                        page_size: this.params.page_size,
                    },
                    s.generation,
                )
            }) else {
                return;
            };
            let job = AbortOnDropHandle::new(runtime.spawn(async move {
                hub.update_settings(move |s| s.server_browser = settings, None)
                    .await
            }));
            let result = job.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.preferences.take();
                this.session.update(cx, |s, cx| {
                    if s.generation == generation && !s.importing {
                        match result {
                            Ok(saved) => s.settings.server_browser = saved.server_browser,
                            Err(err) => this.notify_storage_error(
                                this.locale
                                    .tr("浏览偏好保存失败", "Could not save browser preferences"),
                                &err,
                                cx,
                            ),
                        }
                    }
                });
                cx.notify();
            });
        }));
        if debounce {
            self.debounce = Some(cx.spawn(async |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let _ = this.update(cx, |this, cx| this.query(false, cx));
            }));
        } else {
            self.query(false, cx);
        }
        cx.notify();
    }

    fn schedule_history(&mut self, cx: &mut Context<Self>) {
        self.remember = Some(cx.spawn(async |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(900))
                .await;
            let _ = this.update(cx, |this, cx| this.remember_now(cx));
        }));
    }

    fn notify_storage_error(&self, title: &'static str, error: &AppError, cx: &mut gpui_kit::App) {
        crate::session::alert(
            self.window,
            Notification::error(self.locale.error(error)).title(title),
            cx,
        );
    }

    fn remember_now(&mut self, cx: &mut Context<Self>) {
        self.remember.take();
        let value = self.params.filters.query.trim();
        if value.is_empty()
            || self
                .session
                .read(cx)
                .searches
                .first()
                .is_some_and(|row| row.query == value)
        {
            return;
        }
        self.update_history(Some(value.to_owned()), None, cx);
    }

    fn update_history(
        &mut self,
        value: Option<String>,
        remove: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let state = self.session.read(cx);
        let core = state.hub.clone();
        let job = state.runtime.spawn(async move {
            if let Some(id) = remove {
                search_history_store::delete_search_history(core.pool(), id).await?;
            }
            if let Some(q) = value {
                search_history_store::add_search_history(core.pool(), q).await
            } else {
                search_history_store::list_search_history(core.pool()).await
            }
        });
        self.history_job = Some(cx.spawn(async move |this, cx| {
            let result = job.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.history_job.take();
                match result {
                    Ok(entries) => this.session.update(cx, |s, cx| {
                        s.searches = entries;
                        cx.notify();
                    }),
                    Err(error) => this.notify_storage_error(
                        this.locale
                            .tr("搜索历史更新失败", "Could not update recent searches"),
                        &error,
                        cx,
                    ),
                }
                cx.notify();
            });
        }));
    }

    fn query(&mut self, force: bool, cx: &mut Context<Self>) {
        self.debounce.take();
        self.revision += 1;
        let revision = self.revision;
        let session = self.session.read(cx);
        if session.importing {
            self.request.take();
            return;
        }
        let generation = session.generation;
        let core = session.hub.clone();
        let params = self.params.clone();
        let job = AbortOnDropHandle::new(
            session
                .runtime
                .spawn(async move { core.query(params, force).await }),
        );
        self.error = None;
        self.request = Some(cx.spawn(async move |this, cx| {
            let result = job.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                this.receive(revision, generation, result, cx)
            });
        }));
        cx.notify();
    }

    fn receive(
        &mut self,
        revision: u64,
        generation: u64,
        result: Result<ServerQueryResult, AppError>,
        cx: &mut Context<Self>,
    ) {
        let session = self.session.read(cx);
        if revision != self.revision || generation != session.generation || session.importing {
            return;
        }
        self.request.take();
        match result {
            Ok(page) => self.apply_page(page, cx),
            Err(err) => self.error = Some(err),
        }
        cx.notify();
    }

    fn apply_page(&mut self, page: ServerQueryResult, cx: &mut Context<Self>) {
        let reset = self.displayed.0 != page.page || self.displayed.1 != page.page_size;
        self.total = page.total;
        self.partial = page.possibly_truncated;
        self.params.page = page.page.max(1);
        self.displayed = (self.params.page, page.page_size.max(1), page.items.len());
        self.refreshed = page.refreshed_at;
        self.table.update(cx, |table, cx| {
            table.delegate_mut().set_rows(page.items);
            table.refresh(cx);
            if reset {
                table.scroll_to_row(0, cx);
            }
        });
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.request.is_some() {
            return;
        }
        self.remember_now(cx);
        self.query(true, cx);
    }

    fn handle_row(&mut self, action: &RowAction, window: &mut Window, cx: &mut Context<Self>) {
        let address = match action {
            RowAction::Open(id) | RowAction::Favorite(id) | RowAction::Join(id) => id,
        };
        let Some(row) = self.table.read(cx).delegate().by_address(address).cloned() else {
            return;
        };
        match action {
            RowAction::Open(_) => self.inspect(row, window, cx),
            RowAction::Favorite(_) => self
                .session
                .update(cx, |state, cx| state.toggle_favorite(row, window, cx)),
            RowAction::Join(_) => self.session.update(cx, |state, cx| {
                state.join(address.clone(), Some(row), window, cx)
            }),
        }
    }

    fn inspect(&self, row: ServerSnapshot, window: &mut Window, cx: &mut Context<Self>) {
        detail::open(&self.session, detail::target(row), false, window, cx);
    }

    fn inspect_selection(
        &mut self,
        _: &table::Inspect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let table = self.table.read(cx);
        if let Some(ix) = table.selected_row() {
            self.inspect(table.delegate().row(ix).clone(), window, cx);
        }
    }
}

impl Browser {
    fn empty(&self, cx: &Context<Self>) -> gpui_kit::Div {
        let l = self.locale;
        let (title, text) = if let Some(err) = &self.error {
            (
                l.tr(
                    "当前页服务器加载失败。",
                    "Could not load this page of servers.",
                ),
                l.error(err),
            )
        } else if self.request.is_some() && self.refreshed.is_none() {
            (
                l.tr("正在加载服务器...", "Loading servers..."),
                l.tr(
                    "正在获取首份服务器列表。",
                    "Waiting for the first server list.",
                ),
            )
        } else {
            (
                l.tr(
                    "当前筛选下没有服务器。",
                    "No servers matched the current filters.",
                ),
                l.tr(
                    "可以放宽筛选条件或重新刷新当前页。",
                    "Try a broader search or refresh the current page.",
                ),
            )
        };
        v_flex()
            .w_full()
            .h(gpui_kit::rems(18.))
            .max_h_full()
            .justify_center()
            .items_center()
            .gap_2()
            .p_6()
            .text_center()
            .when(self.error.is_some(), |v| {
                v.child(Icon::new(IconName::CircleX).text_color(cx.theme().danger))
            })
            .child(div().font_weight(gpui_kit::FontWeight::MEDIUM).child(title))
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
    }
}

impl Focusable for Browser {
    fn focus_handle(&self, _: &gpui_kit::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let (page, size, count) = self.displayed;
        let start = if self.total == 0 || count == 0 {
            0
        } else {
            page.saturating_sub(1)
                .saturating_mul(size)
                .saturating_add(1)
        };
        let last = start
            .saturating_add(count)
            .saturating_sub(1)
            .min(self.total);
        let title = l.tr("公开服务器", "Public servers");
        let recent = self.refreshed.map(|d| l.date_time(d));
        let summary = if start == 0 {
            l.tr("当前页没有服务器", "No servers on this page")
                .to_owned()
        } else {
            format!("{start}-{last} / {}", self.total)
        };
        theme::page()
            .key_context("Browser")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::inspect_selection))
            .on_action(cx.listener(|this, _: &Find, w, cx| cx.focus_view(&this.search, w)))
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.refresh(cx)))
            .child(
                theme::heading(title)
                    .child(theme::meta(summary, cx))
                    .child(div().flex_1())
                    .children(recent.map(|value| {
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(format!("{}{value}", l.tr("最近更新：", "Last updated ")))
                    })),
            )
            .child(
                theme::panel(cx)
                    .child(self.toolbar(window, cx))
                    .when_some(self.error.as_ref().filter(|_| count > 0), |v, err| {
                        v.child(
                            div()
                                .px_4()
                                .pb_2()
                                .text_color(cx.theme().danger)
                                .child(l.error(err)),
                        )
                    })
                    .when(self.partial, |v| {
                        v.child(
                            div()
                                .px_4()
                                .pb_2()
                                .text_color(cx.theme().warning)
                                .child(l.tr(
                                    "部分分组未返回完整结果，请稍后刷新。",
                                    "Some groups are incomplete. Refresh to try again.",
                                )),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .when(count > 0, |v| {
                                v.border_t_1().border_color(cx.theme().border)
                            })
                            .child(if count == 0 {
                                self.empty(cx)
                            } else {
                                table::grid(&self.table, title, cx)
                            }),
                    )
                    .child(table::footer(
                        page,
                        self.total.div_ceil(size),
                        l,
                        div(),
                        cx.listener(|this, page: &usize, _, cx| {
                            this.params.page = *page;
                            this.query(false, cx);
                        }),
                        cx,
                    )),
            )
    }
}
