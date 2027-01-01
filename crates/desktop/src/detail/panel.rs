//! A window-owned Kit sheet with a reversible entrance and exit. The styled
//! sheet in Kit 1.2 only animates its last 100 px and unmounts on close.
use super::*;
use gpui_kit::{
    FocusHandle, Role, WeakFocusHandle,
    base::{
        Root, RootPlugin, Sheet, TextSelection,
        motion::{Presence, Transition},
    },
};

pub(crate) fn init_panel(cx: &mut App) {
    Root::register_plugin(cx, |_, cx| Panel {
        detail: None,
        focus: cx.focus_handle(),
        previous: None,
    });
}

struct Panel {
    detail: Option<Entity<Detail>>,
    focus: FocusHandle,
    previous: Option<WeakFocusHandle>,
}

impl RootPlugin for Panel {
    fn has_open_layers(&self, _: &App) -> bool {
        self.detail.is_some()
    }
}

fn layer(w: &Window, cx: &App) -> Entity<Panel> {
    Root::read(w, cx)
        .plugin()
        .expect("detail panel registered at startup")
}

pub(crate) fn panel_visible(w: &Window, cx: &App) -> bool {
    layer(w, cx).read(cx).detail.is_some()
}

pub(super) fn show(detail: Entity<Detail>, w: &mut Window, cx: &mut App) {
    layer(w, cx).update(cx, |panel, cx| {
        if let Some(old) = panel.detail.replace(detail) {
            old.update(cx, |old, _| old.stop());
        } else {
            panel.previous = w.focused(cx).map(|f| f.downgrade());
        }
        TextSelection::clear(w, cx);
        w.focus(&panel.focus, cx);
        cx.notify();
    });
}

impl Panel {
    fn dismiss(&mut self, cx: &mut Context<Self>) {
        // Stop the network request and retry timer immediately, even while the
        // last visible contents are still sliding out.
        if let Some(detail) = &self.detail {
            detail.update(cx, |view, _| view.stop());
            cx.notify();
        }
    }

    fn unmount(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.detail.take();
        let previous = self.previous.take();
        let focus = self.focus.clone();
        w.defer(cx, move |w, cx| {
            if panel_visible(w, cx) || w.has_active_dialog(cx) {
                return;
            }
            if w.focused(cx).is_some() && !focus.contains_focused(w, cx) {
                return;
            }
            TextSelection::clear(w, cx);
            if let Some(handle) = previous
                .and_then(|h| h.upgrade())
                .filter(|h| h.is_rendered(w))
            {
                w.focus(&handle, cx);
            } else {
                w.blur(cx);
            }
        });
    }
}

