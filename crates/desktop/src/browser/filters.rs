use super::*;
use crate::models::{CustomRuleBlock, CustomRulePriority, ServerCustomRules, ServerSort};
use gpui_kit::{
    App, SharedString,
    component::{
        Selectable,
        badge::Badge,
        button::ButtonVariants,
        checkbox::Checkbox,
        input::{Textarea, TextareaState},
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
        radio::RadioGroup,
        tab::TabBar,
    },
    rems,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Players,
    Maps,
    Modes,
    All,
}

fn rule_count(rules: &ServerCustomRules) -> usize {
    [
        &rules.whitelist.ip,
        &rules.whitelist.text,
        &rules.blacklist.ip,
        &rules.blacklist.text,
    ]
    .into_iter()
    .flat_map(|text| text.lines())
    .filter(|line| !line.trim().is_empty())
    .count()
}

impl Browser {
    pub(super) fn toolbar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let width = window.viewport_size().width;
        let compact = width < window.rem_size() * 55.;
        let stacked = width < window.rem_size() * 69.;
        let busy = self.request.is_some();
        let count = rule_count(&self.params.filters.custom_rules);
        let mut rules_label = l.tr(Msg::CustomRules).to_owned();
        if count > 0 {
            rules_label.push_str(&format!(" ({count})"));
        }
        let search = self.search_field(window, cx);
        let controls = h_flex()
            .gap_2()
            .child(
                Badge::new()
                    .count(count)
                    .max(usize::MAX)
                    .color(cx.theme().primary)
                    .child(
                        Button::new("rules")
                            .size_7()
                            .icon(IconName::Bookmark)
                            .selected(count > 0)
                            .accessibility_label(format!("{rules_label}…"))
                            .tooltip(rules_label)
                            .on_click(cx.listener(|this, _, w, cx| this.rules(w, cx))),
                    ),
            )
            .child(self.sort_menu(cx))
            .child(self.size_menu(cx))
            .map(|bar| {
                if compact {
                    bar.child(self.filter_popover(Category::All, cx))
                } else {
                    bar.children(
                        [Category::Players, Category::Maps, Category::Modes]
                            .map(|category| self.filter_popover(category, cx)),
                    )
                }
            })
            .child(
                Button::new("refresh")
                    .when(stacked, |b| b.ml_auto())
                    .primary()
                    .icon(IconName::RefreshCw)
                    .when(!compact, |b| b.label(l.tr(Msg::Refresh)))
                    .accessibility_label(l.tr(Msg::Refresh))
                    .tooltip(l.tr(Msg::RefreshShortcut))
                    .loading(busy)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            );
        let bar = if stacked {
            v_flex()
                .child(search.flex_none().w_full())
                .child(controls.w_full())
        } else {
            h_flex().child(search).child(controls)
        };
        bar.flex_shrink_0().p_4().gap_2()
    }

    fn sort_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let choices = [
            (ServerSort::None, l.tr(Msg::DefaultOrder)),
            (ServerSort::PlayersDesc, l.tr(Msg::MostPlayers)),
            (ServerSort::PlayersAsc, l.tr(Msg::FewestPlayers)),
        ];
        let active = self.params.sort.clone();
        let label = choices.iter().find(|(kind, _)| kind == &active).unwrap().1;
        let weak = cx.weak_entity();
        Button::new("sort")
            .label(label)
            .min_w(rems(7.))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for (kind, label) in &choices {
                    let owner = weak.clone();
                    let kind = kind.clone();
                    menu = menu.item(PopupMenuItem::new(*label).checked(kind == active).on_click(
                        move |_, _, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.params.sort = kind.clone();
                                this.changed(false, cx);
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn size_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.params.page_size;
        let weak = cx.weak_entity();
        let l = self.locale;
        Button::new("page-size")
            .label(l.page_size(current))
            .min_w_20()
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for size in ServerBrowserSettings::PAGE_SIZES {
                    let owner = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(l.page_size(size))
                            .checked(size == current)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |this, cx| {
                                    this.params.page_size = size;
                                    this.changed(false, cx);
                                });
                            }),
                    );
                }
                menu
            })
    }

    fn filter_popover(&self, category: Category, cx: &mut Context<Self>) -> Popover {
        let l = self.locale;
        let f = &self.params.filters;
        let (id, label) = match category {
            Category::Players => ("filter-players", l.tr(Msg::Players)),
            Category::Maps => ("filter-maps", l.tr(Msg::Map)),
            Category::Modes => ("filter-modes", l.tr(Msg::Mode)),
            Category::All => ("filter", l.tr(Msg::Filters)),
        };
        let all = category == Category::All;
        let mut count = 0;
        let mut panel = v_flex().gap_3().p_1().when(all, |p| p.w(rems(15.)));
        for (group, header, controls) in [
            (
                Category::Players,
                l.tr(Msg::Players),
                [
                    ("online", l.tr(Msg::Occupied), f.show_online),
                    ("empty", l.tr(Msg::Empty), f.show_empty),
                ],
            ),
            (
                Category::Maps,
                l.tr(Msg::Map),
                [
                    ("official", l.tr(Msg::Official), f.show_official),
                    ("community", l.tr(Msg::Community), f.show_third),
                ],
            ),
        ] {
            if !all && category != group {
                continue;
            }
            count += controls.iter().filter(|(_, _, on)| !on).count();
            panel = panel
                .when(all, |p| {
                    p.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(header),
                    )
                })
                .child(
                    (if all { h_flex() } else { v_flex() })
                        .gap_3()
                        .children(controls.map(|(id, label, checked)| {
                            Checkbox::new(id)
                                .label(label)
                                .checked(checked)
                                .on_change(cx.listener(move |this, value, _, cx| {
                                    let filters = &mut this.params.filters;
                                    match id {
                                        "online" => filters.show_online = *value,
                                        "empty" => filters.show_empty = *value,
                                        "official" => filters.show_official = *value,
                                        _ => filters.show_third = *value,
                                    }
                                    this.changed(true, cx);
                                }))
                        })),
                );
        }
        if all || category == Category::Modes {
            count += table::MODES
                .iter()
                .filter(|mode| !f.mode_selections.iter().any(|v| v == **mode))
                .count();
            panel = panel
                .when(all, |p| {
                    p.child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(l.tr(Msg::Mode)),
                    )
                })
                .child(
                    (if all { h_flex().flex_wrap() } else { v_flex() })
                        .gap_y_3()
                        .children(table::MODES.map(|mode| {
                            div().when(all, |v| v.w_1_2()).child(
                                Checkbox::new(mode)
                                    .label(table::mode_label(mode, l))
                                    .checked(f.mode_selections.iter().any(|v| v == mode))
                                    .on_change(cx.listener(move |this, value, _, cx| {
                                        let modes = &mut this.params.filters.mode_selections;
                                        modes.retain(|v| v != mode);
                                        if *value {
                                            modes.push(mode.into());
                                        }
                                        this.changed(true, cx);
                                    })),
                            )
                        })),
                );
        }
        let panel = panel.child(
            Button::new(format!("reset-{id}"))
                .ghost()
                .small()
                .label(l.tr(Msg::Reset))
                .disabled(count == 0)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let f = &mut this.params.filters;
                    let defaults = crate::models::ServerFilters::default();
                    if all || category == Category::Players {
                        f.show_online = defaults.show_online;
                        f.show_empty = defaults.show_empty;
                    }
                    if all || category == Category::Maps {
                        f.show_official = defaults.show_official;
                        f.show_third = defaults.show_third;
                    }
                    if all || category == Category::Modes {
                        f.mode_selections = defaults.mode_selections;
                    }
                    this.changed(true, cx);
                })),
        );
        Popover::new(format!("categories-{id}"))
            .trigger(
                Button::new(id)
                    .min_w(rems(4.5))
                    .dropdown_caret(true)
                    .label(if count == 0 {
                        label.to_string()
                    } else {
                        format!("{label} · {count}")
                    })
                    .selected(count != 0)
                    .when(count != 0, |b| {
                        b.bg(cx.theme().accent)
                            .text_color(cx.theme().accent_foreground)
                    }),
            )
            .child(panel)
    }

    fn rules(&self, window: &mut Window, cx: &mut Context<Self>) {
        let l = self.locale;
        let editor = cx.new(|cx| Rules::new(&self.params.filters.custom_rules, l, window, cx));
        let owner = cx.weak_entity();
        window.open_dialog(cx, move |dialog, window, _| {
            let apply = editor.clone();
            let owner = owner.clone();
            let commit = move |cx: &mut App| {
                let data = apply.read(cx).value(cx);
                let _ = owner.update(cx, |this, cx| {
                    this.params.filters.custom_rules = data;
                    this.changed(false, cx);
                });
            };
            let submit = commit.clone();
            dialog
                .title(l.tr(Msg::CustomRules))
                .centered()
                .width(window.rem_size() * 33.)
                .child(editor.clone())
                .on_ok(move |_, _, cx| {
                    submit(cx);
                    true
                })
                .footer(
                    crate::theme::dialog_footer(l, false).child(
                        Button::new("apply-rules")
                            .primary()
                            .label(l.tr(Msg::ApplyRules))
                            .on_click(move |_, w, cx| {
                                commit(cx);
                                w.close_dialog(cx);
                            }),
                    ),
                )
        });
    }
}

