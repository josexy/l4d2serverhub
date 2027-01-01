use super::*;
use crate::test_support::{click, frame, until, view};
use gpui_kit::{
    ElementInputHandler, TestAppContext,
    test::{TestInput, TestWindowExt},
};

#[gpui_kit::test]
async fn rule_badge_counts_nonblank_lines_and_clear_resets_priority(cx: &mut TestAppContext) {
    use crate::models::{CustomRuleBlock, CustomRulePriority, ServerCustomRules};

    let (_rt, w, browser, _) = view(cx, Browser::new).await;
    cx.update(|cx| {
        browser.update(cx, |b, cx| {
            b.params.filters.custom_rules = ServerCustomRules {
                priority: CustomRulePriority::Whitelist,
                whitelist: CustomRuleBlock {
                    ip: "127.0.0.1:27015,27016\r\n \n".into(),
                    text: "A\n\nB".into(),
                },
                blacklist: CustomRuleBlock {
                    ip: "127.0.0.2".into(),
                    text: "\t\nC".into(),
                },
            };
            cx.notify();
        })
    });
    frame(cx, w, |window, _| {
        assert!(window.find("rules").label().unwrap().contains("(5)"));
    });
    click(cx, w, "rules");
    click(cx, w, "clear-rules");
    frame(cx, w, |window, cx| window.press("escape", cx));
    frame(cx, w, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        let rules = &browser.read(cx).params.filters.custom_rules;
        assert_eq!(rules.priority, CustomRulePriority::Whitelist);
        assert_eq!(rules.whitelist.text, "A\n\nB");
        assert!(window.find("rules").label().unwrap().contains("(5)"));
    });
    click(cx, w, "rules");
    click(cx, w, "clear-rules");
    click(cx, w, "apply-rules");
    frame(cx, w, |window, cx| {
        let rules = &browser.read(cx).params.filters.custom_rules;
        assert_eq!(rules, &ServerCustomRules::default());
        assert_eq!(rules.priority, CustomRulePriority::Blacklist);
        assert!(!window.find("rules").label().unwrap().contains('('));
    });
}

#[gpui_kit::test]
async fn recent_searches_stay_open_and_dismissible_after_last_delete(cx: &mut TestAppContext) {
    let (rt, w, browser, session) = view(cx, Browser::new).await;
    let empty = cx.update(|cx| session.read(cx).locale.tr(Msg::NoRecentSearches));
    click(cx, w, "search");
    frame(cx, w, |window, cx| {
        assert_eq!(window.find("recent-heading").label(), Some(empty));
        window.press("escape", cx);
    });
    crate::test_support::fill(cx, w, "search", "coop");
    frame(cx, w, |window, cx| window.press("enter", cx));
    until(&rt, cx, |cx| session.read(cx).searches.len() == 1);
    let id = cx.update(|cx| session.read(cx).searches[0].id.clone());
    click(cx, w, "search");
    click(cx, w, format!("forget-{id}"));
    until(&rt, cx, |cx| session.read(cx).searches.is_empty());
    frame(cx, w, |window, cx| {
        assert!(browser.read(cx).history.open);
        assert_eq!(window.find("recent-heading").label(), Some(empty));
        window.press("escape", cx);
    });
    frame(cx, w, |window, cx| {
        assert!(window.try_find("recent-heading").is_none());
        assert!(!browser.read(cx).history.open);
    });
}

