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
    #[cfg(any(windows, target_os = "linux"))]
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

fn request_close(tray: Option<&Tray>, w: &mut Window, cx: &mut App) {
    if tray.is_some_and(Tray::available) {
        #[cfg(any(windows, target_os = "linux"))]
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
        // Wayland has no X11-style unmap request. Use the compositor's minimize request
        // and keep an additional restore path through the status notifier.
        #[cfg(target_os = "linux")]
        {
            w.minimize_window();
            return;
        }
    }
    cx.quit();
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
        let labels = tray_labels(&s.settings.language);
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
        let translated = tray.clone();
        let prefs = cx.subscribe(&session, move |_, session, _: &PreferencesChanged, cx| {
            if let Some(tray) = &translated {
                tray.update(tray_labels(&session.read(cx).settings.language));
            }
        });
        let close = tray.clone();
        window.on_window_should_close(cx, move |w, cx| {
            request_close(close.as_deref(), w, cx);
            false
        });
        Self {
            tray,
            _listener: listen(receive, window, cx, |_, cx| cx.quit()),
            _subscriptions: vec![bounds, prefs],
        }
    }

    pub(crate) fn close(&self, w: &mut Window, cx: &mut App) {
        request_close(self.tray.as_deref(), w, cx);
    }
}
