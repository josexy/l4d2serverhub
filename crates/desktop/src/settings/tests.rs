use super::*;
use crate::{
    models::FavoriteInput,
    sandbox,
    test_support::{choose, click, fill, frame, scroll_down, until, view},
};
use gpui_kit::{ClipboardItem, TestAppContext, test::TestWindowExt};
use hub_core::{favorites_store, history_store, import_export};

async fn sample_backup_json() -> String {
    let pool = hub_core::create_pool("sqlite::memory:").await.unwrap();
    let group = favorites_store::create_group(&pool, "Campaign".into())
        .await
        .unwrap();
    let group_id = group.id.as_str();
    for (id, index) in [("default", 0), (group_id, 0), (group_id, 1)] {
        let row = sandbox::sample(index);
        let input = FavoriteInput {
            address: row.address.clone(),
            server_id: row.server_id.clone(),
            group_id: id.into(),
            notes: String::new(),
            tags: vec![],
        };
        favorites_store::add_favorite_with_snapshot(&pool, input, Some(&row))
            .await
            .unwrap();
    }
    for _ in 0..2 {
        history_store::add_history(&pool, &sandbox::sample(0))
            .await
            .unwrap();
    }
    let mut data = import_export::export_data(&pool).await.unwrap();
    data.settings.language = LanguagePreference::ZhCn;
    data.settings.server_browser.page_size = 25;
    serde_json::to_string_pretty(&data).unwrap()
}

#[tokio::test]
async fn save_as_cancel_is_a_noop_and_selected_path_receives_complete_json() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("服务器.json");
    let text = sample_backup_json().await;
    assert!(!backup::write_selected(None, &text).await.unwrap());
    assert!(!path.exists());
    assert!(
        backup::write_selected(Some(path.clone()), &text)
            .await
            .unwrap()
    );
    assert_eq!(std::fs::read_to_string(path).unwrap(), text);
}

#[gpui_kit::test]
async fn key_errors_clear_after_leaving_and_after_saving(cx: &mut TestAppContext) {
    let (rt, w, _, session) = view(cx, crate::shell::Shell::new).await;
    click(cx, w, "settings");
    choose(cx, w, "source", "down");
    fill(cx, w, "steam-key", "unsaved");
    click(cx, w, "about");
    click(cx, w, "settings");
    // A masked field never exposes its value through the accessibility tree.
    // Testing with no saved key distinguishes an empty field from the old draft.
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    frame(cx, w, |window, cx| {
        assert_eq!(
            window.find("steam-key-error").label(),
            Some(key_feedback(
                session.read(cx).locale,
                &AppError::SteamKeyMissing
            ))
        );
    });
    for after_save in [false, true] {
        fill(cx, w, "steam-key", "bad");
        click(cx, w, "save-settings");
        frame(cx, w, |window, cx| {
            let error = window.find("steam-key-error");
            assert!(error.label().unwrap().contains("32"));
            assert!(error.bounds().top() >= window.find("steam-key").bounds().bottom());
            assert!(!session.read(cx).saving);
        });
        fill(cx, w, "steam-key", &"a1b2".repeat(8));
        frame(cx, w, |window, _| {
            assert!(window.try_find("steam-key-error").is_none())
        });
        if !after_save {
            click(cx, w, "save-settings");
            until(&rt, cx, |cx| !session.read(cx).saving);
            frame(cx, w, |window, _| {
                assert!(window.try_find("steam-key-error").is_none())
            });
        }
    }
}

#[gpui_kit::test]
async fn missing_steam_key_test_is_inline_and_old_input_is_unsubscribed(cx: &mut TestAppContext) {
    let (rt, w, settings, _) = view(cx, Settings::new).await;
    choose(cx, w, "source", "down");
    let old = cx.update(|cx| settings.read(cx).key.clone());
    choose(cx, w, "source", "up");
    choose(cx, w, "source", "down");
    click(cx, w, "test-steam");
    until(&rt, cx, |cx| settings.read(cx).testing.is_none());
    frame(cx, w, |window, cx| {
        old.update(cx, |s, cx| s.set_value("old draft", window, cx));
    });
    frame(cx, w, |window, cx| {
        let page = settings.read(cx);
        assert!(page.error.is_none());
        assert_eq!(
            window.find("steam-key-error").label(),
            Some(page.locale(cx).tr(Msg::EnterSteamKey))
        );
    });
    fill(cx, w, "steam-key", "new");
    frame(cx, w, |window, _| {
        assert!(window.try_find("steam-key-error").is_none())
    });
}