#[gpui_kit::test]
async fn recent_searches_follow_input_focus_and_accept_pointer_and_arrow_keys(
    cx: &mut TestAppContext,
) {
    let (rt, w, browser, session) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    crate::test_support::fill(cx, w, "search", "战役");
    frame(cx, w, |window, cx| window.press("enter", cx));
    until(&rt, cx, |cx| session.read(cx).searches.len() == 1);
    let id = cx.update(|cx| session.read(cx).searches[0].id.clone());
    frame(cx, w, |window, cx| {
        assert!(window.try_find("recent").is_none());
        assert!(window.try_find("recent-searches").is_none());
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-f"
            } else {
                "ctrl-f"
            },
            cx,
        );
    });
    frame(cx, w, |window, cx| {
        let input = window.find("search");
        let menu = window.find("recent-searches");
        assert_eq!(input.focused(), Some(true));
        assert!(menu.bounds().top() >= input.bounds().bottom());
        assert_eq!(menu.bounds().left(), input.bounds().left());
        assert_eq!(menu.bounds().size.width, input.bounds().size.width);
        window.press("escape", cx);
        assert_eq!(window.find("search").value(), Some("战役"));
        assert_eq!(window.find("search").focused(), Some(true));
    });
    click(cx, w, "search");
    frame(cx, w, |window, cx| {
        window.click(format!("use-{id}"), cx);
    });
    frame(cx, w, |window, _| {
        assert!(window.try_find("recent-searches").is_none());
        assert_eq!(window.find("search").focused(), Some(true));
    });
    crate::test_support::fill(cx, w, "search", "other");
    frame(cx, w, |window, cx| {
        window.press("down", cx);
        assert_eq!(window.find(format!("use-{id}")).selected(), Some(true));
        window.press("enter", cx);
    });
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    frame(cx, w, |window, cx| {
        assert_eq!(window.find("search").value(), Some("战役"));
        assert_eq!(browser.read(cx).params.filters.query, "战役");
        assert!(window.try_find("recent-searches").is_none());
        window.click("search", cx);
    });
    click(cx, w, "rules");
    frame(cx, w, |window, cx| {
        assert!(window.has_active_dialog(cx));
        assert!(window.try_find("recent-searches").is_none());
    });
}

#[gpui_kit::test]
async fn long_server_list_has_a_draggable_right_scrollbar_at_rest(cx: &mut TestAppContext) {
    use gpui_kit::{
        component::{
            Theme,
            scroll::{Scrollbar, ScrollbarMode},
        },
        point, px, size,
    };

    let (rt, w, browser, _) = view(cx, Browser::new).await;
    cx.update(|cx| Theme::set_scrollbar_mode(ScrollbarMode::Scrolling, cx));
    cx.simulate_window_resize(w, size(px(820.), px(540.)));
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    frame(cx, w, |window, cx| {
        let (first, last) = browser.read(cx).loaded_page(124, cx).unwrap();
        let table = window.find("table").bounds();
        let thumb = window
            .painted_quads()
            .iter()
            .find(|q| {
                q.background == cx.theme().tokens.scrollbar_thumb.background
                    && q.bounds.size.height > q.bounds.size.width
            })
            .expect("vertical thumb before hover or scrolling")
            .bounds
            .map(|p| px(p.as_f32() / window.scale_factor()));
        let track_left = table.right() - Scrollbar::width();
        assert!(thumb.left() >= track_left && thumb.right() <= table.right());
        assert!(window.find(format!("join-{first}")).bounds().right() <= track_left);
        assert!(window.try_find(format!("row-{last}")).is_none());
        window.drag(thumb.center(), point(thumb.center().x, table.bottom()), cx);
        assert!(window.find(format!("row-{last}")).visible());
        assert!(!detail::panel_visible(window, cx));
    });
}

#[gpui_kit::test]
async fn enter_opens_the_focused_table_row_and_join_does_not_select_it(cx: &mut TestAppContext) {
    let (rt, w, browser, session) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    let first = crate::sandbox::sample(0).address;
    click(cx, w, format!("join-{first}"));
    until(&rt, cx, |cx| session.read(cx).dispatches == 1);
    frame(cx, w, |window, cx| {
        assert!(!detail::panel_visible(window, cx));
        assert_eq!(window.find(format!("row-{first}")).selected(), Some(false));
        window.click("search", cx);
        window.press("enter", cx);
    });
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    frame(cx, w, |window, cx| {
        window.press("down", cx);
        assert_eq!(window.find(format!("row-{first}")).selected(), Some(true));
        window.press("enter", cx);
    });
    frame(cx, w, |window, cx| {
        assert!(detail::panel_visible(window, cx));
        assert!(window.find("detail-join").visible());
    });
}

