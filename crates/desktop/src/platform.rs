mod instance;
mod tray;
use crate::{
    locale::tray_labels,
    session::{PreferencesChanged, Session},
    window::placement::Placement,
};
use gpui_kit::{App, Context, Entity, Render, Subscription, Task, Window};
pub(crate) use instance::Instance;
use std::{cell::Cell, path::PathBuf, rc::Rc};
use tray::Tray;

pub(crate) type Sender = tokio::sync::mpsc::UnboundedSender<Command>;
pub(crate) type Receiver = tokio::sync::mpsc::UnboundedReceiver<Command>;
pub(crate) enum Command {
    Activate,
    Quit,
}
pub(crate) type FinalPlacement = Rc<Cell<Option<(PathBuf, Placement)>>>;

pub(crate) struct Platform {
    tray: Option<Rc<Tray>>,
    _listener: Task<()>,
    _subscriptions: Vec<Subscription>,
}

pub(crate) fn show(w: &mut Window, cx: &mut App) {
    #[cfg(windows)]
    crate::window::set_visible(w, true);
    cx.activate(true);
    w.activate_window();
}

pub(crate) fn listen<V: Render>(
    mut receive: Receiver,
    window: &Window,
    cx: &mut Context<V>,
    quit: impl Fn(&mut Window, &mut App) + 'static,
) -> Task<()> {
    let handle = window.window_handle();
    cx.spawn(async move |_, cx| {
        while let Some(command) = receive.recv().await {
            if handle
                .update(cx, |_, w, cx| match command {
                    Command::Activate => show(w, cx),
                    Command::Quit => quit(w, cx),
                })
                .is_err()
                || matches!(command, Command::Quit)
            {
                break;
            }
        }
    })
}

fn request_close(has_tray: bool, w: &mut Window, cx: &mut App) {
    if has_tray {
        #[cfg(windows)]
        if crate::window::set_visible(w, false) {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            if !crate::window::hide(w) {
                cx.hide();
            }
            return;
        }
    }
    cx.quit();
}

// Observe the effective Kit mode so manual and system changes share the
// same path, including a switch while the main window is hidden.
#[cfg(any(windows, test))]
pub(crate) fn observe_menu_theme<V: 'static>(
    cx: &mut Context<V>,
    mut apply: impl FnMut(bool) + 'static,
) -> Subscription {
    use gpui_kit::component::{ActiveTheme, Theme};
    let mut dark = cx.theme().is_dark();
    apply(dark);
    cx.observe_global::<Theme>(move |_, cx| {
        let next = cx.theme().is_dark();
        if dark != next {
            dark = next;
            apply(dark);
        }
    })
}

impl Platform {
    pub(crate) fn attach<V: Render>(
        session: Entity<Session>,
        enabled: bool,
        sender: Sender,
        receive: Receiver,
        last: FinalPlacement,
        window: &mut Window,
        cx: &mut Context<V>,
    ) -> Self {
        let s = session.read(cx);
        let mut labels = tray_labels(s.locale);
        let tray = enabled
            .then(|| Tray::new(labels, sender).ok().map(Rc::new))
            .flatten();
        let path = s.files.config.clone();
        let observe = move |w: &Window| {
            if let (Some(config), Some(state)) = (&path, Placement::capture(w)) {
                last.set(Some((config.clone(), state)));
            }
        };
        observe(window);
        let bounds = cx.observe_window_bounds(window, move |_, w, _| observe(w));
        let mut subscriptions = vec![bounds];
        if let Some(icon) = &tray {
            #[cfg(windows)]
            {
                let themed = icon.clone();
                subscriptions.push(observe_menu_theme(cx, move |dark| themed.set_dark(dark)));
            }
            let translated = icon.clone();
            subscriptions.push(cx.subscribe(
                &session,
                move |_, session, _: &PreferencesChanged, cx| {
                    let next = tray_labels(session.read(cx).locale);
                    if labels != next {
                        translated.update(next);
                        labels = next;
                    }
                },
            ));
        }
        let has_tray = tray.is_some();
        window.on_window_should_close(cx, move |w, cx| {
            request_close(has_tray, w, cx);
            false
        });
        Self {
            tray,
            _listener: listen(receive, window, cx, |_, cx| cx.quit()),
            _subscriptions: subscriptions,
        }
    }

    pub(crate) fn close(&self, w: &mut Window, cx: &mut App) {
        request_close(self.tray.is_some(), w, cx);
    }
}
