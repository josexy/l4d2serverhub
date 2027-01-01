use super::*;
use crate::ui::{self, form};
use gpui_kit::{
    Div, InteractiveElement, StatefulInteractiveElement, TestSupportExt,
    component::checkbox::Checkbox,
};

fn panel(cx: &App) -> Div {
    ui::inset(cx)
        .w_full()
        .p_4()
        .gap_5()
        .flex_shrink_0()
        .bg(cx.theme().background.opacity(0.4))
}

impl Settings {
    fn operation_button(&self, action: Operation, l: Locale) -> Button {
        let (id, icon, label, progress) = match action {
            Operation::Reload => (
                "reload-settings",
                IconName::RefreshCw,
                Msg::Refresh,
                Msg::Reloading,
            ),
            Operation::Save => ("save-settings", IconName::Save, Msg::Save, Msg::Saving),
            Operation::Export => (
                "export",
                IconName::Download,
                Msg::ExportData,
                Msg::Exporting,
            ),
        };
        Button::new(id)
            .icon(icon)
            .label(l.tr(label))
            .when(self.operation == Some(action), |b| {
                b.loading(true).accessibility_label(l.tr(progress))
            })
    }

    fn network(&self, layout: form::Layout, locked: bool, cx: &Context<Self>) -> Div {
        let l = self.locale(cx);
        let steam = self.draft.server_list_source == ServerListSource::Steam;
        let values = self.network_fields(cx);
        let input = |id, label, state: &Entity<InputState>, error| {
            form::validated_input(id, label, state, error, cx, |v| v.disabled(locked))
        };
        let source = l.tr(Msg::ListSource);
        let http = l.tr(Msg::HttpTimeout);
        let udp = l.tr(Msg::A2sTimeout);
        let method = l.tr(Msg::DetailQuery);
        let display = l.tr(Msg::DetailDisplay);
        let proxy = l.tr(Msg::HttpProxy);
        let mut fields = v_flex().gap_3().flex_shrink_0().child(layout.row(
            source,
            if steam {
                l.tr(Msg::SteamSourceHelp)
            } else {
                l.tr(Msg::PublicSourceHelp)
            },
            self.source.control("source", source, locked, cx),
            cx,
        ));
        if steam {
            let cache = l.tr(Msg::CacheDuration);
            let link = l.tr(Msg::RequestKey);
            let key_label = l.tr(Msg::SteamKey);
            let key_input =
                form::validated_input("steam-key", key_label, &self.key, self.key_error, cx, |v| {
                    v.mask_toggle()
                        .disabled(locked || self.operation == Some(Operation::Save))
                });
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
            let register = ui::ExternalLink::new("register-key", STEAM_REGISTER, link);
            let key = v_flex()
                .min_w_0()
                .gap_1p5()
                .child(key_input)
                .child(h_flex().gap_2().flex_wrap().child(test).child(register));
            fields = fields
                .child(layout.row(key_label, l.tr(Msg::KeyStorageHelp), key, cx))
                .child(layout.row(
                    cache,
                    l.tr(Msg::CacheHelp),
                    input("cache-duration", cache, &self.cache, values.cache.err()),
                    cx,
                ));
        }
        fields
            .child(layout.row(
                http,
                l.tr(Msg::HttpTimeoutHelp),
                input("http-timeout", http, &self.http, values.http.err()),
                cx,
            ))
            .child(layout.row(
                udp,
                l.tr(Msg::A2sTimeoutHelp),
                input("a2s-timeout", udp, &self.udp, values.udp.err()),
                cx,
            ))
            .child(
                layout.row(
                    method,
                    if steam {
                        l.tr(Msg::SteamQueryHelp)
                    } else {
                        l.tr(Msg::DetailQueryHelp)
                    },
                    self.query
                        .control("query-mode", method, steam || locked, cx),
                    cx,
                ),
            )
            .child(layout.row(
                display,
                l.tr(Msg::DetailDisplayHelp),
                self.display.control("display-mode", display, locked, cx),
                cx,
            ))
            .child(
                layout.row(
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
                    cx,
                ),
            )
    }

    fn logging(&self, layout: form::Layout, locked: bool, cx: &Context<Self>) -> Div {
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
        let actions = layout
            .actions()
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
            .child(ui::section_header(
                l.tr(Msg::DiagnosticLogs),
                description,
                None,
                cx,
            ))
            .child(layout.row(logging, l.tr(Msg::EnableLogsHelp), checkbox, cx))
            .child(
                layout.row(
                    level,
                    l.tr(Msg::LogLevelHelp),
                    self.log_level
                        .control("log-level", level, locked || !enabled, cx),
                    cx,
                ),
            )
            .child(actions)
    }

    fn form(&self, layout: form::Layout, locked: bool, cx: &Context<Self>) -> Div {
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
            .child(ui::section_header(
                l.tr(Msg::QueryBehavior),
                l.tr(Msg::QueryBehaviorHelp),
                Some(IconName::Settings),
                cx,
            ))
            .child(
                self.network(layout, freeze_fields, cx)
                    .child(layout.row(
                        theme,
                        l.tr(Msg::ThemeHelp),
                        self.theme.control("appearance", theme, freeze_fields, cx),
                        cx,
                    ))
                    .child(
                        layout.row(
                            language,
                            l.tr(Msg::LanguageHelp),
                            self.language
                                .control("language", language, freeze_fields, cx),
                            cx,
                        ),
                    )
                    .child(self.logging(layout, freeze_fields, cx)),
            );
        let backups = panel(cx).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    self.operation_button(Operation::Export, l)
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
        let layout = form::Layout::new(w);
        ui::page()
            .child(
                ui::page_header(l.tr(Msg::ClientSettings), None, cx)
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
                                self.operation_button(Operation::Reload, l)
                                    .small()
                                    .h_7()
                                    .disabled(locked)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.persist(true, w, cx)),
                                    ),
                            )
                            .child(
                                self.operation_button(Operation::Save, l)
                                    .primary()
                                    .small()
                                    .h_7()
                                    .disabled(locked)
                                    .on_click(
                                        cx.listener(|this, _, w, cx| this.persist(false, w, cx)),
                                    ),
                            ),
                    ),
            )
            .child(
                ui::panel(cx)
                    .when_some(self.error, |v, error| {
                        v.child(ui::inline_error("settings-error", error, cx).px_4().pt_3())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .child(
                                v_flex()
                                    .items_center()
                                    .p_4()
                                    .child(self.form(layout, locked, cx)),
                            )
                            .overflow_y_scrollbar()
                            .id("settings-scroll"),
                    ),
            )
    }
}
