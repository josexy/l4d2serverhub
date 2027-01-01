use super::*;
use crate::{
    models::{Favorite, FavoriteInput},
    picker::Picker,
    session::{Library, failed_task},
};
use gpui_kit::{
    SharedString,
    base::TestTextExt,
    component::{
        IndexPath, WindowExt,
        input::{Textarea, TextareaState},
        notification::Notification,
        searchable_list::SearchableListItem,
        select::{Select, SelectState},
    },
};
use hub_core::{
    DeleteCheck, Hub, SnapshotRefresh, errors::AppResult, favorites_store as favorites,
};
use std::sync::Arc;

#[derive(Clone)]
pub(super) enum Intent {
    Favorite(Option<Box<Favorite>>),
    Pick(Box<Target>),
    Move(Vec<String>),
    Group(Option<FavoriteGroup>),
    DeleteGroup(FavoriteGroup, HashSet<String>),
    Delete(SavedList, Vec<SavedRecord>, u64),
    ClearHistory(Vec<SavedRecord>, u64),
    Clean {
        list: SavedList,
        rows: Vec<SavedRecord>,
        refresh: SnapshotRefresh,
        checked: usize,
        outside: usize,
        incomplete: usize,
    },
}

impl Intent {
    fn title(&self, l: Locale) -> &'static str {
        match self {
            Self::Favorite(None) => l.tr("添加收藏", "Add favorite"),
            Self::Favorite(Some(_)) => l.tr("编辑收藏", "Edit favorite"),
            Self::Pick(_) => l.tr("保存收藏", "Save favorite"),
            Self::Move(_) => l.tr("移动收藏", "Move favorites"),
            Self::Group(None) => l.tr("创建分组", "Create group"),
            Self::Group(Some(_)) => l.tr("重命名分组", "Rename group"),
            Self::DeleteGroup(..) => l.tr("删除分组", "Delete group"),
            Self::Delete(SavedList::Favorites, ..) => l.tr("删除收藏", "Delete favorites"),
            Self::Delete(SavedList::History, ..) => l.tr("删除历史记录", "Delete history"),
            Self::ClearHistory(..) => l.tr("清空历史", "Clear history"),
            Self::Clean { .. } => l.tr("清理查询失败的记录", "Remove failed entries"),
        }
    }

    fn destructive(&self) -> bool {
        matches!(
            self,
            Self::DeleteGroup(..) | Self::Delete(..) | Self::ClearHistory(..) | Self::Clean { .. }
        )
    }

    fn description(&self, l: Locale) -> Option<String> {
        Some(match self {
            Self::DeleteGroup(group, ids) => {
                let n = ids.len();
                if l == Locale::Zh {
                    format!(
                        "将删除「{}」分组及其中的 {n} 条收藏。其他分组不受影响。",
                        group.name
                    )
                } else if n == 1 {
                    format!(
                        "Delete “{}” and its only favorite? Other groups will be kept.",
                        group.name
                    )
                } else {
                    format!(
                        "Delete “{}” and its {n} favorites? Other groups will be kept.",
                        group.name
                    )
                }
            }
            Self::Delete(_, rows, _) => {
                if l == Locale::Zh {
                    format!("将永久删除所选的 {} 条记录。", rows.len())
                } else if rows.len() == 1 {
                    "Permanently delete the selected record?".into()
                } else {
                    format!("Permanently delete {} selected records?", rows.len())
                }
            }
            Self::ClearHistory(records, _) => {
                let n = records.len();
                if l == Locale::Zh {
                    format!("将永久删除全部 {n} 条连接记录，收藏不受影响。")
                } else if n == 1 {
                    "Delete the only history record? Favorites will be kept.".into()
                } else {
                    format!("Delete all {n} history records? Favorites will be kept.")
                }
            }
            Self::Clean {
                list,
                rows,
                checked,
                outside,
                incomplete,
                ..
            } => {
                let n = rows.len();
                let mut text = match (l, list) {
                    (Locale::Zh, SavedList::Favorites) => format!(
                        "已复查当前分组全部 {checked} 条收藏。将永久删除其中 {n} 条查询失败的收藏。"
                    ),
                    (Locale::Zh, SavedList::History) => format!(
                        "已复查全部 {checked} 条历史。将永久删除其中 {n} 条查询失败的记录。"
                    ),
                    (Locale::En, SavedList::Favorites) if *checked == 1 => {
                        "The only favorite in this group failed the recheck. Permanently delete it?"
                            .into()
                    }
                    (Locale::En, SavedList::History) if *checked == 1 => {
                        "The only history record failed the recheck. Permanently delete it?".into()
                    }
                    (Locale::En, SavedList::Favorites) => format!(
                        "Rechecked this entire group ({checked} favorites). Permanently delete the failed entries ({n})?"
                    ),
                    (Locale::En, SavedList::History) => format!(
                        "Rechecked all {checked} history records. Permanently delete the failed entries ({n})?"
                    ),
                };
                if *outside > 0 {
                    text.push_str(&match l {
                        Locale::Zh => format!("待删除项中有 {outside} 条不在当前筛选结果内。"),
                        Locale::En if *outside == 1 => {
                            " This includes one record outside the current filter.".into()
                        }
                        Locale::En => {
                            format!(" Of these, {outside} are outside the current filter.")
                        }
                    });
                }
                if *incomplete > 0 {
                    text.push_str(&match l {
                        Locale::Zh => format!("另有 {incomplete} 条请求未完成，已排除。"),
                        Locale::En if *incomplete == 1 => {
                            " One incomplete query was excluded.".into()
                        }
                        Locale::En => format!(" Excluded {incomplete} incomplete queries."),
                    });
                }
                text.push_str(l.tr(
                    "网络故障也可能导致查询失败。",
                    " Temporary network issues can cause failures.",
                ));
                text
            }
            Self::Move(ids) => {
                if l == Locale::Zh {
                    format!("移动所选的 {} 条收藏", ids.len())
                } else {
                    format!("Move {} selected favorites", ids.len())
                }
            }
            Self::Pick(_) => l
                .tr(
                    "选择保存此服务器的分组，或创建一个新分组。",
                    "Choose a group to save this server or create a new one.",
                )
                .to_owned(),
            Self::Favorite(_) => l
                .tr(
                    "给服务器保存一个分组、备注和标签。",
                    "Save a group, notes and tags for the server.",
                )
                .to_owned(),
            Self::Group(None) => l
                .tr("新增一个收藏分组。", "Add a favorite group.")
                .to_owned(),
            Self::Group(Some(group)) => match l {
                Locale::Zh => format!("重命名 {} 分组。", group.name),
                Locale::En => format!("Rename the {} group.", group.name),
            },
        })
    }
}