#[gpui_kit::test]
async fn saving_keeps_the_form_live_and_preserves_later_edits(cx: &mut TestAppContext) {
    let (rt, w, settings, session) = view(cx, Settings::new).await;
    let key = cx.update(|cx| settings.read(cx).key.clone());
    fill(cx, w, "http-timeout", "2000");
    let mut bounds = None;
    frame(cx, w, |window, cx| {
        bounds = Some(window.find("http-timeout").bounds());
        window.click("save-settings", cx);
    });
    // GPUI can process more input before Tokio finishes this save.
    frame(cx, w, |window, _| {
        assert_eq!(window.find("save-settings").disabled(), Some(true));
        for field in ["source", "http-timeout", "language", "appearance"] {
            assert_ne!(window.find(field).disabled(), Some(true), "{field}");
        }
    });
    fill(cx, w, "http-timeout", "2500");
    until(&rt, cx, |cx| !session.read(cx).saving);
    frame(cx, w, |window, cx| {
        let field = window.find("http-timeout");
        assert_eq!(Some(field.bounds()), bounds);
        assert_eq!(field.value(), Some("2500"));
        assert!(window.try_find("settings-feedback").is_none());
        assert_eq!(session.read(cx).settings.http_timeout_ms, 2000);
        assert_eq!(settings.read(cx).key, key);
    });
    click(cx, w, "reload-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    frame(cx, w, |window, _| {
        assert_eq!(window.find("http-timeout").value(), Some("2000"))
    });
}

#[gpui_kit::test]
async fn only_the_active_settings_action_loads_and_all_three_are_locked(cx: &mut TestAppContext) {
    let (rt, w, settings, _) = view(cx, Settings::new).await;
    let actions = ["save-settings", "reload-settings", "export"];
    // Tokio stays parked while GPUI paints the pending operation.
    for id in actions {
        if id == "export" {
            scroll_down(cx, w, "query-mode");
        }
        click(cx, w, id);
        frame(cx, w, |window, _| {
            for other in actions {
                let button = window.find(other);
                assert_eq!(button.disabled(), Some(true));
                assert_eq!(
                    button.label().unwrap().ends_with('…'),
                    id == other,
                    "{id} / {other}"
                );
            }
        });
        until(&rt, cx, |cx| settings.read(cx).operation.is_none());
    }
}

#[gpui_kit::test]
async fn steam_test_does_not_save_and_switching_back_preserves_http_and_browser_preferences(
    cx: &mut TestAppContext,
) {
    let (rt, w, settings, session) = view(cx, Settings::new).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    choose(cx, w, "query-mode", "down");
    choose(cx, w, "source", "down");
    frame(cx, w, |window, _| {
        assert_eq!(window.find("query-mode").disabled(), Some(true));
        assert_eq!(window.find("query-mode").value(), Some("A2S UDP"));
    });
    click(cx, w, "register-key");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://steamcommunity.com/dev/apikey")
    );
    fill(cx, w, "cache-duration", "105");
    let secret = "1ab3".repeat(8);
    fill(cx, w, "steam-key", &secret);
    click(cx, w, "test-steam");
    until(&rt, cx, |cx| {
        settings.read(cx).testing.is_none() && settings.read(cx).checking.is_none()
    });
    assert!(!rt.block_on(hub.has_key()).unwrap());
    cx.update(|cx| {
        assert!(settings.read(cx).error.is_none());
        assert!(settings.read(cx).key_error.is_none());
    });
    rt.block_on(hub.update_settings(|s| s.server_browser.page_size = 25, None))
        .unwrap();
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    let saved = rt.block_on(hub.settings()).unwrap();
    assert_eq!(saved.server_browser.page_size, 25);
    assert!(saved.use_a2s() && saved.server_list_source == ServerListSource::Steam);
    assert_eq!(
        saved.server_details_query_mode,
        ServerDetailsQueryMode::Http
    );
    assert!(rt.block_on(hub.has_key()).unwrap());
    assert!(!serde_json::to_string(&saved).unwrap().contains(&secret));
    frame(cx, w, |window, cx| {
        assert!(settings.read(cx).key.read(cx).value().is_empty());
        assert_eq!(window.find("source").value(), Some("Steam Web API"));
    });
    choose(cx, w, "source", "up");
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    let saved = rt.block_on(hub.settings()).unwrap();
    assert!(!saved.use_a2s());
    assert_eq!(saved.steam_cache_seconds, 105);
}

