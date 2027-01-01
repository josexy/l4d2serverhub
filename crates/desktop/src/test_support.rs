//! Drive the same Kit window and entities as the application, with in-memory services.
use crate::session::Session;
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Context, Entity, Render, TestAppContext, Window,
    WindowBounds, WindowOptions, px, size,
};
use std::time::{Duration, Instant};
use tokio::runtime::Runtime;

pub(crate) async fn view<V: Render>(
    cx: &mut TestAppContext,
    build: impl FnOnce(Entity<Session>, &mut Window, &mut Context<V>) -> V + 'static,
) -> (Runtime, AnyWindowHandle, Entity<V>, Entity<Session>) {
    view_with_data(cx, None, 124, build).await
}

pub(crate) async fn view_with_data<V: Render>(
    cx: &mut TestAppContext,
    directory: Option<std::path::PathBuf>,
    row_count: usize,
    build: impl FnOnce(Entity<Session>, &mut Window, &mut Context<V>) -> V + 'static,
) -> (Runtime, AnyWindowHandle, Entity<V>, Entity<Session>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let loaded = runtime
        .block_on(crate::load_session(true, directory, row_count, false))
        .unwrap();
    cx.update(crate::init);
    let session = cx.update(|cx| Session::attach(loaded, cx));
    let state = session.clone();
    let (window, view) = cx
        .update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(1280.), px(800.)),
                    ))),
                    ..Default::default()
                },
                cx,
                move |window, cx| cx.new(|cx| build(state, window, cx)),
            )
        })
        .await
        .unwrap();
    (runtime, window, view, session)
}

// Advance GPUI and Tokio on the same thread. Only the current-thread runtime may
// wake GPUI's deterministic test scheduler when SQLite has delivered a result.
#[track_caller]
pub(crate) fn until(
    runtime: &Runtime,
    cx: &mut TestAppContext,
    mut check: impl FnMut(&App) -> bool,
) {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if cx.update(|cx| check(cx)) {
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "Tokio operation did not finish"
        );
        runtime.block_on(async { tokio::time::sleep(Duration::from_millis(1)).await });
    }
}

pub(crate) fn frame(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    action: impl FnOnce(&mut Window, &mut App),
) {
    use gpui_kit::test::TestWindowExt;
    cx.run_until_parked();
    cx.executor().advance_clock(Duration::from_millis(280));
    cx.run_until_parked();
    cx.update_window(handle, |_, w, cx| {
        w.render_frame(cx);
        action(w, cx);
    })
    .unwrap();
}

pub(crate) fn click(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: impl Into<gpui_kit::ElementId>,
) {
    use gpui_kit::test::TestWindowExt;
    frame(cx, handle, |w, cx| w.click(id, cx));
}

pub(crate) fn fill(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str, text: &str) {
    use gpui_kit::test::TestWindowExt;
    frame(cx, handle, |w, cx| {
        w.click(id, cx);
        w.press(
            if cfg!(target_os = "macos") {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            cx,
        );
        w.input(text, cx);
    });
}

pub(crate) fn choose(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    id: &'static str,
    key: &str,
) {
    use gpui_kit::test::TestWindowExt;
    click(cx, handle, id);
    frame(cx, handle, |w, cx| {
        for key in key.split_whitespace() {
            w.press(key, cx);
        }
        w.press("enter", cx);
    });
    cx.run_until_parked();
}

pub(crate) fn scroll_down(cx: &mut TestAppContext, handle: AnyWindowHandle, id: &'static str) {
    use gpui_kit::test::TestWindowExt;
    frame(cx, handle, |w, cx| {
        w.scroll(
            id,
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(-1400.))),
            cx,
        )
    });
}