#[derive(Clone)]
struct Choice {
    id: String,
    name: SharedString,
}
impl SearchableListItem for Choice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.name.clone()
    }
    fn value(&self) -> &String {
        &self.id
    }
}

fn group_choices<'a>(groups: impl Iterator<Item = &'a FavoriteGroup>, l: Locale) -> Vec<Choice> {
    groups
        .map(|g| Choice {
            id: g.id.clone(),
            name: group_name(g, l).into(),
        })
        .collect()
}

struct Editor {
    session: Entity<Session>,
    generation: u64,
    intent: Intent,
    group: Option<Entity<SelectState<Vec<Choice>>>>,
    address: Entity<InputState>,
    name: Entity<InputState>,
    notes: Entity<TextareaState>,
    tags: Entity<InputState>,
    mode: Option<Picker<&'static str>>,
    tag: &'static str,
    creating_group: bool,
    error: Option<&'static str>,
    saving: bool,
}

pub(super) fn open(
    session: &Entity<Session>,
    intent: Intent,
    group: &str,
    window: &mut Window,
    cx: &mut App,
) {
    let state = session.read(cx);
    if state.importing || state.editing || window.has_active_dialog(cx) {
        return;
    }
    let state = session.read(cx);
    let l = state.locale;
    let title = intent.title(l);
    let destructive = intent.destructive();
    let button = if destructive {
        l.tr("删除", "Delete")
    } else if matches!(intent, Intent::Move(_)) {
        l.tr("移动", "Move")
    } else if matches!(intent, Intent::Pick(_) | Intent::Favorite(_)) {
        l.tr("保存收藏", "Save favorite")
    } else {
        l.tr("保存", "Save")
    };
    let width = match intent {
        Intent::Favorite(_) => 32.,
        Intent::Pick(_) => 28.,
        _ => 27.,
    };
    let picker = matches!(intent, Intent::Pick(_));
    let generation = state.generation;
    let groups = state.library.groups.clone();
    let editor = cx.new(|cx| {
        let existing = if let Intent::Favorite(f) = &intent {
            f.as_deref()
        } else {
            None
        };
        let group = if matches!(
            intent,
            Intent::Favorite(_) | Intent::Pick(_) | Intent::Move(_)
        ) {
            let id = existing.map_or(group, |f| f.group_id.as_str());
            let choices = group_choices(
                groups
                    .iter()
                    .filter(|g| !matches!(intent, Intent::Move(_)) || g.id != id),
                l,
            );
            let index = choices.iter().position(|g| g.id == id).unwrap_or(0);
            Some(cx.new(|cx| {
                SelectState::new(
                    choices,
                    Some(IndexPath {
                        row: index,
                        ..Default::default()
                    }),
                    window,
                    cx,
                )
            }))
        } else {
            None
        };
        let name = if let Intent::Group(Some(g)) = &intent {
            g.name.clone()
        } else {
            existing
                .and_then(|f| f.custom_name.clone())
                .unwrap_or_default()
        };
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(if matches!(intent, Intent::Favorite(_)) {
                    l.tr("可选名称", "Optional name")
                } else {
                    l.tr("战役车队", "Co-op crew")
                })
                .default_value(name)
        });
        let address = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("127.0.0.1:27015")
                .default_value(existing.map(|f| f.address.clone()).unwrap_or_default())
        });
        let notes = cx.new(|cx| {
            TextareaState::new(window, cx)
                .rows(4)
                .placeholder(l.tr("可选备注", "Optional notes"))
                .default_value(existing.map(|f| f.notes.clone()).unwrap_or_default())
        });
        let tags = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("coop, friends")
                .default_value(existing.map(|f| f.tags.join(", ")).unwrap_or_default())
        });
        // Preserve arbitrary and multi-tag values from backups until the user
        // explicitly chooses a single mode.
        let tag = match existing.map(|f| f.tags.as_slice()).unwrap_or_default() {
            [] => "unknown",
            [one] => table::MODES
                .into_iter()
                .find(|mode| *mode == one)
                .unwrap_or("custom"),
            _ => "custom",
        };
        let mode = matches!(intent, Intent::Favorite(_)).then(|| {
            Picker::new(
                &[
                    ("versus", "对抗", "Versus"),
                    ("realism", "写实", "Realism"),
                    ("coop", "战役", "Co-op"),
                    ("survival", "生存", "Survival"),
                    ("scavenge", "清道夫", "Scavenge"),
                    ("unknown", "未知", "Unknown"),
                    ("custom", "自定义…", "Custom…"),
                ],
                &tag,
                l,
                window,
                cx,
                |this: &mut Editor, tag, _, _| this.tag = tag,
            )
        });
        Editor {
            mode,
            tag,
            creating_group: false,
            session: session.clone(),
            generation,
            intent,
            group,
            address,
            name,
            notes,
            tags,
            error: None,
            saving: false,
        }
    });
    window.open_dialog(cx, move |dialog, window, cx| {
        let busy = editor.read(cx).saving;
        let action = editor.clone();
        let submit = editor.clone();
        dialog
            .title(title)
            .centered()
            .width(window.rem_size() * width)
            .keyboard(!busy)
            .close_button(!picker && !busy)
            .overlay_closable(!busy)
            .child(editor.clone())
            .on_ok(move |_, w, cx| {
                submit.update(cx, |e, cx| {
                    let inline = e.creating_group && !e.name.read(cx).value().trim().is_empty();
                    e.submit(inline, w, cx);
                });
                false
            })
            .footer(
                crate::theme::dialog_footer(l, busy).child(
                    Button::new("save-entry")
                        .when(destructive, |b| b.danger())
                        .when(!destructive, |b| b.primary())
                        .label(button)
                        .disabled(busy)
                        .loading(busy)
                        .on_click(move |_, w, cx| {
                            action.update(cx, |e, cx| e.submit(false, w, cx))
                        }),
                ),
            )
    });
}

