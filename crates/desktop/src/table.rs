use std::{cmp::Ordering, collections::HashSet, sync::LazyLock};

use crate::{models::ServerSnapshot, shell::Locale, theme};
use gpui_kit::{
    App, Context, Div, Entity, EventEmitter, InteractiveElement, IntoElement, ParentElement,
    Pixels, SharedString, Stateful, StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName,
    base::ElementExt,
    component::{
        ActiveTheme, Disableable, Icon, SelectionKey, Sizable,
        button::{Button, ButtonVariants},
        h_flex,
        progress::Progress,
        table::{Column, DataTable, TableDelegate, TableState},
        tooltip::Tooltip,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};

gpui_kit::actions!(hub, [Inspect]);

mod pagination;
pub(crate) use pagination::footer;

// The reference tables expand their colgroup proportionally. Measure the actual
// panel so dragging the groups splitter works independently of window resizing.
// After a manual column resize, keep the user's widths instead.
pub(crate) trait ResponsiveTable: TableDelegate {
    fn fit_columns(&mut self, width: Pixels, rem: Pixels) -> bool;
}

pub(crate) fn grid<D: ResponsiveTable>(
    state: &Entity<TableState<D>>,
    label: &'static str,
    cx: &App,
) -> Div {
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
        .child(table)
        .on_prepaint(move |bounds, _, cx| {
            state.update(cx, |state, cx| {
                if state.delegate_mut().fit_columns(bounds.size.width, rem) {
                    state.refresh(cx);
                }
            });
        })
}

pub(crate) enum RowAction {
    Open(String),
    Favorite(String),
    Join(String),
}
impl EventEmitter<RowAction> for TableState<Servers> {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Field {
    Star,
    Name,
    Address,
    Map,
    Players,
    Ping,
    Mode,
    Join,
}
const FIELDS: [Field; 8] = [
    Field::Star,
    Field::Name,
    Field::Address,
    Field::Map,
    Field::Players,
    Field::Ping,
    Field::Mode,
    Field::Join,
];

impl Field {
    fn label(self, l: Locale) -> &'static str {
        match self {
            Self::Star => "",
            Self::Name => l.tr("服务器", "Server"),
            Self::Address => l.tr("地址", "Address"),
            Self::Map => l.tr("地图", "Map"),
            Self::Players => l.tr("人数", "Players"),
            Self::Ping => l.tr("延迟", "Ping"),
            Self::Mode => l.tr("标签", "Tags"),
            Self::Join => l.tr("连接", "Join"),
        }
    }
    fn width(self) -> f32 {
        match self {
            Self::Star => 2.75,
            Self::Name => 16.875,
            Self::Address => 10.75,
            Self::Map => 10.,
            Self::Players => 5.375,
            Self::Ping => 5.625,
            Self::Mode => 7.,
            Self::Join => 6.25,
        }
    }
    fn sortable(self) -> bool {
        !matches!(self, Self::Star | Self::Join)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Sort<F>(pub(crate) Option<(F, bool)>);

impl<F> Default for Sort<F> {
    fn default() -> Self {
        Self(None)
    }
}

impl<F: Copy + Eq> Sort<F> {
    pub(crate) fn toggle(&mut self, field: F) {
        self.0 = match self.0 {
            Some((old, true)) if old == field => Some((field, false)),
            Some((old, false)) if old == field => None,
            _ => Some((field, true)),
        };
    }

    pub(crate) fn icon(&self, field: F) -> IconName {
        match self.0 {
            Some((col, true)) if col == field => IconName::SortAscending,
            Some((col, false)) if col == field => IconName::SortDescending,
            _ => IconName::ArrowUpDown,
        }
    }
}

impl Sort<Field> {
    fn order(&self, rows: &[ServerSnapshot], locale: Locale) -> Vec<usize> {
        let mut order: Vec<_> = (0..rows.len()).collect();
        let Some((field, asc)) = self.0 else {
            return order;
        };
        let text = |row: &ServerSnapshot| match field {
            Field::Name => row.name.clone(),
            Field::Map => row.map.clone(),
            Field::Address => row.address.clone(),
            Field::Mode => tag_text(&tags(Some(row), &[]), locale),
            _ => String::new(),
        };
        match field {
            Field::Players => order.sort_by(|&a, &b| {
                compare(Some(rows[a].players), Some(rows[b].players), asc, Ord::cmp)
            }),
            Field::Ping => {
                order.sort_by(|&a, &b| compare(rows[a].ping_ms, rows[b].ping_ms, asc, Ord::cmp))
            }
            _ => {
                let values: Vec<_> = rows.iter().map(text).collect();
                let key =
                    |ix: usize| (!values[ix].trim().is_empty()).then_some(values[ix].as_str());
                order.sort_by(|&a, &b| compare(key(a), key(b), asc, |a, b| COLLATOR.compare(a, b)));
            }
        }
        order
    }
}

pub(crate) static COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut prefs = CollatorPreferences::default();
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    Collator::try_new(prefs, options).expect("built-in Unicode collation data")
});

pub(crate) fn compare<T>(
    a: Option<T>,
    b: Option<T>,
    asc: bool,
    cmp: impl Fn(&T, &T) -> Ordering,
) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if asc => cmp(&a, &b),
        (Some(a), Some(b)) => cmp(&b, &a),
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        _ => Ordering::Equal,
    }
}