struct Rules {
    locale: Locale,
    tab: usize,
    priority: CustomRulePriority,
    fields: [Entity<TextareaState>; 4],
}

impl Rules {
    fn new(
        rules: &ServerCustomRules,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = [
            &rules.whitelist.ip,
            &rules.whitelist.text,
            &rules.blacklist.ip,
            &rules.blacklist.text,
        ]
        .map(|text| {
            cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .default_value(text.clone())
            })
        });
        Self {
            fields,
            locale,
            tab: 0,
            priority: rules.priority.clone(),
        }
    }

    fn value(&self, cx: &App) -> ServerCustomRules {
        let block = |i: usize| CustomRuleBlock {
            ip: self.fields[i].read(cx).value().to_string(),
            text: self.fields[i + 1].read(cx).value().to_string(),
        };
        ServerCustomRules {
            priority: self.priority.clone(),
            whitelist: block(0),
            blacklist: block(2),
        }
    }
}

impl Render for Rules {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let i = self.tab * 2;
        let ip = l.tr(Msg::AddressRulesHelp);
        let text = l.tr(Msg::NameRulesHelp);
        v_flex()
            .gap_3()
            .text_sm()
            .child(
                RadioGroup::horizontal("priority")
                    .children([l.tr(Msg::AllowlistFirst), l.tr(Msg::BlocklistFirst)])
                    .selected_index(Some(usize::from(
                        self.priority == CustomRulePriority::Blacklist,
                    )))
                    .on_change(cx.listener(|this, ix, _, cx| {
                        this.priority = if *ix == 0 {
                            CustomRulePriority::Whitelist
                        } else {
                            CustomRulePriority::Blacklist
                        };
                        cx.notify();
                    })),
            )
            .child(
                TabBar::new("rule-list")
                    .segmented()
                    .children([l.tr(Msg::Allowlist), l.tr(Msg::Blocklist)])
                    .selected_index(self.tab)
                    .on_click(cx.listener(|this, ix, _, cx| {
                        this.tab = *ix;
                        cx.notify();
                    })),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(ip)
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("192.0.2.1:27015,27020-27030"),
                    )
                    .child(
                        Textarea::new(&self.fields[i])
                            .bg(cx.theme().group_box)
                            .aria_label(ip)
                            .h(rems(5.5)),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(text)
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child("/coop|versus/i"),
                    )
                    .child(
                        Textarea::new(&self.fields[i + 1])
                            .bg(cx.theme().group_box)
                            .aria_label(text)
                            .h(rems(5.5)),
                    ),
            )
            .child(
                h_flex().child(
                    Button::new("clear-rules")
                        .ghost()
                        .small()
                        .label(l.tr(Msg::ClearRules))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.priority = CustomRulePriority::Blacklist;
                            for field in &this.fields {
                                field.update(cx, |s, cx| {
                                    s.set_value(SharedString::default(), w, cx)
                                });
                            }
                            cx.notify();
                        })),
                ),
            )
    }
}
