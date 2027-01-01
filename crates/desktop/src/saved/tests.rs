use super::*;
use crate::{
    models::{FavoriteInput, HistoryRecord},
    sandbox,
    test_support::{click, fill, frame, until, view},
};
use gpui_kit::{
    TestAppContext,
    component::{WindowExt, scroll::Scrollbar},
    test::TestWindowExt,
};
use hub_core::{favorites_store, history_store};

#[test]
fn history_groups_by_server_and_keeps_recent_endpoint_when_its_snapshot_is_missing() {
    let record = |ix, count| {
        let snap = sandbox::sample(ix);
        HistoryRecord {
            id: ix.to_string(),
            server_id: Some("shared".into()),
            address: snap.address.clone(),
            last_snapshot: (ix != 0).then_some(snap),
            server_name: "Hub".into(),
            map: "swamp".into(),
            players: 3,
            max_players: 8,
            connected_at: chrono::Utc::now(),
            connection_count: count,
        }
    };
    let rows = rows::history(&[record(0, 5), record(1, 2)]);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].count, 7);
    assert_eq!(rows[0].records.len(), 2);
    assert_eq!(rows[0].target.address, "127.0.0.1:27015");
    assert!(rows[0].snapshot().is_none());
    assert_eq!(rows[0].players(), Some((3, 8)));
}

