mod edit;
mod grid;
mod refresh;
mod rows;

use crate::{
    browser::{Find, Refresh},
    detail,
    locale::{Locale, Msg},
    models::{FavoriteGroup, SavedServerSnapshotQueryTarget as Target, ServerSnapshot},
    session::{LibraryChanged, PreferencesChanged, Session, SnapshotChanged},
    table::{self, Field, Sort},
    ui::{
        self,
        server_table::{Action, Layout, RowAction, Update, sort_button},
    },
};
use edit::Intent;
use gpui_kit::{
    App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Render, Styled, Subscription, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Selectable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        input::{InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        resizable::{ResizableState, h_resizable, resizable_panel},
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};
use grid::Grid;
use hub_core::{SavedList, SavedRecord};
use rows::Row;
use std::collections::HashSet;

struct GroupSelected(String, Option<String>);
impl EventEmitter<GroupSelected> for Session {}

pub(crate) fn pick_group(
    session: &Entity<Session>,
    target: Target,
    window: &mut Window,
    cx: &mut App,
) {
    edit::open(
        session,
        Intent::Pick(Box::new(target)),
        "default",
        window,
        cx,
    );
}

pub(crate) fn group_name(group: &FavoriteGroup, l: Locale) -> &str {
    if group.id == "default" {
        l.tr(Msg::DefaultGroup)
    } else {
        &group.name
    }
}

pub(crate) struct Saved {
    session: Entity<Session>,
    list: SavedList,
    table: ui::ServerTable<Grid>,
    search: Entity<InputState>,
    query: String,
    search_open: bool,
    focus: gpui_kit::FocusHandle,
    group: String,
    sidebar: bool,
    splitter: Entity<ResizableState>,
    rows: Vec<Row>,
    page: usize,
    page_size: usize,
    revision: u64,
    batch: Option<refresh::Batch>,
    _subscriptions: Vec<Subscription>,
}

fn removal_button(id: &'static str, label: &'static str, cx: &App) -> Button {
    let t = cx.theme();
    ui::icon_button(id, IconName::Trash, label)
        .small()
        .bg(t.danger.opacity(0.1))
        .border_color(t.transparent)
        .text_color(t.danger)
}

impl Saved {
    pub(crate) fn new(
        list: SavedList,
        session: Entity<Session>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = session.read(cx).locale;
        let search = cx.new(|cx| InputState::new(w, cx).placeholder(locale.tr(Msg::SearchSaved)));
        let table = ui::ServerTable::new(Grid::new(locale, list), &session, w, cx);
        let splitter = cx.new(|_| ResizableState::default());
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe(&session, |this, _, _: &LibraryChanged, cx| {
                this.rebuild(false, cx)
            }),
            cx.subscribe_in(&session, w, |this, _, event: &GroupSelected, w, cx| {
                if this.favorites() {
                    this.change_group(event.0.clone(), cx);
                    if let Some(id) = &event.1 {
                        this.start_refresh(Some(id), false, w, cx);
                    }
                }
            }),
            cx.subscribe_in(&session, w, |this, _, event: &PreferencesChanged, w, cx| {
                if event.network {
                    this.cancel(cx);
                }
                let locale = this.session.read(cx).locale;
                if !event.imported && this.table.source(cx).locale == locale {
                    return;
                }
                this.search.update(cx, |s, cx| {
                    s.set_placeholder(locale.tr(Msg::SearchSaved), w, cx);
                    if event.imported {
                        s.set_value("", w, cx);
                    }
                });
                if event.imported {
                    this.group = "default".into();
                    this.query.clear();
                    this.search_open = false;
                }
                this.rebuild(event.imported, cx);
            }),
            cx.subscribe_in(&session, w, |this, _, event: &SnapshotChanged, w, cx| {
                this.detail_snapshot(event, w, cx)
            }),
            cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) && !search.read(cx).is_composing() {
                    this.query = search.read(cx).value().trim().to_lowercase();
                    this.rebuild(true, cx);
                }
            }),
            cx.subscribe_in(table.state(), w, |this, _, action: &Action, w, cx| {
                this.act(action, w, cx)
            }),
        ];
        let mut this = Self {
            list,
            session,
            search,
            table,
            splitter,
            sidebar: true,
            rows: vec![],
            query: String::new(),
            search_open: false,
            focus: cx.focus_handle(),
            group: "default".into(),
            page: 1,
            page_size: 50,
            revision: 0,
            batch: None,
            _subscriptions: subscriptions,
        };
        this.rebuild(false, cx);
        this
    }

    fn favorites(&self) -> bool {
        self.list == SavedList::Favorites
    }
    fn change_group(&mut self, id: String, cx: &mut Context<Self>) {
        if self.group != id {
            self.cancel(cx);
            self.group = id;
            self.rebuild(true, cx);
        }
    }
    fn apply_received(&self, rows: &mut [Row]) {
        if let Some(batch) = &self.batch {
            for row in rows {
                if let Some(snapshot) = batch.received.get(&row.target.address) {
                    row.apply(snapshot);
                }
            }
        }
    }
    fn rebuild(&mut self, reset: bool, cx: &mut Context<Self>) {
        let state = self.session.read(cx);
        let library = &state.library;
        let locale = state.locale;
        if !library.groups.iter().any(|g| g.id == self.group) {
            self.group = "default".into();
        }
        let mut rows: Vec<Row> = if self.favorites() {
            library
                .favorites
                .iter()
                .filter(|f| f.group_id == self.group)
                .map(Row::from)
                .collect()
        } else {
            rows::history(&library.history)
        };
        self.apply_received(&mut rows);
        rows.retain(|row| row.matches(&self.query, locale));
        let sort = self.table.source(cx).sort;
        if sort.field().is_some() {
            rows.sort_by(|a, b| sort.compare(a.into(), b.into(), locale));
        }
        self.rows = rows;
        self.page = if reset {
            1
        } else {
            self.page
                .min(self.rows.len().div_ceil(self.page_size).max(1))
        };
        self.show_page(reset, cx);
    }

    fn show_page(&self, reset: bool, cx: &mut Context<Self>) {
        let start = (self.page - 1) * self.page_size;
        let end = (start + self.page_size).min(self.rows.len());
        let locale = self.session.read(cx).locale;
        self.table.update(cx, |g| {
            g.locale = locale;
            g.rows = self.rows[start..end].to_vec();
            self.apply_received(&mut g.rows);
            if reset {
                g.chosen.clear();
                Update::Reset
            } else {
                g.chosen.retain(|id| g.rows.iter().any(|r| r.id == *id));
                Update::Reorder
            }
        });
        cx.notify();
    }

    fn act(&mut self, action: &Action, w: &mut Window, cx: &mut Context<Self>) {
        let (command, id) = match action {
            Action::Sort(col) => {
                self.table.update(cx, |grid| {
                    grid.sort.toggle(*col);
                    Update::Unchanged
                });
                self.rebuild(true, cx);
                return;
            }
            Action::Check(_, _) | Action::All(_) => {
                self.table.update(cx, |grid| {
                    match action {
                        Action::Check(id, true) => {
                            grid.chosen.insert(id.clone());
                        }
                        Action::Check(id, false) => {
                            grid.chosen.remove(id);
                        }
                        Action::All(true) => {
                            grid.chosen = grid.rows.iter().map(|r| r.id.clone()).collect()
                        }
                        _ => grid.chosen.clear(),
                    }
                    Update::Repaint
                });
                cx.notify();
                return;
            }
            Action::Row(command, id) => (command, id),
        };
        let Some(row) = self
            .table
            .source(cx)
            .rows
            .iter()
            .find(|r| r.id == *id)
            .cloned()
        else {
            return;
        };
        match command {
            RowAction::Open => detail::open(&self.session, row.target, false, w, cx),
            RowAction::Join => self.session.update(cx, |s, cx| {
                s.join_saved(row.target, row.records[0].clone(), self.list, w, cx)
            }),
            RowAction::Star => self
                .session
                .update(cx, |s, cx| s.toggle_target(row.target, w, cx)),
            RowAction::Edit => {
                let favorite = self
                    .session
                    .read(cx)
                    .library
                    .favorites
                    .iter()
                    .find(|f| f.id == *id)
                    .cloned();
                if let Some(entry) = favorite {
                    self.edit(Intent::Favorite(Some(Box::new(entry))), w, cx);
                }
            }
            RowAction::Delete => self.confirm_delete(row.records, w, cx),
        }
    }

    fn confirm_delete(&mut self, rows: Vec<SavedRecord>, w: &mut Window, cx: &mut Context<Self>) {
        let epoch = self.session.read(cx).hub.snapshot_epoch();
        self.edit(Intent::Delete(self.list, rows, epoch), w, cx);
    }

    fn edit(&mut self, intent: Intent, w: &mut Window, cx: &mut Context<Self>) {
        self.cancel(cx);
        edit::open(&self.session, intent, &self.group, w, cx)
    }

    fn selected(&self, cx: &App) -> Vec<SavedRecord> {
        let grid = self.table.source(cx);
        grid.rows
            .iter()
            .filter(|row| grid.chosen.contains(&row.id))
            .flat_map(|row| row.records.iter().cloned())
            .collect()
    }

    fn groups(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let state = self.session.read(cx);
        let l = state.locale;
        let lib = &state.library;
        let busy = state.importing || state.editing;
        let t = cx.theme();
        let mut list = v_flex().p_2().gap_1();
        for group in &lib.groups {
            let id = group.id.clone();
            let label = group_name(group, l).to_owned();
            let count = lib.group_counts(&group.id).total;
            let name = label.clone();
            let delete = group.clone();

            let active = group.id == self.group;
            list =
                list.child(
                    h_flex()
                        .h(rems(2.75))
                        .flex_shrink_0()
                        .pr_1()
                        .border_1()
                        .border_color(t.transparent)
                        .rounded(t.radius)
                        .when(active, |v| {
                            v.bg(t.sidebar_accent).border_color(t.primary.opacity(0.12))
                        })
                        .child(
                            Button::new(format!("group-{id}"))
                                .ghost()
                                .small()
                                .h_full()
                                .flex_1()
                                .flex_shrink(1.)
                                .min_w_0()
                                .px_2()
                                .selected(active)
                                .aria_selected(active)
                                .when(active, |b| {
                                    b.bg(t.transparent).text_color(t.sidebar_accent_foreground)
                                })
                                .icon(
                                    Icon::new(if active {
                                        IconName::FolderOpen
                                    } else {
                                        IconName::Folder
                                    })
                                    .text_color(if active {
                                        t.primary
                                    } else {
                                        t.muted_foreground
                                    }),
                                )
                                .accessibility_label(label.clone())
                                .tooltip(label)
                                .child(div().min_w_0().flex_1().truncate().child(name))
                                .child(
                                    h_flex()
                                        .flex_shrink_0()
                                        .px_1()
                                        .h_5()
                                        .min_w(rems(1.375))
                                        .justify_center()
                                        .rounded(t.radius)
                                        .bg(if active { t.group_box } else { t.secondary })
                                        .text_xs()
                                        .text_color(if active {
                                            t.primary
                                        } else {
                                            t.secondary_foreground
                                        })
                                        .child(count.to_string()),
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_group(id.clone(), cx)
                                })),
                        )
                        .when(active && group.id != "default", |v| {
                            v.child(
                                ui::icon_button(
                                    "delete-group",
                                    IconName::Trash,
                                    l.tr(Msg::ConfirmDeleteGroup),
                                )
                                .ghost()
                                .small()
                                .disabled(busy)
                                .on_click(cx.listener(
                                    move |this, _, w, cx| this.delete_group(delete.clone(), w, cx),
                                )),
                            )
                        }),
                );
        }
        v_flex()
            .size_full()
            .bg(t.table_head)
            .rounded_l(t.radius_lg)
            .border_r_1()
            .border_color(t.border)
            .child(
                h_flex()
                    .h(rems(2.625))
                    .flex_shrink_0()
                    .px_4()
                    .border_b_1()
                    .border_color(t.border)
                    .text_xs()
                    .text_color(t.muted_foreground)
                    .child(l.tr(Msg::Groups)),
            )
            .child(div().flex_1().min_h_0().child(list).overflow_y_scrollbar())
    }

    fn delete_group(&mut self, group: FavoriteGroup, w: &mut Window, cx: &mut Context<Self>) {
        let ids = self
            .session
            .read(cx)
            .library
            .favorites
            .iter()
            .filter(|f| f.group_id == group.id)
            .map(|f| f.id.clone())
            .collect();
        self.edit(Intent::DeleteGroup(group, ids), w, cx);
    }

    fn group_menu(&self, group: &FavoriteGroup, cx: &Context<Self>) -> impl IntoElement {
        let state = self.session.read(cx);
        let l = state.locale;
        let label = l.tr(Msg::GroupActions);
        let owner = cx.weak_entity();
        let group = group.clone();
        ui::icon_button("group-menu", IconName::Ellipsis, label)
            .small()
            .ghost()
            .disabled(state.importing || state.editing)
            .dropdown_menu(move |menu, _, _| {
                let rename = owner.clone();
                let edit = group.clone();
                let delete = owner.clone();
                let remove = group.clone();
                menu.item(
                    PopupMenuItem::new(l.tr(Msg::RenameGroup))
                        .icon(IconName::SquarePen)
                        .on_click(move |_, w, cx| {
                            let _ = rename.update(cx, |this, cx| {
                                this.edit(Intent::Group(Some(edit.clone())), w, cx)
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(l.tr(Msg::DeleteGroup))
                        .icon(IconName::Trash)
                        .danger()
                        .on_click(move |_, w, cx| {
                            let _ = delete
                                .update(cx, |this, cx| this.delete_group(remove.clone(), w, cx));
                        }),
                )
            })
    }

    fn heading(&self, compact: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let s = self.session.read(cx);
        let l = s.locale;
        let fav = self.favorites();
        let busy = s.importing || s.editing;
        let sidebar = l.tr(Msg::ToggleGroups);
        let refresh = if fav {
            l.tr(Msg::RefreshGroup)
        } else {
            l.tr(Msg::RefreshHistory)
        };
        let chosen = self.table.source(cx).chosen.len();
        let (caption, summary) = if fav {
            let count = s.library.favorites.len();
            (l.tr(Msg::FavoriteServers), l.saved_count(count))
        } else {
            let summary = if chosen > 0 {
                l.selected(chosen)
            } else {
                l.records(self.rows.len())
            };
            (l.tr(Msg::RecentConnections), summary)
        };
        let mut bar = ui::page_header(caption, Some(summary), cx).when(fav, |h| {
            let icon = if self.sidebar {
                IconName::PanelLeftClose
            } else {
                IconName::PanelLeftOpen
            };
            h.child(
                ui::icon_button("group-sidebar", icon, sidebar)
                    .when(!compact, |b| {
                        b.label(if self.sidebar {
                            l.tr(Msg::HideGroups)
                        } else {
                            l.tr(Msg::ShowGroups)
                        })
                    })
                    .small()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.sidebar = !this.sidebar;
                        cx.notify();
                    })),
            )
        });
        if !fav {
            bar = bar
                .when(chosen > 0, |h| h.child(self.delete_button(compact, cx)))
                .child(self.cleanup_button(compact, cx));
        }
        let empty = if fav {
            s.library.group_counts(&self.group).total == 0
        } else {
            s.library.history.is_empty()
        };
        let hint = match &self.batch {
            Some(batch) => format!(
                "{} · {} / {}",
                l.tr(Msg::Refreshing),
                batch.received.len(),
                batch.total
            ),
            None => refresh.to_owned(),
        };
        bar = bar.child(
            ui::icon_button("refresh-saved", IconName::RefreshCw, hint)
                .small()
                .when(!compact, |b| b.label(l.tr(Msg::Refresh)))
                .loading(self.batch.is_some())
                .disabled(busy || empty || self.batch.is_some())
                .on_click(cx.listener(|this, _, w, cx| this.refresh(w, cx))),
        );
        if fav {
            let label = l.tr(Msg::NewGroup);
            bar = bar
                .child(
                    ui::icon_button("create-group", IconName::Plus, label)
                        .small()
                        .when(!compact, |b| b.label(l.tr(Msg::Group)))
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, w, cx| this.edit(Intent::Group(None), w, cx)),
                        ),
                )
                .child(
                    Button::new("add-entry")
                        .primary()
                        .small()
                        .icon(IconName::Plus)
                        .label(l.tr(Msg::Server))
                        .accessibility_label(l.tr(Msg::AddServer))
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, w, cx| this.edit(Intent::Favorite(None), w, cx)),
                        ),
                );
        } else {
            bar = bar.child(
                removal_button("clear-history", l.tr(Msg::ClearHistory), cx)
                    .label(l.tr(Msg::ClearHistoryShort))
                    .disabled(busy || s.library.history.is_empty() || !s.joining.is_empty())
                    .on_click(cx.listener(|this, _, w, cx| {
                        let rows = this
                            .session
                            .read(cx)
                            .library
                            .history
                            .iter()
                            .map(SavedRecord::from)
                            .collect();
                        let epoch = this.session.read(cx).hub.snapshot_epoch();
                        this.edit(Intent::ClearHistory(rows, epoch), w, cx);
                    })),
            );
        }
        bar
    }

    fn delete_button(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let s = self.session.read(cx);
        let label = s.locale.tr(Msg::DeleteSelected);
        removal_button("delete-entries", label, cx)
            .when(!compact, |b| b.label(label))
            .disabled(s.importing || s.editing)
            .on_click(cx.listener(|this, _, w, cx| this.confirm_delete(this.selected(cx), w, cx)))
    }

    fn cleanup_button(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let s = self.session.read(cx);
        let l = s.locale;
        let fav = self.favorites();
        // Count raw records in the same scope as start_refresh, before
        // filtering, grouping history by server id, or paginating.
        let crate::session::RecordCounts { total, errors } = if fav {
            s.library.group_counts(&self.group)
        } else {
            s.library.history_counts
        };
        let scope = l.recheck_scope(fav, total, errors);
        let cleanup = l.tr(Msg::CleanErrors);
        Button::new("clear-errors")
            .small()
            .icon(IconName::Trash)
            .accessibility_label(format!("{cleanup}… {scope}"))
            .tooltip(scope)
            .disabled(self.batch.is_some() || s.importing || s.editing || total == 0)
            .when(!compact, |b| {
                b.label(if errors > 0 {
                    format!("{cleanup} ({errors})…")
                } else {
                    format!("{cleanup}…")
                })
            })
            .on_click(cx.listener(|this, _, w, cx| this.start_refresh(None, true, w, cx)))
    }

    fn toolbar(&self, compact: bool, cx: &Context<Self>) -> impl IntoElement {
        let s = self.session.read(cx);
        let l = s.locale;
        let group = s.library.groups.iter().find(|g| g.id == self.group);
        let chosen = self.table.source(cx).chosen.len();
        let move_label = l.tr(Msg::MoveToGroup);
        h_flex()
            .flex_shrink_0()
            .h(rems(2.625))
            .gap_2()
            .px_4()
            .border_b_1()
            .border_color(cx.theme().border)
            .when(!compact || chosen == 0, |bar| {
                bar.child(
                    div()
                        .max_w(rems(16.))
                        .min_w_0()
                        .truncate()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .children(group.map(|g| group_name(g, l).to_owned())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(l.saved_count(self.rows.len())),
                )
            })
            .child(div().flex_1())
            .when(chosen > 0, |bar| {
                bar.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(l.selected(chosen)),
                )
                .child(
                    ui::toolbar_button("move-entries", IconName::Folder, move_label, compact)
                        .disabled(s.importing || s.editing || s.library.groups.len() < 2)
                        .on_click(cx.listener(|this, _, w, cx| {
                            let ids = this.selected(cx).into_iter().map(|r| r.id).collect();
                            this.edit(Intent::Move(ids), w, cx);
                        })),
                )
                .child(self.delete_button(compact, cx))
            })
            .child(self.cleanup_button(compact, cx))
            .when_some(group.filter(|g| g.id != "default"), |bar, g| {
                bar.child(self.group_menu(g, cx))
            })
    }

    fn show_search(&mut self, open: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.search_open = open;
        if open {
            cx.focus_view(&self.search, w);
        } else {
            self.search
                .update(cx, |state, cx| state.set_value("", w, cx));
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    fn search_bar(&self, cx: &Context<Self>) -> impl IntoElement {
        let l = self.session.read(cx).locale;
        h_flex()
            .flex_shrink_0()
            .px_4()
            .py_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div().flex_1().min_w_0().child(
                    ui::SearchInput::new("saved-search", &self.search, l.tr(Msg::SearchRecords))
                        .compact(),
                ),
            )
            .when(!self.favorites(), |bar| {
                let count = Field::Count;
                bar.child(
                    sort_button(
                        "saved-sort-Count".into(),
                        l.tr(Msg::Joins),
                        self.table.source(cx).sort.icon(count),
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.act(&Action::Sort(count), w, cx)),
                    ),
                )
            })
    }

    fn go_to_page(&mut self, page: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.page = page.clamp(1, self.rows.len().div_ceil(self.page_size).max(1));
        self.show_page(true, cx);
        self.refresh(w, cx);
    }

    fn pagination(&self, cx: &Context<Self>) -> ui::PaginationBar {
        let l = self.session.read(cx).locale;
        let icon = if self.search_open {
            IconName::X
        } else {
            IconName::Search
        };
        let find = ui::icon_button("find-saved", icon, l.tr(Msg::SearchRecords))
            .small()
            .ghost()
            .on_click(cx.listener(|this, _, w, cx| this.show_search(!this.search_open, w, cx)));
        let sizes = ui::page_size_menu(
            "saved-page-size",
            self.page_size,
            l,
            cx.listener(|this, size: &usize, w, cx| {
                this.page_size = *size;
                this.go_to_page(1, w, cx);
            }),
        );
        ui::PaginationBar::new(
            "pagination",
            self.page,
            self.rows.len().div_ceil(self.page_size),
            l,
            cx.listener(|this, page: &usize, w, cx| this.go_to_page(*page, w, cx)),
        )
        .actions(h_flex().gap_2().child(find).child(sizes))
    }
}