pub(crate) const MODES: [&str; 6] = [
    "versus", "realism", "coop", "survival", "scavenge", "unknown",
];

pub(crate) fn mode_label(mode: &str, l: Locale) -> &'static str {
    match mode {
        "versus" => l.tr("对抗", "Versus"),
        "realism" => l.tr("写实", "Realism"),
        "coop" => l.tr("战役", "Co-op"),
        "survival" => l.tr("生存", "Survival"),
        "scavenge" => l.tr("清道夫", "Scavenge"),
        _ => l.tr("未知", "Unknown"),
    }
}

/// Preserve the same ordering and fallback in sort keys, tooltips and badges.
pub(crate) fn tags<'a>(row: Option<&ServerSnapshot>, custom: &'a [String]) -> Vec<&'a str> {
    let mut tags = Vec::new();
    if let Some(row) = row {
        tags.extend(
            MODES
                .into_iter()
                .filter(|s| row.mode_tags.iter().any(|t| t.eq_ignore_ascii_case(s))),
        );
        if tags.is_empty() {
            tags.push("unknown");
        }
    }
    tags.extend(
        custom
            .iter()
            .map(String::as_str)
            .filter(|tag| row.is_none() || !MODES.contains(tag)),
    );
    tags
}

fn tag_label(tag: &str, l: Locale) -> &str {
    if MODES.contains(&tag) {
        mode_label(tag, l)
    } else {
        tag
    }
}

pub(crate) fn tag_text(tags: &[&str], l: Locale) -> String {
    tags.iter()
        .map(|tag| tag_label(tag, l))
        .collect::<Vec<_>>()
        .join(" · ")
}

pub(crate) fn badge(tag: &str, l: Locale, cx: &App) -> impl IntoElement + use<> {
    theme::mode_tag(tag, cx.theme())
        .min_w_0()
        .max_w_full()
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(tag_label(tag, l).to_owned()),
        )
}

pub(crate) fn tag_cell(id: &str, tags: &[&str], l: Locale, cx: &App) -> impl IntoElement + use<> {
    if tags.is_empty() {
        return div()
            .text_color(cx.theme().muted_foreground)
            .child("—")
            .into_any_element();
    }
    let full = tag_text(tags, l);
    // Virtualized rows have a fixed height. Show two badges and keep the
    // entire list available on hover even after the user narrows the column.
    h_flex()
        .id(format!("tags-{id}"))
        .w_full()
        .gap_1()
        .child(
            v_flex()
                .min_w_0()
                .items_start()
                .gap_0p5()
                .children(tags.iter().take(2).map(|tag| badge(tag, l, cx))),
        )
        .when(tags.len() > 2, |v| {
            v.child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("+{}", tags.len() - 2)),
            )
        })
        .tooltip(move |w, cx| Tooltip::new(full.clone()).max_w_96().build(w, cx))
        .into_any_element()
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
        .child(div().text_size(rems(0.6875)).child(label))
        .child(
            Icon::new(icon)
                .xsmall()
                .when(icon == IconName::ArrowUpDown, |i| i.opacity(0.6)),
        )
}

