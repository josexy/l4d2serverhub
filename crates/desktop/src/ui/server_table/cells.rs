use super::Layout;
use crate::{
    locale::{Locale, Msg},
    models::ServerSnapshot,
    table::{Field, ServerRow, mode_label, snapshot_error},
    theme,
};
use gpui_kit::{
    AnyElement, App, AppContext, InteractiveElement, IntoElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, TestSupportExt, Window,
    assets::IconName,
    base::{Progress, ProgressIndicator},
    component::{ActiveTheme, Icon, Sizable, h_flex, tooltip::Tooltip, v_flex},
    div,
    prelude::FluentBuilder as _,
    rems,
};

pub(super) fn cell(
    field: Field,
    row: ServerRow<'_>,
    refreshing: bool,
    layout: Layout,
    l: Locale,
    cx: &App,
) -> AnyElement {
    let id = row.id;
    match field {
        Field::Name => name_cell(row, refreshing, layout, l, cx),
        Field::Address => address_cell(id, row.address, cx).into_any_element(),
        Field::Map => truncated(
            format!("map-{id}"),
            if row.map.is_empty() { "—" } else { row.map },
        )
        .into_any_element(),
        Field::Players => match row.snapshot {
            Some(s) => population(s, cx).into_any_element(),
            None => div()
                .child(
                    row.players
                        .map_or_else(|| "—".into(), |(p, m)| format!("{p} / {m}")),
                )
                .into_any_element(),
        },
        Field::Ping => latency(row.ping(), l, cx).into_any_element(),
        Field::Tags => tag_cell(id, row.mode(), l, cx).into_any_element(),
        Field::Connected => {
            let date = row.connected.map_or_else(|| "—".into(), |t| l.date_time(t));
            h_flex()
                .w_full()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(truncated(format!("joined-{id}"), &date))
                .into_any_element()
        }
        Field::Count => div().child(row.count.to_string()).into_any_element(),
    }
}

fn name_cell(
    row: ServerRow<'_>,
    refreshing: bool,
    layout: Layout,
    l: Locale,
    cx: &App,
) -> AnyElement {
    let id = row.id;
    let name = h_flex()
        .w_full()
        .gap_2()
        .font_weight(gpui_kit::FontWeight::MEDIUM)
        .child(status(row.snapshot, refreshing, l, cx))
        .child(truncated(format!("name-{id}"), row.name))
        .when(
            layout == Layout::Public && row.snapshot.is_some_and(|s| s.vac_secured),
            |view| {
                view.child(
                    div()
                        .id(format!("vac-{id}"))
                        .tooltip(cell_tooltip("VAC".into()))
                        .child(
                            Icon::new(IconName::ShieldCheck)
                                .small()
                                .text_color(cx.theme().muted_foreground),
                        ),
                )
            },
        );
    let detail = match layout {
        Layout::Public => return name.into_any_element(),
        Layout::History if row.count > 1 => Some(l.connections(row.count)),
        Layout::Favorites if let Some(alias) = row.custom_name => Some(if row.notes.is_empty() {
            alias.to_owned()
        } else {
            format!("{alias} · {}", row.notes)
        }),
        _ => (!row.notes.is_empty()).then(|| row.notes.to_owned()),
    };
    v_flex()
        .w_full()
        .min_w_0()
        .child(name)
        .when_some(detail, |v, detail| {
            v.child(
                h_flex()
                    .w_full()
                    .pl_6()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(truncated(format!("notes-{id}"), &detail)),
            )
        })
        .into_any_element()
}

pub(crate) fn badge(mode: &str, l: Locale, cx: &App) -> impl IntoElement + use<> {
    theme::mode_tag(mode, cx.theme())
        .min_w_0()
        .max_w_full()
        .child(div().min_w_0().truncate().child(mode_label(mode, l)))
}

fn tag_cell(id: &str, mode: &str, l: Locale, cx: &App) -> impl IntoElement + use<> {
    let label = mode_label(mode, l);
    h_flex()
        .id(format!("tags-{id}"))
        .test_support()
        .role(gpui_kit::Role::Group)
        .aria_label(label)
        .w_full()
        .child(badge(mode, l, cx))
        .tooltip(cell_tooltip(label.into()))
}

fn address_cell(id: &str, address: &str, cx: &App) -> impl IntoElement + use<> {
    h_flex()
        .w_full()
        .text_xs()
        .font_family(cx.theme().mono_font_family.clone())
        .text_color(cx.theme().muted_foreground)
        .child(truncated(format!("address-{id}"), address))
}

fn cell_tooltip(text: SharedString) -> impl Fn(&mut Window, &mut App) -> gpui_kit::AnyView {
    move |window, cx| {
        if crate::window::has_modal_overlay(window, cx) {
            return cx.new(|_| gpui_kit::EmptyView).into();
        }
        Tooltip::new(text.clone()).max_w_96().build(window, cx)
    }
}

pub(crate) fn text_cell(
    id: String,
    text: SharedString,
) -> impl IntoElement + StatefulInteractiveElement {
    div()
        .id(id)
        .test_support()
        .flex_1()
        .min_w_0()
        .truncate()
        .child(text)
}

fn truncated(id: String, text: &str) -> impl IntoElement + use<> {
    let full = SharedString::from(text.to_owned());
    text_cell(id, full.clone()).tooltip(cell_tooltip(full))
}

fn status(row: Option<&ServerSnapshot>, refreshing: bool, l: Locale, cx: &App) -> impl IntoElement {
    let t = cx.theme();
    let error = row.and_then(|r| snapshot_error(r, l));
    let (icon, color, label): (_, _, SharedString) = match (row, error) {
        (_, error) if refreshing => {
            let label = l.tr(Msg::Refreshing);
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
            l.tr(Msg::Unknown).into(),
        ),
        (Some(r), _) if r.max_players > 0 && r.players >= r.max_players => {
            (IconName::CirclePause, t.warning, l.tr(Msg::Full).into())
        }
        (Some(r), _) if r.players == 0 => (
            IconName::CircleMinus,
            t.muted_foreground,
            l.tr(Msg::Empty).into(),
        ),
        _ => (IconName::CircleCheck, t.success, l.tr(Msg::Open).into()),
    };
    div()
        .id("status")
        .test_support()
        .role(gpui_kit::Role::Image)
        .aria_label(label.clone())
        .tooltip(cell_tooltip(label))
        .size_4()
        .flex_shrink_0()
        .child(Icon::new(icon).size_4().text_color(color))
}

fn population(row: &ServerSnapshot, cx: &App) -> impl IntoElement {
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
            // Show the snapshot directly. Interpolating even one bar schedules
            // a repaint of the virtual table on every tick.
            Progress::new(format!("population-{}", row.address))
                .w_12()
                .h(rems(0.1875))
                .rounded_full()
                .bg(cx.theme().primary.opacity(0.2))
                .accessibility_label(label)
                .value(percent)
                .child(
                    ProgressIndicator::new()
                        .h_full()
                        .w(gpui_kit::relative(percent / 100.))
                        .rounded_full()
                        .bg(cx.theme().primary),
                ),
        )
}

fn latency(ms: Option<u32>, l: Locale, cx: &App) -> impl IntoElement {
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
        .child(ms.map_or_else(|| l.tr(Msg::Unknown).into(), |v| v.to_string()))
        .when(ms.is_some(), |h| {
            h.child(div().text_xs().text_color(t.muted_foreground).child("ms"))
        })
}
