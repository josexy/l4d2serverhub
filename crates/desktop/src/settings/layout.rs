use super::*;
use crate::theme;
use gpui_kit::{
    Div, FontWeight, InteractiveElement, StatefulInteractiveElement, TestSupportExt,
    component::checkbox::Checkbox,
};

// Pair the label width with the gutter used by the offset actions below.
fn setting(
    label: &'static str,
    description: &'static str,
    control: impl IntoElement,
    stacked: bool,
    cx: &App,
) -> Div {
    let labels = v_flex()
        .min_w_0()
        .when(!stacked, |v| v.w(rems(16.5)).flex_shrink_0())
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
                        .disabled(
                            locked
                                || (id == "steam-key" && self.operation == Some(Operation::Save)),
                        )
                        .when(error.is_some(), |v| v.border_color(cx.theme().danger))
                        .bg(cx.theme().group_box),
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
        let source = l.tr(Msg::ListSource);
        let http = l.tr(Msg::HttpTimeout);
        let udp = l.tr(Msg::A2sTimeout);
        let method = l.tr(Msg::DetailQuery);
        let display = l.tr(Msg::DetailDisplay);
        let proxy = l.tr(Msg::HttpProxy);
        let mut fields = v_flex().gap_3().flex_shrink_0().child(setting(
            source,
            if steam {
                l.tr(Msg::SteamSourceHelp)
            } else {
                l.tr(Msg::PublicSourceHelp)
            },
            self.source.control("source", source, locked, cx),
            stacked,
            cx,
        ));
        if steam {
            let cache = l.tr(Msg::CacheDuration);
            let link = l.tr(Msg::RequestKey);
            let key_input = input("steam-key", l.tr(Msg::SteamKey), &self.key, self.key_error);
            let test = Button::new("test-steam")
                .small()
                .h_7()
                .label(if self.testing.is_some() {
                    l.tr(Msg::Testing)
                } else {
                    l.tr(Msg::TestConnection)
                })
                .loading(self.testing.is_some())
                .disabled(self.locked(cx))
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
                    l.tr(Msg::SteamKey),
                    l.tr(Msg::KeyStorageHelp),
                    key,
                    stacked,
                    cx,
                ))
                .child(setting(
                    cache,
                    l.tr(Msg::CacheHelp),
                    input("cache-duration", cache, &self.cache, values.cache.err()),
                    stacked,
                    cx,
                ));
        }
        fields
            .child(setting(
                http,
                l.tr(Msg::HttpTimeoutHelp),
                input("http-timeout", http, &self.http, values.http.err()),
                stacked,
                cx,
            ))
            .child(setting(
                udp,
                l.tr(Msg::A2sTimeoutHelp),
                input("a2s-timeout", udp, &self.udp, values.udp.err()),
                stacked,
                cx,
            ))
            .child(setting(
                method,
                if steam {
                    l.tr(Msg::SteamQueryHelp)
                } else {
                    l.tr(Msg::DetailQueryHelp)
                },
                self.query
                    .control("query-mode", method, steam || locked, cx),
                stacked,
                cx,
            ))
            .child(setting(
                display,
                l.tr(Msg::DetailDisplayHelp),
                self.display.control("display-mode", display, locked, cx),
                stacked,
                cx,
            ))
            .child(setting(
                proxy,
                l.tr(Msg::ProxyHelp),
                v_flex()
                    .gap_2()
                    .child(self.proxy_mode.control("proxy-mode", proxy, locked, cx))
                    .when(self.draft.http_proxy.mode == HttpProxyMode::Custom, |v| {
                        v.child(input(
                            "proxy-url",
                            l.tr(Msg::ProxyUrl),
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
        let logging = l.tr(Msg::EnableLogs);
        let level = l.tr(Msg::LogLevel);
        let description = l.tr(Msg::LogRotationHelp);
        let checkbox = Checkbox::new("logging")
            .checked(enabled)
            .disabled(locked)
            .label(if enabled {
                l.tr(Msg::Enabled)
            } else {
                l.tr(Msg::Disabled)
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
                this.edited();
                cx.notify();
            }));
        let actions = h_flex()
            .flex_wrap()
            .gap_2()
            .when(!stacked, |v| v.ml(rems(17.75)))
            .child(
                Button::new("open-logs")
                    .icon(IconName::FolderOpen)
                    .label(l.tr(Msg::OpenLogs))
                    .disabled(locked)
                    .on_click(
                        cx.listener(|this, _, w, cx| backup::logs(&this.session, false, w, cx)),
                    ),
            )
            .child(
                Button::new("clear-logs")
                    .icon(IconName::Trash)
                    .label(l.tr(Msg::ClearLogs))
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
            .child(section(l.tr(Msg::DiagnosticLogs), description, cx))
            .child(setting(
                logging,
                l.tr(Msg::EnableLogsHelp),
                checkbox,
                stacked,
                cx,
            ))
            .child(setting(
                level,
                l.tr(Msg::LogLevelHelp),
                self.log_level
                    .control("log-level", level, locked || !enabled, cx),
                stacked,
                cx,
            ))
            .child(actions)
    }

    fn form(&self, stacked: bool, locked: bool, cx: &Context<Self>) -> Div {
        let l = self.locale(cx);
        let theme = l.tr(Msg::Theme);
        let language = l.tr(Msg::Language);
        let s = self.session.read(cx);
        let no_replace = locked || s.editing || !s.joining.is_empty() || !s.starring.is_empty();
        // Saving a snapshot locks commands, not the whole form. Avoid flashing
        // every field between disabled and enabled for a short local write.
        let freeze_fields =
            s.importing || self.testing.is_some() || self.operation == Some(Operation::Reload);
        let preferences = panel(cx)
            .gap_4()
            .child(
                h_flex()
                    .gap_3()
                    .child(theme::section_icon(IconName::Settings, cx))
                    .child(section(
                        l.tr(Msg::QueryBehavior),
                        l.tr(Msg::QueryBehaviorHelp),
                        cx,
                    )),
            )
            .child(
                self.network(stacked, freeze_fields, cx)
                    .child(setting(
                        theme,
                        l.tr(Msg::ThemeHelp),
                        self.theme.control("appearance", theme, freeze_fields, cx),
                        stacked,
                        cx,
                    ))
                    .child(setting(
                        language,
                        l.tr(Msg::LanguageHelp),
                        self.language
                            .control("language", language, freeze_fields, cx),
                        stacked,
                        cx,
                    ))
                    .child(self.logging(stacked, freeze_fields, cx)),
            );
        let backups = panel(cx).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    Button::new("export")
                        .icon(IconName::Download)
                        .label(l.tr(Msg::ExportData))
                        .when(self.operation == Some(Operation::Export), |b| {
                            b.loading(true).accessibility_label(l.tr(Msg::Exporting))
                        })
                        .disabled(no_replace)
                        .on_click(cx.listener(|this, _, w, cx| this.export(w, cx))),
                )
                .child(
                    Button::new("import")
                        .icon(IconName::Upload)
                        .label(l.tr(Msg::ImportData))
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
                theme::heading(l.tr(Msg::ClientSettings))
                    .child(div().flex_1())
                    .when_some(self.feedback.as_ref(), |heading, (action, _)| {
                        let text = if *action == Operation::Reload {
                            l.tr(Msg::SettingsReloaded)
                        } else {
                            l.tr(Msg::SettingsSaved)
                        };
                        heading.child(
                            div()
                                .id("settings-feedback")
                                .test_support()
                                .role(gpui_kit::Role::Status)
                                .aria_label(text)
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .text_color(cx.theme().success)
                                .child(text),
                        )
                    })
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new("reload-settings")
                                    .small()
                                    .h_7()
                                    .icon(IconName::RefreshCw)
                                    .label(l.tr(Msg::Refresh))
                                    .when(self.operation == Some(Operation::Reload), |b| {
                                        b.loading(true).accessibility_label(l.tr(Msg::Reloading))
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
                                    .label(l.tr(Msg::Save))
                                    .when(self.operation == Some(Operation::Save), |b| {
                                        b.loading(true).accessibility_label(l.tr(Msg::Saving))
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
