use gpui_kit::{
    App, ElementId, Entity, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, Styled, TestSupportExt, Window,
    assets::IconName,
    base::Link,
    component::{
        ActiveTheme, Icon, Sizable,
        button::Button,
        h_flex,
        input::{Input, InputState},
    },
    div,
    prelude::FluentBuilder as _,
};

/// Keep an icon command named for both pointer and screen reader users.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
) -> Button {
    let label = label.into();
    Button::new(id)
        .icon(icon)
        .accessibility_label(label.clone())
        .tooltip(label)
}

/// Hide only the visible label when the toolbar runs out of space.
pub(crate) fn toolbar_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: &'static str,
    compact: bool,
) -> Button {
    icon_button(id, icon, label)
        .small()
        .when(!compact, |b| b.label(label))
}

/// A clearable search field whose editing state and focus belong to the page.
#[derive(IntoElement)]
pub(crate) struct SearchInput {
    input: Input,
    compact: bool,
}

impl SearchInput {
    pub(crate) fn new(
        id: impl Into<ElementId>,
        state: &Entity<InputState>,
        label: impl Into<SharedString>,
    ) -> Self {
        Self {
            input: Input::new(state).id(id).aria_label(label).cleanable(true),
            compact: false,
        }
    }

    pub(crate) fn compact(mut self) -> Self {
        self.compact = true;
        self
    }
}

impl RenderOnce for SearchInput {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = cx.theme();
        self.input
            .when(!self.compact, |input| input.h_9())
            .bg(t.muted.opacity(0.7))
            .border_color(t.transparent)
            .prefix(
                Icon::new(IconName::Search)
                    .when(self.compact, |icon| icon.small())
                    .text_color(t.muted_foreground),
            )
    }
}

/// A keyboard-accessible link to a fixed application URL.
#[derive(IntoElement)]
pub(crate) struct ExternalLink {
    id: ElementId,
    url: &'static str,
    label: &'static str,
    show_url: bool,
}

impl ExternalLink {
    pub(crate) fn new(id: impl Into<ElementId>, url: &'static str, label: &'static str) -> Self {
        Self {
            id: id.into(),
            url,
            label,
            show_url: false,
        }
    }

    /// Display the URL with a leading icon and keep the descriptive accessible name.
    pub(crate) fn show_url(mut self) -> Self {
        self.show_url = true;
        self
    }
}

impl RenderOnce for ExternalLink {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let text = if self.show_url { self.url } else { self.label };
        let icon = || Icon::new(IconName::ExternalLink).size_3p5();
        Link::new(self.id.clone())
            .href(self.url)
            .open_with(|url, _, _, cx| cx.open_url(url))
            .accessibility_label(self.label)
            .text_color(cx.theme().link)
            .cursor_pointer()
            .child(
                h_flex()
                    .id(self.id)
                    .test_support()
                    .min_w_0()
                    .gap_1p5()
                    .when(self.show_url, |v| v.text_sm().child(icon()))
                    .hover(|v| v.underline())
                    .child(div().min_w_0().truncate().child(text))
                    .when(!self.show_url, |v| v.child(icon())),
            )
    }
}