impl Editor {
    fn group_created(
        &mut self,
        items: Vec<Choice>,
        id: &String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(select) = &self.group {
            select.update(cx, |state, cx| {
                state.set_items(items, w, cx);
                state.set_selected_value(id, w, cx);
            });
        }
        self.name.update(cx, |input, cx| input.set_value("", w, cx));
        self.creating_group = false;
        self.saving = false;
        cx.notify();
    }

    fn validate(
        &self,
        intent: &Intent,
        name: &str,
        group: &str,
        address: &str,
        cx: &App,
    ) -> Result<(), &'static str> {
        let state = self.session.read(cx);
        let l = state.locale;
        let lib = &state.library;
        if state.generation != self.generation || state.importing || state.editing {
            return Err(l.tr(
                "数据已更改，请关闭后重试。",
                "Data has changed. Close and try again.",
            ));
        }
        let conflict = l.tr(
            "此分组已有相同地址。请选择其他分组。",
            "This group already contains that address. Choose another group.",
        );
        if self.group.is_some() && !lib.groups.iter().any(|g| g.id == group) {
            return Err(l.tr("请选择分组。", "Choose a group."));
        }
        match intent {
            Intent::Group(original) => {
                if name.trim().is_empty() {
                    return Err(l.tr("请输入分组名称。", "Enter a group name."));
                }
                if lib.groups.iter().any(|g| {
                    (g.name == name || group_name(g, l) == name)
                        && original.as_ref().is_none_or(|o| o.id != g.id)
                }) {
                    return Err(l.tr("分组名称已存在。", "A group with this name already exists."));
                }
            }
            Intent::Pick(_) | Intent::Favorite(_) => {
                let parsed =
                    hub_core::steam_launcher::parse_server_address(address).map_err(|_| {
                        l.tr(
                            "请输入有效的主机和端口，例如 127.0.0.1:27015。",
                            "Enter a valid host and port, such as 127.0.0.1:27015.",
                        )
                    })?;
                let address = parsed.as_string();
                if lib.favorites.iter().any(|f| {
                    f.address == address && f.group_id == group
                    && !matches!(intent, Intent::Favorite(Some(existing)) if f.id == existing.id)
                }) {
                    return Err(conflict);
                }
            }
            Intent::Move(ids) => {
                let targets: HashSet<_> = lib
                    .favorites
                    .iter()
                    .filter(|f| f.group_id == group)
                    .map(|f| &f.address)
                    .collect();
                if lib
                    .favorites
                    .iter()
                    .any(|f| ids.contains(&f.id) && targets.contains(&f.address))
                {
                    return Err(l.tr(
                        "目标组有重复地址，所有收藏均未移动。",
                        "The destination contains a duplicate address. Nothing was moved.",
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn submit(&mut self, inline_group: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.saving {
            return;
        }
        let group = self
            .group
            .as_ref()
            .and_then(|select| select.read(cx).selected_value().cloned())
            .unwrap_or_default();
        let name = self.name.read(cx).value().trim().to_owned();
        let address = if let Intent::Pick(target) = &self.intent {
            target.address.clone()
        } else {
            self.address.read(cx).value().trim().to_owned()
        };
        let intent = if inline_group && matches!(self.intent, Intent::Pick(_)) {
            Intent::Group(None)
        } else {
            self.intent.clone()
        };
        if let Err(error) = self.validate(&intent, &name, &group, &address, cx) {
            self.error = Some(error);
            cx.notify();
            return;
        }
        let notes = self.notes.read(cx).value().trim().to_owned();
        let tags = if self.tag == "custom" {
            self.tags
                .read(cx)
                .value()
                .split([',', '，'])
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
                .collect()
        } else {
            vec![self.tag.to_owned()]
        };
        let owner = cx.weak_entity();
        let handle = window.window_handle();
        let id = window.active_dialog(cx);
        self.saving = true;
        self.error = None;
        cx.notify();
        self.session.update(cx, |s, cx| {
            s.cancel_pending_joins();
            s.editing = true;
            cx.notify();
            let hub = s.hub.clone();
            let task = s.runtime.spawn(async move {
                let effect = save(hub.clone(), intent, group, name, address, notes, tags).await?;
                // A committed edit must never be dispatched a second time on a failed reload.
                Ok((effect, Library::load(&hub).await))
            });
            cx.spawn(async move |session, cx| {
                let result = task.await.map_err(failed_task).and_then(|v| v);
                let _ = session.update(cx, |s, cx| {
                    s.editing = false;
                    cx.notify();
                    match result {
                        Ok((group, library)) => {
                            s.reload.take();
                            match library {
                                Ok(library) => {
                                    s.library = library;
                                    cx.emit(LibraryChanged);
                                    if let Some(group) = group {
                                        if inline_group {
                                            let items =
                                                group_choices(s.library.groups.iter(), s.locale);
                                            let _ = handle.update(cx, |_, w, cx| {
                                                let _ = owner.update(cx, |form, cx| {
                                                    form.group_created(items, &group.0, w, cx);
                                                });
                                            });
                                            return;
                                        }
                                        cx.emit(group);
                                    }
                                }
                                Err(e) => {
                                    crate::session::alert(
                                        handle,
                                        Notification::error(s.locale.error(&e)),
                                        cx,
                                    );
                                    s.reload(handle, cx);
                                }
                            }
                            if let Some(id) = id {
                                let _ = handle.update(cx, |_, w, cx| w.close_dialog_by_id(id, cx));
                            }
                        }
                        Err(err) => {
                            if matches!(err, hub_core::errors::AppError::SavedDataChanged) {
                                s.reload(handle, cx);
                            }
                            let _ = owner.update(cx, |form, cx| {
                                form.saving = false;
                                form.error = Some(s.locale.error(&err));
                                cx.notify();
                            });
                        }
                    }
                });
            })
            .detach();
        });
    }
}

async fn save(
    hub: Arc<Hub>,
    intent: Intent,
    group: String,
    name: String,
    address: String,
    notes: String,
    tags: Vec<String>,
) -> AppResult<Option<GroupSelected>> {
    let db = hub.pool();
    match intent {
        Intent::Favorite(existing) => {
            let input = FavoriteInput {
                address,
                group_id: group,
                custom_name: (!name.is_empty()).then_some(name),
                notes,
                tags,
                server_id: None,
            };
            return if let Some(old) = existing {
                let saved = favorites::update_favorite(db, old.id, input).await?;
                Ok(Some(GroupSelected(saved.group_id, None)))
            } else {
                let saved = favorites::add_favorite(db, input).await?;
                Ok(Some(GroupSelected(saved.group_id, Some(saved.id))))
            };
        }
        Intent::Pick(target) => {
            let input = FavoriteInput {
                address,
                group_id: group,
                custom_name: target.fallback_name.clone(),
                server_id: target.server_id.clone(),
                notes: String::new(),
                tags: target
                    .matching_snapshot()
                    .map(|s| s.mode_tags.clone())
                    .unwrap_or_default(),
            };
            favorites::add_favorite_with_snapshot(db, input, target.matching_snapshot()).await?;
        }
        Intent::Group(existing) => {
            if let Some(old) = existing {
                favorites::update_group(db, old.id, name).await?;
            } else {
                return Ok(Some(GroupSelected(
                    favorites::create_group(db, name).await?.id,
                    None,
                )));
            }
        }
        Intent::DeleteGroup(group, ids) => {
            favorites::delete_group_if_unchanged(db, group.id, Some(&ids)).await?
        }
        Intent::Move(ids) => {
            favorites::move_favorites_to_group(db, ids, group).await?;
        }
        Intent::Delete(list, rows, epoch) => {
            hub.delete_saved(DeleteCheck::Content(epoch), list, &rows)
                .await?
        }
        Intent::ClearHistory(rows, epoch) => {
            hub.delete_saved(DeleteCheck::Content(epoch), SavedList::History, &rows)
                .await?
        }
        Intent::Clean {
            list,
            rows,
            refresh,
            ..
        } => {
            hub.delete_saved(DeleteCheck::Failed(refresh), list, &rows)
                .await?
        }
    }
    Ok(None)
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.session.read(cx).locale;
        let favorite = matches!(self.intent, Intent::Favorite(_));
        let group = matches!(self.intent, Intent::Group(_));
        let address = l.tr("地址", "Address");
        let group_label = l.tr("分组", "Group");
        let name = if group || matches!(self.intent, Intent::Pick(_)) {
            l.tr("分组名称", "Group name")
        } else {
            l.tr("自定义名称", "Custom name")
        };
        let tags = l.tr("标签", "Tags");
        let notes = l.tr("备注", "Notes");
        let input = |id: &'static str, label: &'static str, state: &Entity<InputState>| {
            v_flex().gap_1p5().child(label).child(
                Input::new(state)
                    .id(id)
                    .aria_label(label)
                    .disabled(self.saving),
            )
        };
        v_flex()
            .text_sm()
            .gap_3()
            .when_some(self.intent.description(l), |v, message| {
                let message = SharedString::from(message);
                v.child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(message.clone())
                        .test_text(message),
                )
            })
            .when(favorite, |v| {
                v.child(input("entry-address", address, &self.address))
            })
            .when_some(self.group.as_ref(), |v, select| {
                v.child(
                    v_flex().gap_1p5().child(group_label).child(
                        Select::new(select)
                            .id("entry-group")
                            .accessibility_label(group_label)
                            .disabled(self.saving),
                    ),
                )
            })
            .when(matches!(self.intent, Intent::Pick(_)), |v| {
                v.child(
                    h_flex().child(
                        Button::new("new-group")
                            .ghost()
                            .small()
                            .h_7()
                            .icon(IconName::FolderPlus)
                            .label(l.tr("新建分组", "New group"))
                            .child(
                                Icon::new(if self.creating_group {
                                    IconName::ChevronUp
                                } else {
                                    IconName::ChevronDown
                                })
                                .small(),
                            )
                            .disabled(self.saving)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.creating_group = !this.creating_group;
                                this.error = None;
                                cx.notify();
                            })),
                    ),
                )
                .when(self.creating_group, |v| {
                    v.child(
                        v_flex()
                            .p_3()
                            .border_1()
                            .border_color(cx.theme().border)
                            .rounded(cx.theme().radius)
                            .gap_2()
                            .child(input("entry-name", name, &self.name))
                            .child(
                                h_flex().justify_end().child(
                                    Button::new("create-inline-group")
                                        .small()
                                        .h_7()
                                        .label(l.tr("创建分组", "Create group"))
                                        .disabled(self.saving)
                                        .on_click(
                                            cx.listener(|this, _, w, cx| this.submit(true, w, cx)),
                                        ),
                                ),
                            ),
                    )
                })
            })
            .when(favorite || group, |v| {
                v.child(input("entry-name", name, &self.name))
            })
            .when_some(self.mode.as_ref(), |v, mode| {
                v.child(
                    v_flex().gap_1p5().child(notes).child(
                        Textarea::new(&self.notes)
                            .aria_label(notes)
                            .disabled(self.saving),
                    ),
                )
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(tags)
                        .child(mode.select("entry-mode", tags, self.saving, cx))
                        .when(self.tag == "custom", |v| {
                            v.child(
                                Input::new(&self.tags)
                                    .id("entry-tags")
                                    .aria_label(l.tr(
                                        "自定义标签（以逗号分隔）",
                                        "Custom tags (comma-separated)",
                                    ))
                                    .disabled(self.saving),
                            )
                        }),
                )
            })
            .when_some(self.error, |v, error| {
                v.child(
                    div()
                        .text_color(cx.theme().danger)
                        .child(error)
                        .test_text(error),
                )
            })
    }
}