#[gpui_kit::test]
async fn detail_updates_only_reorder_rows_if_the_sort_order_changes(cx: &mut TestAppContext) {
    let (rt, w, browser, _) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).total == 124);
    click(cx, w, "sort-Players");
    cx.update(|cx| {
        browser
            .read(cx)
            .table
            .state()
            .clone()
            .update(cx, |table, cx| {
                table.set_selected_row(0, cx);
                let servers = table.delegate_mut().source_mut();
                let mut row = servers.row(0).clone();
                row.version = Some("new metadata".into());
                assert_eq!(servers.replace(&row), Update::Unchanged);
                assert_eq!(servers.row(0).version, row.version);
                row.ping_ms = Some(750);
                assert_eq!(servers.replace(&row), Update::Repaint);
                row.players = 16;
                row.max_players = 20;
                assert_eq!(servers.replace(&row), Update::Reorder);
                table.refresh(cx);
                assert_eq!(table.selected_row(), Some(49));
                assert_eq!(table.delegate().source().row(49).address, row.address);
            });
    });
}

#[gpui_kit::test]
async fn a_player_count_change_does_not_animate_the_entire_table(cx: &mut TestAppContext) {
    let (rt, w, browser, session) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).total == 124);
    cx.update(|cx| cx.set_reduce_motion(false));
    // Settle the column widths measured during the first table prepaint.
    frame(cx, w, |_, _| {});
    let before = cx
        .update_window(w, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
            browser.read(cx).table.renders(cx)
        })
        .unwrap();
    cx.update(|cx| {
        let mut row = browser.read(cx).table.source(cx).row(0).clone();
        row.players = if row.players == 0 { 1 } else { 0 };
        session.update(cx, |s, cx| {
            let refresh = s.begin_detail(&row.address);
            cx.emit(SnapshotChanged(row, refresh))
        });
    });
    let mut counts = Vec::new();
    for _ in 0..8 {
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        cx.update_window(w, |_, w, cx| {
            w.simulate_next_frame(cx);
            w.draw(cx).clear(cx);
            counts.push(browser.read(cx).table.renders(cx));
        })
        .unwrap();
    }
    assert_eq!(counts, vec![before + 1; 8], "one paint for the new count");
}

#[gpui_kit::test]
async fn status_icon_reports_the_redacted_snapshot_reason(cx: &mut TestAppContext) {
    let (rt, w, browser, _) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    let mut row = crate::sandbox::sample(0);
    row.last_query_error = Some("A2S timeout https://user:pass@localhost/".into());
    cx.update(|cx| {
        browser
            .read(cx)
            .table
            .state()
            .clone()
            .update(cx, |table, cx| {
                table.delegate_mut().source_mut().replace(&row);
                table.refresh(cx);
            });
    });
    frame(cx, w, |window, cx| {
        let status = window.within(format!("row-{}", row.address)).find("status");
        let reason = format!(
            "{} · A2S timeout [redacted]",
            browser.read(cx).locale.tr(Msg::QueryFailed)
        );
        assert_eq!(status.label(), Some(reason.as_str()));
    });
}

#[gpui_kit::test]
async fn failed_preferences_and_history_notify_without_poisoning_empty_results(
    cx: &mut TestAppContext,
) {
    let (rt, w, browser, session) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).total == 124);
    crate::test_support::fill(cx, w, "search", "no-such-public-server");
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(250));
    until(&rt, cx, |cx| browser.read(cx).total == 0);
    // Fail both local writes after the offline search succeeded.
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(hub.pool().close());
    for (delay, count) in [(250, 1), (400, 2)] {
        cx.executor().advance_clock(Duration::from_millis(delay));
        until(&rt, cx, |cx| {
            let b = browser.read(cx);
            b.preferences.is_none()
                && (count == 1 || (b.remember.is_none() && b.history_job.is_none()))
        });
        cx.update_window(w, |_, window, cx| {
            assert!(browser.read(cx).error.is_none());
            assert_eq!(window.notifications(cx).len(), count);
        })
        .unwrap();
    }
}

