use super::*;
use gpui_kit::{
    ClickEvent, Div, EventEmitter, Pixels, SharedString, Stateful, StatefulInteractiveElement,
    component::{
        SelectionKey,
        checkbox::Checkbox,
        table::{Column, TableDelegate},
    },
};

use ColumnId::*;

const FAVORITE_COLUMNS: &[ColumnId] = &[Select, Name, Address, Map, Players, Ping, Tags, Actions];
const HISTORY_COLUMNS: &[ColumnId] = &[
    Select, Name, Address, Map, Players, Ping, Tags, Connected, Actions,
];

impl ColumnId {
    fn label(self, l: Locale) -> &'static str {
        match self {
            Select => "",
            Name => l.tr(Msg::Server),
            Address => l.tr(Msg::Address),
            Map => l.tr(Msg::Map),
            Players => l.tr(Msg::Players),
            Ping => l.tr(Msg::Ping),
            Tags => l.tr(Msg::Tags),
            Connected => l.tr(Msg::Connected),
            Count => l.tr(Msg::JoinCount),
            Actions => "",
        }
    }
    fn width(self, list: SavedList) -> f32 {
        let width = match self {
            Select => 36.,
            Name if list == SavedList::History => 220.,
            Name => 180.,
            Address => 158.,
            Map => 120.,
            Players => 76.,
            Ping | Tags | Count => 80.,
            Connected => 152.,
            Actions => 96.,
        };
        width / 16.
    }
}

#[derive(Clone)]
pub(super) enum Action {
    Open(String),
    Join(String),
    Edit(String),
    Delete(String),
    Star(String),
    Check(String, bool),
    All(bool),
    Sort(ColumnId),
}
impl EventEmitter<Action> for TableState<Grid> {}

pub(super) struct Grid {
    pub rows: Vec<Row>,
    pub filtered: bool,
    pub chosen: HashSet<String>,
    pub pending: HashSet<String>,
    pub widths: Vec<Pixels>,
    column_unit: Pixels,
    pub sort: Sort<ColumnId>,
    pub locale: Locale,
    pub list: SavedList,
    pub session: Entity<Session>,
}

impl Grid {
    pub fn new(session: Entity<Session>, locale: Locale, list: SavedList) -> Self {
        Self {
            rows: vec![],
            filtered: false,
            chosen: HashSet::new(),
            pending: HashSet::new(),
            widths: vec![],
            column_unit: Pixels::default(),
            locale,
            list,
            session,
            sort: Sort::default(),
        }
    }
    fn columns(&self) -> &'static [ColumnId] {
        if self.list == SavedList::Favorites {
            FAVORITE_COLUMNS
        } else {
            HISTORY_COLUMNS
        }
    }
    pub(super) fn empty(&self, cx: &App) -> Div {
        let l = self.locale;
        let (icon, title, help) = if self.filtered {
            (
                IconName::Search,
                l.tr(Msg::NoMatches),
                l.tr(Msg::TryAnotherSearch),
            )
        } else if self.list == SavedList::History {
            (
                IconName::RotateCcwClock,
                l.tr(Msg::NoHistory),
                l.tr(Msg::HistoryHelp),
            )
        } else if self.session.read(cx).library.favorites.is_empty() {
            (
                IconName::Star,
                l.tr(Msg::NoFavorites),
                l.tr(Msg::FavoritesHelp),
            )
        } else {
            (
                IconName::Star,
                l.tr(Msg::EmptyGroup),
                l.tr(Msg::EmptyGroupHelp),
            )
        };
        let t = cx.theme();
        h_flex()
            .size_full()
            .justify_center()
            .p_4()
            .gap_3p5()
            .child(theme::section_icon(icon, cx))
            .child(
                v_flex()
                    .min_w_0()
                    .gap_1p5()
                    .child(
                        div()
                            .text_size(rems(0.9375))
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(div().text_sm().text_color(t.muted_foreground).child(help)),
            )
    }
    fn actions(&self, row: &Row, cx: &mut Context<TableState<Self>>) -> impl IntoElement {
        let l = self.locale;
        let state = self.session.read(cx);
        let favorite = self.list == SavedList::Favorites;
        let starred = state.library.favorite(&row.target.address).is_some();
        let busy = state.importing || state.editing;
        let buttons = [
            (
                "join",
                IconName::ExternalLink,
                l.tr(Msg::Join),
                Action::Join(row.id.clone()),
                state.joining.contains(&row.target.address) || state.importing,
            ),
            if favorite {
                (
                    "edit",
                    IconName::SquarePen,
                    l.tr(Msg::EditFavoriteAction),
                    Action::Edit(row.id.clone()),
                    busy,
                )
            } else {
                (
                    "star",
                    if starred {
                        IconName::StarFill
                    } else {
                        IconName::Star
                    },
                    if starred {
                        l.tr(Msg::RemoveFavorite)
                    } else {
                        l.tr(Msg::ChooseFavoriteGroup)
                    },
                    Action::Star(row.id.clone()),
                    busy || state.starring.contains(&row.target.address),
                )
            },
            (
                "delete",
                IconName::Trash,
                l.tr(Msg::DeleteAction),
                Action::Delete(row.id.clone()),
                busy,
            ),
        ];
        h_flex()
            .size_full()
            .justify_end()
            .gap_1()
            .children(buttons.map(|(id, icon, label, action, disabled)| {
                Button::new(format!("saved-{id}-{}", row.id))
                    .when(id != "join", |b| b.ghost())
                    .xsmall()
                    .size_6()
                    .icon(icon)
                    .when(id == "star" && starred && !disabled, |b| {
                        b.bg(cx.theme().secondary)
                            .text_color(cx.theme().secondary_foreground)
                    })
                    .disabled(disabled)
                    .tooltip(label)
                    .accessibility_label(format!("{label} {}", row.target.address))
                    .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        if e.click_count() <= 1 {
                            cx.emit(action.clone());
                        }
                    }))
            }))
    }
}

