#[cfg(test)]
mod tests;

use crate::{
    assets::{LOGO, TITLE_ICON},
    browser::Browser,
    locale::{Locale, Msg},
    models::ThemePreference,
    saved::Saved,
    session::{PreferencesChanged, Session, failed_task},
    settings::Settings,
    ui,
    window::NAME,
};
use gpui_kit::component::{Disableable, notification::Notification};
use gpui_kit::{
    App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Selectable, Theme, ThemeMode, TitleBar,
        button::{Button, ButtonVariants as _},
        h_flex,
        scroll::ScrollableElement as _,
        v_flex,
    },
    div, img,
    prelude::FluentBuilder as _,
    rems,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Servers,
    Favorites,
    History,
    Settings,
    About,
}

impl Page {
    fn item(self, locale: Locale) -> (&'static str, &'static str, IconName) {
        match self {
            Self::Servers => ("servers", locale.tr(Msg::Servers), IconName::Server),
            Self::Favorites => ("favorites", locale.tr(Msg::Favorites), IconName::Star),
            Self::History => ("history", locale.tr(Msg::History), IconName::RotateCcwClock),
            Self::Settings => ("settings", locale.tr(Msg::Settings), IconName::Settings),
            Self::About => ("about", locale.tr(Msg::About), IconName::Info),
        }
    }
}

pub(crate) struct Shell {
    pub(crate) platform: Option<crate::platform::Platform>,
    page: Page,
    browser: Entity<Browser>,
    favorites: Entity<Saved>,
    history: Entity<Saved>,
    settings: Entity<Settings>,
    locale: Locale,
    theme: ThemePreference,
    session: Entity<Session>,
    _subscriptions: Vec<Subscription>,
}

fn apply_theme(theme: &ThemePreference, window: &mut Window, cx: &mut App) {
    let mode = match theme {
        ThemePreference::Light => ThemeMode::Light,
        ThemePreference::Dark => ThemeMode::Dark,
        ThemePreference::System => window.appearance().into(),
    };
    // Theme::change reloads the palette and refreshes every window, even
    // when the resolved mode is already active.
    if cx.theme().mode != mode {
        Theme::change(mode, Some(window), cx);
    }
}

impl Shell {
    pub(crate) fn new(
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let locale = session.read(cx).locale;
        gpui_kit::component::set_locale(locale.kit_locale());
        let theme = session.read(cx).settings.theme.clone();
        apply_theme(&theme, window, cx);
        let browser = cx.new(|cx| Browser::new(session.clone(), window, cx));
        let favorites =
            cx.new(|cx| Saved::new(hub_core::SavedList::Favorites, session.clone(), window, cx));
        let history =
            cx.new(|cx| Saved::new(hub_core::SavedList::History, session.clone(), window, cx));
        let settings = cx.new(|cx| Settings::new(session.clone(), window, cx));
        if window.focused(cx).is_none() {
            cx.focus_view(&browser, window);
        }
        let appearance = cx.observe_window_appearance(window, |this, window, cx| {
            if this.theme == ThemePreference::System {
                apply_theme(&this.theme, window, cx);
            }
        });
        let preferences = cx.subscribe_in(
            &session,
            window,
            |this, session, _: &PreferencesChanged, window, cx| {
                let data = session.read(cx);
                let theme = data.settings.theme.clone();
                if this.locale != data.locale {
                    this.locale = data.locale;
                    gpui_kit::component::set_locale(this.locale.kit_locale());
                }
                if this.theme != theme {
                    this.theme = theme;
                    apply_theme(&this.theme, window, cx);
                }
                cx.notify();
            },
        );
        let state = cx.observe(&session, |_, _, cx| cx.notify());
        Self {
            platform: None,
            page: Page::Servers,
            browser,
            favorites,
            history,
            settings,
            locale,
            theme,
            session,
            _subscriptions: vec![appearance, preferences, state],
        }
    }