#[gpui_kit::test]
async fn saved_sort_and_row_actions_use_the_record_id_without_opening_details(
    cx: &mut TestAppContext,
) {
    let (rt, w, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let (first, second) = rt.block_on(async {
        let add = async |ix, name: &str| {
            let mut snapshot = sandbox::sample(ix);
            snapshot.name = name.to_owned();
            favorites_store::add_favorite_with_snapshot(
                hub.pool(),
                FavoriteInput {
                    notes: format!("Notes {ix}"),
                    ..favorite_input(ix)
                },
                Some(&snapshot),
            )
            .await
            .unwrap()
        };
        (add(1, "Map 2").await, add(2, "Map 10").await)
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(w, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 2);
    click(cx, w, "saved-sort-Name");
    frame(cx, w, |window, cx| {
        let row = window.find(format!("saved-{}", first.id));
        assert_eq!(
            row.label(),
            Some(format!("Map 2 · {}", first.address).as_str())
        );
        assert!(window.find(format!("notes-{}", first.id)).visible());
        assert!(row.bounds().top() < window.find(format!("saved-{}", second.id)).bounds().top());
        assert!(saved.read(cx).selected(cx).is_empty());
    });
    click(cx, w, format!("check-{}", first.id));
    click(cx, w, format!("saved-edit-{}", second.id));
    frame(cx, w, |window, cx| {
        assert!(window.has_active_dialog(cx));
        assert_eq!(
            window.find("entry-address").value(),
            Some(second.address.as_str())
        );
        assert!(!detail::panel_visible(window, cx));
        assert!(
            saved
                .read(cx)
                .table
                .state()
                .read(cx)
                .selected_row()
                .is_none()
        );
        let selected = saved.read(cx).selected(cx);
        assert_eq!(selected.len(), 1);
        assert_eq!(selected[0].id, first.id);
        window.press("escape", cx);
    });
    click(cx, w, "saved-sort-Name");
    frame(cx, w, |window, cx| {
        assert_eq!(saved.read(cx).rows[0].id, second.id);
        assert!(saved.read(cx).selected(cx).is_empty());
        window.click(format!("name-{}", first.id), cx);
    });
    frame(cx, w, |window, cx| {
        assert!(detail::panel_visible(window, cx));
        assert_eq!(
            saved.read(cx).table.state().read(cx).selected_row(),
            Some(1)
        );
    });
}

#[gpui_kit::test]
async fn star_picker_can_create_and_select_a_group_before_saving(cx: &mut TestAppContext) {
    let (rt, handle, _, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    frame(cx, handle, |w, cx| {
        let mut server = sandbox::sample(1);
        server.mode_tags.extend(["gravity".into(), "secure".into()]);
        pick_group(&session, detail::target(server), w, cx);
    });
    click(cx, handle, "new-group");
    fill(cx, handle, "entry-name", "好友服");
    click(cx, handle, "create-inline-group");
    until(&rt, cx, |cx| session.read(cx).library.groups.len() == 2);
    frame(cx, handle, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert!(session.read(cx).library.favorites.is_empty());
        assert_eq!(w.find("entry-group").value(), Some("好友服"));
    });
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.favorites.len() == 1);
    cx.update(|cx| {
        let library = &session.read(cx).library;
        let entry = &library.favorites[0];
        assert_eq!(library.groups[1].id, entry.group_id);
        assert_eq!(
            serde_json::to_value(entry).unwrap().get("customName"),
            Some(&serde_json::Value::Null)
        );
        assert_eq!(entry.tags, ["coop"]);
        assert_eq!(
            entry.last_snapshot.as_ref().unwrap().mode_tags,
            ["coop", "gravity", "secure"]
        );
    });
}

#[gpui_kit::test]
async fn refresh_shows_the_latest_server_name_for_an_existing_favorite(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let current = sandbox::sample(6);
    let mut old = current.clone();
    old.name = "Old name".into();
    let entry = rt.block_on(async {
        let entry =
            favorites_store::add_favorite_with_snapshot(hub.pool(), favorite_input(6), Some(&old))
                .await
                .unwrap();
        // Older versions copied the server name into customName when starring.
        let backup = hub_core::import_export::export_data(hub.pool())
            .await
            .unwrap();
        let mut json = serde_json::to_value(backup).unwrap();
        json["favorites"][0]["customName"] = old.name.clone().into();
        hub.import(serde_json::from_value(json).unwrap())
            .await
            .unwrap();
        entry
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    frame(cx, handle, |w, _| {
        assert_eq!(
            w.find(format!("saved-{}", entry.id)).label(),
            Some(format!("{} · {}", old.name, old.address).as_str())
        );
    });
    click(cx, handle, "refresh-saved");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    cx.simulate_window_resize(handle, size(px(820.), px(540.)));
    frame(cx, handle, |w, cx| {
        let row = &saved.read(cx).rows[0];
        assert_eq!(row.snapshot().unwrap().name, current.name);
        assert_eq!(row.name(), current.name);
        assert_eq!(row.target.fallback_name.as_ref(), Some(&current.name));
        assert!(row.matches("城镇", Locale::Zh));
        assert!(!row.matches("old name", Locale::En));
        assert_eq!(
            w.find(format!("saved-{}", entry.id)).label(),
            Some(format!("{} · {}", current.name, current.address).as_str())
        );
        assert!(w.find(format!("name-{}", entry.id)).visible());
        assert!(w.try_find(format!("notes-{}", entry.id)).is_none());
    });
}

#[gpui_kit::test]
async fn enter_creates_the_inline_group_without_also_saving_the_favorite(cx: &mut TestAppContext) {
    let (rt, handle, _, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    frame(cx, handle, |w, cx| {
        pick_group(&session, detail::target(sandbox::sample(1)), w, cx);
    });
    click(cx, handle, "new-group");
    fill(cx, handle, "entry-name", "Weekend");
    frame(cx, handle, |w, cx| w.press("enter", cx));
    until(&rt, cx, |cx| session.read(cx).library.groups.len() == 2);
    frame(cx, handle, |w, cx| {
        assert_eq!(w.find("entry-group").value(), Some("Weekend"));
        assert!(w.try_find("entry-name").is_none());
        assert!(session.read(cx).library.favorites.is_empty());
        w.press("escape", cx);
    });
    frame(cx, handle, |w, cx| {
        assert!(!w.has_active_dialog(cx));
        assert!(session.read(cx).library.favorites.is_empty());
    });
}

#[gpui_kit::test]
async fn enter_requires_a_nonblank_inline_group_but_the_save_button_keeps_the_selection(
    cx: &mut TestAppContext,
) {
    let (rt, handle, _, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    frame(cx, handle, |w, cx| {
        pick_group(&session, detail::target(sandbox::sample(1)), w, cx);
    });
    click(cx, handle, "new-group");
    for name in ["", "   "] {
        fill(cx, handle, "entry-name", name);
        frame(cx, handle, |w, cx| w.press("enter", cx));
        frame(cx, handle, |w, cx| {
            assert!(w.has_active_dialog(cx));
            let state = session.read(cx);
            assert_eq!(
                w.find("entry-error").label(),
                Some(state.locale.tr(Msg::EnterGroupName))
            );
            assert_eq!(w.find("entry-name").value(), Some(name));
            assert!(!state.editing);
            assert!(state.library.favorites.is_empty());
            assert_eq!(state.library.groups.len(), 1);
        });
    }
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.favorites.len() == 1);
    cx.update(|cx| assert_eq!(session.read(cx).library.favorites[0].group_id, "default"));
}

#[gpui_kit::test]
async fn favorite_validation_stays_visible_above_actions_in_a_short_window(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{px, size};
    let (_rt, handle, _, _) = view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    cx.simulate_window_resize(handle, size(px(760.), px(520.)));
    click(cx, handle, "add-entry");
    frame(cx, handle, |w, _| {
        assert!(w.try_find("entry-name").is_none())
    });
    fill(cx, handle, "entry-address", "127.0.0.1:0");
    frame(cx, handle, |w, cx| w.press("enter", cx));
    frame(cx, handle, |w, cx| {
        assert!(w.has_active_dialog(cx));
        let error = w.find("entry-error");
        let save = w.find("save-entry");
        assert!(error.visible() && save.visible());
        assert!(error.bounds().bottom() <= save.bounds().top());
        assert!(save.bounds().bottom() <= w.viewport_size().height);
        assert_eq!(w.find("entry-address").value(), Some("127.0.0.1:0"));
    });
}

#[gpui_kit::test]
async fn group_dialog_ignores_repeat_submit_and_escape_during_save(cx: &mut TestAppContext) {
    let (rt, handle, _, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    click(cx, handle, "create-group");
    fill(cx, handle, "entry-name", "Quick join");
    frame(cx, handle, |w, cx| w.press("enter", cx));
    // The test's current-thread runtime only advances when we drive it below.
    frame(cx, handle, |w, cx| {
        assert!(session.read(cx).editing);
        assert_eq!(w.find("save-entry").disabled(), Some(true));
        w.input(" unexpected edit", cx);
        w.press("enter", cx);
        w.press("escape", cx);
    });
    frame(cx, handle, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert_eq!(w.find("entry-name").value(), Some("Quick join"));
    });
    until(&rt, cx, |cx| !session.read(cx).editing);
    frame(cx, handle, |w, cx| {
        assert!(!w.has_active_dialog(cx));
        let groups = &session.read(cx).library.groups;
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[1].name, "Quick join");
    });
}

#[gpui_kit::test]
async fn group_edit_duplicate_and_confirmed_removal_use_real_dialogs(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    click(cx, handle, "create-group");
    fill(cx, handle, "entry-name", "战役小队");
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.groups.len() == 2);
    let group = cx.update(|cx| saved.read(cx).group.clone());
    assert_ne!(group, "default");
    crate::test_support::choose(cx, handle, "group-menu", "down");
    fill(cx, handle, "entry-name", "常用");
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| {
        session.read(cx).library.groups[1].name == "常用"
    });
    click(cx, handle, "add-entry");
    fill(cx, handle, "entry-address", "127.0.0.1:0");
    click(cx, handle, "save-entry");
    frame(cx, handle, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert_eq!(w.find("entry-address").value(), Some("127.0.0.1:0"));
        assert_eq!(
            w.find("entry-error").label(),
            Some(session.read(cx).locale.tr(Msg::InvalidGameAddress))
        );
    });
    fill(cx, handle, "entry-address", "127.0.0.1:27015");
    crate::test_support::choose(cx, handle, "entry-mode", "down");
    fill(cx, handle, "entry-tags", "测试, 常用");
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.favorites.len() == 1);
    let id = cx.update(|cx| {
        let entry = &session.read(cx).library.favorites[0];
        assert_eq!(entry.tags, ["测试", "常用"]);
        assert!(Row::from(entry).matches("常用", Locale::Zh));
        entry.id.clone()
    });
    click(cx, handle, format!("saved-edit-{id}"));
    frame(cx, handle, |w, _| {
        assert!(w.try_find("entry-name").is_none())
    });
    fill(cx, handle, "entry-tags", "常用, 周末");
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| {
        session.read(cx).library.favorites[0].tags == ["常用", "周末"]
    });
    click(cx, handle, "add-entry");
    fill(cx, handle, "entry-address", "127.0.0.1:27015");
    click(cx, handle, "save-entry");
    frame(cx, handle, |w, cx| {
        assert!(!session.read(cx).editing);
        assert!(w.has_active_dialog(cx));
        w.press("escape", cx);
    });
    click(cx, handle, "delete-group");
    frame(cx, handle, |w, cx| w.press("escape", cx));
    cx.update(|cx| assert_eq!(session.read(cx).library.favorites.len(), 1));
    click(cx, handle, "delete-group");
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.favorites.is_empty());
    cx.update(|cx| assert_eq!(saved.read(cx).group, "default"));
}