#[gpui_kit::test]
async fn filter_menus_share_selections_and_keep_page_controls_in_sync(cx: &mut TestAppContext) {
    let (rt, w, browser, _) = view(cx, Browser::new).await;
    until(&rt, cx, |cx| browser.read(cx).request.is_none());
    click(cx, w, "last");
    until(&rt, cx, |cx| browser.read(cx).displayed == (3, 50, 24));
    frame(cx, w, |window, _| {
        assert_eq!(window.find("next").disabled(), Some(true));
        assert_eq!(window.find(("page", 3usize)).selected(), Some(true));
    });
    click(cx, w, "first");
    until(&rt, cx, |cx| browser.read(cx).displayed == (1, 50, 50));
    for (menu, option) in [("filter-players", "empty"), ("filter-modes", "versus")] {
        click(cx, w, menu);
        click(cx, w, option);
        frame(cx, w, |window, cx| window.press("escape", cx));
    }
    until(&rt, cx, |cx| browser.read(cx).total == 96);
    click(cx, w, "filter-players");
    click(cx, w, "reset-filter-players");
    frame(cx, w, |window, cx| window.press("escape", cx));
    cx.simulate_window_resize(w, gpui_kit::size(gpui_kit::px(720.), gpui_kit::px(520.)));
    click(cx, w, "filter");
    frame(cx, w, |window, _| {
        assert_eq!(window.find("empty").checked(), Some(true));
        assert_eq!(window.find("versus").checked(), Some(false));
    });
    click(cx, w, "reset-filter");
    frame(cx, w, |window, cx| window.press("escape", cx));
    until(&rt, cx, |cx| browser.read(cx).total == 124);
}

#[gpui_kit::test]
async fn production_search_composes_ime_and_keeps_keyboard_selection(cx: &mut TestAppContext) {
    let (runtime, window, browser, _) = view(cx, Browser::new).await;
    let wait_query =
        |cx: &mut TestAppContext| until(&runtime, cx, |cx| browser.read(cx).request.is_none());
    wait_query(cx);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("search").bounds().bottom() <= window.find("table").bounds().top());
        window.click("search", cx);
        let input = browser.read(cx).search.clone();
        let bounds = window.find("search").bounds();
        let mut handler = TestInput::new(ElementInputHandler::new(bounds, input), window);
        handler.compose_text(None, "zhanyi", Some(6..6), cx);
        assert_eq!(handler.marked_text_range(cx), Some(0..6));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert!(browser.read(cx).params.filters.query.is_empty()));
    cx.update_window(window, |_, window, cx| {
        let input = browser.read(cx).search.clone();
        let bounds = window.find("search").bounds();
        let mut handler = TestInput::new(ElementInputHandler::new(bounds, input), window);
        handler.commit_text("战役", cx);
        assert!(handler.marked_text_range(cx).is_none());
        assert_eq!(window.find("search").value(), Some("战役"));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(window, |_, w, cx| w.press("enter", cx))
        .unwrap();
    wait_query(cx);
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        assert_eq!(browser.read(cx).total, 16);
        assert_eq!(w.find("table").focused(), Some(true));
        w.press("down", cx);
        w.press("down", cx);
        assert_eq!(w.find("row-127.0.0.1:27023").selected(), Some(true));
        w.click("sort-Players", cx);
        assert_eq!(w.find("row-127.0.0.1:27023").selected(), Some(true));
        w.click("star-127.0.0.1:27023", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(300));
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click("save-entry", cx);
    })
    .unwrap();
    until(&runtime, cx, |cx| {
        browser
            .read(cx)
            .session
            .read(cx)
            .library
            .favorite("127.0.0.1:27023")
            .is_some()
    });
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("copy-address").is_none());
        assert!(
            browser
                .read(cx)
                .session
                .read(cx)
                .library
                .favorite("127.0.0.1:27023")
                .is_some()
        );
    })
    .unwrap();
}

