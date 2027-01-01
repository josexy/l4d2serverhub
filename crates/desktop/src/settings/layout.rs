use super::*;
use crate::theme;
use gpui_kit::{
    Div, FontWeight, InteractiveElement, StatefulInteractiveElement, TestSupportExt,
    component::checkbox::Checkbox,
};

// At the default 16px rem the label column is 220px and the gutter is 20px.
fn setting(
    label: &'static str,
    description: &'static str,
    control: impl IntoElement,
    stacked: bool,
    cx: &App,
) -> Div {
    let labels = v_flex()
        .min_w_0()
        .when(!stacked, |v| v.w(rems(13.75)).flex_shrink_0())
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(rems(1.3125))
                .child(label),
        )
        .child(
            div()
                .text_xs()
                .line_height(rems(1.))
                .text_color(cx.theme().muted_foreground)
                .child(description),
        );
    let row = if stacked {
        v_flex().gap_2()
    } else {
        h_flex().items_start().gap_5()
    };
    row.flex_shrink_0().child(labels).child(control)
}

fn section(title: &'static str, help: &'static str, cx: &App) -> Div {
    v_flex()
        .min_w_0()
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .line_height(rems(1.5))
                .child(title),
        )
        .child(
            div()
                .text_sm()
                .line_height(rems(1.25))
                .text_color(cx.theme().muted_foreground)
                .child(help),
        )
}

fn panel(cx: &App) -> Div {
    let t = cx.theme();
    v_flex()
        .w_full()
        .p_4()
        .gap_5()
        .flex_shrink_0()
        .rounded(t.radius * 1.25)
        .border_1()
        .border_color(t.border)
        .bg(t.background.opacity(0.4))
}