#[gpui_kit::test]
async fn paging_during_refresh_keeps_received_snapshots_on_both_pages(cx: &mut TestAppContext) {
    let (rt, w, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(async {
        for ix in 0..51 {
            favorites_store::add_favorite(hub.pool(), favorite_input(ix))
                .await
                .unwrap();
        }
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(w, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 51);
    click(cx, w, "refresh-saved");
    // The single-thread runtime cannot run the final write until we drive it again.
    until(&rt, cx, |cx| {
        saved
            .read(cx)
            .batch
            .as_ref()
            .is_some_and(|batch| batch.received.len() == 51)
    });
    for (button, page) in [("next", 2), ("prev", 1)] {
        click(cx, w, button);
        cx.update(|cx| {
            let view = saved.read(cx);
            assert_eq!(view.page, page);
            let batch = view.batch.as_ref().unwrap();
            let rows = &view.table.source(cx).rows;
            assert!(!rows.is_empty());
            for row in rows {
                let latest = &batch.received[&row.target.address];
                assert_eq!(row.snapshot().unwrap().name, latest.name);
            }
        });
    }
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
}

#[gpui_kit::test]
async fn selection_is_page_local_but_refresh_includes_the_whole_group(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(async {
        for ix in 0..55 {
            favorites_store::add_favorite(
                hub.pool(),
                FavoriteInput {
                    address: sandbox::sample(ix).address,
                    server_id: None,
                    group_id: "default".into(),
                    notes: String::new(),
                    tags: vec![],
                },
            )
            .await
            .unwrap();
        }
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 55);
    click(cx, handle, "select-page");
    cx.update(|cx| assert_eq!(saved.read(cx).selected(cx).len(), 50));
    let mut button_bounds = None;
    frame(cx, handle, |w, cx| {
        let delete = w.find(format!("saved-delete-{}", saved.read(cx).rows[0].id));
        let track_left = w.find("table").bounds().right() - Scrollbar::width();
        assert!(delete.bounds().right() <= track_left);
        button_bounds = Some(w.find("refresh-saved").bounds());
    });
    click(cx, handle, "next");
    cx.update(|cx| {
        assert_eq!(saved.read(cx).page, 2);
        assert!(saved.read(cx).selected(cx).is_empty());
    });
    click(cx, handle, "select-page");
    cx.update(|cx| assert_eq!(saved.read(cx).selected(cx).len(), 5));
    cx.update(|cx| assert_eq!(saved.read(cx).batch.as_ref().unwrap().total, 55));
    let revision = cx.update(|cx| saved.read(cx).revision);
    frame(cx, handle, |w, _| {
        assert!(w.try_find("cancel-refresh").is_none());
        let button = w.find("refresh-saved");
        assert_eq!(button.disabled(), Some(true));
        assert_eq!(Some(button.bounds()), button_bounds);
    });
    click(cx, handle, "refresh-saved");
    cx.update(|cx| assert_eq!(saved.read(cx).revision, revision));
    click(cx, handle, "create-group");
    cx.update(|cx| assert!(saved.read(cx).batch.is_none()));
    frame(cx, handle, |w, cx| w.press("escape", cx));
    click(cx, handle, "find-saved");
    fill(cx, handle, "saved-search", "27015");
    click(cx, handle, "refresh-saved");
    until(&rt, cx, |cx| {
        let s = session.read(cx);
        s.library
            .favorites
            .iter()
            .all(|r| r.last_snapshot.is_some())
    });
    cx.update(|cx| {
        assert_eq!(saved.read(cx).rows.len(), 1);
        assert!(saved.read(cx).selected(cx).is_empty());
        assert_eq!(session.read(cx).library.favorites.len(), 55);
    });
}

#[gpui_kit::test]
async fn history_reconnect_refresh_cancel_and_clear_preserve_counts(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::History, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let record = rt
        .block_on(history_store::add_history(hub.pool(), &sandbox::sample(5)))
        .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    click(cx, handle, format!("saved-join-{}", record.id));
    until(&rt, cx, |cx| saved.read(cx).rows[0].count == 2);
    frame(cx, handle, |w, cx| {
        assert!(w.find(format!("notes-{}", record.id)).visible());
        assert!(w.find(format!("saved-star-{}", record.id)).visible());
        assert!(w.find("saved-sort-Connected").visible());
        assert!(!detail::panel_visible(w, cx));
        w.clear_notifications(cx);
    });
    click(cx, handle, "refresh-saved");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert_eq!(saved.read(cx).rows[0].count, 2);
        assert!(w.notifications(cx).is_empty());
        assert_ne!(w.find("refresh-saved").disabled(), Some(true));
    });
    click(cx, handle, "clear-history");
    frame(cx, handle, |w, cx| w.press("escape", cx));
    cx.update(|cx| assert_eq!(saved.read(cx).rows.len(), 1));
    click(cx, handle, "clear-history");
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| saved.read(cx).rows.is_empty());
    assert!(
        rt.block_on(history_store::list_history(hub.pool()))
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
async fn missing_snapshot_is_resolved_before_join_and_cleanup_rechecks_the_entire_group(
    cx: &mut TestAppContext,
) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let id = rt.block_on(async {
        let add = |address| {
            favorites_store::add_favorite(
                hub.pool(),
                FavoriteInput {
                    address,
                    server_id: None,
                    group_id: "default".into(),
                    notes: String::new(),
                    tags: vec![],
                },
            )
        };
        let valid = add(sandbox::sample(2).address).await.unwrap();
        add("127.0.0.1:30555".into()).await.unwrap();
        valid.id
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 2);
    click(cx, handle, format!("saved-join-{id}"));
    until(&rt, cx, |cx| !session.read(cx).library.history.is_empty());
    assert_eq!(cx.update(|cx| session.read(cx).dispatches), 1);
    click(cx, handle, "clear-errors");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert_eq!(session.read(cx).library.favorites.len(), 2);
        w.press("escape", cx);
    });
    click(cx, handle, "clear-errors");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.favorites.len() == 1);
    assert_eq!(
        cx.update(|cx| session.read(cx).library.favorites[0].id.clone()),
        id
    );
}

