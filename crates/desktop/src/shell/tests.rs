#[cfg(windows)]
mod workload;

use super::*;
use crate::{
    detail,
    locale::tray_labels,
    models::{LanguagePreference, ServerDetailsDisplayMode},
    sandbox,
    test_support::{choose, click, fill, frame, until, view, view_with_data},
};
use gpui_kit::{Focusable, TestAppContext, component::WindowExt as _, test::TestWindowExt};
use hub_core::{database, history_store};

fn navigate(cx: &mut TestAppContext, w: gpui_kit::AnyWindowHandle, id: &'static str) {
    click(cx, w, id);
}

#[gpui_kit::test]
async fn public_shortcuts_work_on_startup_and_return_from_settings(cx: &mut TestAppContext) {
    let (rt, w, shell, _) = view(cx, Shell::new).await;
    let browser = cx.update(|cx| shell.read(cx).browser.clone());
    for returning in [false, true] {
        if returning {
            navigate(cx, w, "settings");
            navigate(cx, w, "servers");
        }
        until(&rt, cx, |cx| {
            browser.read(cx).loaded_page(124, cx).is_some()
        });
        frame(cx, w, |window, cx| {
            assert!(browser.focus_handle(cx).is_focused(window));
            window.press("f5", cx);
            assert_eq!(window.find("refresh").disabled(), Some(true));
        });
        until(&rt, cx, |cx| {
            browser.read(cx).loaded_page(124, cx).is_some()
        });
        frame(cx, w, |window, cx| {
            window.press(
                if cfg!(target_os = "macos") {
                    "cmd-f"
                } else {
                    "ctrl-f"
                },
                cx,
            );
            assert_eq!(window.find("search").focused(), Some(true));
            window.render_frame(cx);
            assert_eq!(window.find("search").focused(), Some(true));
        });
    }
}

