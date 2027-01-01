use gpui_kit::{
    App, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement, Rems, Role,
    SharedString, StatefulInteractiveElement, Styled, TestSupportExt,
    assets::IconName,
    component::{ActiveTheme, Icon, h_flex, v_flex},
    div, rems,
};

pub(crate) fn page() -> Div {
    v_flex().flex_1().min_w_0().min_h_0().h_full().gap_2p5()
}

/// Append page actions after the flexible space following the title and summary.
pub(crate) fn page_header(title: &'static str, summary: Option<String>, cx: &App) -> Div {
    h_flex()
        .flex_shrink_0()
        .min_h_8()
        .gap_2p5()
        .child(
            div()
                .truncate()
                .text_lg()
                .font_weight(FontWeight::BOLD)
                .child(title),
        )
        .children(summary.map(|text| meta(text, cx)))
        .child(div().flex_1())
}

fn meta(text: String, cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .flex_shrink_0()
        .justify_center()
        .h(rems(1.625))
        .px_2()
        .rounded(t.radius)
        .bg(t.group_box)
        .border_1()
        .border_color(t.border)
        .text_color(t.muted_foreground)
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .child(text)
}

pub(crate) fn panel(cx: &App) -> Div {
    let t = cx.theme();
    v_flex()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .bg(t.group_box)
        .border_1()
        .border_color(t.border)
        .rounded(t.radius_lg)
}

pub(crate) fn inset(cx: &App) -> Div {
    let t = cx.theme();
    v_flex()
        .rounded(t.radius * 1.25)
        .border_1()
        .border_color(t.border)
}

/// Append the value as a child so links and selectable text keep their behavior.
pub(crate) fn property_row(label: &'static str, width: Rems, cx: &App) -> Div {
    h_flex().child(
        div()
            .w(width)
            .flex_shrink_0()
            .text_color(cx.theme().muted_foreground)
            .child(label),
    )
}

pub(crate) fn inline_error(
    id: impl Into<ElementId>,
    message: impl Into<SharedString>,
    cx: &App,
) -> impl IntoElement + Styled {
    let message = message.into();
    div()
        .id(id)
        .test_support()
        .role(Role::Alert)
        .aria_label(message.clone())
        .text_color(cx.theme().danger)
        .child(message)
}

pub(crate) fn section_header(
    title: &'static str,
    help: &'static str,
    icon: Option<IconName>,
    cx: &App,
) -> Div {
    let text = v_flex()
        .min_w_0()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(rems(1.5))
                .child(title),
        )
        .child(
            div()
                .text_sm()
                .line_height(rems(1.25))
                .text_color(cx.theme().muted_foreground)
                .child(help),
        );
    match icon {
        Some(icon) => h_flex().gap_3().child(section_icon(icon, cx)).child(text),
        None => text,
    }
}

pub(crate) fn section_icon(icon: IconName, cx: &App) -> Div {
    let t = cx.theme();
    h_flex()
        .size(rems(2.875))
        .flex_shrink_0()
        .justify_center()
        .rounded(t.radius_lg)
        .border_1()
        .border_color(t.primary.opacity(0.15))
        .bg(t.sidebar_accent)
        .text_color(t.primary)
        .child(Icon::new(icon).size_5())
}
