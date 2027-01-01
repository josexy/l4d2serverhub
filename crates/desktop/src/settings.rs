mod backup;
mod layout;
#[cfg(test)]
mod tests;

use crate::{
    locale::{Locale, Msg},
    models::{
        AppSettings, HttpProxyMode, LanguagePreference, LogLevel, ServerDetailsDisplayMode,
        ServerDetailsQueryMode, ServerListSource, ThemePreference,
    },
    picker::Picker,
    session::{PreferencesChanged, Session, failed_task},
};
use gpui_kit::{
    App, AppContext, Context, Entity, Focusable, IntoElement, ParentElement, Render, Styled,
    Subscription, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme, Disableable, Sizable, WindowExt,
        button::{Button, ButtonVariants},
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        scroll::ScrollableElement,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    rems,
};
use hub_core::errors::{AppError, AppResult};
use tokio_util::task::AbortOnDropHandle;

pub(crate) const STEAM_REGISTER: &str = "https://steamcommunity.com/dev/apikey";

// Both the inline hints and the save/test commands use the same parsed fields.
struct NetworkFields {
    http: Result<u64, &'static str>,
    udp: Result<u64, &'static str>,
    cache: Result<u64, &'static str>,
    proxy: Result<crate::models::HttpProxySettings, &'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Save,
    Reload,
    Export,
}

pub(crate) struct Settings {
    session: Entity<Session>,
    source: Picker<ServerListSource>,
    query: Picker<ServerDetailsQueryMode>,
    display: Picker<ServerDetailsDisplayMode>,
    proxy_mode: Picker<HttpProxyMode>,
    theme: Picker<ThemePreference>,
    language: Picker<LanguagePreference>,
    log_level: Picker<LogLevel>,
    draft: AppSettings,
    previous_theme: ThemePreference,
    http: Entity<InputState>,
    udp: Entity<InputState>,
    cache: Entity<InputState>,
    proxy: Entity<InputState>,
    key: Entity<InputState>,
    key_subscription: Subscription,
    key_error: Option<&'static str>,
    has_key: Option<bool>,
    checking: Option<Task<()>>,
    testing: Option<Task<()>>,
    operation: Option<Operation>,
    feedback: Option<(Operation, Task<()>)>,
    edit_revision: u64,
    error: Option<&'static str>,
    _subscriptions: Vec<Subscription>,
}

// Steam forces direct queries without replacing the user's third-party preference.
fn query_mode(draft: &AppSettings) -> ServerDetailsQueryMode {
    if draft.use_a2s() {
        ServerDetailsQueryMode::A2sUdp
    } else {
        ServerDetailsQueryMode::Http
    }
}

fn key_placeholder(locale: Locale, saved: bool) -> &'static str {
    if saved {
        locale.tr(Msg::SavedKeyPlaceholder)
    } else {
        locale.tr(Msg::KeyPlaceholder)
    }
}

fn key_feedback(locale: Locale, error: &AppError) -> &'static str {
    match error {
        AppError::SteamKeyMissing => locale.tr(Msg::EnterSteamKey),
        _ => locale.error(error),
    }
}