#[gpui_kit::test]
async fn background_cleanup_never_takes_focus_from_server_search(cx: &mut TestAppContext) {
    use crate::models::FavoriteInput;
    let (rt, w, _, session) = view(cx, Shell::new).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(async {
        // One reachable server and one confirmed miss qualify for deletion review.
        for ix in [1, 200] {
            let row = sandbox::sample(ix);
            history_store::add_history(hub.pool(), &row).await.unwrap();
            hub_core::favorites_store::add_favorite(
                hub.pool(),
                FavoriteInput {
                    address: row.address,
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
    cx.update(|cx| session.update(cx, |s, cx| s.reload(w, cx)));
    until(&rt, cx, |cx| session.read(cx).library.favorites.len() == 2);
    for page in ["favorites", "history"] {
        navigate(cx, w, page);
        click(cx, w, "clear-errors");
        // Switch before the current-thread runtime delivers the query.
        navigate(cx, w, "servers");
        fill(cx, w, "search", page);
        until(&rt, cx, |cx| {
            let library = &session.read(cx).library;
            if page == "favorites" {
                library.group_counts("default").errors == 1
            } else {
                library.history_counts.errors == 1
            }
        });
        frame(cx, w, |window, cx| {
            assert!(!window.has_active_dialog(cx));
            assert_eq!(window.find("search").focused(), Some(true));
            window.press("enter", cx);
            let state = session.read(cx);
            assert!(!state.editing);
            assert_eq!(state.library.history.len(), 2);
            assert_eq!(state.library.favorites.len(), 2);
        });
    }
}

#[gpui_kit::test]
async fn initial_search_focus_survives_loading_and_does_not_escape_a_dialog(
    cx: &mut TestAppContext,
) {
    let (rt, w, shell, _) = view(cx, Shell::new).await;
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    frame(cx, w, |window, cx| window.press(find, cx));
    until(&rt, cx, |cx| {
        shell
            .read(cx)
            .browser
            .read(cx)
            .loaded_page(124, cx)
            .is_some()
    });
    frame(cx, w, |window, _| {
        assert_eq!(window.find("search").focused(), Some(true))
    });
    click(cx, w, "rules");
    frame(cx, w, |window, cx| {
        window.press(find, cx);
        window.press("f5", cx);
        assert!(window.has_active_dialog(cx));
        assert_ne!(window.find("search").focused(), Some(true));
        assert_ne!(window.find("refresh").disabled(), Some(true));
        window.press("escape", cx);
    });
}

#[gpui_kit::test]
async fn server_rows_and_navigation_stay_aligned_after_resize(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};
    let (rt, w, shell, _) = view(cx, Shell::new).await;
    let browser = cx.update(|cx| shell.read(cx).browser.clone());
    until(&rt, cx, |cx| {
        browser.read(cx).loaded_page(124, cx).is_some()
    });
    let (address, _) = cx.update(|cx| browser.read(cx).loaded_page(124, cx).unwrap());
    for (width, height, scale, font) in [
        (1400., 850., 1., 16.),
        (1280., 800., 1.25, 18.),
        (720., 520., 1.5, 16.),
    ] {
        cx.simulate_window_resize(w, size(px(width), px(height)));
        cx.simulate_window_scale_factor_change(w, scale);
        cx.update(|cx| Theme::update(cx, |theme| theme.font_size = px(font)));
        frame(cx, w, |window, _| {
            let nav = window.find("servers");
            assert_eq!(nav.selected(), Some(true));
            assert!(nav.bounds().right() < window.find("search").bounds().left());
            assert!(window.find("theme").bounds().bottom() <= window.viewport_size().height);
            let table = window.find("table").bounds();
            let refresh = window.find("refresh").bounds();
            assert!(refresh.right() <= table.right() && refresh.bottom() < table.top());
            let star = window.find(format!("star-{address}")).bounds();
            for id in ["name", "address", "join"] {
                let item = window.find(format!("{id}-{address}")).bounds();
                // Even and odd physical heights can differ by half a pixel at the center.
                let offset = (item.center().y - star.center().y).as_f32() * scale;
                assert!(offset.abs() < 0.51, "{id} at {width} / {scale}: {offset}");
                assert!(item.right() <= table.right());
            }
        });
    }
    navigate(cx, w, "favorites");
    open_saved_search(cx, w);
    frame(cx, w, |window, _| {
        assert_eq!(window.find("favorites").selected(), Some(true));
        assert!(window.find("saved-search").bounds().size.width > px(100.));
        assert!(
            window.find("last").bounds().right() < window.find("saved-page-size").bounds().left()
        );
    });
}

fn open_saved_search(cx: &mut TestAppContext, w: gpui_kit::AnyWindowHandle) {
    frame(cx, w, |window, cx| {
        assert!(window.try_find("saved-search").is_none());
        assert!(window.try_find("select-page").is_none());
        assert!(window.try_find("saved-page-size").is_none());
        window.press(
            if cfg!(target_os = "macos") {
                "cmd-f"
            } else {
                "ctrl-f"
            },
            cx,
        );
    });
}

fn sandbox_directory() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join(".l4d2-sandbox"), []).unwrap();
    dir
}

#[gpui_kit::test]
async fn corrupt_startup_data_shows_an_exit_and_keeps_the_original_bytes(cx: &mut TestAppContext) {
    let dir = sandbox_directory();
    let path = dir.path().join(hub_core::DATABASE_FILE_NAME);
    let damaged = b"not a database";
    std::fs::write(&path, damaged).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let error = runtime
        .block_on(crate::load_session(
            true,
            Some(dir.path().to_owned()),
            0,
            true,
        ))
        .err()
        .expect("corrupt data must fail startup");
    cx.update(crate::init);
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    sender.send(crate::platform::Command::Activate).unwrap();
    let (handle, _) = cx
        .update(|cx| {
            let options = crate::window::main_options(cx);
            gpui_kit::open_window(options, cx, move |w, cx| {
                cx.new(|cx| crate::window::Failure::new(error, receiver, w, cx))
            })
        })
        .await
        .unwrap();
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(cx.active_window().unwrap().window_id(), handle.window_id()));
    click(cx, handle, "quit");
    until(&runtime, cx, |cx| cx.windows().is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), damaged);
    assert!(!dir.path().join("logs").exists());
    assert!(
        !dir.path()
            .join(hub_core::database::BACKUP_FILE_NAME)
            .exists()
    );
}

#[gpui_kit::test]
async fn failure_window_responds_to_reactivation_and_quit(cx: &mut TestAppContext) {
    use crate::{platform::Command, window::Failure};
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    cx.update(crate::init);
    let (handle, _) = cx
        .update(|cx| {
            gpui_kit::open_window(crate::window::main_options(cx), cx, move |w, cx| {
                cx.new(|cx| Failure::new(hub_core::errors::AppError::DataInUse, receiver, w, cx))
            })
        })
        .await
        .unwrap();
    let mut visual = gpui_kit::VisualTestContext::from_window(handle, cx);
    for _ in 0..2 {
        visual.deactivate_window();
        cx.update(|cx| assert!(cx.active_window().is_none()));
        sender.send(Command::Activate).unwrap();
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(cx.active_window().unwrap().window_id(), handle.window_id()));
    }
    sender.send(Command::Quit).unwrap();
    cx.run_until_parked();
    assert!(cx.windows().is_empty());
    assert!(sender.is_closed());
}