pub(crate) fn address_cell(id: &str, address: &str, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .w_full()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().muted_foreground)
        .child(truncated(format!("address-{id}"), address))
}

pub(crate) struct Servers {
    rows: Vec<ServerSnapshot>,
    order: Vec<usize>,
    sort: Sort<Field>,
    locale: Locale,
    widths: Vec<Pixels>,
    column_unit: Pixels,
    pub(crate) favorites: HashSet<String>,
    joining: HashSet<String>,
    starring: HashSet<String>,
}

impl Servers {
    pub(crate) fn new(locale: Locale) -> Self {
        Self {
            rows: vec![],
            order: vec![],
            sort: Sort::default(),
            locale,
            widths: vec![],
            column_unit: Pixels::default(),
            favorites: HashSet::new(),
            joining: HashSet::new(),
            starring: HashSet::new(),
        }
    }
    pub(crate) fn sync(&mut self, state: &crate::session::Session) {
        self.favorites = state
            .library
            .favorites
            .iter()
            .map(|f| f.address.clone())
            .collect();
        self.joining.clone_from(&state.joining);
        self.starring.clone_from(&state.starring);
        if self.locale != state.locale {
            self.locale = state.locale;
            self.order = self.sort.order(&self.rows, self.locale);
        }
    }
    pub(crate) fn replace(&mut self, row: &ServerSnapshot) {
        if let Some(item) = self.rows.iter_mut().find(|r| r.address == row.address) {
            item.clone_from(row);
            self.order = self.sort.order(&self.rows, self.locale);
        }
    }
    pub(crate) fn set_rows(&mut self, rows: Vec<ServerSnapshot>) {
        self.order = self.sort.order(&rows, self.locale);
        self.rows = rows;
    }
    pub(crate) fn keep_widths(&mut self, widths: &[Pixels]) {
        self.widths = widths.to_vec();
    }
    pub(crate) fn row(&self, row_ix: usize) -> &ServerSnapshot {
        &self.rows[self.order[row_ix]]
    }
    pub(crate) fn by_address(&self, address: &str) -> Option<&ServerSnapshot> {
        self.rows.iter().find(|row| row.address == address)
    }
}

impl ResponsiveTable for Servers {
    fn fit_columns(&mut self, width: Pixels, rem: Pixels) -> bool {
        let unit = (width / FIELDS.into_iter().map(Field::width).sum::<f32>()).max(rem);
        if !self.widths.is_empty() || self.column_unit == unit {
            return false;
        }
        self.column_unit = unit;
        true
    }
}

impl TableDelegate for Servers {
    fn columns_count(&self, _: &App) -> usize {
        FIELDS.len()
    }
    fn rows_count(&self, _: &App) -> usize {
        self.order.len()
    }

    fn column(&self, col_ix: usize, cx: &App) -> Column {
        let field = FIELDS[col_ix];
        let rem = cx.theme().font_size;
        let width = self
            .widths
            .get(col_ix)
            .copied()
            .unwrap_or(self.column_unit.max(rem) * field.width());
        let col = Column::new(format!("{field:?}"), field.label(self.locale))
            .width(width)
            .min_width(rem * (field.width() * 0.75))
            .movable(false)
            .resizable(field.sortable());
        match field {
            Field::Star => col.fixed_left().text_center(),
            Field::Join => col.fixed_right().text_center(),
            Field::Players | Field::Ping => col.text_right(),
            _ => col,
        }
    }
    fn fill_column(&self, col_ix: usize, _: &App) -> bool {
        self.widths.is_empty() && FIELDS[col_ix] == Field::Name
    }
    fn row_key(&self, ix: usize, _: &App) -> Option<SelectionKey> {
        Some(SharedString::from(self.row(ix).address.clone()).into())
    }
    fn row_label(&self, ix: usize, _: &App) -> Option<SharedString> {
        let row = self.row(ix);
        Some(format!("{} · {}", row.name, row.address).into())
    }