#[gpui_kit::test]
async fn clearing_history_preserves_a_new_connection_made_while_confirming(
    cx: &mut TestAppContext,
) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::History, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(history_store::add_history(hub.pool(), &sandbox::sample(0)))
        .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    click(cx, handle, "clear-history");
    let newest = sandbox::sample(1);
    frame(cx, handle, |w, cx| {
        session.update(cx, |s, cx| {
            s.join(newest.address.clone(), Some(newest.clone()), w, cx)
        });
    });
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 2);
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    let rows = rt
        .block_on(history_store::list_history(hub.pool()))
        .unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].address, newest.address);
}

fn favorite_input(ix: usize) -> FavoriteInput {
    FavoriteInput {
        address: sandbox::sample(ix).address,
        server_id: None,
        group_id: "default".into(),
        notes: String::new(),
        tags: vec![],
    }
}

fn assert_dialog_contains(w: &mut Window, cx: &mut App, zh: &str, en: &str) {
    assert!(w.has_active_dialog(cx));
    let text = gpui_kit::base::test_support::texts(w);
    assert!(
        text.iter()
            .any(|row| row.visible() && (row.text().contains(zh) || row.text().contains(en))),
        "expected {zh} or {en}, got {:?}",
        text.iter().map(|row| row.text()).collect::<Vec<_>>()
    );
}

