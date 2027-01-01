mod edit;
mod grid;
mod refresh;
mod rows;

use crate::{
    browser::{Find, Refresh},
    detail,
    locale::Locale,
    models::{
        FavoriteGroup, SavedServerSnapshotQueryTarget as Target, ServerBrowserSettings,
        ServerSnapshot,
    },
    session::{LibraryChanged, PreferencesChanged, Session, SnapshotChanged},
    table::{self, Sort},
    theme,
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
        input::{Input, InputEvent, InputState},
        menu::{DropdownMenu, PopupMenuItem},
        resizable::{ResizableState, h_resizable, resizable_panel},
        scroll::ScrollableElement,
        table::{TableEvent, TableState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};
use grid::{Action, Grid};
use hub_core::{SavedList, SavedRecord};
use rows::{ColumnId, Row};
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
        l.tr("默认分组", "Default")
    } else {
        &group.name
    }
}

fn selected_label(count: usize, l: Locale) -> String {
    match l {
        Locale::Zh => format!("已选择 {count} 条"),
        Locale::En => format!("{count} selected"),
    }
}

pub(crate) struct Saved {
    session: Entity<Session>,
    list: SavedList,
    table: Entity<TableState<Grid>>,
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

impl Saved {
    pub(crate) fn new(
        list: SavedList,
        session: Entity<Session>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = session.read(cx).locale;
        let search = cx.new(|cx| {
            InputState::new(w, cx)
                .placeholder(locale.tr("搜索名称、地址或标签", "Search name, address or tags"))
        });
        let table = cx.new(|cx| {
            TableState::new(Grid::new(session.clone(), locale, list), w, cx)
                .col_movable(false)
                .col_selectable(false)
                .loop_selection(false)
        });
        let splitter = cx.new(|_| ResizableState::default());
        let subscriptions = vec![
            cx.observe(&session, |this, _, cx| {
                this.table.update(cx, |_, cx| cx.notify());
                cx.notify();
            }),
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
                this.search.update(cx, |s, cx| {
                    s.set_placeholder(
                        locale.tr("搜索名称、地址或标签", "Search name, address or tags"),
                        w,
                        cx,
                    );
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
            cx.subscribe_in(&table, w, |this, _, action: &Action, w, cx| {
                this.act(action, w, cx)
            }),
            cx.subscribe(&table, |_, table, ev: &TableEvent, cx| {
                if let TableEvent::ColumnWidthsChanged(widths) = ev {
                    table.update(cx, |state, _| {
                        state.delegate_mut().widths.clone_from(widths)
                    });
                }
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
        if let Some(batch) = &self.batch {
            for row in &mut rows {
                if let Some(snapshot) = batch.received.get(&row.target.address) {
                    row.apply(snapshot);
                }
            }
        }
        rows.retain(|row| row.matches(&self.query, locale));
        if let Some((col, asc)) = self.table.read(cx).delegate().sort.0 {
            col.order(&mut rows, asc, locale);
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
        self.table.update(cx, |state, cx| {
            let g = state.delegate_mut();
            g.locale = locale;
            g.filtered = !self.query.is_empty();
            g.rows = self.rows[start..end].to_vec();
            if reset {
                g.chosen.clear();
            } else {
                g.chosen.retain(|id| g.rows.iter().any(|r| r.id == *id));
            }
            state.refresh(cx);
            if reset {
                state.scroll_to_row(0, cx);
            }
        });
        cx.notify();
    }

    fn act(&mut self, action: &Action, w: &mut Window, cx: &mut Context<Self>) {
        let id = match action {
            Action::Sort(col) => {
                self.table
                    .update(cx, |t, _| t.delegate_mut().sort.toggle(*col));
                self.rebuild(true, cx);
                return;
            }
            Action::Check(_, _) | Action::All(_) => {
                self.table.update(cx, |t, cx| {
                    let grid = t.delegate_mut();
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
                    cx.notify();
                });
                cx.notify();
                return;
            }
            Action::Open(id)
            | Action::Join(id)
            | Action::Star(id)
            | Action::Edit(id)
            | Action::Delete(id) => id,
        };
        let Some(row) = self
            .table
            .read(cx)
            .delegate()
            .rows
            .iter()
            .find(|r| r.id == *id)
            .cloned()
        else {
            return;
        };
        match action {
            Action::Open(_) => detail::open(&self.session, row.target, false, w, cx),
            Action::Join(_) => self.session.update(cx, |s, cx| {
                s.join_saved(row.target, row.records[0].clone(), self.list, w, cx)
            }),
            Action::Star(_) => self
                .session
                .update(cx, |s, cx| s.toggle_target(row.target, w, cx)),
            Action::Edit(_) => {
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
            Action::Delete(_) => self.confirm_delete(row.records, w, cx),
            _ => {}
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
        let grid = self.table.read(cx).delegate();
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
        let mut counts = std::collections::HashMap::new();
        for f in &lib.favorites {
            *counts.entry(&f.group_id).or_insert(0usize) += 1;
        }
        let t = cx.theme();
        let mut list = v_flex().p_2().gap_1();
        for group in &lib.groups {
            let id = group.id.clone();
            let label = group_name(group, l).to_owned();
            let count = counts.get(&group.id).copied().unwrap_or_default();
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
                                        .text_size(rems(0.6875))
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
                                Button::new("delete-group")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Trash)
                                    .disabled(busy)
                                    .accessibility_label(l.tr("删除分组…", "Delete group…"))
                                    .tooltip(l.tr("删除分组…", "Delete group…"))
                                    .on_click(cx.listener(move |this, _, w, cx| {
                                        this.delete_group(delete.clone(), w, cx)
                                    })),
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
                    .child(l.tr("分组", "Groups")),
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
        let label = l.tr("更多分组操作", "More group actions");
        let owner = cx.weak_entity();
        let group = group.clone();
        Button::new("group-menu")
            .small()
            .ghost()
            .icon(IconName::Ellipsis)
            .disabled(state.importing || state.editing)
            .tooltip(label)
            .accessibility_label(label)
            .dropdown_menu(move |menu, _, _| {
                let rename = owner.clone();
                let edit = group.clone();
                let delete = owner.clone();
                let remove = group.clone();
                menu.item(
                    PopupMenuItem::new(l.tr("重命名分组", "Rename group"))
                        .icon(IconName::SquarePen)
                        .on_click(move |_, w, cx| {
                            let _ = rename.update(cx, |this, cx| {
                                this.edit(Intent::Group(Some(edit.clone())), w, cx)
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(l.tr("删除分组", "Delete group"))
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
        let sidebar = l.tr("显示或隐藏分组", "Toggle groups");
        let refresh = if fav {
            l.tr("刷新当前分组", "Refresh group")
        } else {
            l.tr("刷新全部历史", "Refresh history")
        };
        let chosen = self.table.read(cx).delegate().chosen.len();
        let (caption, summary) = if fav {
            let count = s.library.favorites.len();
            (
                l.tr("收藏服务器", "Favorite servers"),
                format!("{count} {}", l.tr("条", "saved")),
            )
        } else {
            let summary = if chosen > 0 {
                selected_label(chosen, l)
            } else {
                let n = self.rows.len();
                format!(
                    "{n} {}",
                    l.tr("条记录", if n == 1 { "record" } else { "records" })
                )
            };
            (l.tr("最近连接", "Recent connections"), summary)
        };
        let mut bar = theme::heading(caption)
            .child(theme::meta(summary, cx))
            .child(div().flex_1())
            .when(fav, |h| {
                h.child(
                    Button::new("group-sidebar")
                        .when(!compact, |b| {
                            b.label(if self.sidebar {
                                l.tr("隐藏分组", "Hide groups")
                            } else {
                                l.tr("显示分组", "Show groups")
                            })
                        })
                        .small()
                        .icon(if self.sidebar {
                            IconName::PanelLeftClose
                        } else {
                            IconName::PanelLeftOpen
                        })
                        .accessibility_label(sidebar)
                        .tooltip(sidebar)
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
        if let Some(batch) = &self.batch {
            let cancel = l.tr("取消刷新", "Cancel refresh");
            bar = bar
                .child(div().text_color(cx.theme().muted_foreground).child(format!(
                    "{} / {}",
                    batch.received.len(),
                    batch.total
                )))
                .child(
                    Button::new("cancel-refresh")
                        .small()
                        .icon(IconName::X)
                        .label(cancel)
                        .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                );
        } else {
            bar = bar.child(
                Button::new("refresh-saved")
                    .small()
                    .icon(IconName::RefreshCw)
                    .accessibility_label(refresh)
                    .tooltip(refresh)
                    .when(!compact, |b| b.label(l.tr("刷新", "Refresh")))
                    .disabled(
                        busy || if fav {
                            !s.library.favorites.iter().any(|f| f.group_id == self.group)
                        } else {
                            s.library.history.is_empty()
                        },
                    )
                    .on_click(cx.listener(|this, _, w, cx| this.refresh(w, cx))),
            );
        }
        if fav {
            let label = l.tr("新建分组", "New group");
            bar = bar
                .child(
                    Button::new("create-group")
                        .small()
                        .icon(IconName::Plus)
                        .accessibility_label(label)
                        .tooltip(label)
                        .when(!compact, |b| b.label(l.tr("分组", "Group")))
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
                        .label(l.tr("服务器", "Server"))
                        .accessibility_label(l.tr("添加服务器", "Add server"))
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, w, cx| this.edit(Intent::Favorite(None), w, cx)),
                        ),
                );
        } else {
            bar = bar.child(
                Button::new("clear-history")
                    .small()
                    .icon(IconName::Trash)
                    .bg(cx.theme().danger.opacity(0.1))
                    .border_color(cx.theme().transparent)
                    .text_color(cx.theme().danger)
                    .label(l.tr("清空", "Clear"))
                    .accessibility_label(l.tr("清空历史", "Clear history"))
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
        let label = s.locale.tr("删除所选", "Delete selected");
        Button::new("delete-entries")
            .small()
            .icon(IconName::Trash)
            .bg(cx.theme().danger.opacity(0.1))
            .border_color(cx.theme().transparent)
            .text_color(cx.theme().danger)
            .accessibility_label(label)
            .tooltip(label)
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
        let count = |(total, errors), snapshot: &Option<ServerSnapshot>| {
            let failed = snapshot
                .as_ref()
                .is_some_and(|r| r.last_query_error.is_some());
            (total + 1, errors + usize::from(failed))
        };
        let (total, errors) = if fav {
            s.library
                .favorites
                .iter()
                .filter(|f| f.group_id == self.group)
                .map(|f| &f.last_snapshot)
                .fold((0usize, 0usize), count)
        } else {
            s.library
                .history
                .iter()
                .map(|h| &h.last_snapshot)
                .fold((0usize, 0usize), count)
        };
        let scope = match (l, fav) {
            (Locale::Zh, true) => {
                format!("复查当前分组全部 {total} 条收藏，含筛选外记录。上次查询失败 {errors} 条。")
            }
            (Locale::Zh, false) => {
                format!("复查全部 {total} 条历史，含筛选外记录。上次查询失败 {errors} 条。")
            }
            (Locale::En, true) if total == 1 => format!(
                "Recheck the only favorite in this group, even if filtered out. {errors} failed last time."
            ),
            (Locale::En, false) if total == 1 => format!(
                "Recheck the only history record, even if filtered out. {errors} failed last time."
            ),
            (Locale::En, true) => format!(
                "Recheck all {total} favorites in this group, including filtered-out entries. {errors} failed last time."
            ),
            (Locale::En, false) => format!(
                "Recheck all {total} history records, including filtered-out entries. {errors} failed last time."
            ),
        };
        let cleanup = l.tr("清理错误", "Clean errors");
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
        let chosen = self.table.read(cx).delegate().chosen.len();
        let move_label = l.tr("移动到分组", "Move to group");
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
                        .child(format!("{} {}", self.rows.len(), l.tr("条", "saved"))),
                )
            })
            .child(div().flex_1())
            .when(chosen > 0, |bar| {
                bar.child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(selected_label(chosen, l)),
                )
                .child(
                    Button::new("move-entries")
                        .small()
                        .icon(IconName::Folder)
                        .accessibility_label(move_label)
                        .tooltip(move_label)
                        .when(!compact, |b| b.label(move_label))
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
                    Input::new(&self.search)
                        .id("saved-search")
                        .bg(cx.theme().muted.opacity(0.7))
                        .border_color(cx.theme().transparent)
                        .cleanable(true)
                        .aria_label(l.tr("搜索记录", "Search records"))
                        .prefix(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                ),
            )
            .when(!self.favorites(), |bar| {
                let count = ColumnId::Count;
                bar.child(
                    table::sort_button(
                        "saved-sort-Count".into(),
                        l.tr("连接次数", "Joins"),
                        self.table.read(cx).delegate().sort.icon(count),
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, w, cx| this.act(&Action::Sort(count), w, cx)),
                    ),
                )
            })
    }

    fn size_menu(&self, cx: &Context<Self>) -> impl IntoElement {
        let l = self.session.read(cx).locale;
        let size = self.page_size;
        let owner = cx.weak_entity();
        let size_text = move |n| {
            if l == Locale::Zh {
                format!("{n} 行")
            } else {
                format!("{n} rows")
            }
        };
        Button::new("saved-page-size")
            .min_w_20()
            .label(size_text(size))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for value in ServerBrowserSettings::PAGE_SIZES {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(size_text(value))
                            .checked(value == size)
                            .on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.page_size = value;
                                    this.page = 1;
                                    this.show_page(true, cx);
                                    this.refresh(w, cx);
                                });
                            }),
                    );
                }
                menu
            })
    }
}

impl gpui_kit::Focusable for Saved {
    fn focus_handle(&self, _: &App) -> gpui_kit::FocusHandle {
        self.focus.clone()
    }
}

impl Render for Saved {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.session.read(cx).locale;
        let caption = if self.favorites() {
            l.tr("收藏", "Favorites")
        } else {
            l.tr("历史", "History")
        };
        let compact = w.viewport_size().width < w.rem_size() * 66.;
        let total = self.rows.len();
        let rem = w.rem_size();
        let grouped = self.favorites() && self.sidebar;
        // On narrow windows the page controls need the full panel width.
        let mut footer = (total > 0 || self.search_open).then(|| {
            table::footer(
                self.page,
                total.div_ceil(self.page_size),
                l,
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("find-saved")
                            .small()
                            .ghost()
                            .icon(if self.search_open {
                                IconName::X
                            } else {
                                IconName::Search
                            })
                            .accessibility_label(l.tr("搜索记录", "Search records"))
                            .tooltip(l.tr("搜索记录", "Search records"))
                            .on_click(cx.listener(|this, _, w, cx| {
                                this.show_search(!this.search_open, w, cx)
                            })),
                    )
                    .child(self.size_menu(cx)),
                cx.listener(|this, page: &usize, w, cx| {
                    this.page = (*page).clamp(1, this.rows.len().div_ceil(this.page_size).max(1));
                    this.show_page(true, cx);
                    this.refresh(w, cx);
                }),
                cx,
            )
        });
        let grid = v_flex()
            .size_full()
            .min_w_0()
            .when(self.favorites(), |v| v.child(self.toolbar(compact, cx)))
            .when(self.search_open, |v| v.child(self.search_bar(cx)))
            .child(div().flex_1().min_h_0().child(if total == 0 {
                self.table.read(cx).delegate().empty(cx)
            } else {
                table::grid(&self.table, caption, cx)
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
        theme::page()
            .key_context("Saved")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &Find, w, cx| this.show_search(true, w, cx)))
            .on_action(cx.listener(|this, _: &Refresh, w, cx| this.refresh(w, cx)))
            .on_action(cx.listener(|this, _: &table::Inspect, w, cx| {
                let grid = this.table.read(cx);
                if let Some(row) = grid
                    .selected_row()
                    .and_then(|ix| grid.delegate().rows.get(ix))
                {
                    detail::open(&this.session, row.target.clone(), false, w, cx);
                }
            }))
            .child(self.heading(compact, cx))
            .child(
                theme::panel(cx)
                    .child(div().flex_1().min_h_0().child(body))
                    .children(footer),
            )
    }
}

#[cfg(test)]
mod tests;