    fn render_th(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let field = FIELDS[ix];
        let label = field.label(self.locale);
        if !field.sortable() {
            return h_flex()
                .w_full()
                .justify_center()
                .text_size(rems(0.6875))
                .child(label)
                .into_any_element();
        }
        // Kit starts descending. Use a header button to sort ascending first.
        sort_button(format!("sort-{field:?}"), label, self.sort.icon(field), cx)
            .when(matches!(field, Field::Players | Field::Ping), |b| {
                b.ml_auto()
            })
            .on_click(cx.listener(move |state, _, _, cx| {
                cx.stop_propagation();
                let table = state.delegate_mut();
                table.sort.toggle(field);
                table.order = table.sort.order(&table.rows, table.locale);
                state.refresh(cx);
            }))
            .into_any_element()
    }

    fn render_tr(
        &mut self,
        ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let address = self.row(ix).address.clone();
        div()
            .id(format!("row-{address}"))
            .text_size(rems(0.8125))
            .on_click(cx.listener(move |_, click: &gpui_kit::ClickEvent, _, cx| {
                if click.click_count() == 1 {
                    cx.emit(RowAction::Open(address.clone()))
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
        let row = self.row(ix);
        let id = &row.address;
        let content = match FIELDS[col_ix] {
            Field::Star => {
                let favorite = self.favorites.contains(id);
                let label = if favorite {
                    l.tr("取消收藏", "Remove favorite")
                } else {
                    l.tr("收藏…", "Add favorite…")
                };
                let address = id.clone();
                h_flex()
                    .size_full()
                    .justify_center()
                    .child(
                        Button::new(format!("star-{id}"))
                            .disabled(self.starring.contains(id))
                            .ghost()
                            .small()
                            .icon(
                                Icon::new(if favorite {
                                    IconName::StarFill
                                } else {
                                    IconName::Star
                                })
                                .text_color(if favorite {
                                    theme::favorite(cx.theme())
                                } else {
                                    cx.theme().muted_foreground
                                }),
                            )
                            .accessibility_label(format!("{label} {id}"))
                            .tooltip(label)
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(RowAction::Favorite(address.clone()));
                            })),
                    )
                    .into_any_element()
            }
            Field::Name => h_flex()
                .w_full()
                .gap_2()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(status(Some(row), false, l, cx))
                .child(truncated(format!("name-{id}"), &row.name))
                .when(row.vac_secured, |view| {
                    view.child(
                        div()
                            .id(format!("vac-{id}"))
                            .tooltip(|window, cx| Tooltip::new("VAC").build(window, cx))
                            .child(
                                Icon::new(IconName::ShieldCheck)
                                    .small()
                                    .text_color(cx.theme().muted_foreground),
                            ),
                    )
                })
                .into_any_element(),
            Field::Address => address_cell(id, id, cx).into_any_element(),
            Field::Map => truncated(
                format!("map-{id}"),
                if row.map.is_empty() { "—" } else { &row.map },
            )
            .into_any_element(),
            Field::Players => population(row, cx).into_any_element(),
            Field::Ping => latency(row.ping_ms, l, cx).into_any_element(),
            Field::Mode => tag_cell(id, &tags(Some(row), &[]), l, cx).into_any_element(),
            Field::Join => {
                let address = id.clone();
                let label = l.tr("连接", "Join");
                h_flex()
                    .size_full()
                    .justify_center()
                    .child(
                        Button::new(format!("join-{id}"))
                            .disabled(self.joining.contains(id))
                            .loading(self.joining.contains(id))
                            .primary()
                            .outline()
                            .small()
                            .w_20()
                            .h_7()
                            .when(!self.joining.contains(id), |b| {
                                b.bg(cx.theme().group_box)
                                    .border_color(cx.theme().primary.opacity(0.2))
                            })
                            .icon(IconName::ExternalLink)
                            .label(label)
                            .accessibility_label(format!("{label} {id}"))
                            .on_click(cx.listener(move |_, e: &gpui_kit::ClickEvent, _, cx| {
                                cx.stop_propagation();
                                if e.click_count() <= 1 {
                                    cx.emit(RowAction::Join(address.clone()));
                                }
                            })),
                    )
                    .into_any_element()
            }
        };
        h_flex().size_full().child(content)
    }
}

pub(crate) fn truncated(id: String, text: &str) -> impl IntoElement + use<> {
    let full = SharedString::from(text.to_owned());
    div()
        .id(id)
        .test_support()
        .flex_1()
        .min_w_0()
        .truncate()
        .child(full.clone())
        .tooltip(move |window, cx| Tooltip::new(full.clone()).max_w_96().build(window, cx))
}

pub(crate) fn snapshot_error(row: &ServerSnapshot, l: Locale) -> Option<String> {
    let reason = hub_core::errors::query_error_summary(row.last_query_error.as_deref()?);
    let label = l.tr("查询失败", "Query failed");
    Some(if reason.is_empty() {
        label.to_owned()
    } else {
        format!("{label} · {reason}")
    })
}

pub(crate) fn status(
    row: Option<&ServerSnapshot>,
    refreshing: bool,
    l: Locale,
    cx: &App,
) -> impl IntoElement {
    let t = cx.theme();
    let error = row.and_then(|r| snapshot_error(r, l));
    let (icon, color, label): (_, _, SharedString) = match (row, error) {
        (_, error) if refreshing => {
            let label = l.tr("刷新中", "Refreshing");
            let text = match error {
                Some(reason) => format!("{label} · {reason}").into(),
                None => label.into(),
            };
            (IconName::LoaderCircle, t.primary, text)
        }
        (_, Some(message)) => (IconName::CircleX, t.danger, message.into()),
        (None, _) => (
            IconName::CircleQuestionMark,
            t.muted_foreground,
            l.tr("未知", "Unknown").into(),
        ),
        (Some(r), _) if r.max_players > 0 && r.players >= r.max_players => (
            IconName::CirclePause,
            t.warning,
            l.tr("满员", "Full").into(),
        ),
        (Some(r), _) if r.players == 0 => (
            IconName::CircleMinus,
            t.muted_foreground,
            l.tr("空服", "Empty").into(),
        ),
        _ => (
            IconName::CircleCheck,
            t.success,
            l.tr("开放", "Open").into(),
        ),
    };
    div()
        .id("status")
        .test_support()
        .role(gpui_kit::Role::Image)
        .aria_label(label.clone())
        .tooltip(move |window, cx| Tooltip::new(label.clone()).max_w_96().build(window, cx))
        .size_4()
        .flex_shrink_0()
        .child(Icon::new(icon).size_4().text_color(color))
}

pub(crate) fn population(row: &ServerSnapshot, cx: &App) -> impl IntoElement {
    let percent = if row.max_players == 0 {
        0.
    } else {
        row.players.min(row.max_players) as f32 * 100. / row.max_players as f32
    };
    let label = format!("{} / {}", row.players, row.max_players);
    v_flex()
        .items_end()
        .w_full()
        .gap_0p5()
        .text_xs()
        .child(
            h_flex()
                .gap_1()
                .child(
                    div()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .child(row.players.to_string()),
                )
                .child(
                    div()
                        .text_color(cx.theme().muted_foreground)
                        .child(format!("/ {}", row.max_players)),
                ),
        )
        .child(
            Progress::new(format!("population-{}", row.address))
                .xsmall()
                .w_12()
                .h(rems(0.1875))
                .accessibility_label(label)
                .color(cx.theme().primary)
                .value(percent),
        )
}

pub(crate) fn latency(ms: Option<u32>, l: Locale, cx: &App) -> impl IntoElement {
    let t = cx.theme();
    let (active, color) = match ms {
        None => (0, t.muted_foreground),
        Some(0..100) => (3, t.success),
        Some(100..200) => (2, t.warning),
        Some(_) => (1, t.danger),
    };
    h_flex()
        .w_full()
        .justify_end()
        .gap_1()
        .text_xs()
        .child(
            h_flex()
                .items_end()
                .gap(rems(0.1))
                .children((1..=3).map(|bar| {
                    div()
                        .w(rems(0.18))
                        .h(rems(0.25 * bar as f32))
                        .bg(if bar <= active { color } else { t.border })
                })),
        )
        .child(ms.map_or_else(|| l.tr("未知", "Unknown").into(), |v| v.to_string()))
        .when(ms.is_some(), |h| {
            h.child(
                div()
                    .text_size(rems(0.6875))
                    .text_color(t.muted_foreground)
                    .child("ms"),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::sample;

    #[test]
    fn status_error_is_single_line_redacted_and_bounded() {
        let mut row = sample(0);
        assert!(snapshot_error(&row, Locale::En).is_none());
        row.last_query_error = Some(format!(
            "A2S timeout\r\n{} https://user:pass@localhost/k {}",
            "fA11".repeat(8),
            "超".repeat(200)
        ));
        let text = snapshot_error(&row, Locale::En).unwrap();
        assert!(text.starts_with("Query failed · A2S timeout"));
        assert!(!text.contains(['\r', '\n']));
        assert!(!text.contains("fA11") && !text.contains("pass"));
        assert!(text.ends_with('…'));
        assert!(text.chars().count() <= 160 + "Query failed · ".chars().count());
        row.last_query_error = Some("HTTP 403 token=private".into());
        assert_eq!(
            snapshot_error(&row, Locale::Zh).unwrap(),
            "查询失败 · HTTP 403 [redacted]"
        );
    }

    #[test]
    fn mode_badges_keep_the_display_order_and_all_custom_labels() {
        let mut row = sample(0);
        row.mode_tags = vec![
            "COOP".into(),
            "versus".into(),
            "coop".into(),
            "custom".into(),
        ];
        let custom = vec!["coop".into(), "好友".into()];
        let displayed = tags(Some(&row), &custom);
        assert_eq!(displayed, ["versus", "coop", "好友"]);
        assert_eq!(tag_text(&displayed, Locale::Zh), "对抗 · 战役 · 好友");
        assert_eq!(tag_text(&tags(None, &custom), Locale::En), "Co-op · 好友");
        row.mode_tags.clear();
        assert_eq!(tags(Some(&row), &[]), ["unknown"]);
        assert!(tags(None, &[]).is_empty());
    }

    #[test]
    fn ascending_descending_and_restore_are_stable_with_missing_values_last() {
        let mut rows = (0..5).map(sample).collect::<Vec<_>>();
        for (row, ms) in rows
            .iter_mut()
            .zip([Some(32), None, Some(8), Some(32), None])
        {
            row.ping_ms = ms;
        }
        let mut sort = Sort::default();
        for expected in [[2, 0, 3, 1, 4], [0, 3, 2, 1, 4], [0, 1, 2, 3, 4]] {
            sort.toggle(Field::Ping);
            assert_eq!(sort.order(&rows, Locale::Zh), expected);
        }
        for (row, name) in rows
            .iter_mut()
            .zip(["Map 10", "map 2", " ", "MAP 2", "map 3"])
        {
            row.name = name.to_string();
        }
        sort.toggle(Field::Name);
        assert_eq!(sort.order(&rows, Locale::En), [1, 3, 4, 0, 2]);
        sort.toggle(Field::Name);
        assert_eq!(sort.order(&rows, Locale::En), [0, 4, 1, 3, 2]);
    }
}
