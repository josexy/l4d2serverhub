//! Fixed edge controls act on a stable row key, independently of the selected row.
use super::{Action, Delegate, Layout, RowAction, Rows, State};
use crate::{locale::Msg, session::Session, table::ServerRow, theme, ui};
use gpui_kit::{
    AnyElement, ClickEvent, Context, IntoElement, ParentElement, Styled,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Icon, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
    },
    prelude::FluentBuilder as _,
};

impl<D: Rows> Delegate<D> {
    fn row_button(button: Button, action: RowAction, id: &str, cx: &Context<State<D>>) -> Button {
        let id = id.to_owned();
        button.on_click(cx.listener(move |_, event: &ClickEvent, _, cx| {
            cx.stop_propagation();
            if event.click_count() <= 1 {
                cx.emit(Action::Row(action, id.clone()));
            }
        }))
    }

    fn star(&self, row: ServerRow<'_>, state: &Session, cx: &Context<State<D>>) -> Button {
        let l = self.source.locale();
        let starred = state.library.favorite(row.address).is_some();
        let disabled = state.importing || state.editing || state.starring.contains(row.address);
        let (icon, label) = if starred {
            (IconName::StarFill, l.tr(Msg::RemoveFavorite))
        } else {
            (IconName::Star, l.tr(Msg::ChooseFavoriteGroup))
        };
        let button = if self.columns.layout == Layout::Public {
            let color = if starred {
                theme::favorite(cx.theme())
            } else {
                cx.theme().muted_foreground
            };
            Button::new(format!("star-{}", row.id))
                .small()
                .icon(Icon::new(icon).text_color(color))
        } else {
            Button::new(format!("saved-star-{}", row.id))
                .xsmall()
                .size_6()
                .icon(icon)
                .when(starred && !disabled, |b| {
                    b.bg(cx.theme().secondary)
                        .text_color(cx.theme().secondary_foreground)
                })
        };
        Self::row_button(
            button
                .ghost()
                .disabled(disabled)
                .tooltip(label)
                .accessibility_label(format!("{label} {}", row.address)),
            RowAction::Star,
            row.id,
            cx,
        )
    }

    pub(super) fn leading(&self, row: ServerRow<'_>, cx: &Context<State<D>>) -> AnyElement {
        let cell = h_flex().size_full().justify_center();
        if let Some(chosen) = self.source.checked() {
            let id = row.id.to_owned();
            let label = self.source.locale().tr(Msg::Select);
            cell.child(
                Checkbox::new(format!("check-{id}"))
                    .checked(chosen.contains(&id))
                    .accessibility_label(format!("{label} {}", row.address))
                    .on_change(cx.listener(move |_, value, _, cx| {
                        cx.stop_propagation();
                        cx.emit(Action::Check(id.clone(), *value));
                    })),
            )
            .into_any_element()
        } else {
            cell.child(self.star(row, self.session.read(cx), cx))
                .into_any_element()
        }
    }

    pub(super) fn actions(&self, row: ServerRow<'_>, cx: &Context<State<D>>) -> AnyElement {
        let state = self.session.read(cx);
        let l = self.source.locale();
        let layout = self.columns.layout;
        let joining = state.joining.contains(row.address);
        let label = l.tr(Msg::Join);
        let join = Button::new(format!("{}join-{}", layout.prefix(), row.id))
            .disabled(joining || state.importing)
            .icon(IconName::ExternalLink)
            .accessibility_label(format!("{label} {}", row.address));
        let join = Self::row_button(join, RowAction::Join, row.id, cx);
        if layout == Layout::Public {
            return h_flex()
                .size_full()
                .justify_center()
                .child(
                    join.loading(joining)
                        .primary()
                        .outline()
                        .small()
                        .w_20()
                        .h_7()
                        .when(!joining, |b| {
                            b.bg(cx.theme().group_box)
                                .border_color(cx.theme().primary.opacity(0.2))
                        })
                        .label(label),
                )
                .into_any_element();
        }
        let saved_button = |id, icon, message, action| {
            let label = l.tr(message);
            let button = ui::icon_button(format!("saved-{id}-{}", row.id), icon, label)
                .ghost()
                .xsmall()
                .size_6()
                .disabled(state.importing || state.editing)
                .accessibility_label(format!("{label} {}", row.address));
            Self::row_button(button, action, row.id, cx)
        };
        let middle = if layout == Layout::Favorites {
            saved_button(
                "edit",
                IconName::SquarePen,
                Msg::EditFavoriteAction,
                RowAction::Edit,
            )
        } else {
            self.star(row, state, cx)
        };
        h_flex()
            .size_full()
            .justify_end()
            .gap_1()
            .child(join.xsmall().size_6().tooltip(label))
            .child(middle)
            .child(saved_button(
                "delete",
                IconName::Trash,
                Msg::DeleteAction,
                RowAction::Delete,
            ))
            .into_any_element()
    }
}