#[gpui_kit::test]
async fn narrow_settings_stack_controls_and_keep_log_actions_aligned(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};
    let (_rt, handle, _, _) = view(cx, Settings::new).await;
    cx.simulate_window_resize(handle, size(px(650.), px(600.)));
    frame(cx, handle, |w, _| {
        let source = w.find("source").bounds();
        let field = w.find("http-timeout").bounds();
        assert!(source.left() < w.viewport_size().width * 0.25);
        assert_eq!(source.left(), field.left());
        assert_eq!(source.size.width, field.size.width);
        assert!(field.top() > source.bottom());
    });
    scroll_down(cx, handle, "http-timeout");
    frame(cx, handle, |w, _| {
        let actions = w.find("open-logs").bounds();
        assert_eq!(actions.left(), w.find("log-level").bounds().left());
        assert!(w.find("clear-logs").bounds().right() <= w.viewport_size().width);
    });
}

#[gpui_kit::test]
async fn settings_share_one_scroll_area_and_invalid_fields_cannot_be_saved(
    cx: &mut TestAppContext,
) {
    let (rt, w, settings, session) = view(cx, Settings::new).await;
    frame(cx, w, |window, _| {
        let first = window.find("source").bounds();
        assert_eq!(first.size.width, window.rem_size() * 14.);
        assert_eq!(first.size.height, window.rem_size() * 2.);
        let mut bottom = first.bottom();
        for id in [
            "http-timeout",
            "a2s-timeout",
            "query-mode",
            "display-mode",
            "proxy-mode",
            "appearance",
            "language",
        ] {
            let field = window.find(id).bounds();
            assert_eq!(field.left(), first.left(), "{id}");
            assert!(field.top() > bottom, "{id}");
            bottom = field.bottom();
        }
        assert!(window.try_find("proxy-url").is_none());
    });
    choose(cx, w, "proxy-mode", "down");
    fill(cx, w, "proxy-url", "invalid");
    fill(cx, w, "http-timeout", "0");
    click(cx, w, "save-settings");
    frame(cx, w, |window, cx| {
        assert!(window.try_find("proxy-url-error").is_some());
        assert!(window.try_find("http-timeout-error").is_some());
        assert!(settings.read(cx).error.is_some());
        assert_eq!(
            session.read(cx).settings.http_proxy.mode,
            HttpProxyMode::System
        );
        assert!(!session.read(cx).saving);
    });
    fill(cx, w, "http-timeout", "1500");
    fill(
        cx,
        w,
        "proxy-url",
        "http://private-user:private-pass@localhost",
    );
    click(cx, w, "save-settings");
    frame(cx, w, |window, cx| {
        assert!(window.find("proxy-url-error").visible());
        assert!(!settings.read(cx).error.unwrap().contains("private-"));
        assert!(!session.read(cx).saving);
        assert_eq!(
            session.read(cx).settings.http_proxy.mode,
            HttpProxyMode::System
        );
    });
    fill(cx, w, "proxy-url", "http://127.0.0.1:7890");
    frame(cx, w, |window, _| {
        assert!(window.try_find("http-timeout-error").is_none());
        assert!(window.try_find("proxy-url-error").is_none());
    });
    scroll_down(cx, w, "query-mode");
    frame(cx, w, |window, _| {
        assert_eq!(window.find("log-level").disabled(), Some(true));
        assert!(window.find("export").bounds().bottom() <= window.viewport_size().height);
    });
    click(cx, w, "logging");
    choose(cx, w, "log-level", "down");
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    cx.update(|cx| {
        let saved = &session.read(cx).settings;
        assert!(saved.logging.enabled);
        assert_eq!(saved.logging.level, LogLevel::Debug);
        assert_eq!(saved.http_proxy.mode, HttpProxyMode::Custom);
        assert_eq!(saved.http_proxy.custom_url, "http://127.0.0.1:7890");
        assert_eq!(saved.http_timeout_ms, 1500);
    });
}