impl Settings {
    fn network(&self, stacked: bool, locked: bool, cx: &Context<Self>) -> Div {
        let l = self.locale(cx);
        let steam = self.draft.server_list_source == ServerListSource::Steam;
        let values = self.network_fields(cx);
        let input = |id: &'static str,
                     label: &'static str,
                     state: &Entity<InputState>,
                     error: Option<&'static str>| {
            v_flex()
                .w(rems(14.))
                .max_w_full()
                .gap_1()
                .child(
                    Input::new(state)
                        .id(id)
                        .aria_label(label)
                        .when(id == "steam-key", |input| input.mask_toggle())
                        .disabled(locked)
                        .when(error.is_some(), |v| v.border_color(cx.theme().danger))
                        .bg(cx.theme().transparent),
                )
                .when_some(error, |v, message| {
                    v.child(
                        div()
                            .id(format!("{id}-error"))
                            .test_support()
                            .role(gpui_kit::Role::Alert)
                            .aria_label(message)
                            .text_xs()
                            .text_color(cx.theme().danger)
                            .child(message),
                    )
                })
        };
        let source = l.tr("服务器列表来源", "Server list source");
        let http = l.tr("HTTP 超时", "HTTP timeout");
        let udp = l.tr("A2S UDP 超时", "A2S UDP timeout");
        let method = l.tr("详情查询方式", "Details query method");
        let display = l.tr("详情显示方式", "Details display");
        let proxy = l.tr("HTTP 代理", "HTTP proxy");
        let mut fields = v_flex().gap_5().flex_shrink_0().child(setting(
            source,
            if steam {
                l.tr(
                    "仅访问 Steam，失败时不切换来源。",
                    "Fetch the list directly from Steam. No third-party fallback.",
                )
            } else {
                l.tr(
                    "使用现有公共服务器列表，无需 Key。",
                    "Use the public server list without a key.",
                )
            },
            self.source.control("source", source, locked, cx),
            stacked,
            cx,
        ));
        if steam {
            let cache = l.tr("列表缓存时间（秒）", "List cache (seconds)");
            let link = l.tr("申请 Key", "Get a key");
            let key_input = input("steam-key", "Steam Web API Key", &self.key, self.key_error);
            let test = Button::new("test-steam")
                .small()
                .h_7()
                .label(if self.testing.is_some() {
                    l.tr("正在测试…", "Testing…")
                } else {
                    l.tr("测试连接", "Test connection")
                })
                .loading(self.testing.is_some())
                .disabled(locked)
                .on_click(cx.listener(|this, _, w, cx| this.test_key(w, cx)));
            let register =
                crate::shell::external_link("register-key", STEAM_REGISTER, link, link, cx);
            let key = v_flex()
                .min_w_0()
                .gap_1p5()
                .child(key_input)
                .child(h_flex().gap_2().flex_wrap().child(test).child(register));
            fields = fields
                .child(setting(
                    "Steam Web API Key",
                    l.tr(
                        "存入系统凭据库，不随备份导出。",
                        "Saved in your system credential store and excluded from backups.",
                    ),
                    key,
                    stacked,
                    cx,
                ))
                .child(setting(
                    cache,
                    l.tr(
                        "手动刷新会跳过缓存。",
                        "Search and page through cached results. Refresh always requests a new list.",
                    ),
                    input("cache-duration", cache, &self.cache, values.cache.err()),
                    stacked,
                    cx,
                ));
        }
        fields
            .child(setting(
                http,
                l.tr(
                    "上游 HTTP 请求允许使用的毫秒数。",
                    "Milliseconds allowed for upstream HTTP requests.",
                ),
                input("http-timeout", http, &self.http, values.http.err()),
                stacked,
                cx,
            ))
            .child(setting(
                udp,
                l.tr(
                    "直接 A2S UDP 请求允许使用的毫秒数。",
                    "Milliseconds allowed for direct A2S UDP requests.",
                ),
                input("a2s-timeout", udp, &self.udp, values.udp.err()),
                stacked,
                cx,
            ))
            .child(setting(
                method,
                if steam {
                    l.tr(
                        "详情、收藏和历史均使用 A2S UDP。",
                        "Details, favorites and history use direct A2S UDP queries.",
                    )
                } else {
                    l.tr(
                        "A2S UDP 查询服务器详情更快，且不使用 HTTP 代理。",
                        "A2S UDP is faster for server details and does not use the HTTP proxy.",
                    )
                },
                self.query
                    .control("query-mode", method, steam || locked, cx),
                stacked,
                cx,
            ))
            .child(setting(
                display,
                l.tr(
                    "选择在右侧面板或独立窗口中打开服务器详情。",
                    "Choose whether server details open in the side panel or separate windows.",
                ),
                self.display.control("display-mode", display, locked, cx),
                stacked,
                cx,
            ))
            .child(setting(
                proxy,
                l.tr(
                    "用于上游服务器列表 HTTP 请求的代理。",
                    "Proxy used for upstream server list HTTP requests.",
                ),
                v_flex()
                    .gap_2()
                    .child(self.proxy_mode.control("proxy-mode", proxy, locked, cx))
                    .when(self.draft.http_proxy.mode == HttpProxyMode::Custom, |v| {
                        v.child(input(
                            "proxy-url",
                            l.tr("代理地址", "Proxy URL"),
                            &self.proxy,
                            values.proxy.err(),
                        ))
                    }),
                stacked,
                cx,
            ))
    }

    fn logging(&self, stacked: bool, locked: bool, cx: &Context<Self>) -> Div {
        let l = self.locale(cx);
        let t = cx.theme();
        let enabled = self.draft.logging.enabled;
        let logging = l.tr("启用日志", "Enable logs");
        let level = l.tr("日志级别", "Log level");
        let description = l.tr(
            "将故障排查日志写入应用日志目录。单文件达到 5 MiB 后轮转，保留最近 5 个文件。",
            "Write troubleshooting logs to the app log directory. Files rotate at 5 MiB and keep the latest 5 files.",
        );
        let checkbox = Checkbox::new("logging")
            .checked(enabled)
            .disabled(locked)
            .label(if enabled {
                l.tr("已启用", "Enabled")
            } else {
                l.tr("已禁用", "Disabled")
            })
            .accessibility_label(logging)
            .px_3()
            .py_2()
            .rounded(t.radius)
            .bg(t.background.opacity(0.6))
            .border_1()
            .border_color(t.border)
            .on_change(cx.listener(|this, value, _, cx| {
                this.draft.logging.enabled = *value;
                cx.notify();
            }));
        let actions = h_flex()
            .flex_wrap()
            .gap_2()
            .when(!stacked, |v| v.ml(rems(15.)))
            .child(
                Button::new("open-logs")
                    .icon(IconName::FolderOpen)
                    .label(l.tr("打开日志文件夹", "Open log folder"))
                    .disabled(locked)
                    .on_click(
                        cx.listener(|this, _, w, cx| backup::logs(&this.session, false, w, cx)),
                    ),
            )
            .child(
                Button::new("clear-logs")
                    .icon(IconName::Trash)
                    .label(l.tr("清空日志", "Clear logs"))
                    .disabled(locked)
                    .on_click(
                        cx.listener(|this, _, w, cx| backup::confirm_clear(&this.session, w, cx)),
                    ),
            );
        v_flex()
            .gap_5()
            .flex_shrink_0()
            .pt_5()
            .border_t_1()
            .border_color(t.border)
            .child(section(
                l.tr("诊断日志", "Diagnostic logging"),
                description,
                cx,
            ))
            .child(setting(
                logging,
                l.tr(
                    "保存设置后开始记录诊断日志。",
                    "Start recording diagnostic logs when you save settings.",
                ),
                checkbox,
                stacked,
                cx,
            ))
            .child(setting(
                level,
                l.tr(
                    "更详细的级别可能包含更多上游诊断信息。",
                    "Higher detail levels can include larger upstream diagnostics.",
                ),
                self.log_level
                    .control("log-level", level, locked || !enabled, cx),
                stacked,
                cx,
            ))
            .child(actions)
    }

    fn form(&self, stacked: bool, locked: bool, cx: &Context<Self>) -> Div {
        let l = self.locale(cx);
        let theme = l.tr("主题", "Theme");
        let language = l.tr("语言", "Language");
        let s = self.session.read(cx);
        let no_replace = locked || s.editing || !s.joining.is_empty() || !s.starring.is_empty();
        let preferences = panel(cx)
            .gap_4()
            .child(
                h_flex()
                    .gap_3()
                    .child(theme::section_icon(IconName::Settings, cx))
                    .child(section(
                        l.tr("查询行为", "Query behavior"),
                        l.tr(
                            "调整应用查询服务器列表和详情数据的方式。",
                            "Tune how the app queries server list and detail data.",
                        ),
                        cx,
                    )),
            )
            .child(
                self.network(stacked, locked, cx)
                    .child(setting(
                        theme,
                        l.tr("桌面应用的外观。", "Visual appearance of the desktop app."),
                        self.theme.control("appearance", theme, locked, cx),
                        stacked,
                        cx,
                    ))
                    .child(setting(
                        language,
                        l.tr("界面显示语言。", "Display language for the interface."),
                        self.language.control("language", language, locked, cx),
                        stacked,
                        cx,
                    ))
                    .child(self.logging(stacked, locked, cx)),
            );
        let backups = panel(cx).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("export")
                        .icon(IconName::Download)
                        .label(l.tr("导出数据", "Export data"))
                        .when(self.operation == Some(Operation::Export), |b| {
                            b.loading(true)
                                .accessibility_label(l.tr("正在导出…", "Exporting…"))
                        })
                        .disabled(no_replace)
                        .on_click(cx.listener(|this, _, w, cx| this.export(w, cx))),
                )
                .child(
                    Button::new("import")
                        .icon(IconName::Upload)
                        .label(l.tr("导入数据", "Import data"))
                        .disabled(no_replace)
                        .on_click(
                            cx.listener(|this, _, w, cx| backup::import(&this.session, w, cx)),
                        ),
                ),
        );
        v_flex()
            .w_full()
            .max_w(rems(56.))
            .gap_4()
            .child(preferences)
            .child(backups)
    }
}