#[gpui_kit::test]
async fn detail_timer_preserves_open_deletion_and_direct_unstar(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let favorite = rt
        .block_on(favorites_store::add_favorite(hub.pool(), favorite_input(1)))
        .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    frame(cx, handle, |w, cx| {
        detail::open(&session, (&favorite).into(), true, w, cx)
    });
    until(&rt, cx, |cx| saved.read(cx).rows[0].snapshot().is_some());
    let inspector = cx.update(|cx| session.read(cx).details[&favorite.address].unwrap());
    click(cx, handle, format!("saved-delete-{}", favorite.id));
    let mut interim = sandbox::sample(1);
    interim.name = "Interim".into();
    rt.block_on(favorites_store::update_favorite_snapshot(
        hub.pool(),
        favorite.id.clone(),
        &interim,
    ))
    .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows[0].name() == "Interim");
    cx.executor().advance_clock(Duration::from_secs(11));
    until(&rt, cx, |cx| {
        saved.read(cx).rows[0].name() == sandbox::sample(1).name
    });
    frame(cx, handle, |w, cx| {
        assert!(w.has_active_dialog(cx));
        assert_eq!(
            session.read(cx).library.favorites[0].updated_at,
            favorite.updated_at
        );
    });
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| saved.read(cx).rows.is_empty());

    // Re-add while the same detail window stays open. Write back a snapshot
    // before the session reloads to exercise direct unstar with the old copy.
    let second = rt
        .block_on(favorites_store::add_favorite(hub.pool(), favorite_input(1)))
        .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    rt.block_on(favorites_store::update_favorite_snapshot(
        hub.pool(),
        second.id,
        &interim,
    ))
    .unwrap();
    click(cx, inspector, "detail-star");
    until(&rt, cx, |cx| saved.read(cx).rows.is_empty());
    assert!(
        rt.block_on(favorites_store::list_favorites(hub.pool()))
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
async fn old_delete_dialog_refuses_an_edited_favorite(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let favorite = rt
        .block_on(favorites_store::add_favorite(hub.pool(), favorite_input(1)))
        .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 1);
    click(cx, handle, format!("saved-delete-{}", favorite.id));
    let mut input = favorite_input(1);
    input.notes = "edited".into();
    rt.block_on(favorites_store::update_favorite(
        hub.pool(),
        favorite.id,
        input,
    ))
    .unwrap();
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| {
        !session.read(cx).editing && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert_dialog_contains(w, cx, "记录已变更", "Records changed");
        assert_eq!(saved.read(cx).rows[0].notes, "edited");
        w.press("escape", cx);
    });
}

