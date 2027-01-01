//! Shared framing for Kit dialogs. The owning view keeps the draft and decides
//! when a submission has succeeded and the dialog can close.
use crate::locale::{Locale, Msg};
use gpui_kit::{
    App, Div, ParentElement, Rems, Styled, Window,
    base::TestTextExt,
    component::{
        Disableable, WindowExt,
        button::Button,
        dialog::{Dialog, DialogClose, DialogFooter, DialogId},
    },
    div,
    prelude::FluentBuilder as _,
};

pub(crate) fn open(
    window: &mut Window,
    cx: &mut App,
    title: &'static str,
    width: Option<Rems>,
    build: impl Fn(Dialog, &mut Window, &mut App) -> Dialog + 'static,
) -> DialogId {
    window.open_dialog(cx, move |dialog, window, cx| {
        let dialog = dialog.title(title).centered().when_some(width, |d, width| {
            d.width(width.to_pixels(window.rem_size()))
        });
        build(dialog, window, cx)
    })
}

/// Apply last while a write or validation is pending. Kit's keyboard switch
/// controls Escape only, so also suppress the host's default Enter action.
pub(crate) fn lock(dialog: Dialog) -> Dialog {
    dialog
        .keyboard(false)
        .close_button(false)
        .overlay_closable(false)
        .on_cancel(|_, _, _| false)
        .on_ok(|_, _, _| false)
}

pub(crate) fn footer(l: Locale, busy: bool, submit: Button) -> DialogFooter {
    let cancel = l.tr(Msg::Cancel);
    // Kit's DialogClose fills its parent. Keep it in a single button slot.
    let close =
        DialogClose::new().trigger(|b| b.label(cancel).accessibility_label(cancel).disabled(busy));
    DialogFooter::new()
        .child(div().w_20().h_8().child(close))
        .child(submit.when(busy, |b| b.disabled(true).loading(true)))
}

/// Kit scrolls the dialog body independently. Keep validation feedback visible
/// above the actions even if the last field is below the fold.
pub(crate) fn form_footer(
    id: &'static str,
    error: Option<&'static str>,
    actions: DialogFooter,
    cx: &App,
) -> Div {
    super::form::stack()
        .when_some(error, |v, message| {
            v.child(super::inline_error(id, message, cx).test_text(message))
        })
        .child(actions)
}
