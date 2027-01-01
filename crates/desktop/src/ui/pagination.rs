use crate::{
    locale::{Locale, Msg},
    models::ServerBrowserSettings,
};
use gpui_kit::{
    AnyElement, App, ElementId, IntoElement, ParentElement, RenderOnce, Styled, Window,
    assets::IconName,
    base::{Pagination, PaginationItem, PaginationState},
    component::{
        ActiveTheme, Disableable, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        menu::{DropdownMenu, PopupMenuItem},
    },
    div,
    prelude::FluentBuilder,
};
use std::rc::Rc;

/// Show the allowed page sizes and let the owner decide how to reload its list.
pub(crate) fn page_size_menu(
    id: impl Into<ElementId>,
    current: usize,
    l: Locale,
    on_change: impl Fn(&usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let on_change = Rc::new(on_change);
    Button::new(id)
        .label(l.page_size(current))
        .min_w_20()
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            for size in ServerBrowserSettings::PAGE_SIZES {
                let on_change = on_change.clone();
                menu = menu.item(
                    PopupMenuItem::new(l.page_size(size))
                        .checked(size == current)
                        .on_click(move |_, w, cx| on_change(&size, w, cx)),
                );
            }
            menu
        })
}

/// A controlled page navigator with optional trailing actions.
#[derive(IntoElement)]
pub(crate) struct PaginationBar {
    id: ElementId,
    state: PaginationState,
    locale: Locale,
    actions: Option<AnyElement>,
}

impl PaginationBar {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        page: usize,
        total_pages: usize,
        locale: Locale,
        on_change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state: PaginationState::new(page, total_pages)
                .on_change(move |page, w, cx| on_change(&page, w, cx)),
            locale,
            actions: None,
        }
    }

    pub(crate) fn actions(mut self, actions: impl IntoElement) -> Self {
        self.actions = Some(actions.into_any_element());
        self
    }
}

impl RenderOnce for PaginationBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let summary = self
            .locale
            .page(self.state.current_page(), self.state.total_pages());
        // Equal flexible sides keep the page buttons centered with or without actions.
        h_flex()
            .flex_shrink_0()
            .h(gpui_kit::rems(3.5))
            .px_4()
            .border_t_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(summary),
            )
            .child(controls(self.id, self.state, self.locale))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .justify_end()
                    .children(self.actions),
            )
    }
}

fn controls(id: ElementId, state: PaginationState, l: Locale) -> Pagination {
    let page = state.current_page();
    let last = state.total_pages();
    let arrow = |id, icon: IconName, label: &'static str, target: Option<usize>| {
        let state = state.clone();
        super::icon_button(id, icon, label)
            .ghost()
            .small()
            .size_7()
            .disabled(target.is_none())
            .when_some(target, |b, n| {
                b.on_click(move |_, w, cx| state.request_page(n, w, cx))
            })
    };
    let mut items = state.items();
    if last == 1 {
        items.push(PaginationItem::Page(1));
    }
    Pagination::new(id, state.clone())
        .accessibility_label(l.tr(Msg::Pagination))
        .flex()
        .items_center()
        .gap_1()
        .child(arrow(
            "first",
            IconName::ChevronsLeft,
            l.tr(Msg::FirstPage),
            state.previous_page().map(|_| 1),
        ))
        .child(arrow(
            "prev",
            IconName::ChevronLeft,
            l.tr(Msg::PreviousPage),
            state.previous_page(),
        ))
        .children(items.into_iter().map(|item| {
            let state = state.clone();
            match item {
                PaginationItem::Page(n) => Button::new(("page", n))
                    .small()
                    .h_7()
                    .min_w_7()
                    .px_1()
                    .label(n.to_string())
                    .aria_selected(n == page)
                    .map(|b| {
                        if n == page {
                            b.primary()
                        } else {
                            b.ghost()
                                .on_click(move |_, w, cx| state.request_page(n, w, cx))
                        }
                    })
                    .into_any_element(),
                PaginationItem::Ellipsis(range) => Button::new(("more-pages", range.start))
                    .small()
                    .ghost()
                    .size_7()
                    .icon(IconName::Ellipsis)
                    .accessibility_label(l.tr(Msg::MorePages))
                    .dropdown_menu(move |mut menu, _, _| {
                        // As in Kit, bound the menu to the nearest 100 hidden pages.
                        let skip = if range.end <= page {
                            range.len().saturating_sub(100)
                        } else {
                            0
                        };
                        for n in range.clone().skip(skip).take(100) {
                            let state = state.clone();
                            menu = menu.item(
                                PopupMenuItem::new(n.to_string())
                                    .on_click(move |_, w, cx| state.request_page(n, w, cx)),
                            );
                        }
                        menu
                    })
                    .into_any_element(),
            }
        }))
        .child(arrow(
            "next",
            IconName::ChevronRight,
            l.tr(Msg::NextPage),
            state.next_page(),
        ))
        .child(arrow(
            "last",
            IconName::ChevronsRight,
            l.tr(Msg::LastPage),
            state.next_page().map(|_| last),
        ))
}