impl Render for Panel {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(detail) = self.detail.clone() else {
            return div().into_any_element();
        };
        let active = detail.read(cx).active;
        let motion = cx.theme().motion_tokens();
        let duration = if active {
            motion.duration_normal
        } else {
            motion.duration_fast
        };
        let sample = Presence::new("detail-panel", active)
            .transition(Transition::new(duration).ease(|t| t * t * (3. - 2. * t)))
            .sample(w, cx);
        if !sample.should_render() {
            self.unmount(w, cx);
            return div().into_any_element();
        }
        let top = cx.theme().sheet.margin_top;
        let width = panel_width(w);
        let scale = w.scale_factor();
        let offset = (width * (sample.progress - 1.) * scale).round() / scale;
        let view = detail.read(cx);
        let close = view.session.read(cx).locale.tr(Msg::CloseDetail);
        let name = view.window_title().to_owned();
        let header = detail.update(cx, |detail, cx| detail.title(cx));
        let surface = v_flex()
            .id("sheet-content")
            .test_support()
            .role(Role::Dialog)
            .aria_label(name)
            .a11y_synthetic_children(|builder| builder.parent_node().set_modal())
            .absolute()
            .top_0()
            .bottom_0()
            .right(offset)
            .w(width)
            .occlude()
            .bg(cx.theme().group_box)
            .border_l_1()
            .border_color(cx.theme().border)
            .shadow_md()
            .child(
                h_flex()
                    .w_full()
                    .flex_shrink_0()
                    .pl_4()
                    .pr_3()
                    .py_2()
                    .child(header)
                    .child(
                        Button::new("close")
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .accessibility_label(close)
                            .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                    ),
            )
            .child(div().relative().flex_1().min_h_0().child(detail))
            .when(!active, |v| v.child(div().absolute().inset_0().occlude()));
        // Keep the list and title bar in their normal layout. Only this
        // overlay and the position of its fixed-width surface change.
        Sheet::new(cx)
            .focus_handle(self.focus.clone())
            .top(top)
            .h((w.viewport_size().height - top).max(px(0.)))
            .overflow_hidden()
            .overlay(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(cx.theme().overlay.opacity(sample.progress)),
            )
            .surface(surface)
            .on_close(cx.listener(|this, _, _, cx| this.dismiss(cx)))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        sandbox,
        shell::Shell,
        test_support::{frame, until, view},
    };
    use gpui_kit::{TestAppContext, test::TestWindowExt};

    #[gpui_kit::test]
    async fn reversing_the_panel_keeps_the_selected_row_and_restores_focus(
        cx: &mut TestAppContext,
    ) {
        let (rt, handle, browser, session) = view(cx, crate::browser::Browser::new).await;
        cx.update(|cx| cx.set_reduce_motion(false));
        until(&rt, cx, |cx| {
            browser.read(cx).loaded_page(124, cx).is_some()
        });
        let address = "127.0.0.1:27016";
        let mut original = None;
        frame(cx, handle, |w, cx| {
            let row = format!("row-{address}");
            original = Some((w.find("table").bounds(), w.find(row.clone()).bounds()));
            w.click(row, cx);
        });
        let draw = |cx: &mut TestAppContext, ms| {
            cx.executor().advance_clock(Duration::from_millis(ms));
            cx.run_until_parked();
            cx.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                w.render_frame(cx);
                let row = w.find(format!("row-{address}"));
                assert_eq!(Some((w.find("table").bounds(), row.bounds())), original);
                assert_eq!(row.selected(), Some(true));
                w.try_find("sheet-content")
                    .map_or(px(0.), |s| w.viewport_size().width - s.bounds().left())
            })
            .unwrap()
        };
        assert_eq!(draw(cx, 0), px(0.));
        let mid = draw(cx, 80);
        assert!(mid > px(0.) && mid < px(400.));
        let first = cx
            .update_window(handle, |_, w, cx| {
                layer(w, cx).read(cx).detail.clone().unwrap()
            })
            .unwrap();
        cx.update_window(handle, |_, w, cx| w.press("escape", cx))
            .unwrap();
        assert_eq!(draw(cx, 0), mid);
        cx.update(|cx| {
            let view = first.read(cx);
            assert!(!view.active && view.timer.is_none() && view.query.is_none());
        });
        let closing = draw(cx, 20);
        assert!(closing > px(0.) && closing < mid);
        cx.update_window(handle, |_, w, cx| {
            open(&session, target(sandbox::sample(3)), false, w, cx);
        })
        .unwrap();
        assert_eq!(draw(cx, 0), closing);
        let full = draw(cx, 200);
        assert!(full > mid);
        cx.update_window(handle, |_, w, cx| {
            let current = layer(w, cx).read(cx).detail.clone().unwrap();
            assert_eq!(current.read(cx).target.address, sandbox::sample(3).address);
            w.within("sheet-content").click("close", cx);
        })
        .unwrap();
        assert_eq!(draw(cx, 0), full);
        let halfway = draw(cx, 60);
        assert!(halfway > px(0.) && halfway < full);
        assert_eq!(draw(cx, 100), px(0.));
        frame(cx, handle, |w, cx| {
            assert!(!panel_visible(w, cx));
            assert_eq!(w.find("table").focused(), Some(true));
        });
    }

    #[gpui_kit::test]
    async fn busy_roster_stays_scrollable_while_actions_remain_fixed(cx: &mut TestAppContext) {
        let (rt, handle, _, session) = view(cx, Shell::new).await;
        let detail = cx
            .update_window(handle, |_, w, cx| {
                open(&session, target(sandbox::sample(1)), false, w, cx);
                layer(w, cx).read(cx).detail.clone().unwrap()
            })
            .unwrap();
        until(&rt, cx, |cx| detail.read(cx).data.is_some());
        cx.update(|cx| {
            detail.update(cx, |detail, cx| {
                let data = detail.data.as_mut().unwrap();
                data.snapshot.players = 255;
                data.snapshot.max_players = 255;
                data.players.clear();
                cx.notify();
            });
            cx.set_reduce_motion(false);
        });
        let mut ticks = Vec::new();
        for _ in 0..15 {
            cx.executor().advance_clock(Duration::from_millis(8));
            cx.update_window(handle, |_, w, cx| {
                w.simulate_next_frame(cx);
                let start = std::time::Instant::now();
                w.draw(cx).clear(cx);
                ticks.push(start.elapsed());
            })
            .unwrap();
        }
        ticks.sort();
        println!(
            "255 players median={:.1?}, max={:.1?}",
            ticks[ticks.len() / 2],
            ticks.last().unwrap()
        );
        let mut fixed = None;
        frame(cx, handle, |w, cx| {
            fixed = Some((w.find("detail-join").bounds(), w.find("waiting").bounds()));
            assert!(w.try_find("player-0").is_some());
            assert!(w.try_find("player-254").is_none());
            detail.read(cx).scroll.scroll_to_reveal_item(255);
        });
        frame(cx, handle, |w, _| {
            assert_eq!(
                fixed,
                Some((w.find("detail-join").bounds(), w.find("waiting").bounds()))
            );
            assert!(w.try_find("player-0").is_none());
            assert!(w.try_find("player-254").is_some());
        });
        cx.update(|cx| {
            detail.update(cx, |d, cx| {
                d.data.as_mut().unwrap().snapshot.players = 2;
                cx.notify();
            })
        });
        frame(cx, handle, |w, _| {
            assert!(w.try_find("player-254").is_none());
            assert!(w.try_find("player-1").is_some());
        });
    }
}