impl gpui_kit::Focusable for Saved {
    fn focus_handle(&self, _: &App) -> gpui_kit::FocusHandle {
        self.focus.clone()
    }
}

impl Render for Saved {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = w.viewport_size().width < w.rem_size() * 66.;
        let total = self.rows.len();
        let rem = w.rem_size();
        let grouped = self.favorites() && self.sidebar;
        // On narrow windows the page controls need the full panel width.
        let mut footer = (total > 0 || self.search_open).then(|| self.pagination(cx));
        let grid = v_flex()
            .size_full()
            .min_w_0()
            .when(self.favorites(), |v| v.child(self.toolbar(compact, cx)))
            .when(self.search_open, |v| v.child(self.search_bar(cx)))
            .child(div().flex_1().min_h_0().child(if total == 0 {
                self.empty(cx)
            } else {
                self.table.element()
            }))
            .when(!grouped || !compact, |v| v.children(footer.take()));
        let body = if grouped {
            let max_groups =
                ((w.viewport_size().width - rem * 7.) * 0.4).clamp(rem * 10.5, rem * 32.5);
            h_resizable("saved-split")
                .with_state(&self.splitter)
                .child(
                    resizable_panel()
                        .size(rem * 12.25)
                        .size_range(rem * 10.5..max_groups)
                        .child(self.groups(cx)),
                )
                .child(
                    resizable_panel()
                        .size_range(rem * (if compact { 22. } else { 36. })..rem * 4096.0)
                        .child(grid),
                )
                .into_any_element()
        } else {
            grid.into_any_element()
        };
        ui::page()
            .key_context("Saved")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Find, w, cx| this.show_search(true, w, cx)))
            .on_action(cx.listener(|this, _: &Refresh, w, cx| this.refresh(w, cx)))
            .child(self.heading(compact, cx))
            .child(
                ui::panel(cx)
                    .child(div().flex_1().min_h_0().child(body))
                    .children(footer),
            )
    }
}

#[cfg(test)]
mod tests;