#[gpui_kit::test]
async fn filtered_cleanup_counts_the_group_and_rejects_recovered_entries(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let missing = rt.block_on(async {
        favorites_store::add_favorite(hub.pool(), favorite_input(1))
            .await
            .unwrap();
        favorites_store::add_favorite(hub.pool(), favorite_input(200))
            .await
            .unwrap()
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 2);
    click(cx, handle, "refresh-saved");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert!(w.notifications(cx).is_empty());
        let rows = &saved.read(cx).rows;
        assert!(
            rows.iter()
                .any(|r| r.snapshot().unwrap().last_query_error.is_some())
        );
        let row = rows.iter().find(|r| r.mode() == "coop").unwrap();
        assert_eq!(
            w.find(format!("tags-{}", row.id)).label(),
            Some(session.read(cx).locale.tr(Msg::Coop))
        );
    });
    click(cx, handle, "find-saved");
    fill(cx, handle, "saved-search", "27016");
    frame(cx, handle, |w, cx| {
        assert_eq!(saved.read(cx).rows.len(), 1);
        let button = w.find("clear-errors");
        let label = button.label().unwrap();
        assert!(
            label.contains("分组全部 2 条收藏") || label.contains("all 2 favorites"),
            "{label}"
        );
        assert!(
            label.contains("失败 1 条") || label.contains("1 failed"),
            "{label}"
        );
    });
    click(cx, handle, "clear-errors");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert_dialog_contains(w, cx, "当前分组全部 2 条收藏", "entire group (2 favorites)");
        assert_dialog_contains(w, cx, "1 条不在当前筛选结果内", "one record outside");
    });
    let recovered = sandbox::sample(200);
    assert_eq!(
        rt.block_on(hub.save_snapshots(
            hub.begin_refresh(),
            SavedList::Favorites,
            &[(&missing).into()],
            &[recovered]
        ))
        .unwrap(),
        1
    );
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| {
        !session.read(cx).editing && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert_dialog_contains(w, cx, "记录已变更", "Records changed");
        assert_eq!(session.read(cx).library.favorites.len(), 2);
        w.press("escape", cx);
    });
}

