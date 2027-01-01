//! Layout and native Kit controls shared by dialogs and preferences.
use gpui_kit::{
    App, Div, Entity, FontWeight, IntoElement, ParentElement, Styled, Window,
    component::{
        ActiveTheme, h_flex,
        input::{Input, InputState, Textarea, TextareaState},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};

pub(crate) fn stack() -> Div {
    v_flex().gap_3().text_sm()
}

pub(crate) fn field(label: &'static str) -> Div {
    v_flex().gap_1p5().child(label)
}

pub(crate) fn input(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    cx: &App,
) -> Input {
    Input::new(state)
        .id(id)
        .aria_label(label)
        .bg(cx.theme().group_box)
}

pub(crate) fn textarea(label: &'static str, state: &Entity<TextareaState>, cx: &App) -> Textarea {
    Textarea::new(state)
        .aria_label(label)
        .bg(cx.theme().group_box)
}

/// Keep the field's error border and the corresponding alert in sync.
pub(crate) fn validated_input(
    id: &'static str,
    label: &'static str,
    state: &Entity<InputState>,
    error: Option<&'static str>,
    cx: &App,
    configure: impl FnOnce(Input) -> Input,
) -> Div {
    let input = configure(input(id, label, state, cx));
    control()
        .gap_1()
        .child(input.when(error.is_some(), |v| v.border_color(cx.theme().danger)))
        .when_some(error, |v, message| {
            v.child(super::inline_error(format!("{id}-error"), message, cx).text_xs())
        })
}

/// Keep inputs and pickers aligned even when their labels stack above them.
pub(super) fn control() -> Div {
    v_flex().w(rems(14.)).max_w_full()
}

const LABEL_WIDTH: f32 = 16.5;
const GUTTER: f32 = 1.25;

/// Label, description and control rows share a breakpoint and action offset.
#[derive(Clone, Copy)]
pub(crate) struct Layout {
    stacked: bool,
}

impl Layout {
    pub(crate) fn new(window: &Window) -> Self {
        Self {
            stacked: window.viewport_size().width < window.rem_size() * 48.,
        }
    }

    pub(crate) fn row(
        self,
        label: &'static str,
        description: &'static str,
        control: impl IntoElement,
        cx: &App,
    ) -> Div {
        let labels = v_flex()
            .min_w_0()
            .when(!self.stacked, |v| v.w(rems(LABEL_WIDTH)).flex_shrink_0())
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(rems(1.3125))
                    .child(label),
            )
            .child(
                div()
                    .text_size(rems(0.8125))
                    .line_height(rems(1.125))
                    .text_color(cx.theme().muted_foreground)
                    .child(description),
            );
        let row = if self.stacked {
            v_flex().gap_2()
        } else {
            h_flex().items_start().gap(rems(GUTTER))
        };
        row.flex_shrink_0().child(labels).child(control)
    }

    pub(crate) fn actions(self) -> Div {
        h_flex()
            .flex_wrap()
            .gap_2()
            .when(!self.stacked, |v| v.ml(rems(LABEL_WIDTH + GUTTER)))
    }
}