#[gpui_kit::test]
async fn about_values_align_and_scroll_in_short_windows(cx: &mut TestAppContext) {
    use gpui_kit::{px, size};
    let (_rt, w, _, _) = view(cx, Shell::new).await;
    navigate(cx, w, "about");
    let mut top = px(0.);
    cx.simulate_window_resize(w, size(px(720.), px(260.)));
    frame(cx, w, |window, _| {
        let version = window.find("about-version").bounds();
        let link = window.find("repository").bounds();
        assert_eq!(version.left(), link.left());
        top = link.top();
    });
    crate::test_support::scroll_down(cx, w, "about-version");
    frame(cx, w, |window, _| {
        let link = window.find("repository").bounds();
        assert!(link.top() < top);
        assert!(link.bottom() <= window.viewport_size().height);
    });
}

#[gpui_kit::test]
async fn page_size_changes_are_local_to_each_list(cx: &mut TestAppContext) {
    let (rt, w, shell, session) = view(cx, Shell::new).await;
    let browser = cx.update(|cx| shell.read(cx).browser.clone());
    let l = cx.update(|cx| session.read(cx).locale);
    let loaded = |cx: &App| browser.read(cx).loaded_page(124, cx).is_some();
    until(&rt, cx, loaded);
    click(cx, w, "last");
    until(&rt, cx, loaded);
    frame(cx, w, |window, _| {
        assert_eq!(window.find(("page", 3usize)).selected(), Some(true));
    });
    click(cx, w, "page-size");
    frame(cx, w, |window, cx| {
        let menu = window.within("popup-menu");
        assert_eq!(menu.find_by_label(&l.page_size(50)).checked(), Some(true));
        window.press("up", cx);
        window.press("enter", cx);
    });
    until(&rt, cx, loaded);
    frame(cx, w, |window, _| {
        assert_eq!(window.find(("page", 1usize)).selected(), Some(true));
        assert!(window.find(("page", 5usize)).visible());
    });

    navigate(cx, w, "favorites");
    open_saved_search(cx, w);
    click(cx, w, "saved-page-size");
    frame(cx, w, |window, cx| {
        let mut menu = window.within("popup-menu");
        assert_eq!(menu.find_by_label(&l.page_size(50)).checked(), Some(true));
        let option = menu.find_by_label(&l.page_size(100));
        menu.click(option.path().last().unwrap().clone(), cx);
    });
    for (page, id, size) in [
        ("history", "saved-page-size", 50),
        ("favorites", "saved-page-size", 100),
        ("servers", "page-size", 25),
    ] {
        navigate(cx, w, page);
        if page == "history" {
            open_saved_search(cx, w);
        }
        frame(cx, w, |window, _| {
            assert_eq!(window.find(id).label(), Some(l.page_size(size).as_str()));
        });
    }
}

#[gpui_kit::test]
async fn page_navigation_retains_each_search_and_unsaved_settings(cx: &mut TestAppContext) {
    let (rt, w, shell, session) = view(cx, Shell::new).await;
    fill(cx, w, "search", "战役");
    navigate(cx, w, "favorites");
    open_saved_search(cx, w);
    fill(cx, w, "saved-search", "好友服");
    navigate(cx, w, "history");
    open_saved_search(cx, w);
    fill(cx, w, "saved-search", "27015");
    navigate(cx, w, "settings");
    choose(cx, w, "display-mode", "down");
    navigate(cx, w, "about");
    frame(cx, w, |window, cx| {
        assert_eq!(shell.read(cx).page, Page::About);
        assert!(window.try_find("repository").is_some());
    });
    click(cx, w, "repository");
    assert_eq!(
        cx.opened_url().as_deref(),
        Some("https://github.com/josexy/l4d2serverhub")
    );
    for (page, id, expected) in [
        ("servers", "search", "战役"),
        ("favorites", "saved-search", "好友服"),
        ("history", "saved-search", "27015"),
    ] {
        navigate(cx, w, page);
        frame(cx, w, |window, _| {
            assert_eq!(window.find(id).value(), Some(expected))
        });
    }
    for expected in [ThemePreference::System, ThemePreference::Light] {
        click(cx, w, "theme");
        until(&rt, cx, |cx| !session.read(cx).saving);
        cx.update(|cx| assert_eq!(session.read(cx).settings.theme, expected));
    }
    navigate(cx, w, "settings");
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    let saved = rt.block_on(hub.settings()).unwrap();
    assert_eq!(
        saved.server_details_display_mode,
        ServerDetailsDisplayMode::Window
    );
    assert_eq!(saved.server_browser.filters.query, "战役");
    assert_eq!(saved.theme, ThemePreference::Light);
}

