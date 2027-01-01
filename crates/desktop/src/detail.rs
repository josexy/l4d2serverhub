mod panel;
pub(crate) use panel::{init_panel, panel_visible};

use crate::{
    assets::TITLE_ICON,
    locale::{Locale, Msg},
    models::{
        SavedServerSnapshotQueryTarget as Target, ServerDetails, ServerDetailsDisplayMode,
        ServerSnapshot,
    },
    session::{JoinStarted, PreferencesChanged, Session, SnapshotChanged, alert, failed_task},
    table,
    ui::{self, Picker, server_table},
    window::APP_ID,
};
use gpui_kit::{
    App, AppContext, Bounds, ClickEvent, Context, Div, Entity, FontWeight, InteractiveElement,
    IntoElement, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Task,
    TestSupportExt, Window, WindowBounds, WindowOptions,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable, TitleBar, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        notification::Notification,
        scroll::ScrollableElement,
        v_flex,
    },
    div, img,
    prelude::FluentBuilder as _,
    px, rems, size,
};
use hub_core::errors::{AppError, query_error_summary};
use std::time::Duration;
use tokio_util::task::AbortOnDropHandle;

pub(crate) fn target(row: ServerSnapshot) -> Target {
    Target {
        address: row.address.clone(),
        server_id: row.server_id.clone(),
        fallback_name: Some(row.name.clone()),
        fallback_snapshot: Some(row),
    }
}

fn detail_text(id: String, text: &str) -> impl IntoElement + use<> {
    let full = gpui_kit::SharedString::from(text.to_owned());
    server_table::text_cell(id, full.clone()).tooltip(move |w, cx| {
        gpui_kit::component::tooltip::Tooltip::new(full.clone())
            .max_w_96()
            .build(w, cx)
    })
}

fn panel_width(window: &Window) -> gpui_kit::Pixels {
    let rem = window.rem_size();
    (window.viewport_size().width / 3.).clamp(rem * 24., rem * 32.)
}

fn window_options(display_id: Option<gpui_kit::DisplayId>, cx: &App) -> WindowOptions {
    let bounds = Bounds::centered(display_id, size(px(620.), px(760.)), cx);
    WindowOptions {
        display_id,
        app_id: Some(APP_ID.into()),
        #[cfg(target_os = "linux")]
        icon: crate::window::icon(),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(480.), px(560.)).min(&bounds.size)),
        ..TitleBar::window_options()
    }
}