#[gpui_kit::test]
async fn late_search_or_old_generation_never_overwrites_a_newer_page(cx: &mut TestAppContext) {
    let (runtime, window, browser, session) = view(cx, Browser::new).await;
    until(&runtime, cx, |cx| browser.read(cx).request.is_none());
    let revision = cx.update(|cx| browser.read(cx).revision);
    let generation = cx.update(|cx| session.read(cx).generation);
    cx.update_window(window, |_, w, cx| {
        w.render_frame(cx);
        w.click("search", cx);
        let input = browser.read(cx).search.clone();
        let bounds = w.find("search").bounds();
        TestInput::new(ElementInputHandler::new(bounds, input), w).commit_text("战役", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(249));
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(browser.read(cx).total, 124));
    cx.executor().advance_clock(Duration::from_millis(1));
    until(&runtime, cx, |cx| browser.read(cx).total == 16);
    let stale = ServerQueryResult {
        items: vec![],
        page: 1,
        page_size: 50,
        total: 0,
        refreshed_at: None,
        possibly_truncated: false,
    };
    cx.update(|cx| {
        browser.update(cx, |b, cx| {
            b.receive(revision, generation, Ok(stale), cx);
            assert_eq!(b.total, 16);
        });
        assert!(session.read(cx).searches.is_empty());
    });
    cx.executor().advance_clock(Duration::from_millis(250));
    until(&runtime, cx, |cx| {
        session.read(cx).settings.server_browser.filters.query == "战役"
    });
    cx.update(|cx| assert!(session.read(cx).searches.is_empty()));
    cx.executor().advance_clock(Duration::from_millis(400));
    until(&runtime, cx, |cx| session.read(cx).searches.len() == 1);
    cx.update(|cx| {
        session.update(cx, |s, cx| {
            s.sync_settings(Default::default(), true, false, cx)
        });
    });
    until(&runtime, cx, |cx| browser.read(cx).total == 124);
    cx.update(|cx| {
        browser.update(cx, |b, cx| {
            b.receive(b.revision, generation, Err(AppError::NetworkTimeout), cx);
            assert!(b.error.is_none());
        });
        assert_eq!(session.read(cx).searches[0].query, "战役");
    });
}

#[gpui_kit::test]
async fn duplicate_window_requests_coalesce_and_reopening_after_close_gets_a_new_handle(
    cx: &mut TestAppContext,
) {
    let (runtime, window, browser, session) = view(cx, Browser::new).await;
    until(&runtime, cx, |cx| browser.read(cx).request.is_none());
    let open_row = |cx: &mut TestAppContext, ix| {
        cx.update_window(window, |_, w, cx| {
            detail::open(
                &session,
                detail::target(crate::sandbox::sample(ix)),
                true,
                w,
                cx,
            );
        })
        .unwrap();
    };
    let address = "127.0.0.1:27016";
    open_row(cx, 1);
    open_row(cx, 1);
    open_row(cx, 2);
    until(&runtime, cx, |cx| {
        session
            .read(cx)
            .details
            .values()
            .filter(|h| h.is_some())
            .count()
            == 2
    });
    let first = cx.update(|cx| {
        assert_eq!(cx.windows().len(), 3);
        session.read(cx).details[address].unwrap()
    });
    cx.update_window(first, |_, w, _| w.remove_window())
        .unwrap();
    until(&runtime, cx, |cx| {
        !session.read(cx).details.contains_key(address)
    });
    open_row(cx, 1);
    until(&runtime, cx, |cx| {
        session
            .read(cx)
            .details
            .get(address)
            .is_some_and(Option::is_some)
    });
    cx.update(|cx| {
        assert_eq!(cx.windows().len(), 3);
        assert_ne!(
            first.window_id(),
            session.read(cx).details[address].unwrap().window_id()
        );
        assert_eq!(session.read(cx).dispatches, 0);
    });
}