impl table::ResponsiveTable for Grid {
    fn caption(&self) -> &'static str {
        if self.list == SavedList::Favorites {
            self.locale.tr(Msg::Favorites)
        } else {
            self.locale.tr(Msg::History)
        }
    }

    fn fit_columns(&mut self, width: Pixels, rem: Pixels) -> bool {
        let total: f32 = self.columns().iter().map(|col| col.width(self.list)).sum();
        let unit = (width / total).max(rem);
        if !self.widths.is_empty() || self.column_unit == unit {
            return false;
        }
        self.column_unit = unit;
        true
    }
}

impl TableDelegate for Grid {
    fn columns_count(&self, _: &App) -> usize {
        self.columns().len()
    }
    fn rows_count(&self, _: &App) -> usize {
        self.rows.len()
    }
    fn column(&self, ix: usize, cx: &App) -> Column {
        let col = self.columns()[ix];
        let rem = cx.theme().font_size;
        let width = self
            .widths
            .get(ix)
            .copied()
            .unwrap_or(self.column_unit.max(rem) * col.width(self.list));
        let field = Column::new(format!("saved-{col:?}"), col.label(self.locale))
            .width(width)
            .min_width(rem * (col.width(self.list) * 0.85))
            .movable(false)
            .resizable(!matches!(col, Select | Actions));
        match col {
            Select => field.fixed_left().text_center(),
            Actions => field.fixed_right().text_center(),
            Players | Ping | Count => field.text_right(),
            _ => field,
        }
    }
    fn fill_column(&self, ix: usize, _: &App) -> bool {
        self.widths.is_empty() && self.columns()[ix] == Name
    }
    fn row_key(&self, ix: usize, _: &App) -> Option<SelectionKey> {
        Some(SharedString::from(self.rows[ix].id.clone()).into())
    }
    fn row_label(&self, ix: usize, _: &App) -> Option<SharedString> {
        let row = &self.rows[ix];
        Some(format!("{} · {}", row.name(), row.target.address).into())
    }
    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let col = self.columns()[ix];
        let l = self.locale;
        let label = col.label(l);
        match col {
            Select => {
                let checked = self
                    .rows
                    .iter()
                    .filter(|row| self.chosen.contains(&row.id))
                    .count();
                let total = self.rows.len();
                let title = l.tr(Msg::SelectPage);
                h_flex()
                    .w_full()
                    .justify_center()
                    .child(
                        Checkbox::new("select-page")
                            .accessibility_label(title)
                            .tooltip(title)
                            .checked(checked > 0 && checked == total)
                            .indeterminate(checked > 0 && checked < total)
                            .disabled(total == 0)
                            .on_change(cx.listener(|_, value, _, cx| {
                                cx.stop_propagation();
                                cx.emit(Action::All(*value));
                            })),
                    )
                    .into_any_element()
            }
            Actions => h_flex()
                .w_full()
                .justify_center()
                .text_xs()
                .child(label)
                .into_any_element(),
            _ => table::sort_button(
                format!("saved-sort-{col:?}"),
                label,
                self.sort.icon(col),
                cx,
            )
            .when(matches!(col, Players | Ping | Count), |b| b.ml_auto())
            .on_click(cx.listener(move |_, _, _, cx| {
                cx.stop_propagation();
                cx.emit(Action::Sort(col));
            }))
            .into_any_element(),
        }
    }
    fn render_tr(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let row = &self.rows[ix];
        let id = row.id.clone();
        div()
            .id(format!("saved-{id}"))
            .text_sm()
            .when(self.chosen.contains(&id), |r| r.bg(cx.theme().table_active))
            .on_click(cx.listener(move |_, click: &ClickEvent, _, cx| {
                if click.click_count() == 1 {
                    cx.emit(Action::Open(id.clone()));
                }
            }))
    }
    fn render_td(
        &mut self,
        ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let l = self.locale;
        let row = &self.rows[ix];
        let id = &row.id;
        let snap = row.snapshot();
        let address = &row.target.address;
        let col = self.columns()[col_ix];
        let content = match col {
            Select => {
                let key = id.clone();
                h_flex()
                    .size_full()
                    .justify_center()
                    .child(
                        Checkbox::new(format!("check-{id}"))
                            .checked(self.chosen.contains(id))
                            .accessibility_label(format!("{} {address}", l.tr(Msg::Select)))
                            .on_change(cx.listener(move |_, value, _, cx| {
                                cx.stop_propagation();
                                cx.emit(Action::Check(key.clone(), *value));
                            })),
                    )
                    .into_any_element()
            }
            Name => {
                let detail = if self.list == SavedList::History && row.count > 1 {
                    Some(l.connections(row.count))
                } else {
                    (!row.notes.is_empty()).then(|| row.notes.clone())
                };
                v_flex()
                    .w_full()
                    .min_w_0()
                    .child(
                        h_flex()
                            .w_full()
                            .gap_2()
                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                            .child(table::status(snap, self.pending.contains(address), l, cx))
                            .child(table::truncated(format!("name-{id}"), row.name())),
                    )
                    .when_some(detail, |v, detail| {
                        v.child(
                            h_flex()
                                .w_full()
                                .pl_6()
                                .text_xs()
                                .text_color(cx.theme().muted_foreground)
                                .child(table::truncated(format!("notes-{id}"), &detail)),
                        )
                    })
                    .into_any_element()
            }
            Address => table::address_cell(id, address, cx).into_any_element(),
            Map => table::truncated(
                format!("map-{id}"),
                if row.map().is_empty() {
                    "—"
                } else {
                    row.map()
                },
            )
            .into_any_element(),
            Players => match snap {
                Some(s) => table::population(s, cx).into_any_element(),
                None => div()
                    .child(
                        row.players()
                            .map_or_else(|| "—".into(), |(p, m)| format!("{p} / {m}")),
                    )
                    .into_any_element(),
            },
            Ping => table::latency(snap.and_then(|s| s.ping_ms), l, cx).into_any_element(),
            Tags => table::tag_cell(id, row.mode(), l, cx).into_any_element(),
            Count => div().child(row.count.to_string()).into_any_element(),
            Connected => {
                let date = row.connected.map_or_else(|| "—".into(), |t| l.date_time(t));
                h_flex()
                    .w_full()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(table::truncated(format!("joined-{id}"), &date))
                    .into_any_element()
            }
            Actions => self.actions(row, cx).into_any_element(),
        };
        h_flex()
            .size_full()
            .when(matches!(col, Players | Ping | Count), |v| v.justify_end())
            .child(content)
    }
}