pub(crate) fn open(
    session: &Entity<Session>,
    target: Target,
    separate: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let state = session.read(cx);
    let l = state.locale;
    if let Err(error) = hub_core::steam_launcher::parse_server_address(&target.address) {
        window.push_notification(Notification::error(l.error(&error)), cx);
        return;
    }
    let address = target.address.clone();
    if let Some(handle) = state.details.get(&address) {
        let Some(handle) = *handle else { return };
        if handle.update(cx, |_, w, _| w.activate_window()).is_ok() {
            return;
        }
    }
    if !separate
        && session.read(cx).settings.server_details_display_mode
            == ServerDetailsDisplayMode::SidePanel
    {
        let detail = cx.new(|cx| Detail::new(session.clone(), target, false, window, cx));
        panel::show(detail, window, cx);
        return;
    }
    let requester = window.window_handle();
    let generation = session.read(cx).generation;
    session.update(cx, |state, _| {
        state.details.insert(address.clone(), None);
    });
    let session = session.clone();
    let owner = session.downgrade();
    let options = window_options(window.display(cx).map(|d| d.id()), cx);
    let opening = gpui_kit::open_window(options, cx, move |window, cx| {
        cx.new(|cx| Detail::new(session, target, true, window, cx))
    });
    cx.spawn(async move |cx| {
        let result = opening.await;
        let _ = owner.update(cx, |state, cx| match result {
            Ok((handle, detail)) => {
                if generation != state.generation {
                    detail.update(cx, |view, _| view.stop());
                    let _ = handle.update(cx, |_, w, _| w.remove_window());
                    state.details.remove(&address);
                } else {
                    state.details.insert(address, Some(handle));
                }
            }
            Err(_) => {
                state.details.remove(&address);
                alert(
                    requester,
                    Notification::error(state.locale.tr(Msg::OpenDetailFailed)),
                    cx,
                );
            }
        });
    })
    .detach();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WaitMode {
    Off,
    Remind,
    Join,
}

/// Only real players count. The missing list of a full server cannot prove a free slot.
fn available(details: &ServerDetails) -> bool {
    let row = &details.snapshot;
    let capacity = row.max_players as usize;
    capacity > 0
        && row.last_query_error.is_none()
        && details.players.len() < capacity
        && (!details.players.is_empty() || row.players < row.max_players)
}

fn failed_snapshot(target: &Target, error: &AppError) -> Option<ServerSnapshot> {
    let mut row = target.matching_snapshot()?.clone();
    row.last_query_error = Some(query_error_summary(&error.to_string()));
    Some(row)
}

struct Detail {
    session: Entity<Session>,
    target: Target,
    data: Option<ServerDetails>,
    error: Option<AppError>,
    scroll: gpui_kit::ListState,
    windowed: bool,
    active: bool,
    wait: WaitMode,
    waiting: Picker<WaitMode>,
    query: Option<Task<()>>,
    timer: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Detail {
    fn new(
        session: Entity<Session>,
        target: Target,
        windowed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let waiting = Picker::new(
            &[
                (WaitMode::Off, Msg::RetryOff),
                (WaitMode::Remind, Msg::RetryRemind),
                (WaitMode::Join, Msg::RetryJoin),
            ],
            &WaitMode::Off,
            session.read(cx).locale,
            window,
            cx,
            |this, mode, w, cx| {
                this.wait = mode;
                this.check_slot(w, cx);
            },
        );
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(&session, window, |this, _, event: &JoinStarted, w, cx| {
                if this.target.address == event.0 {
                    this.disarm(w, cx);
                }
            }),
            cx.subscribe_in(
                &session,
                window,
                |this, _, changed: &PreferencesChanged, w, cx| {
                    if changed.network {
                        this.stop();
                        if this.windowed {
                            w.remove_window();
                        } else {
                            cx.notify();
                        }
                    } else {
                        this.scroll.remeasure_items(0..1);
                        this.waiting
                            .sync(&this.wait, this.session.read(cx).locale, w, cx);
                        cx.notify();
                    }
                },
            ),
        ];
        let mut this = Self {
            session,
            target,
            data: None,
            error: None,
            scroll: gpui_kit::ListState::new(
                1,
                gpui_kit::ListAlignment::Top,
                window.rem_size() * 2.5,
            ),
            windowed,
            active: true,
            wait: WaitMode::Off,
            waiting,
            query: None,
            timer: None,
            _subscriptions: subscriptions,
        };
        if windowed {
            window.set_window_title(this.window_title());
        }
        this.refresh(window, cx);
        this.timer = Some(cx.spawn_in(window, async |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(10))
                    .await;
                if this
                    .update_in(cx, |this, w, cx| this.refresh(w, cx))
                    .is_err()
                {
                    break;
                }
            }
        }));
        this
    }

    fn stop(&mut self) {
        self.active = false;
        self.wait = WaitMode::Off;
        self.timer.take();
        self.query.take();
    }

    fn refresh(&mut self, window: &Window, cx: &mut Context<Self>) {
        let state = self.session.read(cx);
        if !self.active || self.query.is_some() || state.importing {
            return;
        }
        let request = self.target.clone();
        let refresh = state.begin_detail(&request.address);
        let generation = state.generation;
        let hub = state.hub.clone();
        let job = AbortOnDropHandle::new(
            state
                .runtime
                .spawn(async move { hub.details(&request).await }),
        );
        self.query = Some(cx.spawn_in(window, async move |this, cx| {
            let result = job.await.map_err(failed_task).and_then(|r| r);
            let _ = this.update_in(cx, |this, window, cx| {
                this.query.take();
                this.scroll.remeasure_items(0..1);
                let state = this.session.read(cx);
                if !this.active || state.generation != generation || state.importing {
                    return;
                }
                match result {
                    Ok(details) if details.snapshot.validate_for(&this.target.address).is_ok() => {
                        let row = details.snapshot.clone();
                        this.error = None;
                        let mut next = target(row.clone());
                        if row.name.trim().is_empty() {
                            next.fallback_name = this.target.fallback_name.take();
                        }
                        this.target = next;
                        this.data = Some(details);
                        if this.windowed {
                            window.set_window_title(this.window_title());
                        }
                        this.session
                            .update(cx, |_, cx| cx.emit(SnapshotChanged(row, refresh)));
                        this.check_slot(window, cx);
                    }
                    outcome => {
                        let err = outcome.err().unwrap_or_else(|| {
                            AppError::InvalidAddress("Mismatched response".into())
                        });
                        if let Some(row) = failed_snapshot(&this.target, &err) {
                            this.session
                                .update(cx, |_, cx| cx.emit(SnapshotChanged(row, refresh)));
                        }
                        this.error = Some(err);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn row(&self) -> Option<&ServerSnapshot> {
        self.data
            .as_ref()
            .map(|d| &d.snapshot)
            .or_else(|| self.target.matching_snapshot())
    }

    fn window_title(&self) -> &str {
        self.target
            .fallback_name
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(&self.target.address)
    }

    fn disarm(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wait = WaitMode::Off;
        self.waiting
            .sync(&self.wait, self.session.read(cx).locale, w, cx);
        cx.notify();
    }

    fn join(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active {
            return;
        }
        self.disarm(window, cx);
        let row = self.row().cloned();
        self.session.update(cx, |state, cx| {
            state.join(self.target.address.clone(), row, window, cx)
        });
    }

    fn check_slot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.active
            || self.error.is_some()
            || self.query.is_some()
            || !self.data.as_ref().is_some_and(available)
        {
            return;
        }
        let state = self.session.read(cx);
        if state.importing || state.joining.contains(&self.target.address) {
            return;
        }
        match self.wait {
            WaitMode::Off => {}
            WaitMode::Remind => {
                let l = state.locale;
                crate::platform::show(window, cx);
                window.request_attention();
                window.push_notification(
                    Notification::info(format!(
                        "{} · {}",
                        self.target.address,
                        l.tr(Msg::SlotAvailable)
                    ))
                    .id1::<Self>(self.target.address.clone()),
                    cx,
                );
            }
            WaitMode::Join => self.join(window, cx),
        }
    }

    fn title(&self, cx: &Context<Self>) -> Div {
        let l = self.session.read(cx).locale;
        let address = &self.target.address;
        let title = self
            .row()
            .map(|r| r.name.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| self.window_title());
        let show_window = l.tr(Msg::DetachDetail);
        h_flex()
            .min_w_0()
            .flex_1()
            .gap_2()
            .when(self.windowed, |v| v.flex_none().w_full().px_4().py_4())
            .when(!self.windowed, |v| v.py_2())
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_1()
                    .child(
                        h_flex()
                            .w_full()
                            .h_6()
                            .text_base()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(detail_text("detail-name".into(), title)),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .h_5()
                            .text_sm()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(cx.theme().muted_foreground)
                            .child(detail_text("detail-address".into(), address)),
                    ),
            )
            .when(!self.windowed, |h| {
                h.child(
                    ui::icon_button("detach", IconName::ExternalLink, show_window)
                        .ghost()
                        .small()
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.stop();
                            cx.notify();
                            open(&this.session, this.target.clone(), true, w, cx);
                        })),
                )
            })
    }

    fn actions(&self, window: &Window, cx: &Context<Self>) -> Div {
        let state = self.session.read(cx);
        let l = state.locale;
        let address = self.target.address.clone();
        let entry = state.library.favorite(&address);
        let favorite = entry.is_some();
        let star = if let Some(entry) = entry {
            let group = state
                .library
                .groups
                .iter()
                .find(|group| group.id == entry.group_id);
            let mut label = l.tr(Msg::RemoveFavorite).to_owned();
            if let Some(group) = group {
                label.push_str(" · ");
                label.push_str(crate::saved::group_name(group, l));
            }
            label
        } else {
            l.tr(Msg::AddFavorite).to_owned()
        };
        let last_join = state
            .library
            .history
            .iter()
            .find(|h| h.address == address)
            .map(|h| l.last_joined(&l.date_time(h.connected_at)));
        let width = if self.windowed {
            window.viewport_size().width
        } else {
            panel_width(window)
        };
        // Reserve enough room for the longer "Remove favorite" state too.
        let compact = width
            < window.rem_size()
                * match l {
                    Locale::Zh => 24.,
                    Locale::En => 31.,
                };
        let copy = l.tr(Msg::CopyAddress);
        let refresh = l.tr(Msg::Refresh);
        let busy = state.joining.contains(&address);
        h_flex()
            .w_full()
            .flex_shrink_0()
            .flex_wrap()
            .gap_2()
            .px_4()
            .pb_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                Button::new("detail-join")
                    .primary()
                    .small()
                    .h_7()
                    .text_sm()
                    .icon(IconName::ExternalLink)
                    .label(l.tr(Msg::Join))
                    .when_some(last_join, |b, text| b.tooltip(text))
                    .disabled(busy || state.importing)
                    .loading(busy)
                    .on_click(cx.listener(|this, event: &ClickEvent, w, cx| {
                        if event.click_count() <= 1 {
                            this.join(w, cx);
                        }
                    })),
            )
            .child(
                ui::icon_button(
                    "detail-star",
                    if favorite {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    },
                    star,
                )
                .secondary()
                .label(if favorite {
                    l.tr(Msg::RemoveFavorite)
                } else {
                    l.tr(Msg::AddFavorite)
                })
                .small()
                .h_7()
                .text_sm()
                .disabled(
                    state.editing
                        || state.importing
                        || state.starring.contains(&self.target.address),
                )
                .on_click(cx.listener(|this, _, w, cx| {
                    this.session
                        .update(cx, |s, cx| s.toggle_target(this.target.clone(), w, cx));
                })),
            )
            .child(
                ui::toolbar_button("copy-address", IconName::Copy, copy, compact)
                    .when(compact, |b| b.w_7())
                    .h_7()
                    .text_sm()
                    .on_click(move |_, w, cx| {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(address.clone()));
                        w.push_notification(Notification::success(l.tr(Msg::AddressCopied)), cx);
                    }),
            )
            .child(
                ui::toolbar_button("detail-refresh", IconName::RefreshCw, refresh, compact)
                    .when(compact, |b| b.w_7())
                    .h_7()
                    .text_sm()
                    .disabled(self.query.is_some())
                    .loading(self.query.is_some())
                    .on_click(cx.listener(|this, _, w, cx| this.refresh(w, cx))),
            )
    }

    fn footer(&self, cx: &App) -> Div {
        let state = self.session.read(cx);
        let label = state.locale.tr(Msg::AutoRetry);
        let busy = state.importing || state.joining.contains(&self.target.address);
        h_flex()
            .w_full()
            .flex_shrink_0()
            .justify_between()
            .gap_3()
            .p_4()
            .bg(cx.theme().background)
            .border_t_1()
            .border_color(cx.theme().border)
            .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
            .child(
                div().w(rems(9.)).h_7().child(
                    self.waiting
                        .select("waiting", label, busy, cx)
                        .small()
                        .h_7(),
                ),
            )
    }

    fn metadata(&self, row: &ServerSnapshot, l: Locale, cx: &App) -> Div {
        let players = l.population(row.players, row.max_players, row.bots);
        let ping = row
            .ping_ms
            .map_or_else(|| l.tr(Msg::Unknown).into(), |ms| format!("{ms} ms"));
        let vac = if row.vac_secured {
            l.tr(Msg::Secured)
        } else {
            l.tr(Msg::Unsecured)
        };
        let query = row
            .query_port
            .filter(|p| p.get() != row.port)
            .map(|port| port.to_string());
        let fields = [
            (
                l.tr(Msg::Map),
                Some(if row.map.is_empty() {
                    "-"
                } else {
                    row.map.as_str()
                }),
            ),
            (l.tr(Msg::Players), Some(players.as_str())),
            (l.tr(Msg::Ping), Some(ping.as_str())),
            ("VAC", Some(vac)),
            (l.tr(Msg::Game), row.game_description.as_deref()),
            (l.tr(Msg::ServerType), row.server_type.as_deref()),
            (l.tr(Msg::OperatingSystem), row.environment.as_deref()),
            (l.tr(Msg::Version), row.version.as_deref()),
            (l.tr(Msg::QueryPort), query.as_deref()),
        ];
        let mut list = ui::inset(cx).gap_1p5().p_3();
        for (ix, (label, value)) in fields.into_iter().enumerate() {
            if let Some(value) = value.filter(|v| !v.trim().is_empty()) {
                list = list.child(
                    ui::property_row(label, rems(5.5), cx).h_5().gap_2().child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .font_weight(FontWeight::MEDIUM)
                            .child(detail_text(format!("detail-field-{ix}"), value)),
                    ),
                );
            }
        }
        v_flex()
            .gap_2()
            .flex_shrink_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(l.tr(Msg::Snapshot)),
            )
            .child(list)
            .child(h_flex().child(server_table::badge(
                table::primary_mode(Some(row), &[]),
                l,
                cx,
            )))
    }

    fn player_count(&self) -> usize {
        self.data.as_ref().map_or(0, |data| {
            if data.players.is_empty() {
                data.snapshot.players.min(255) as usize
            } else {
                data.players.len()
            }
        })
    }

    fn roster_heading(&self, l: Locale, cx: &App) -> Div {
        let count = self.player_count();
        let mut list = v_flex().flex_shrink_0().gap_1().child(
            h_flex()
                .mb_1()
                .justify_between()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{} ({count})", l.tr(Msg::PlayerList))),
                )
                .child(
                    Icon::new(if self.query.is_some() {
                        IconName::LoaderCircle
                    } else {
                        IconName::Users
                    })
                    .size_4()
                    .text_color(cx.theme().muted_foreground),
                ),
        );
        if count == 0 {
            let message = if self.query.is_some() {
                l.tr(Msg::Loading)
            } else if self.error.is_some() {
                l.tr(Msg::NoPlayerList)
            } else {
                l.tr(Msg::NoPlayers)
            };
            return list.child(div().text_color(cx.theme().muted_foreground).child(message));
        }
        // Placeholder names are display-only and must not participate in slot checks.
        if self
            .data
            .as_ref()
            .is_some_and(|data| data.players.is_empty())
        {
            list = list.child(
                div()
                    .text_color(cx.theme().muted_foreground)
                    .child(l.tr(Msg::PlayerNamesUnavailable)),
            );
        }
        list.child(
            h_flex()
                .gap_2()
                .px_2()
                .text_color(cx.theme().muted_foreground)
                .text_xs()
                .child(div().flex_1().child(l.tr(Msg::Player)))
                .child(div().w_16().text_right().child(l.tr(Msg::Score)))
                .child(div().w(rems(4.5)).text_right().child(l.tr(Msg::PlayTime))),
        )
    }

    fn player_row(&self, i: usize, l: Locale, cx: &App) -> Div {
        let (name, score, duration) =
            if let Some(player) = self.data.as_ref().and_then(|data| data.players.get(i)) {
                (
                    player.name.clone(),
                    player.score.to_string(),
                    if player.duration_formatted.is_empty() {
                        crate::models::format_player_duration(player.duration_sec as f64)
                    } else {
                        player.duration_formatted.clone()
                    },
                )
            } else {
                (
                    format!("{} {}", l.tr(Msg::Player), i + 1),
                    "—".into(),
                    "—".into(),
                )
            };
        div()
            .px_4()
            .pt_1()
            .when(i + 1 == self.player_count(), |v| v.pb_4())
            .child(
                h_flex()
                    .gap_2()
                    .border_1()
                    .rounded(cx.theme().radius)
                    .bg(cx.theme().group_box)
                    .border_color(cx.theme().border)
                    .px_2()
                    .h(rems(2.125))
                    .flex_shrink_0()
                    .child(detail_text(format!("player-{i}"), &name))
                    .child(
                        div()
                            .text_right()
                            .w_16()
                            .text_color(cx.theme().muted_foreground)
                            .child(score),
                    )
                    .child(
                        div()
                            .text_right()
                            .w(rems(4.5))
                            .text_color(cx.theme().muted_foreground)
                            .child(duration),
                    ),
            )
    }

    fn summary(&self, l: Locale, cx: &App) -> Div {
        let error = self
            .error
            .as_ref()
            .map(|err| l.error(err).to_owned())
            .or_else(|| self.row().and_then(|row| table::snapshot_error(row, l)));
        v_flex()
            .w_full()
            .px_4()
            .pt_4()
            .when(self.player_count() == 0, |v| v.pb_4())
            .gap_5()
            .when_some(error, |view, message| {
                view.child(ui::inline_error("detail-error", message, cx))
            })
            .when_some(self.row(), |view, row| {
                view.child(self.metadata(row, l, cx))
            })
            .child(self.roster_heading(l, cx))
    }
}