impl Settings {
    pub(crate) fn new(
        session: Entity<Session>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let draft = session.read(cx).settings.clone();
        let l = session.read(cx).locale;
        let (key, key_subscription) = Self::key_input(key_placeholder(l, false), window, cx);
        let subscriptions = vec![
            cx.observe(&session, |_, _, cx| cx.notify()),
            cx.subscribe_in(
                &session,
                window,
                |this, state, event: &PreferencesChanged, w, cx| {
                    let saved = &state.read(cx).settings;
                    if event.imported {
                        this.reset(saved.clone(), w, cx);
                    } else {
                        // A quick theme change should follow the sidebar unless this field is dirty.
                        if this.draft.theme == this.previous_theme {
                            this.draft.theme = saved.theme.clone();
                        }
                        this.previous_theme = saved.theme.clone();
                        this.sync_pickers(w, cx);
                    }
                    cx.notify();
                },
            ),
        ];
        let mut settings = Self {
            session,
            source: Picker::new(
                &[
                    (ServerListSource::ThirdParty, Msg::ThirdPartySource),
                    (ServerListSource::Steam, Msg::SteamSource),
                ],
                &draft.server_list_source,
                l,
                window,
                cx,
                |this, source, w, cx| {
                    if this.draft.server_list_source == source {
                        return;
                    }
                    this.draft.server_list_source = source;
                    this.edited();
                    this.query
                        .sync(&query_mode(&this.draft), this.locale(cx), w, cx);
                    if source == ServerListSource::Steam {
                        this.enter(w, cx);
                    } else {
                        this.leave(w, cx);
                    }
                },
            ),
            query: Picker::new(
                &[
                    (ServerDetailsQueryMode::A2sUdp, Msg::QueryUdp),
                    (ServerDetailsQueryMode::Http, Msg::QueryHttp),
                ],
                &query_mode(&draft),
                l,
                window,
                cx,
                |this, value, _, _| {
                    this.draft.server_details_query_mode = value;
                    this.edited();
                },
            ),
            display: Picker::new(
                &[
                    (ServerDetailsDisplayMode::SidePanel, Msg::SidePanel),
                    (ServerDetailsDisplayMode::Window, Msg::SeparateWindow),
                ],
                &draft.server_details_display_mode,
                l,
                window,
                cx,
                |this, value, _, _| {
                    this.draft.server_details_display_mode = value;
                    this.edited();
                },
            ),
            proxy_mode: Picker::new(
                &[
                    (HttpProxyMode::None, Msg::ProxyOff),
                    (HttpProxyMode::System, Msg::ProxySystem),
                    (HttpProxyMode::Custom, Msg::ProxyCustom),
                ],
                &draft.http_proxy.mode,
                l,
                window,
                cx,
                |this, value, _, _| {
                    this.draft.http_proxy.mode = value;
                    this.edited();
                },
            ),
            theme: Picker::new(
                &[
                    (ThemePreference::System, Msg::FollowSystem),
                    (ThemePreference::Light, Msg::Light),
                    (ThemePreference::Dark, Msg::Dark),
                ],
                &draft.theme,
                l,
                window,
                cx,
                |this, value, _, _| {
                    this.draft.theme = value;
                    this.edited();
                },
            ),
            language: Picker::new(
                &[
                    (LanguagePreference::System, Msg::FollowSystem),
                    (LanguagePreference::En, Msg::English),
                    (LanguagePreference::ZhCn, Msg::SimplifiedChinese),
                ],
                &draft.language,
                l,
                window,
                cx,
                |this, value, _, _| {
                    this.draft.language = value;
                    this.edited();
                },
            ),
            log_level: Picker::new(
                &[
                    (LogLevel::Error, Msg::LogError),
                    (LogLevel::Warn, Msg::LogWarning),
                    (LogLevel::Info, Msg::LogInfo),
                    (LogLevel::Debug, Msg::LogDebug),
                    (LogLevel::Trace, Msg::LogTrace),
                ],
                &draft.logging.level,
                l,
                window,
                cx,
                |this, value, _, _| {
                    this.draft.logging.level = value;
                    this.edited();
                },
            ),
            previous_theme: draft.theme.clone(),
            http: cx.new(|cx| {
                InputState::new(window, cx).default_value(draft.http_timeout_ms.to_string())
            }),
            udp: cx.new(|cx| {
                InputState::new(window, cx).default_value(draft.a2s_timeout_ms.to_string())
            }),
            cache: cx.new(|cx| {
                InputState::new(window, cx).default_value(draft.steam_cache_seconds.to_string())
            }),
            proxy: cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder("http://127.0.0.1:7890")
                    .default_value(draft.http_proxy.custom_url.clone())
            }),
            key,
            key_subscription,
            key_error: None,
            draft,
            has_key: None,
            checking: None,
            testing: None,
            operation: None,
            feedback: None,
            edit_revision: 0,
            error: None,
            _subscriptions: subscriptions,
        };
        for input in [
            &settings.http,
            &settings.udp,
            &settings.cache,
            &settings.proxy,
        ] {
            settings
                ._subscriptions
                .push(cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.edited();
                        cx.notify();
                    }
                }));
        }
        settings
    }

    fn edited(&mut self) {
        self.edit_revision = self.edit_revision.wrapping_add(1);
        self.feedback.take();
        self.error = None;
    }

    fn locale(&self, cx: &App) -> Locale {
        self.session.read(cx).locale
    }

    fn locked(&self, cx: &App) -> bool {
        let session = self.session.read(cx);
        self.operation.is_some() || self.testing.is_some() || session.saving || session.importing
    }

    fn sync_pickers(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let l = self.locale(cx);
        self.source.sync(&self.draft.server_list_source, l, w, cx);
        self.query.sync(&query_mode(&self.draft), l, w, cx);
        self.display
            .sync(&self.draft.server_details_display_mode, l, w, cx);
        self.proxy_mode.sync(&self.draft.http_proxy.mode, l, w, cx);
        self.theme.sync(&self.draft.theme, l, w, cx);
        self.language.sync(&self.draft.language, l, w, cx);
        self.log_level.sync(&self.draft.logging.level, l, w, cx);
    }

    fn key_input(
        placeholder: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let key = cx.new(|cx| InputState::new(w, cx).masked(true).placeholder(placeholder));
        let subscription = cx.subscribe(&key, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.edited();
                this.key_error = None;
                cx.notify();
            }
        });
        (key, subscription)
    }

    fn clear_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.testing.take();
        self.key_error = None;
        // Discard the edit history and mask-toggle state together with the draft.
        let placeholder = key_placeholder(self.locale(cx), self.has_key == Some(true));
        (self.key, self.key_subscription) = Self::key_input(placeholder, w, cx);
    }

    pub(crate) fn leave(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.feedback.take();
        self.checking.take();
        self.clear_key(w, cx);
        self.error = None;
        cx.notify();
    }

    pub(crate) fn enter(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.draft.server_list_source != ServerListSource::Steam {
            return;
        }
        let s = self.session.read(cx);
        let core = s.hub.clone();
        let task = AbortOnDropHandle::new(s.runtime.spawn(async move { core.has_key().await }));
        self.checking = Some(cx.spawn_in(w, async move |this, cx| {
            let presence = task.await.map_err(failed_task).and_then(|v| v);
            let _ = this.update_in(cx, |this, w, cx| {
                this.checking.take();
                match presence {
                    Ok(v) => this.has_key = Some(v),
                    Err(e) => {
                        this.has_key = None;
                        this.key_error = Some(this.locale(cx).error(&e));
                    }
                }
                let placeholder = key_placeholder(this.locale(cx), this.has_key == Some(true));
                this.key
                    .update(cx, |key, cx| key.set_placeholder(placeholder, w, cx));
                cx.notify();
            });
        }));
    }

    fn reset(&mut self, data: AppSettings, w: &mut Window, cx: &mut Context<Self>) {
        self.error = None;
        self.clear_key(w, cx);
        self.checking.take();
        self.previous_theme = data.theme.clone();
        self.http.update(cx, |s, cx| {
            s.set_value(data.http_timeout_ms.to_string(), w, cx)
        });
        self.udp.update(cx, |s, cx| {
            s.set_value(data.a2s_timeout_ms.to_string(), w, cx)
        });
        self.cache.update(cx, |s, cx| {
            s.set_value(data.steam_cache_seconds.to_string(), w, cx)
        });
        self.proxy.update(cx, |s, cx| {
            s.set_value(data.http_proxy.custom_url.clone(), w, cx)
        });
        self.draft = data;
        self.sync_pickers(w, cx);
        self.enter(w, cx);
        cx.notify();
    }

    fn network_fields(&self, cx: &App) -> NetworkFields {
        let l = self.locale(cx);
        let number = |input: &Entity<InputState>| input.read(cx).value().trim().parse::<u64>().ok();
        let timeout = |input| number(input).filter(|v| (250..=30_000).contains(v));
        let mut proxy = self.draft.http_proxy.clone();
        proxy.custom_url = self.proxy.read(cx).value().trim().to_owned();
        NetworkFields {
            http: timeout(&self.http).ok_or(l.tr(Msg::InvalidHttpTimeout)),
            udp: timeout(&self.udp).ok_or(l.tr(Msg::InvalidA2sTimeout)),
            cache: number(&self.cache)
                .filter(|v| (1..=3600).contains(v))
                .ok_or(l.tr(Msg::InvalidCacheDuration)),
            proxy: proxy
                .validate()
                .map(|_| proxy)
                .map_err(|_| l.tr(Msg::InvalidProxyUrl)),
        }
    }

    fn validate_network(&self, cx: &App) -> Result<AppSettings, &'static str> {
        let mut settings = self.draft.clone();
        let fields = self.network_fields(cx);
        settings.http_timeout_ms = fields.http?;
        settings.a2s_timeout_ms = fields.udp?;
        settings.http_proxy = fields.proxy?;
        if settings.server_list_source == ServerListSource::Steam {
            settings.steam_cache_seconds = fields.cache?;
        }
        Ok(settings)
    }

    fn validate_form(&mut self, cx: &mut Context<Self>) -> Option<(AppSettings, Option<String>)> {
        let settings = self.validate_network(cx);
        self.error = settings.as_ref().err().copied();
        let input = self.key.read(cx).value();
        let key = (self.draft.server_list_source == ServerListSource::Steam
            && !input.trim().is_empty())
        .then(|| input.trim());
        self.key_error = key
            .filter(|value| hub_core::validate_steam_key(value).is_err())
            .map(|_| self.locale(cx).tr(Msg::InvalidSteamKey));
        if self.error.is_some() || self.key_error.is_some() {
            cx.notify();
            return None;
        }
        Some((settings.ok()?, key.map(str::to_owned)))
    }

    fn test_key(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.locked(cx) {
            return;
        }
        let Some((settings, key)) = self.validate_form(cx) else {
            return;
        };
        let s = self.session.read(cx);
        let core = s.hub.clone();
        let task = AbortOnDropHandle::new(
            s.runtime
                .spawn(async move { core.test_steam(&settings, key).await }),
        );
        self.testing = Some(cx.spawn_in(w, async move |this, cx| {
            let result = task.await.map_err(failed_task).and_then(|v| v);
            let _ = this.update_in(cx, |this, w, cx| {
                this.testing.take();
                let l = this.locale(cx);
                match result {
                    Ok(()) => {
                        let message = if this.session.read(cx).hub.is_isolated() {
                            l.tr(Msg::SimulatedKeyTest)
                        } else {
                            l.tr(Msg::SteamTestPassed)
                        };
                        w.push_notification(Notification::success(message), cx);
                    }
                    Err(error) => this.key_error = Some(key_feedback(l, &error)),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn persist(&mut self, reload: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.locked(cx) {
            return;
        }
        self.feedback.take();
        let fields = if reload {
            None
        } else {
            let Some(input) = self.validate_form(cx) else {
                return;
            };
            Some(input)
        };
        let changed = fields.as_ref().is_some_and(|(_, key)| key.is_some());
        self.error = None;
        let operation = if reload {
            Operation::Reload
        } else {
            Operation::Save
        };
        let revision = self.edit_revision;
        self.operation = Some(operation);
        self.checking.take();
        let (core, runtime) = self.session.update(cx, |s, cx| {
            s.saving = true;
            cx.notify();
            (s.hub.clone(), s.runtime.clone())
        });
        let task = runtime.spawn(async move {
            let Some((mut draft, key)) = fields else {
                return core.settings().await;
            };
            if draft.server_list_source == ServerListSource::Steam
                && key.is_none()
                && !core.has_key().await?
            {
                return Err(AppError::SteamKeyMissing);
            }
            core.update_settings(
                move |data| {
                    // The browser can autosave between opening this page and submitting.
                    draft.server_browser = data.server_browser.clone();
                    *data = draft;
                },
                key,
            )
            .await
        });
        cx.spawn_in(w, async move |this, cx| {
            let result = task.await.map_err(failed_task).and_then(|v| v);
            let _ = this.update_in(cx, |this, w, cx| {
                this.operation = None;
                match result {
                    Ok(settings) => {
                        let reset = reload.then(|| settings.clone());
                        let steam = settings.server_list_source == ServerListSource::Steam;
                        this.previous_theme = settings.theme.clone();
                        // The cache field is hidden for the third-party source.
                        // Keep its last committed value for saves in that mode.
                        this.draft.steam_cache_seconds = settings.steam_cache_seconds;
                        this.session.update(cx, |state, cx| {
                            state.saving = false;
                            state.sync_settings(settings, false, changed, cx)
                        });
                        // Keep input entities, undo history and any edits made while the
                        // save was pending. Only an explicit reload replaces the draft.
                        if let Some(settings) = reset {
                            this.reset(settings, w, cx);
                        } else if steam {
                            this.has_key = Some(true);
                            if changed {
                                this.clear_key(w, cx);
                            } else {
                                let placeholder = key_placeholder(this.locale(cx), true);
                                this.key
                                    .update(cx, |key, cx| key.set_placeholder(placeholder, w, cx));
                            }
                        }
                        // Keep success feedback in the header. A bottom-center toast
                        // can intercept the next click on a preference.
                        if revision == this.edit_revision {
                            this.feedback = Some((
                                operation,
                                cx.spawn(async |this, cx| {
                                    cx.background_executor()
                                        .timer(std::time::Duration::from_secs(2))
                                        .await;
                                    let _ = this.update(cx, |this, cx| {
                                        this.feedback.take();
                                        cx.notify();
                                    });
                                }),
                            ));
                        }
                    }
                    Err(err) => {
                        this.session.update(cx, |s, cx| {
                            s.saving = false;
                            cx.notify();
                        });
                        if matches!(err, AppError::KeySavedSettingsFailed) {
                            this.has_key = Some(true);
                            this.clear_key(w, cx);
                        }
                        if matches!(
                            err,
                            AppError::KeySavedSettingsFailed
                                | AppError::SteamKeyMissing
                                | AppError::SteamKeyUnavailable
                                | AppError::SteamKeyRejected
                        ) {
                            this.key_error = Some(key_feedback(this.locale(cx), &err));
                            if this.key.focus_handle(cx).is_rendered(w) && !w.has_active_dialog(cx)
                            {
                                cx.focus_view(&this.key, w);
                            }
                        } else {
                            this.error = Some(this.locale(cx).error(&err));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