#[gpui_kit::test]
async fn preview_copy_and_validated_import_preserve_local_history_and_key(cx: &mut TestAppContext) {
    let (rt, handle, settings, session) = view(cx, Settings::new).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let secret = "0011".repeat(8);
    rt.block_on(async {
        hub.update_settings(
            |s| s.server_list_source = ServerListSource::Steam,
            Some(secret.clone()),
        )
        .await
        .unwrap();
        hub_core::search_history_store::add_search_history(hub.pool(), "local".into())
            .await
            .unwrap();
    });
    scroll_down(cx, handle, "query-mode");
    click(cx, handle, "export");
    until(&rt, cx, |cx| settings.read(cx).operation.is_none());
    click(cx, handle, "copy-backup");
    let copied = cx.update(|cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert!(!copied.contains(&secret));
    assert!(
        hub_core::import_export::parse_backup(&copied)
            .unwrap()
            .favorites
            .is_empty()
    );
    frame(cx, handle, |w, cx| w.press("escape", cx));
    click(cx, handle, "import");
    let paste = |cx: &mut TestAppContext, text: &str| {
        cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text.into())));
        click(cx, handle, "paste-backup");
        click(cx, handle, "validate-data");
        let mut ready = false;
        for _ in 0..100 {
            rt.block_on(async { tokio::time::sleep(std::time::Duration::from_millis(2)).await });
            frame(cx, handle, |w, _| {
                ready = w.find("validate-data").disabled() != Some(true);
            });
            if ready {
                break;
            }
        }
        assert!(ready);
    };
    paste(cx, r#"{"version":99}"#);
    frame(cx, handle, |w, _| {
        assert!(
            w.find("import-error")
                .label()
                .is_some_and(|s| !s.is_empty())
        );
        assert_eq!(w.find("replace-data").disabled(), Some(true))
    });
    let original = rt.block_on(sample_backup_json());
    paste(cx, &original);
    frame(cx, handle, |w, _| {
        assert!(w.try_find("import-error").is_none());
        assert_ne!(w.find("replace-data").disabled(), Some(true))
    });
    // Pasting over a checked preview must invalidate the previous confirmation.
    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string("{}".into())));
    click(cx, handle, "paste-backup");
    frame(cx, handle, |w, _| {
        assert_eq!(w.find("replace-data").disabled(), Some(true))
    });
    click(cx, handle, "cancel-import");
    assert!(
        rt.block_on(hub_core::favorites_store::list_favorites(hub.pool()))
            .unwrap()
            .is_empty()
    );
    let previous = crate::sandbox::sample(3);
    let address = previous.address.clone();
    frame(cx, handle, |w, cx| {
        crate::detail::open(&session, crate::detail::target(previous), true, w, cx);
    });
    until(&rt, cx, |cx| session.read(cx).details[&address].is_some());
    click(cx, handle, "import");
    paste(cx, &original);
    click(cx, handle, "replace-data");
    frame(cx, handle, |w, cx| {
        assert!(session.read(cx).importing);
        assert_eq!(w.find("cancel-import").disabled(), Some(true));
        assert_eq!(w.find("replace-data").disabled(), Some(true));
        w.press("enter", cx);
        w.press("escape", cx);
    });
    frame(cx, handle, |w, cx| assert!(w.has_active_dialog(cx)));
    until(&rt, cx, |cx| session.read(cx).library.favorites.len() == 3);
    cx.update(|cx| {
        let s = session.read(cx);
        assert_eq!(cx.windows().len(), 1);
        assert!(s.details.is_empty());
        assert_eq!(s.dispatches, 0);
        assert_eq!(s.settings.server_browser.page_size, 25);
        assert_eq!(s.library.groups.len(), 2);
        assert_eq!(s.library.history[0].connection_count, 2);
        assert_eq!(s.locale, Locale::Zh);
    });
    assert!(rt.block_on(hub.has_key()).unwrap());
    assert_eq!(
        rt.block_on(hub_core::search_history_store::list_search_history(
            hub.pool()
        ))
        .unwrap()[0]
            .query,
        "local"
    );
}