#[gpui_kit::test]
async fn tray_receives_the_effective_theme_once_per_change(cx: &mut TestAppContext) {
    use std::{cell::RefCell, rc::Rc};

    let (rt, w, shell, session) = view(cx, Shell::new).await;
    let modes = Rc::new(RefCell::new(Vec::new()));
    let events = modes.clone();
    let _observer = cx.update(|cx| {
        shell.update(cx, |_, cx| {
            crate::platform::observe_menu_theme(cx, move |dark| events.borrow_mut().push(dark))
        })
    });
    assert_eq!(&*modes.borrow(), &[true]);
    // Default dark -> system -> explicit light -> explicit dark. The test
    // platform's appearance may match either explicit preference.
    for _ in 0..3 {
        click(cx, w, "theme");
        until(&rt, cx, |cx| !session.read(cx).saving);
        cx.update(|cx| assert_eq!(modes.borrow().last().copied(), Some(cx.theme().is_dark())));
    }
    navigate(cx, w, "settings");
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    assert_eq!(&*modes.borrow(), &[true, false, true]);
}

#[gpui_kit::test]
async fn theme_language_and_copy_follow_the_main_window_without_reopening_details(
    cx: &mut TestAppContext,
) {
    let (rt, w, _, session) = view(cx, Shell::new).await;
    let row = sandbox::sample(0);
    let address = row.address.clone();
    frame(cx, w, |window, cx| {
        detail::open(&session, detail::target(row), true, window, cx)
    });
    until(&rt, cx, |cx| session.read(cx).details[&address].is_some());
    let inspector = cx.update(|cx| session.read(cx).details[&address].unwrap());
    navigate(cx, w, "settings");
    for (language, mode, copy, tray) in [
        (
            LanguagePreference::En,
            ThemeMode::Dark,
            "Copy address",
            "Open Main Window",
        ),
        (
            LanguagePreference::ZhCn,
            ThemeMode::Light,
            "复制地址",
            "打开主界面",
        ),
    ] {
        choose(cx, w, "language", "down");
        if mode == ThemeMode::Light {
            choose(cx, w, "appearance", "up");
        }
        click(cx, w, "save-settings");
        until(&rt, cx, |cx| !session.read(cx).saving);
        frame(cx, inspector, |window, cx| {
            let s = session.read(cx);
            assert_eq!(s.settings.language, language);
            assert_eq!(
                s.details[&address].unwrap().window_id(),
                inspector.window_id()
            );
            assert_eq!(cx.theme().mode, mode);
            let theme = cx.theme();
            assert_eq!(theme.primary, theme.button_primary);
            assert_eq!(theme.primary, theme.ring);
            assert_eq!(theme.table, theme.group_box);
            assert_ne!(theme.background, theme.table);
            assert_ne!(theme.sidebar, theme.sidebar_accent);
            assert_eq!(tray_labels(s.locale).open_main, tray);
            assert_eq!(window.find("copy-address").label(), Some(copy));
            window.click("copy-address", cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some(address.as_str())
            );
        });
    }
}

#[gpui_kit::test]
async fn saved_preferences_and_cleared_history_survive_file_restart(cx: &mut TestAppContext) {
    let dir = sandbox_directory();
    let (rt, w, _, session) = view_with_data(cx, Some(dir.path().to_owned()), 32, Shell::new).await;
    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(history_store::add_history(hub.pool(), &sandbox::sample(3)))
        .unwrap();
    cx.update(|cx| session.update(cx, |s, cx| s.reload(w, cx)));
    until(&rt, cx, |cx| session.read(cx).library.history.len() == 1);
    navigate(cx, w, "history");
    click(cx, w, "clear-history");
    click(cx, w, "save-entry");
    until(&rt, cx, |cx| session.read(cx).library.history.is_empty());
    navigate(cx, w, "settings");
    choose(cx, w, "language", "down");
    click(cx, w, "save-settings");
    until(&rt, cx, |cx| !session.read(cx).saving);
    cx.update_window(w, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    rt.block_on(async {
        hub.pool().close().await;
        let db = database::open(dir.path()).await.unwrap();
        assert!(history_store::list_history(&db).await.unwrap().is_empty());
        assert_eq!(
            hub_core::settings_store::get_settings(&db)
                .await
                .unwrap()
                .language,
            LanguagePreference::En
        );
        db.close().await;
    });
}
