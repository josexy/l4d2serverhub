use super::*;
use crate::models::{CustomRuleBlock, CustomRulePriority, ServerCustomRules, ServerSort};
use gpui_kit::{
    App, SharedString, StatefulInteractiveElement, TestSupportExt,
    component::{
        Selectable,
        badge::Badge,
        button::ButtonVariants,
        checkbox::Checkbox,
        input::{Textarea, TextareaState},
        menu::{DropdownMenu, PopupMenuItem},
        popover::Popover,
        radio::RadioGroup,
        scroll::ScrollableElement,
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
        let label = l.tr("搜索服务器名称", "Search server names");
        let count = rule_count(&self.params.filters.custom_rules);
        let mut rules_label = l.tr("自定义筛选规则", "Custom filter rules").to_owned();
        if count > 0 {
            rules_label.push_str(&format!(" ({count})"));
        }
        let search = h_flex().flex_1().min_w_0().gap_1().child(
            div().flex_1().min_w_0().child(
                Input::new(&self.search)
                    .id("search")
                    .h_9()
                    .aria_label(label)
                    .bg(cx.theme().muted.opacity(0.7))
                    .border_color(cx.theme().transparent)
                    .prefix(Icon::new(IconName::Search).text_color(cx.theme().muted_foreground))
                    .suffix(self.history_picker(cx))
                    .cleanable(true),
            ),
        );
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
                    .when(!compact, |b| b.label(l.tr("刷新", "Refresh")))
                    .accessibility_label(l.tr("刷新", "Refresh"))
                    .tooltip(l.tr("刷新 (F5)", "Refresh (F5)"))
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

    fn history_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let label = l.tr("搜索历史", "Recent searches");
        let entries = &self.session.read(cx).searches;
        let heading = if entries.is_empty() {
            l.tr("暂无搜索记录", "No recent searches")
        } else {
            label
        };
        let mut list = v_flex().w_72().gap_1().child(
            div()
                .id("recent-heading")
                .test_support()
                .role(gpui_kit::Role::Heading)
                .aria_label(heading)
                .px_2()
                .py_1()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(heading),
        );
        for record in entries {
            let value = record.query.clone();
            let query = value.clone();
            let id = record.id.clone();
            let delete_value = value.clone();
            let delete_label = if l == Locale::Zh {
                format!("删除搜索“{value}”")
            } else {
                format!("Delete search “{value}”")
            };
            list = list.child(
                h_flex()
                    .gap_1()
                    .child(
                        Button::new(format!("use-{id}"))
                            .ghost()
                            .small()
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .accessibility_label(value.clone())
                            .tooltip(value.clone())
                            .child(div().truncate().child(query.clone()))
                            .on_click(cx.listener(move |this, _, w, cx| {
                                this.history_open = false;
                                this.params.filters.query = query.clone();
                                this.search
                                    .update(cx, |s, cx| s.set_value(query.clone(), w, cx));
                                this.changed(false, cx);
                                this.remember_now(cx);
                                cx.focus_view(&this.search, w);
                            })),
                    )
                    .child(
                        Button::new(format!("forget-{id}"))
                            .ghost()
                            .small()
                            .icon(IconName::Trash)
                            .accessibility_label(delete_label)
                            .disabled(self.history_job.is_some())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.params.filters.query.trim() == delete_value {
                                    this.remember.take();
                                }
                                this.update_history(None, Some(id.clone()), cx);
                            })),
                    ),
            );
        }
        Popover::new("history-menu")
            .trigger(
                Button::new("recent")
                    .small()
                    .ghost()
                    .icon(IconName::RotateCcwClock)
                    .tooltip(label)
                    .accessibility_label(label),
            )
            .open(self.history_open)
            .on_open_change(cx.listener(|this, v, _, cx| {
                this.history_open = *v;
                cx.notify();
            }))
            .child(div().max_h(rems(18.)).child(list).overflow_y_scrollbar())
    }

    fn sort_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let choices = [
            (ServerSort::None, l.tr("默认顺序", "Default order")),
            (ServerSort::PlayersDesc, l.tr("人多在前", "Most players")),
            (ServerSort::PlayersAsc, l.tr("人少在前", "Fewest players")),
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
        let label = move |n| {
            if l == Locale::Zh {
                format!("{n} 行")
            } else {
                format!("{n} rows")
            }
        };
        Button::new("page-size")
            .label(label(current))
            .min_w_20()
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                for size in ServerBrowserSettings::PAGE_SIZES {
                    let owner = weak.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(size))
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
            Category::Players => ("filter-players", l.tr("人数", "Players")),
            Category::Maps => ("filter-maps", l.tr("地图", "Map")),
            Category::Modes => ("filter-modes", l.tr("模式", "Mode")),
            Category::All => ("filter", l.tr("筛选", "Filters")),
        };
        let all = category == Category::All;
        let mut count = 0;
        let mut panel = v_flex().gap_3().p_1().when(all, |p| p.w(rems(15.)));
        for (group, header, controls) in [
            (
                Category::Players,
                l.tr("人数", "Players"),
                [
                    ("online", l.tr("在服", "Occupied"), f.show_online),
                    ("empty", l.tr("空服", "Empty"), f.show_empty),
                ],
            ),
            (
                Category::Maps,
                l.tr("地图", "Map"),
                [
                    ("official", l.tr("官图", "Official"), f.show_official),
                    ("community", l.tr("三方图", "Community"), f.show_third),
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
                            .child(l.tr("模式", "Mode")),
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
                .label(l.tr("重置", "Reset"))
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
                .title(l.tr("自定义筛选规则", "Custom filter rules"))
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
                            .label(l.tr("应用规则", "Apply rules"))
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
        let ip = l.tr(
            "IP 和端口范围，每行一条",
            "IP and port ranges, one per line",
        );
        let text = l.tr(
            "服务器名称或正则表达式，每行一条",
            "Server name or regular expression, one per line",
        );
        v_flex()
            .gap_3()
            .text_sm()
            .child(
                RadioGroup::horizontal("priority")
                    .children([
                        l.tr("白名单优先", "Allowlist first"),
                        l.tr("黑名单优先", "Blocklist first"),
                    ])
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
                    .children([l.tr("白名单", "Allowlist"), l.tr("黑名单", "Blocklist")])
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
                    .child(Textarea::new(&self.fields[i]).aria_label(ip).h(rems(5.5))),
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
                            .aria_label(text)
                            .h(rems(5.5)),
                    ),
            )
            .child(
                h_flex().child(
                    Button::new("clear-rules")
                        .ghost()
                        .small()
                        .label(l.tr("清空规则", "Clear rules"))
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
