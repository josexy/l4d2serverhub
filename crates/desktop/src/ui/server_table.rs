//! The Kit delegate, column sizing and row interactions shared by all server lists.
//! Each page owns its source and handles commands using stable row keys.
mod actions;
mod cells;
mod columns;

pub(crate) use cells::{badge, text_cell};
pub(crate) use columns::Layout;
use columns::{Columns, Slot};

use crate::{
    locale::{Locale, Msg},
    session::Session,
    table::{Field, ServerRow, Sort},
};
use gpui_kit::{
    App, AppContext, ClickEvent, Context, Div, Entity, EventEmitter, InteractiveElement,
    IntoElement, ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Window,
    assets::IconName,
    base::ElementExt,
    component::{
        ActiveTheme, Disableable, Icon, SelectionKey, Sizable,
        button::{Button, ButtonVariants},
        checkbox::Checkbox,
        h_flex,
        table::{Column, DataTable, TableDelegate, TableEvent, TableState},
    },
    div,
    prelude::FluentBuilder as _,
};
use std::collections::HashSet;

gpui_kit::actions!(hub, [Inspect]);

/// Access the displayed page without copying snapshots or storing a second row order.
pub(crate) trait Rows: 'static {
    fn layout(&self) -> Layout;
    fn len(&self) -> usize;
    fn record(&self, ix: usize) -> ServerRow<'_>;
    fn locale(&self) -> Locale;
    fn sort(&self) -> Sort;
    fn checked(&self) -> Option<&HashSet<String>> {
        None
    }
    fn refreshing(&self, _address: &str) -> bool {
        false
    }
}

/// How much of the table needs updating after a change to the source.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Update {
    Unchanged,
    Repaint,
    Reorder,
    Reset,
}

#[derive(Clone, Copy)]
pub(crate) enum RowAction {
    Open,
    Join,
    Star,
    Edit,
    Delete,
}

pub(crate) enum Action {
    Row(RowAction, String),
    Sort(Field),
    Check(String, bool),
    All(bool),
}

type State<D> = TableState<Delegate<D>>;
impl<D: Rows> EventEmitter<Action> for State<D> {}

/// Retain one table and its cached rendering boundary for the lifetime of its page.
pub(crate) struct ServerTable<D: Rows> {
    state: Entity<State<D>>,
    view: Entity<TableView<D>>,
    _widths: Subscription,
}

impl<D: Rows> ServerTable<D> {
    pub(crate) fn new(source: D, session: &Entity<Session>, w: &mut Window, cx: &mut App) -> Self {
        let state = cx.new(|cx| {
            let delegate = Delegate {
                columns: Columns::new(source.layout()),
                source,
                session: session.clone(),
                _session: cx.observe(session, |_, _, cx| cx.notify()),
            };
            TableState::new(delegate, w, cx)
                .col_movable(false)
                .col_selectable(false)
                .loop_selection(false)
        });
        let widths = cx.subscribe(&state, |table, ev: &TableEvent, cx| {
            if let TableEvent::ColumnWidthsChanged(widths) = ev {
                table.update(cx, |t, _| t.delegate_mut().columns.keep_widths(widths));
            }
        });
        let view = cx.new(|_| TableView {
            state: state.clone(),
            #[cfg(test)]
            renders: 0,
        });
        Self {
            state,
            view,
            _widths: widths,
        }
    }

    pub(crate) fn state(&self) -> &Entity<State<D>> {
        &self.state
    }

    pub(crate) fn source<'a>(&self, cx: &'a App) -> &'a D {
        self.state.read(cx).delegate().source()
    }

    /// Refresh row keys only when the order can change. A new page also scrolls to the top.
    pub(crate) fn update(&self, cx: &mut App, change: impl FnOnce(&mut D) -> Update) {
        self.state.update(cx, |table, cx| {
            match change(&mut table.delegate_mut().source) {
                Update::Unchanged => {}
                Update::Repaint => cx.notify(),
                Update::Reorder => table.refresh(cx),
                Update::Reset => {
                    table.refresh(cx);
                    table.scroll_to_row(0, cx);
                }
            }
        });
    }

    pub(crate) fn element(&self) -> Div {
        div().size_full().child(
            self.view
                .clone()
                .cached(gpui_kit::StyleRefinement::default().size_full()),
        )
    }

    #[cfg(test)]
    pub(crate) fn renders(&self, cx: &App) -> usize {
        self.view.read(cx).renders
    }
}

// Keep the virtualized table in its own render boundary so sheet animations,
// search carets and notifications can reuse its last frame.
struct TableView<D: Rows> {
    state: Entity<State<D>>,
    #[cfg(test)]
    renders: usize,
}