impl Render for Detail {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.session.read(cx).locale;
        // One scroll area for the variable-height summary and all player rows.
        // Keep the scroll anchor across automatic refreshes and only lay out
        // the visible part of a busy server's roster during the slide.
        let rows = self.player_count() + 1;
        let previous = self.scroll.item_count();
        if rows != previous {
            let keep = previous.min(rows);
            self.scroll.splice(keep..previous, rows - keep);
            self.scroll = self
                .scroll
                .clone()
                .with_uniform_item_height(window.rem_size() * 2.375);
        }
        let detail = cx.entity();
        let content = gpui_kit::list(self.scroll.clone(), move |ix, _, cx| {
            let view = detail.read(cx);
            if ix == 0 {
                view.summary(l, cx)
            } else {
                view.player_row(ix - 1, l, cx)
            }
            .into_any_element()
        })
        .size_full();
        let body = v_flex();
        #[cfg(windows)]
        let body = body.font(crate::theme::ui_font(cx));
        body.size_full()
            .min_h_0()
            .bg(cx.theme().group_box)
            .text_color(cx.theme().foreground)
            .text_sm()
            .when(self.windowed, |view| {
                let title = self.window_title().to_owned();
                view.child(
                    TitleBar::new().child(
                        h_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_2()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .child(img(TITLE_ICON).size_4().flex_shrink_0())
                            .child(
                                div()
                                    .id("detail-caption")
                                    .test_support()
                                    .role(gpui_kit::Role::Heading)
                                    .aria_label(title.clone())
                                    .min_w_0()
                                    .truncate()
                                    .child(title),
                            ),
                    ),
                )
                .child(self.title(cx))
            })
            .child(self.actions(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .child(content)
                    .vertical_scrollbar(&self.scroll),
            )
            .child(self.footer(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        sandbox,
        test_support::{until, view},
    };
    use gpui_kit::{TestAppContext, test::TestWindowExt};

    #[test]
    fn slot_check_uses_real_players_and_never_assumes_an_unreported_full_server_is_open() {
        let mut details = sandbox::rows(2).pop().unwrap();
        assert!(available(&details));
        details.snapshot.last_query_error = Some("offline".into());
        assert!(!available(&details));
        details.snapshot.last_query_error = None;
        details.snapshot.max_players = 0;
        assert!(!available(&details));
        details.snapshot.max_players = 5;
        assert!(!available(&details));
        details.players.pop();
        assert!(available(&details)); // The player list confirms a free slot.
        details.players.clear();
        assert!(!available(&details)); // An empty roster cannot override a full snapshot.
        details.snapshot.players = 4;
        assert!(available(&details)); // Four painted placeholders are not a real roster.
    }

    #[gpui_kit::test]
    fn detached_options_use_the_requested_display_for_placement(cx: &mut TestAppContext) {
        let secondary = gpui_kit::DisplayId::new(42);
        cx.simulate_display_added(secondary, None);
        cx.update(|cx| {
            let options = window_options(Some(secondary), cx);
            assert_eq!(options.display_id, Some(secondary));
            let Some(WindowBounds::Windowed(bounds)) = options.window_bounds else {
                panic!("missing detail window bounds");
            };
            assert_eq!(
                bounds.center(),
                cx.find_display(secondary)
                    .unwrap()
                    .visible_bounds()
                    .center()
            );
        });
    }

    #[test]
    fn detail_snapshot_redacts_sensitive_upstream_errors_before_serialization() {
        let error = AppError::UpstreamUnavailable(
            "HTTP 403 https://private-user:private-pass@proxy.invalid/path\ntoken=private-key"
                .into(),
        );
        let row = failed_snapshot(&target(sandbox::sample(1)), &error).unwrap();
        let reason = row.last_query_error.as_deref().unwrap();
        assert!(reason.contains("HTTP 403"));
        for locale in [Locale::Zh, Locale::En] {
            assert!(!reason.contains(locale.error(&error)));
        }
        let json = serde_json::to_string(&row).unwrap();
        assert!(!json.contains("private-") && !json.contains("proxy.invalid"));
    }

    #[gpui_kit::test]
    async fn detail_failure_persists_the_same_domain_reason_in_both_languages(
        cx: &mut TestAppContext,
    ) {
        use crate::{saved::Saved, test_support::frame};
        let (rt, w, _saved, session) = view(cx, |s, w, cx| {
            Saved::new(hub_core::SavedList::History, s, w, cx)
        })
        .await;
        let hub = cx.update(|cx| session.read(cx).hub.clone());
        for (index, locale) in [(200, Locale::Zh), (201, Locale::En)] {
            // These addresses are outside the sandbox's server list.
            let row = sandbox::sample(index);
            rt.block_on(hub_core::history_store::add_history(hub.pool(), &row))
                .unwrap();
            cx.update(|cx| {
                session.update(cx, |s, cx| {
                    s.locale = locale;
                    s.reload(w, cx);
                })
            });
            until(&rt, cx, |cx| session.read(cx).reload.is_none());
            frame(cx, w, |window, cx| {
                open(&session, target(row.clone()), true, window, cx)
            });
            until(&rt, cx, |cx| {
                let counts = session.read(cx).library.history_counts;
                counts.errors == counts.total && counts.total > 0
            });
            let inspector = cx.update(|cx| session.read(cx).details[&row.address].unwrap());
            frame(cx, inspector, |window, _| {
                assert_eq!(
                    window.find("detail-error").label(),
                    Some(locale.error(&AppError::NetworkTimeout))
                );
            });
            let backup = rt
                .block_on(hub_core::import_export::export_data(hub.pool()))
                .unwrap();
            for record in backup.history {
                let saved = record.last_snapshot.unwrap();
                assert_eq!(saved.last_query_error.as_deref(), Some("Network timeout"));
                assert_eq!(
                    table::snapshot_error(&saved, locale).unwrap(),
                    format!("{} · Network timeout", locale.tr(Msg::QueryFailed))
                );
            }
        }
    }

    #[gpui_kit::test]
    async fn detached_caption_and_system_title_follow_the_server_name(cx: &mut TestAppContext) {
        use crate::test_support::frame;
        use gpui_kit::VisualTestContext;
        let (rt, handle, detail, _) = view(cx, |s, w, cx| {
            let mut request = target(sandbox::sample(6));
            request.fallback_name = Some("  Favorite  ".into());
            Detail::new(s, request, true, w, cx)
        })
        .await;
        let mut visual = VisualTestContext::from_window(handle, cx);
        cx.simulate_window_resize(handle, size(px(480.), px(560.)));
        for expected in ["Favorite".to_owned(), sandbox::sample(6).name] {
            assert_eq!(visual.window_title().as_deref(), Some(expected.as_str()));
            frame(cx, handle, |w, _| {
                let caption = w.find("detail-caption");
                assert_eq!(caption.label(), Some(expected.as_str()));
                #[cfg(windows)]
                assert!(caption.bounds().right() <= w.find("minimize").bounds().left());
            });
            until(&rt, cx, |cx| detail.read(cx).data.is_some());
        }
    }

    #[gpui_kit::test]
    async fn compact_toolbar_keeps_action_names_and_disables_refresh_while_busy(
        cx: &mut TestAppContext,
    ) {
        use crate::test_support::frame;
        let (rt, handle, detail, _) = view(cx, |s, w, cx| {
            s.update(cx, |state, _| state.locale = Locale::En);
            Detail::new(s, target(sandbox::sample(1)), true, w, cx)
        })
        .await;
        until(&rt, cx, |cx| detail.read(cx).data.is_some());
        for (width, compact) in [(800., false), (480., true)] {
            cx.simulate_window_resize(handle, size(px(width), px(560.)));
            frame(cx, handle, |w, cx| {
                for (id, label) in [
                    ("copy-address", Msg::CopyAddress),
                    ("detail-refresh", Msg::Refresh),
                ] {
                    let button = w.find(id);
                    assert!(button.visible());
                    assert_eq!(button.label(), Some(Locale::En.tr(label)));
                    assert_eq!(
                        button.bounds().size.width == button.bounds().size.height,
                        compact
                    );
                }
                w.click("detail-refresh", cx);
                assert_eq!(w.find("detail-refresh").disabled(), Some(true));
            });
            until(&rt, cx, |cx| detail.read(cx).query.is_none());
        }
    }

    #[gpui_kit::test]
    async fn snapshot_error_and_localized_default_star_yield_to_a_new_error(
        cx: &mut TestAppContext,
    ) {
        use crate::test_support::{click, frame};
        let (rt, handle, detail, session) = view(cx, |s, w, cx| {
            s.update(cx, |state, _| state.locale = Locale::Zh);
            let mut request = target(sandbox::sample(11));
            request.fallback_name = Some("   ".into());
            Detail::new(s, request, true, w, cx)
        })
        .await;
        let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
        assert_eq!(visual.window_title(), Some(sandbox::sample(11).address));
        until(&rt, cx, |cx| detail.read(cx).data.is_some());
        frame(cx, handle, |w, _| {
            assert_eq!(w.find("detail-error").label(), Some("查询失败 · Timeout"));
        });
        click(cx, handle, "detail-star");
        click(cx, handle, "save-entry");
        until(&rt, cx, |cx| !session.read(cx).library.favorites.is_empty());
        frame(cx, handle, |w, cx| {
            assert_eq!(w.find("detail-star").label(), Some("取消收藏 · 默认分组"));
            detail.update(cx, |d, cx| {
                d.error = Some(AppError::NetworkTimeout);
                cx.notify();
            });
        });
        frame(cx, handle, |w, _| {
            assert_eq!(
                w.find("detail-error").label(),
                Some(Locale::Zh.error(&AppError::NetworkTimeout))
            );
        });
    }

    #[gpui_kit::test]
    async fn manual_and_automatic_join_share_one_gate_and_timer_cannot_rejoin(
        cx: &mut TestAppContext,
    ) {
        let (runtime, handle, detail, session) = view(cx, |session, w, cx| {
            Detail::new(session, target(sandbox::sample(0)), true, w, cx)
        })
        .await;
        until(&runtime, cx, |cx| detail.read(cx).data.is_some());
        cx.update_window(handle, |_, w, cx| {
            w.render_frame(cx);
            detail.update(cx, |d, cx| {
                d.wait = WaitMode::Join;
                d.check_slot(w, cx);
                d.join(w, cx);
                assert!(d.wait == WaitMode::Off);
                assert_eq!(d.session.read(cx).joining.len(), 1);
            });
        })
        .unwrap();
        until(&runtime, cx, |cx| {
            !session.read(cx).library.history.is_empty()
        });
        cx.executor().advance_clock(Duration::from_secs(11));
        until(&runtime, cx, |cx| detail.read(cx).query.is_none());
        cx.update(|cx| {
            let state = session.read(cx);
            assert_eq!(state.dispatches, 1);
            assert_eq!(state.library.history[0].address, "127.0.0.1:27015");
            assert_eq!(state.library.history[0].connection_count, 1);
            assert_eq!(
                state.library.history[0]
                    .last_snapshot
                    .as_ref()
                    .unwrap()
                    .query_port
                    .unwrap()
                    .get(),
                27016
            );
        });
    }

    #[gpui_kit::test]
    async fn reminder_activates_only_its_owner_and_turning_it_off_stops_focus_changes(
        cx: &mut TestAppContext,
    ) {
        let (runtime, handle, detail, session) = view(cx, |s, w, cx| {
            Detail::new(s, target(sandbox::sample(1)), true, w, cx)
        })
        .await;
        until(&runtime, cx, |cx| detail.read(cx).data.is_some());
        let other = sandbox::sample(3);
        let address = other.address.clone();
        cx.update_window(handle, |_, w, cx| {
            open(&session, target(other), true, w, cx)
        })
        .unwrap();
        until(&runtime, cx, |cx| {
            session.read(cx).details[&address].is_some()
        });
        let second = cx.update(|cx| session.read(cx).details[&address].unwrap());
        let activate_second = |cx: &mut TestAppContext| {
            cx.update_window(second, |_, w, _| w.activate_window())
                .unwrap();
            cx.run_until_parked();
            cx.update(|cx| assert_eq!(cx.active_window().unwrap().window_id(), second.window_id()));
        };
        activate_second(cx);
        crate::test_support::choose(cx, handle, "waiting", "down");
        cx.update(|cx| {
            assert!(detail.read(cx).wait == WaitMode::Remind);
            assert_eq!(cx.active_window().unwrap().window_id(), handle.window_id());
        });
        crate::test_support::choose(cx, handle, "waiting", "up");
        cx.update(|cx| assert!(detail.read(cx).wait == WaitMode::Off));
        activate_second(cx);
        cx.executor().advance_clock(Duration::from_secs(11));
        until(&runtime, cx, |cx| detail.read(cx).query.is_none());
        cx.update(|cx| {
            assert_eq!(cx.active_window().unwrap().window_id(), second.window_id());
            assert!(session.read(cx).library.history.is_empty());
            assert_eq!(session.read(cx).dispatches, 0);
        });
    }

    #[gpui_kit::test]
    async fn sheet_preserves_window_controls_and_dismisses_only_below_the_bar(
        cx: &mut TestAppContext,
    ) {
        use crate::test_support::frame;
        use gpui_kit::{VisualTestContext, point};

        let (_rt, handle, _, session) = view(cx, crate::shell::Shell::new).await;
        let mut visual = VisualTestContext::from_window(handle, cx);
        for escape in [true, false] {
            frame(cx, handle, |w, cx| {
                open(&session, target(sandbox::sample(1)), false, w, cx);
            });
            frame(cx, handle, |w, cx| {
                let bar = w.find("title-bar").bounds();
                let sheet = w.find("sheet-content").bounds();
                assert_eq!(bar.size.height, gpui_kit::component::TITLE_BAR_HEIGHT);
                assert!(sheet.top() >= bar.bottom());
                assert!(sheet.size.width > w.rem_size() * 24.);
                #[cfg(windows)]
                for id in ["minimize", "maximize", "close"] {
                    use gpui_kit::{InputEvent, MouseButton, MouseDownEvent};
                    let position = w.within("title-bar").find(id).bounds().center();
                    assert!(bar.contains(&position));
                    // Kit prevents the default drag only when a caption button takes the press.
                    let result = w.dispatch_event(
                        MouseDownEvent {
                            button: MouseButton::Left,
                            position,
                            click_count: 1,
                            modifiers: Default::default(),
                            first_mouse: false,
                        }
                        .to_platform_input(),
                        cx,
                    );
                    assert!(
                        result.default_prevented && result.propagate,
                        "{id} was occluded"
                    );
                }
                w.click("title-bar", cx);
                assert!(panel_visible(w, cx));
                if escape {
                    w.press("escape", cx);
                }
            });
            if !escape {
                visual.simulate_click(point(px(150.), px(110.)), Default::default());
            }
            frame(cx, handle, |w, cx| assert!(!panel_visible(w, cx)));
        }
    }

    #[gpui_kit::test]
    async fn narrow_sheet_keeps_actions_and_retry_visible_while_scrolling(cx: &mut TestAppContext) {
        use crate::test_support::{choose, frame, scroll_down};

        let (runtime, handle, _, session) = view(cx, crate::shell::Shell::new).await;
        cx.simulate_window_resize(handle, size(px(900.), px(620.)));
        frame(cx, handle, |w, cx| {
            open(&session, target(sandbox::sample(1)), false, w, cx)
        });
        let mut fixed = None;
        frame(cx, handle, |w, _| {
            let sheet = w.find("sheet-content").bounds();
            assert_eq!(sheet.size.width, w.rem_size() * 24.);
            let retry = w.find("waiting").bounds();
            assert!(retry.bottom() <= w.viewport_size().height);
            fixed = Some((retry, w.find("detail-join").bounds()));
        });
        scroll_down(cx, handle, "detail-field-3");
        frame(cx, handle, |w, _| {
            assert_eq!(
                fixed,
                Some((w.find("waiting").bounds(), w.find("detail-join").bounds()))
            );
        });
        choose(cx, handle, "waiting", "down down");
        until(&runtime, cx, |cx| session.read(cx).dispatches == 1);
        frame(cx, handle, |w, cx| {
            let off = session.read(cx).locale.tr(Msg::RetryOff);
            assert_eq!(w.find("waiting").value(), Some(off));
        });
    }

    #[gpui_kit::test]
    async fn cancelled_refresh_and_source_change_disarm_the_detail(cx: &mut TestAppContext) {
        let (runtime, handle, detail, session) = view(cx, |session, w, cx| {
            Detail::new(session, target(sandbox::sample(2)), true, w, cx)
        })
        .await;
        until(&runtime, cx, |cx| detail.read(cx).data.is_some());
        cx.update_window(handle, |_, w, cx| {
            detail.update(cx, |d, cx| {
                d.refresh(w, cx);
                d.wait = WaitMode::Join;
                d.refresh(w, cx);
                assert!(d.query.is_some());
            });
            session.update(cx, |s, cx| {
                let mut next = s.settings.clone();
                next.server_list_source = crate::models::ServerListSource::Steam;
                s.sync_settings(next, false, false, cx);
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(21));
        cx.run_until_parked();
        cx.update(|cx| {
            let detail = detail.read(cx);
            assert!(!detail.active && detail.wait == WaitMode::Off);
            assert!(detail.query.is_none() && detail.timer.is_none());
            assert_eq!(session.read(cx).dispatches, 0);
            assert!(cx.windows().is_empty());
        });
    }
}
