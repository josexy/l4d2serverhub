//! Run on its own with --release and --test-threads=1 to measure process memory.
//! Kit drives real views on its test platform. Timings exclude OS window creation and GPU presentation.
use super::*;
use crate::models::{Favorite, ServerListSource};
use gpui_kit::{InputEvent, ScrollDelta, ScrollEvent, point, px};
use hub_core::import_export::{export_data, import_data};
use std::time::{Duration, Instant};
use windows_sys::Win32::System::{
    ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX},
    Threading::GetCurrentProcess,
};

fn memory(label: &str) {
    let mut counters = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    // SAFETY: the kernel writes a bounded structure for the current test process only.
    let ok =
        unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut counters).cast(), size) };
    assert_ne!(ok, 0);
    let mib = |bytes: usize| bytes as f64 / 1_048_576.;
    println!(
        "{label} working={:.1}MiB peak={:.1}MiB private={:.1}MiB",
        mib(counters.WorkingSetSize),
        mib(counters.PeakWorkingSetSize),
        mib(counters.PrivateUsage),
    );
}

#[gpui_kit::test]
async fn release_workload(cx: &mut TestAppContext) {
    let (n, frames, saved, cycles) = if cfg!(debug_assertions) {
        (256, 24, 55, 2)
    } else {
        (10_000, 160, 1_000, 24)
    };
    let start = Instant::now();
    let (rt, w, shell, session) = view_with_data(cx, None, n, Shell::new).await;
    let browser = cx.update(|cx| shell.read(cx).browser.clone());
    let loaded = |cx: &App| browser.read(cx).loaded_page(n, cx).is_some();
    until(&rt, cx, loaded);
    let (top, bottom) = cx.update(|cx| browser.read(cx).loaded_page(n, cx).unwrap());
    frame(cx, w, |window, _| {
        assert!(window.try_find(format!("row-{top}")).is_some());
        assert!(window.try_find(format!("row-{bottom}")).is_none());
    });
    println!("initial rows={n} first_page={:.1?}", start.elapsed());
    memory("initial");

    // Sample both edges of a real show/dismiss cycle. The ordinary test helper
    // skips ahead 280 ms and forces a refresh, hiding motion and cache misses.
    let reduced = cx.update(|cx| cx.reduce_motion());
    cx.update(|cx| cx.set_reduce_motion(false));
    for opening in [true, false] {
        cx.update_window(w, |_, window, cx| {
            if opening {
                detail::open(
                    &session,
                    detail::target(sandbox::sample(1)),
                    false,
                    window,
                    cx,
                );
            } else {
                window.press("escape", cx);
            }
        })
        .unwrap();
        let mut durations = Vec::new();
        let mut visible = Vec::new();
        for step in 0..=28 {
            if step > 0 {
                cx.executor().advance_clock(Duration::from_millis(8));
                rt.block_on(tokio::task::yield_now());
                cx.run_until_parked();
            }
            cx.update_window(w, |_, window, cx| {
                window.simulate_next_frame(cx);
                let start = Instant::now();
                window.draw(cx).clear(cx);
                durations.push(start.elapsed());
                let width = window.try_find("sheet-content").map_or(px(0.), |sheet| {
                    window.viewport_size().width - sheet.bounds().left()
                });
                visible.push(width.as_f32().round() as i32);
            })
            .unwrap();
        }
        let first = durations[0];
        durations.sort();
        println!(
            "sheet {} first={:.1?} median={:.1?} p95={:.1?} max={:.1?} width={visible:?}",
            if opening { "open" } else { "close" },
            first,
            durations[durations.len() / 2],
            durations[durations.len() * 95 / 100],
            durations.last().unwrap()
        );
        let full = *visible.iter().max().unwrap();
        assert!(full > 0);
        assert_eq!(visible[0], if opening { 0 } else { full });
        assert_eq!(*visible.last().unwrap(), if opening { full } else { 0 });
        assert!(visible.windows(2).all(|pair| {
            let delta = if opening {
                pair[1] - pair[0]
            } else {
                pair[0] - pair[1]
            };
            (0..full / 4).contains(&delta)
        }));
    }
    cx.update(|cx| cx.set_reduce_motion(reduced));

    // TestWindowExt::scroll redraws for targeting and pointer movement as well.
    // Position the pointer once, then time only one wheel event and one redraw.
    let position = cx
        .update_window(w, |_, window, cx| {
            window.hover("table", cx);
            window.find("table").bounds().center()
        })
        .unwrap();
    let mut samples = Vec::with_capacity(frames);
    let mut reached_bottom = false;
    for ix in 0..frames {
        let begin = Instant::now();
        cx.update_window(w, |_, window, cx| {
            let dy = if (ix / 12) % 2 == 0 { -180. } else { 180. };
            window.dispatch_event(
                ScrollEvent {
                    position,
                    delta: ScrollDelta::Pixels(point(px(0.), px(dy))),
                    modifiers: window.modifiers(),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            samples.push(begin.elapsed());
            if !reached_bottom {
                reached_bottom = window.try_find(format!("row-{bottom}")).is_some();
            }
        })
        .unwrap();
        cx.executor().advance_clock(Duration::from_millis(17));
        cx.run_until_parked();
    }
    assert!(reached_bottom, "the wheel must expose the last row");
    samples.sort();
    println!(
        "wheel frames={frames} median={:.1?} p95={:.1?}",
        samples[frames / 2],
        samples[frames * 95 / 100]
    );

    let hub = cx.update(|cx| session.read(cx).hub.clone());
    rt.block_on(async {
        let mut data = export_data(hub.pool()).await.unwrap();
        let now = chrono::Utc::now();
        for ix in (0..n).filter(|ix| ix % 18 != 11).take(saved) {
            data.favorites.push(Favorite {
                id: format!("fixture-{ix}"),
                address: sandbox::sample(ix).address,
                server_id: None,
                group_id: "default".into(),
                #[expect(deprecated, reason = "Required field in JSON v1 fixtures")]
                custom_name: None,
                notes: String::new(),
                tags: vec![],
                created_at: now,
                updated_at: now,
                last_connected_at: None,
                last_snapshot: None,
            });
        }
        import_data(hub.pool(), data).await.unwrap();
    });
    cx.update(|cx| session.update(cx, |s, cx| s.reload(w, cx)));
    until(&rt, cx, |cx| {
        session.read(cx).library.favorites.len() == saved
    });
    navigate(cx, w, "favorites");
    let start = Instant::now();
    click(cx, w, "refresh-saved");
    until(&rt, cx, |cx| {
        let s = session.read(cx);
        s.reload.is_none()
            && s.library
                .favorites
                .iter()
                .all(|f| f.last_snapshot.is_some())
    });
    println!(
        "offline refresh rows={saved} elapsed={:.1?}",
        start.elapsed()
    );
    navigate(cx, w, "servers");

    // Hold the same catalog and library through the warm-up and both samples.
    let open_close = |cx: &mut TestAppContext, ix| {
        let row = sandbox::sample(ix);
        let address = row.address.clone();
        cx.update_window(w, |_, window, cx| {
            detail::open(&session, detail::target(row), true, window, cx);
        })
        .unwrap();
        until(&rt, cx, |cx| session.read(cx).details[&address].is_some());
        let detail = cx.update(|cx| session.read(cx).details[&address].unwrap());
        frame(cx, detail, |window, _| window.remove_window());
        until(&rt, cx, |cx| session.read(cx).details.is_empty());
    };
    let switch = |cx: &mut TestAppContext, first: bool| {
        for source in [ServerListSource::Steam, ServerListSource::ThirdParty] {
            let key = (first && source == ServerListSource::Steam).then(|| "0123".repeat(8));
            let settings = rt
                .block_on(hub.update_settings(|s| s.server_list_source = source, key))
                .unwrap();
            cx.update(|cx| session.update(cx, |s, cx| s.sync_settings(settings, false, false, cx)));
            until(&rt, cx, loaded);
        }
    };
    switch(cx, true);
    open_close(cx, 0);
    frame(cx, w, |_, _| {});
    let idle = rt.metrics().num_alive_tasks();
    memory("warm");
    for round in 1..=2 {
        let start = Instant::now();
        for ix in 0..cycles {
            open_close(cx, ix);
            if ix % 4 == 0 {
                switch(cx, false);
            }
        }
        cx.executor().advance_clock(Duration::from_secs(21));
        frame(cx, w, |_, _| {});
        until(&rt, cx, |_| rt.metrics().num_alive_tasks() <= idle);
        cx.update(|cx| {
            let s = session.read(cx);
            assert_eq!(cx.windows().len(), 1);
            assert!(s.details.is_empty() && s.joining.is_empty() && s.reload.is_none());
            assert_eq!(s.dispatches, 0);
        });
        println!(
            "round={round} details={cycles} switches={} elapsed={:.1?} tasks={}/{}",
            cycles.div_ceil(4) * 2,
            start.elapsed(),
            rt.metrics().num_alive_tasks(),
            idle
        );
        memory("after");
    }
}
