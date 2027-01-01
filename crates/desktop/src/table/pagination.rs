use crate::locale::Locale;
use gpui_kit::{
    App, Div, IntoElement, ParentElement, Styled, Window,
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

/// Keep the page buttons centered whether or not this view has a rows menu.
pub(crate) fn footer(
    page: usize,
    total: usize,
    l: Locale,
    rows: impl IntoElement,
    change: impl Fn(&usize, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Div {
    let state =
        PaginationState::new(page, total).on_change(move |page, w, cx| change(&page, w, cx));
    let page = state.current_page();
    let last = state.total_pages();
    let summary = match l {
        Locale::Zh => format!("第 {page}/{last} 页"),
        Locale::En => format!("Page {page} of {last}"),
    };
    let arrow = |id, icon: IconName, label: &'static str, target: Option<usize>| {
        let state = state.clone();
        Button::new(id)
            .ghost()
            .small()
            .size_7()
            .icon(icon)
            .tooltip(label)
            .accessibility_label(label)
            .disabled(target.is_none())
            .when_some(target, |b, n| {
                b.on_click(move |_, w, cx| state.request_page(n, w, cx))
            })
    };
    let mut items = state.items();
    if last == 1 {
        items.push(PaginationItem::Page(1));
    }
    let controls = Pagination::new("pagination", state.clone())
        .accessibility_label(l.tr("分页", "Pagination"))
        .flex()
        .items_center()
        .gap_1()
        .child(arrow(
            "first",
            IconName::ChevronsLeft,
            l.tr("首页", "First page"),
            state.previous_page().map(|_| 1),
        ))
        .child(arrow(
            "prev",
            IconName::ChevronLeft,
            l.tr("上一页", "Previous page"),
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
                    .accessibility_label(l.tr("更多页", "More pages"))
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
            l.tr("下一页", "Next page"),
            state.next_page(),
        ))
        .child(arrow(
            "last",
            IconName::ChevronsRight,
            l.tr("末页", "Last page"),
            state.next_page().map(|_| last),
        ));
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
        .child(controls)
        .child(h_flex().flex_1().min_w_0().justify_end().child(rows))
}
