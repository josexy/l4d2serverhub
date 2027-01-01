//! The editable field and its popup share focus. A regular Popover would
//! move focus out of the input and consume the Enter/Space text bindings.
use super::*;
use gpui_kit::{
    App, Bounds, MouseButton, Pixels, ScrollHandle, StatefulInteractiveElement, TestSupportExt,
    base::{ElementExt, Popup},
    component::{
        Selectable, ThemeStyled,
        button::ButtonVariants,
        input::{Escape, MoveDown, MoveUp},
        scroll::ScrollableElement,
    },
};
use std::{cell::Cell, rc::Rc};

pub(super) struct HistoryPopup {
    pub(super) focus: FocusHandle,
    pub(super) selected: Option<String>,
    pub(super) open: bool,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    scroll: ScrollHandle,
}

impl HistoryPopup {
    pub(super) fn new(cx: &App) -> Self {
        Self {
            focus: cx.focus_handle(),
            selected: None,
            open: false,
            bounds: Default::default(),
            scroll: ScrollHandle::new(),
        }
    }
}

impl Browser {
    pub(super) fn show_history(&mut self, cx: &mut Context<Self>) {
        if !self.history.open {
            self.history.open = true;
            self.history.scroll.set_offset(Default::default());
            cx.notify();
        }
    }

    pub(super) fn hide_history(&mut self, cx: &mut Context<Self>) {
        if self.history.open {
            self.history.open = false;
            self.history.selected = None;
            cx.notify();
        }
    }

    fn move_history(&mut self, down: bool, cx: &mut Context<Self>) {
        if self.search.read(cx).is_composing() {
            return;
        }
        self.show_history(cx);
        let entries = &self.session.read(cx).searches;
        if entries.is_empty() {
            return;
        }
        let current = entries
            .iter()
            .position(|row| Some(&row.id) == self.history.selected.as_ref());
        let last = entries.len() - 1;
        let ix = match (down, current) {
            (true, Some(ix)) if ix < last => ix + 1,
            (false, Some(ix)) if ix > 0 => ix - 1,
            (true, _) => 0,
            (false, _) => last,
        };
        self.history.selected = Some(entries[ix].id.clone());
        self.history.scroll.scroll_to_item(ix);
        cx.stop_propagation();
        cx.notify();
    }

    pub(super) fn accept_history(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self
            .session
            .read(cx)
            .searches
            .iter()
            .find(|entry| Some(&entry.id) == self.history.selected.as_ref())
        else {
            return false;
        };
        self.use_search(&entry.query.clone(), w, cx);
        true
    }

    fn use_search(&mut self, query: &str, w: &mut Window, cx: &mut Context<Self>) {
        self.hide_history(cx);
        self.params.filters.query = query.to_owned();
        self.search
            .update(cx, |s, cx| s.set_value(query.to_owned(), w, cx));
        self.changed(false, cx);
        self.remember_now(cx);
        cx.focus_view(&self.search, w);
    }

    pub(super) fn search_field(&self, window: &Window, cx: &mut Context<Self>) -> Popup {
        let label = self.locale.tr(Msg::SearchServers);
        let bounds = self.history.bounds.clone();
        let open = self.history.open;
        let input = div()
            .w_full()
            .capture_any_mouse_down(cx.listener(|this, ev: &gpui_kit::MouseDownEvent, _, cx| {
                if ev.button == MouseButton::Left {
                    this.show_history(cx);
                }
            }))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_history(true, cx)))
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_history(false, cx)))
            .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                if this.history.open && !this.search.read(cx).is_composing() {
                    this.hide_history(cx);
                    cx.stop_propagation();
                }
            }))
            .on_prepaint(move |current, w, _| {
                let previous = bounds.replace(current);
                if open && previous.size.width != current.size.width {
                    w.request_animation_frame();
                }
            })
            .child(
                Input::new(&self.search)
                    .id("search")
                    .h_9()
                    .aria_label(label)
                    .bg(cx.theme().muted.opacity(0.7))
                    .border_color(cx.theme().transparent)
                    .prefix(Icon::new(IconName::Search).text_color(cx.theme().muted_foreground))
                    .cleanable(true),
            );
        Popup::new("history-menu", input)
            .flex_1()
            .min_w_0()
            .track_focus(&self.history.focus)
            .offset(window.rem_size() * 0.25)
            .when(open, |popup| popup.content(self.history_picker(window, cx)))
    }

    fn history_picker(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let label = l.tr(Msg::RecentSearches);
        let entries = &self.session.read(cx).searches;
        let heading = if entries.is_empty() {
            l.tr(Msg::NoRecentSearches)
        } else {
            label
        };
        let heading = div()
            .id("recent-heading")
            .test_support()
            .role(gpui_kit::Role::Heading)
            .aria_label(heading)
            .px_2()
            .py_1()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(heading);
        let mut list = v_flex()
            .id("recent-items")
            .gap_1()
            .max_h((window.viewport_size().height * 0.45).min(window.rem_size() * 16.))
            .overflow_y_scroll()
            .track_scroll(&self.history.scroll);
        for record in entries {
            let value = record.query.clone();
            let id = record.id.clone();
            let selected = self.history.selected.as_ref() == Some(&id);
            let delete_value = value.clone();
            let delete_label = l.forget_search(&value);
            list = list.child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .child(
                        Button::new(format!("use-{id}"))
                            .ghost()
                            .selected(selected)
                            .aria_selected(selected)
                            .flex_1()
                            .min_w_0()
                            .accessibility_label(value.clone())
                            .tooltip(value.clone())
                            .child(
                                div()
                                    .w_full()
                                    .min_w_0()
                                    .text_left()
                                    .truncate()
                                    .child(value.clone()),
                            )
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.use_search(&value, w, cx);
                            })),
                    )
                    .child(
                        Button::new(format!("forget-{id}"))
                            .ghost()
                            .small()
                            .icon(IconName::Trash)
                            .accessibility_label(delete_label.clone())
                            .tooltip(delete_label)
                            .disabled(self.history_job.is_some())
                            .on_click(cx.listener(move |this, _, w, cx| {
                                cx.focus_view(&this.search, w);
                                this.history.selected = None;
                                if this.params.filters.query.trim() == delete_value {
                                    this.remember.take();
                                }
                                this.update_history(None, Some(id.clone()), cx);
                            })),
                    ),
            );
        }
        v_flex()
            .id("recent-searches")
            .test_support()
            .aria_label(label)
            .role(gpui_kit::Role::Group)
            .popover_style(cx)
            .p_1p5()
            .w(self
                .history
                .bounds
                .get()
                .size
                .width
                .max(window.rem_size() * 16.))
            .child(heading)
            .child(list.vertical_scrollbar(&self.history.scroll))
            .on_mouse_down_out(
                cx.listener(|this, event: &gpui_kit::MouseDownEvent, _, cx| {
                    if !this.history.bounds.get().contains(&event.position) {
                        this.hide_history(cx);
                    }
                }),
            )
            .on_key_down(cx.listener(|this, event: &gpui_kit::KeyDownEvent, w, cx| {
                if event.keystroke.key == "escape" {
                    this.hide_history(cx);
                    cx.focus_view(&this.search, w);
                    cx.stop_propagation();
                }
            }))
    }
}