    fn save_theme(&self, next: ThemePreference, window: &Window, cx: &mut Context<Self>) {
        self.session.update(cx, |state, cx| {
            if state.saving || state.importing {
                return;
            }
            state.saving = true;
            cx.notify();
            let core = state.hub.clone();
            let task = state
                .runtime
                .spawn(async move { core.update_settings(move |s| s.theme = next, None).await });
            let handle = window.window_handle();
            cx.spawn(async move |this, cx| {
                let result = task.await.map_err(failed_task).and_then(|r| r);
                let _ = this.update(cx, |state, cx| {
                    state.saving = false;
                    match result {
                        Ok(saved) => state.sync_settings(saved, false, false, cx),
                        Err(err) => {
                            crate::session::alert(
                                handle,
                                Notification::error(state.locale.error(&err)),
                                cx,
                            );
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
        });
    }

    fn navigation_item(&self, page: Page, short: bool, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (id, label, icon) = page.item(self.locale);
        let selected = self.page == page;
        let t = cx.theme();
        h_flex()
            .relative()
            .w_full()
            .flex_shrink_0()
            .px_2p5()
            .when(selected, |row| {
                row.child(
                    div()
                        .absolute()
                        .left_0()
                        .w(rems(0.1875))
                        .h_5()
                        .rounded_r(t.radius_tokens().sm)
                        .bg(t.primary),
                )
            })
            .child(
                Button::new(id)
                    .ghost()
                    .selected(selected)
                    .aria_selected(selected)
                    .accessibility_label(label)
                    .tooltip(label)
                    .w_full()
                    .h(if short { rems(2.875) } else { rems(3.75) })
                    .px_0()
                    .rounded(t.radius_lg)
                    .text_color(t.sidebar_foreground)
                    .when(selected, |b| {
                        b.bg(t.sidebar_accent)
                            .text_color(t.sidebar_accent_foreground)
                    })
                    .child(
                        v_flex()
                            .items_center()
                            .gap_1()
                            .child(Icon::new(icon).size_5())
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                                    .child(label),
                            ),
                    )
                    .on_click(cx.listener(move |this, _, w, cx| {
                        if this.page == page {
                            return;
                        }
                        match this.page {
                            Page::Favorites => this.favorites.update(cx, |s, _| s.leave()),
                            Page::History => this.history.update(cx, |s, _| s.leave()),
                            Page::Settings => this.settings.update(cx, |s, cx| s.leave(w, cx)),
                            _ => {}
                        }
                        match page {
                            Page::Servers => cx.focus_view(&this.browser, w),
                            Page::Favorites => cx.focus_view(&this.favorites, w),
                            Page::History => cx.focus_view(&this.history, w),
                            Page::Settings => this.settings.update(cx, |s, cx| s.enter(w, cx)),
                            Page::About => {}
                        }
                        this.page = page;
                        cx.notify();
                    })),
            )
    }

    fn sidebar(&self, short: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let l = self.locale;
        let (icon, label, next) = match self.theme {
            ThemePreference::System => (
                IconName::Monitor,
                l.tr(Msg::UseLightTheme),
                ThemePreference::Light,
            ),
            ThemePreference::Light => (
                IconName::Sun,
                l.tr(Msg::UseDarkTheme),
                ThemePreference::Dark,
            ),
            ThemePreference::Dark => (
                IconName::Moon,
                l.tr(Msg::UseSystemTheme),
                ThemePreference::System,
            ),
        };
        v_flex()
            .id("navigation")
            .role(gpui_kit::Role::Navigation)
            .aria_label(l.tr(Msg::Navigation))
            .w_20()
            .flex_shrink_0()
            .items_center()
            .bg(cx.theme().sidebar)
            .border_r_1()
            .border_color(cx.theme().sidebar_border)
            .pt(rems(1.4375))
            .pb_3()
            .gap_2()
            .when(short, |v| v.py_2().gap_1())
            .child(
                img(LOGO)
                    .size(rems(2.625))
                    .flex_shrink_0()
                    .when(!short, |logo| logo.mb(rems(1.3125))),
            )
            .children(
                [Page::Servers, Page::Favorites, Page::History]
                    .map(|page| self.navigation_item(page, short, cx)),
            )
            .child(div().flex_1())
            .children(
                [Page::Settings, Page::About].map(|page| self.navigation_item(page, short, cx)),
            )
            .child(
                ui::icon_button("theme", icon, label)
                    .ghost()
                    .disabled(self.session.read(cx).saving || self.session.read(cx).importing)
                    .text_color(cx.theme().sidebar_foreground)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.save_theme(next.clone(), window, cx);
                    })),
            )
    }

    fn about(&self, cx: &App) -> impl IntoElement {
        let l = self.locale;
        let repo = env!("CARGO_PKG_REPOSITORY");
        let t = cx.theme();
        let version = env!("CARGO_PKG_VERSION");
        ui::page()
            .child(ui::page_header(NAME, Some(format!("v{version}")), cx))
            .child(
                ui::panel(cx)
                    .items_center()
                    .p_4()
                    .child(
                        ui::inset(cx)
                            .w_full()
                            .flex_shrink_0()
                            .max_w(rems(42.))
                            .gap_4()
                            .p_4()
                            .bg(t.background.opacity(0.3))
                            .child(ui::section_header(
                                NAME,
                                l.tr(Msg::AboutDescription),
                                Some(IconName::Info),
                                cx,
                            ))
                            .child(
                                ui::property_row(l.tr(Msg::Version), rems(9.375), cx)
                                    .pt_4()
                                    .gap_4()
                                    .border_t_1()
                                    .border_color(t.border)
                                    .child(
                                        div()
                                            .id("about-version")
                                            .test_support()
                                            .font_family(t.mono_font_family.clone())
                                            .text_xs()
                                            .child(version),
                                    ),
                            )
                            .child(
                                ui::property_row(l.tr(Msg::Repository), rems(9.375), cx)
                                    .gap_4()
                                    .child(
                                        ui::ExternalLink::new(
                                            "repository",
                                            repo,
                                            l.tr(Msg::ProjectRepository),
                                        )
                                        .show_url(),
                                    ),
                            ),
                    )
                    .overflow_y_scrollbar(),
            )
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let compact = window.viewport_size().width < window.rem_size() * 69.;
        let short = window.viewport_size().height < window.rem_size() * 34.;
        let bar = TitleBar::new()
            .on_close_window(cx.listener(|this, _, w, cx| {
                if let Some(platform) = &this.platform {
                    platform.close(w, cx);
                } else {
                    w.remove_window();
                }
            }))
            .child(
                h_flex()
                    .gap_2()
                    .text_xs()
                    .child(img(TITLE_ICON).size_4())
                    .child(NAME),
            );
        let view = v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_sm()
            .child(bar);
        #[cfg(windows)]
        let view = view.font(crate::theme::ui_font(cx));
        #[cfg(all(windows, feature = "driver"))]
        let view = {
            view.on_action(|_: &crate::window::CheckVisibility, window, cx| {
                crate::window::set_visible(window, false);
                window
                    .spawn(cx, async |cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_millis(900))
                            .await;
                        let _ = cx.update(|window, _| {
                            crate::window::set_visible(window, true);
                            window.activate_window();
                        });
                    })
                    .detach();
            })
        };
        view.child(
            h_flex()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .child(self.sidebar(short, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .px_6()
                        .py_3()
                        .when(compact, |v| v.px_4().py_2p5())
                        .child(match self.page {
                            Page::Favorites => self.favorites.clone().into_any_element(),
                            Page::History => self.history.clone().into_any_element(),
                            Page::About => self.about(cx).into_any_element(),
                            Page::Settings => self.settings.clone().into_any_element(),
                            Page::Servers => self.browser.clone().into_any_element(),
                        }),
                ),
        )
    }
}
