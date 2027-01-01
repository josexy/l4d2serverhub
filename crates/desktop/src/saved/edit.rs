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
            Self::Favorite(None) => l.tr(Msg::NewFavorite),
            Self::Favorite(Some(_)) => l.tr(Msg::EditFavorite),
            Self::Pick(_) => l.tr(Msg::SaveFavorite),
            Self::Move(_) => l.tr(Msg::MoveFavorites),
            Self::Group(None) => l.tr(Msg::CreateGroup),
            Self::Group(Some(_)) => l.tr(Msg::RenameGroup),
            Self::DeleteGroup(..) => l.tr(Msg::DeleteGroup),
            Self::Delete(SavedList::Favorites, ..) => l.tr(Msg::DeleteFavorites),
            Self::Delete(SavedList::History, ..) => l.tr(Msg::DeleteHistory),
            Self::ClearHistory(..) => l.tr(Msg::ClearHistory),
            Self::Clean { .. } => l.tr(Msg::RemoveFailedEntries),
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
            Self::DeleteGroup(group, ids) => l.delete_group(&group.name, ids.len()),
            Self::Delete(_, rows, _) => l.delete_records(rows.len()),
            Self::ClearHistory(records, _) => l.clear_history(records.len()),
            Self::Clean {
                list,
                rows,
                checked,
                outside,
                incomplete,
                ..
            } => l.confirm_cleanup(*list, rows.len(), *checked, *outside, *incomplete),
            Self::Move(ids) => l.move_favorites(ids.len()),
            Self::Pick(_) => l.tr(Msg::ChooseGroupHelp).to_owned(),
            Self::Favorite(_) => l.tr(Msg::FavoriteHelp).to_owned(),
            Self::Group(None) => l.tr(Msg::CreateGroupHelp).to_owned(),
            Self::Group(Some(group)) => l.rename_group(&group.name),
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
        l.tr(Msg::Delete)
    } else if matches!(intent, Intent::Move(_)) {
        l.tr(Msg::Move)
    } else if matches!(intent, Intent::Pick(_) | Intent::Favorite(_)) {
        l.tr(Msg::SaveFavorite)
    } else {
        l.tr(Msg::Save)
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
                    l.tr(Msg::OptionalName)
                } else {
                    l.tr(Msg::ExampleGroup)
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
                .placeholder(l.tr(Msg::OptionalNotes))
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
                    ("versus", Msg::Versus),
                    ("realism", Msg::Realism),
                    ("coop", Msg::Coop),
                    ("survival", Msg::Survival),
                    ("scavenge", Msg::Scavenge),
                    ("unknown", Msg::Unknown),
                    ("custom", Msg::CustomMode),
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
            return Err(l.tr(Msg::DataChanged));
        }
        let conflict = l.tr(Msg::DuplicateFavorite);
        if self.group.is_some() && !lib.groups.iter().any(|g| g.id == group) {
            return Err(l.tr(Msg::ChooseGroup));
        }
        match intent {
            Intent::Group(original) => {
                if name.trim().is_empty() {
                    return Err(l.tr(Msg::EnterGroupName));
                }
                if lib.groups.iter().any(|g| {
                    (g.name == name || group_name(g, l) == name)
                        && original.as_ref().is_none_or(|o| o.id != g.id)
                }) {
                    return Err(l.tr(Msg::DuplicateGroup));
                }
            }
            Intent::Pick(_) | Intent::Favorite(_) => {
                let parsed = hub_core::steam_launcher::parse_server_address(address)
                    .map_err(|_| l.tr(Msg::InvalidGameAddress))?;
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
                    return Err(l.tr(Msg::MoveConflict));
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
                    .map(|s| vec![table::primary_mode(Some(s), &[]).to_owned()])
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
        let address = l.tr(Msg::Address);
        let group_label = l.tr(Msg::Group);
        let name = if group || matches!(self.intent, Intent::Pick(_)) {
            l.tr(Msg::GroupName)
        } else {
            l.tr(Msg::CustomName)
        };
        let tags = l.tr(Msg::Tags);
        let notes = l.tr(Msg::Notes);
        let input = |id: &'static str, label: &'static str, state: &Entity<InputState>| {
            v_flex().gap_1p5().child(label).child(
                Input::new(state)
                    .bg(cx.theme().group_box)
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
                            .bg(cx.theme().group_box)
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
                            .label(l.tr(Msg::NewGroup))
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
                                        .label(l.tr(Msg::CreateGroup))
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
                            .bg(cx.theme().group_box)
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
                                    .bg(cx.theme().group_box)
                                    .id("entry-tags")
                                    .aria_label(l.tr(Msg::CustomTags))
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