#[gpui_kit::test]
async fn filtered_history_cleanup_discloses_hidden_deletions(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::History, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    for ix in [1, 200, 201] {
        rt.block_on(history_store::add_history(hub.pool(), &sandbox::sample(ix)))
            .unwrap();
    }
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 3);
    click(cx, handle, "refresh-saved");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert!(w.notifications(cx).is_empty());
        let rows = &saved.read(cx).rows;
        assert!(
            rows.iter()
                .any(|r| r.snapshot().unwrap().last_query_error.is_some())
        );
        let row = rows.iter().find(|r| r.mode() == "coop").unwrap();
        assert_eq!(
            w.find(format!("tags-{}", row.id)).label(),
            Some(session.read(cx).locale.tr(Msg::Coop))
        );
    });
    click(cx, handle, "find-saved");
    fill(cx, handle, "saved-search", "27016");
    frame(cx, handle, |w, cx| {
        assert_eq!(saved.read(cx).rows.len(), 1);
        let button = w.find("clear-errors");
        let label = button.label().unwrap();
        assert!(
            label.contains("全部 3 条历史") || label.contains("all 3 history"),
            "{label}"
        );
        assert!(
            label.contains("失败 2 条") || label.contains("2 failed"),
            "{label}"
        );
    });
    click(cx, handle, "clear-errors");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert_dialog_contains(w, cx, "全部 3 条历史", "all 3 history");
        assert_dialog_contains(w, cx, "2 条不在当前筛选结果内", "2 are outside");
        w.press("escape", cx);
    });
    assert_eq!(
        rt.block_on(history_store::list_history(hub.pool()))
            .unwrap()
            .len(),
        3
    );
    click(cx, handle, "clear-errors");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    click(cx, handle, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.history.len() == 1);
    assert_eq!(
        session.read_with(cx, |s, _| s.library.history[0].address.clone()),
        sandbox::sample(1).address
    );
}

#[gpui_kit::test]
async fn changed_rows_and_total_udp_failure_do_not_offer_cleanup(cx: &mut TestAppContext) {
    let (rt, handle, saved, session) =
        view(cx, |s, w, cx| Saved::new(SavedList::Favorites, s, w, cx)).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let first = rt
        .block_on(favorites_store::add_favorite(hub.pool(), favorite_input(1)))
        .unwrap();
    rt.block_on(favorites_store::add_favorite(
        hub.pool(),
        favorite_input(200),
    ))
    .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(handle, cx)));
    until(&rt, cx, |cx| saved.read(cx).rows.len() == 2);
    click(cx, handle, "clear-errors");
    // The GPUI task has captured the old versions. Tokio runs on this thread
    // and cannot submit the batch to SQLite until GPUI delivers its results.
    rt.block_on(favorites_store::update_favorite(
        hub.pool(),
        first.id,
        favorite_input(201),
    ))
    .unwrap();
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert!(!w.has_active_dialog(cx));
        assert!(!w.notifications(cx).is_empty());
        let rows = &session.read(cx).library.favorites;
        assert_eq!(rows.iter().filter(|f| f.last_snapshot.is_some()).count(), 1);
        w.clear_notifications(cx);
    });
    click(cx, handle, "clear-errors");
    until(&rt, cx, |cx| {
        saved.read(cx).batch.is_none() && session.read(cx).reload.is_none()
    });
    frame(cx, handle, |w, cx| {
        assert!(!w.has_active_dialog(cx));
        assert!(!w.notifications(cx).is_empty());
        assert_eq!(session.read(cx).library.favorites.len(), 2);
    });
}