impl<D: Rows> Render for TableView<D> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.renders += 1;
        }
        let state = &self.state;
        let delegate = state.read(cx).delegate();
        let label = delegate.columns.layout.caption(delegate.source.locale());
        let rem = cx.theme().font_size;
        let table = DataTable::new(state)
            .bordered(false)
            .fixed_cols_border(false)
            .with_size(rem * 3.)
            .header_row_height(rem * 2.5)
            .accessibility_label(label);
        let state = state.clone();
        div()
            .size_full()
            .on_action(cx.listener(|this, _: &Inspect, _, cx| {
                this.state.update(cx, |table, cx| {
                    let source = table.delegate().source();
                    if let Some(ix) = table.selected_row().filter(|&ix| ix < source.len()) {
                        cx.emit(Action::Row(
                            RowAction::Open,
                            source.record(ix).id.to_owned(),
                        ));
                    }
                });
            }))
            .child(table)
            .on_prepaint(move |bounds, window, cx| {
                state.update(cx, |state, cx| {
                    if state.delegate_mut().columns.fit(bounds.size.width, rem) {
                        state.refresh(cx);
                        // Prepaint is too late to relayout the current frame.
                        window.request_animation_frame();
                    }
                });
            })
    }
}

pub(crate) struct Delegate<D> {
    source: D,
    columns: Columns,
    session: Entity<Session>,
    _session: Subscription,
}

impl<D> Delegate<D> {
    pub(crate) fn source(&self) -> &D {
        &self.source
    }

    #[cfg(test)]
    pub(crate) fn source_mut(&mut self) -> &mut D {
        &mut self.source
    }
}

pub(crate) fn sort_button(id: String, label: &'static str, icon: IconName, cx: &App) -> Button {
    let t = cx.theme();
    Button::new(id)
        .ghost()
        .small()
        .compact()
        .px_0()
        .accessibility_label(label)
        .text_color(if icon == IconName::ArrowUpDown {
            t.muted_foreground
        } else {
            t.primary
        })
        .child(div().text_xs().child(label))
        .child(
            Icon::new(icon)
                .xsmall()
                .when(icon == IconName::ArrowUpDown, |i| i.opacity(0.6)),
        )
}

impl<D: Rows> TableDelegate for Delegate<D> {
    fn columns_count(&self, _: &App) -> usize {
        self.columns.layout.count()
    }

    fn rows_count(&self, _: &App) -> usize {
        self.source.len()
    }

    fn column(&self, ix: usize, cx: &App) -> Column {
        self.columns
            .column(ix, self.source.locale(), cx.theme().font_size)
    }

    fn fill_column(&self, ix: usize, _: &App) -> bool {
        self.columns.fills(ix)
    }

    fn row_key(&self, ix: usize, _: &App) -> Option<SelectionKey> {
        Some(SharedString::from(self.source.record(ix).id.to_owned()).into())
    }

    fn row_label(&self, ix: usize, _: &App) -> Option<SharedString> {
        let row = self.source.record(ix);
        let label = match row.custom_name {
            Some(alias) => format!("{} · {alias} · {}", row.name, row.address),
            None => format!("{} · {}", row.name, row.address),
        };
        Some(label.into())
    }

    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<State<D>>,
    ) -> impl IntoElement {
        let layout = self.columns.layout;
        let slot = layout.slot(ix);
        let l = self.source.locale();
        let label = layout.label(slot, l);
        let centered = || h_flex().w_full().justify_center().text_xs();
        match slot {
            Slot::Leading if let Some(chosen) = self.source.checked() => {
                let total = self.source.len();
                let count = chosen.len();
                let title = l.tr(Msg::SelectPage);
                centered()
                    .child(
                        Checkbox::new("select-page")
                            .accessibility_label(title)
                            .tooltip(title)
                            .checked(count > 0 && count == total)
                            .indeterminate(count > 0 && count < total)
                            .disabled(total == 0)
                            .on_change(cx.listener(|_, value, _, cx| {
                                cx.stop_propagation();
                                cx.emit(Action::All(*value));
                            })),
                    )
                    .into_any_element()
            }
            Slot::Leading | Slot::Actions => centered().child(label).into_any_element(),
            // Kit starts descending. These headers sort ascending first.
            Slot::Data(field) => sort_button(
                format!("{}sort-{}", layout.prefix(), layout.key(slot)),
                label,
                self.source.sort().icon(field),
                cx,
            )
            .when(slot.numeric(), |b| b.ml_auto())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(Action::Sort(field));
            }))
            .into_any_element(),
        }
    }

    fn render_tr(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<State<D>>,
    ) -> Stateful<Div> {
        let id = self.source.record(ix).id.to_owned();
        let prefix = if self.columns.layout == Layout::Public {
            "row"
        } else {
            "saved"
        };
        let checked = self.source.checked().is_some_and(|set| set.contains(&id));
        div()
            .id(format!("{prefix}-{id}"))
            .text_sm()
            .when(checked, |r| r.bg(cx.theme().table_active))
            .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                if click.click_count() == 1 {
                    cx.emit(Action::Row(RowAction::Open, id.clone()))
                }
            }))
    }

    fn render_td(
        &mut self,
        ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<State<D>>,
    ) -> impl IntoElement {
        let row = self.source.record(ix);
        let l = self.source.locale();
        let layout = self.columns.layout;
        let slot = layout.slot(col_ix);
        let content = match slot {
            Slot::Leading => self.leading(row, cx),
            Slot::Actions => self.actions(row, cx),
            Slot::Data(field) => cells::cell(
                field,
                row,
                field == Field::Name && self.source.refreshing(row.address),
                layout,
                l,
                cx,
            ),
        };
        h_flex()
            .size_full()
            .when(slot.numeric(), |v| v.justify_end())
            .child(content)
    }
}