impl Render for Settings {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale(cx);
        let locked = self.locked(cx);
        let stacked = w.viewport_size().width < w.rem_size() * 48.;
        theme::page()
            .child(
                theme::heading(l.tr("客户端设置", "Client settings"))
                    .child(div().flex_1())
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("reload-settings")
                                    .small()
                                    .h_7()
                                    .icon(IconName::RefreshCw)
                                    .label(l.tr("刷新", "Refresh"))
                                    .when(self.operation == Some(Operation::Reload), |b| {
                                        b.loading(true)
                                            .accessibility_label(l.tr("正在刷新…", "Refreshing…"))
                                    })
                                    .disabled(locked)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.persist(true, w, cx)),
                                    ),
                            )
                            .child(
                                Button::new("save-settings")
                                    .primary()
                                    .small()
                                    .h_7()
                                    .icon(IconName::Save)
                                    .label(l.tr("保存", "Save"))
                                    .when(self.operation == Some(Operation::Save), |b| {
                                        b.loading(true)
                                            .accessibility_label(l.tr("正在保存…", "Saving…"))
                                    })
                                    .disabled(locked)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.persist(false, w, cx)),
                                    ),
                            ),
                    ),
            )
            .child(
                theme::panel(cx)
                    .when_some(self.error, |v, error| {
                        v.child(
                            div()
                                .px_4()
                                .pt_3()
                                .text_color(cx.theme().danger)
                                .child(error),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(
                                v_flex()
                                    .items_center()
                                    .p_4()
                                    .child(self.form(stacked, locked, cx)),
                            )
                            .overflow_y_scrollbar()
                            .id("settings-scroll"),
                    ),
            )
    }
}
