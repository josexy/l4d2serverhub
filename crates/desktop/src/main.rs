#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod assets;
mod browser;
mod detail;
mod locale;
mod platform;
mod sandbox;
mod saved;
mod session;
mod settings;
mod shell;
mod table;
#[cfg(test)]
mod test_support;
mod theme;
mod ui;
mod window;

use hub_core::models;

use gpui_kit::{AppContext, KeyBinding};
use hub_core::{
    Hub,
    errors::{AppError, AppResult},
};
use session::{Loaded, Session};
use shell::Shell;

gpui_kit::actions!(hub, [Quit]);

fn init(cx: &mut gpui_kit::App) {
    // Mount the inspector below Kit dialogs, menus and notifications.
    detail::init_panel(cx);
    gpui_kit::init(cx);
    cx.bind_keys([KeyBinding::new(
        if cfg!(target_os = "macos") {
            "cmd-q"
        } else {
            "ctrl-q"
        },
        Quit,
        None,
    )]);
    cx.on_action(|_: &Quit, cx| cx.quit());
    // Embedded Geist Latin variable font, version 5.2.9 from Fontsource.
    // Keep the platform font when this backend cannot register embedded fonts.
    let geist = cx
        .text_system()
        .add_fonts(vec![std::borrow::Cow::Borrowed(include_bytes!(
            "../assets/Geist-Latin.ttf"
        ))]);
    gpui_kit::component::Theme::update(cx, |theme| {
        theme::install(theme);
        if geist.is_ok() {
            theme.font_family = "Geist".into();
        }
        theme.notification.placement = gpui_kit::Anchor::BottomCenter;
        theme.notification.margins.bottom = theme.font_size * 4.;
        theme.notification.max_items = 3;
    });
    #[cfg(all(windows, feature = "driver"))]
    cx.bind_keys([KeyBinding::new(
        "ctrl-shift-h",
        window::CheckVisibility,
        None,
    )]);
    cx.bind_keys([
        KeyBinding::new("enter", ui::server_table::Inspect, Some("DataTable")),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-f"
            } else {
                "ctrl-f"
            },
            browser::Find,
            Some("Browser || Saved"),
        ),
        KeyBinding::new("f5", browser::Refresh, Some("Browser || Saved")),
    ]);
}

fn main() -> anyhow::Result<()> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let requested = args.iter().find_map(|arg| {
        arg.to_string_lossy()
            .strip_prefix("--sandbox-dir=")
            .map(std::path::PathBuf::from)
    });
    let sandbox = requested.is_some()
        || args.iter().any(|arg| {
            arg == "--sandbox"
                || arg == "--sandbox-dir"
                || arg.to_string_lossy().starts_with("--sandbox-rows=")
        })
        || cfg!(feature = "driver");
    let count = args.iter().find_map(|arg| {
        arg.to_string_lossy()
            .strip_prefix("--sandbox-rows=")
            .and_then(|s| s.parse::<usize>().ok())
    });
    let tray = !args.iter().any(|arg| arg == "--no-tray");
    let mut id = window::APP_ID.to_owned();
    if sandbox {
        id.push_str(".sandbox");
        if let Some(path) = &requested {
            use std::hash::{DefaultHasher, Hash, Hasher};
            let mut hash = DefaultHasher::new();
            path.canonicalize()?.hash(&mut hash);
            id.push_str(&format!(".d{:016x}", hash.finish()));
        }
    }
    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let (guard, error) = {
        let _enter = runtime.enter();
        match platform::Instance::acquire(&id, sender.clone()) {
            Ok(Some(guard)) => (Some(guard), None),
            Ok(None) => return Ok(()),
            Err(err) => (None, Some(err)),
        }
    };
    let loading = runtime.spawn(async move {
        if let Some(error) = error {
            return Err(error);
        }
        let loaded = load_session(sandbox, requested, count.unwrap_or(124), true).await?;
        let saved = if let Some(path) = loaded.files.config.as_deref() {
            window::placement::Placement::load(path).await
        } else {
            Default::default()
        };
        Ok((loaded, saved))
    });
    let placement = platform::FinalPlacement::default();
    let last = placement.clone();
    let application = gpui_kit::application().with_assets(assets::HubAssets);
    #[cfg(target_os = "macos")]
    application.on_reopen({
        let sender = sender.clone();
        move |_| {
            let _ = sender.send(platform::Command::Activate);
        }
    });
    application.run(move |cx| {
        init(cx);
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            let result = loading.await.map_err(session::failed_task).and_then(|r| r);
            let options = cx.update(|cx| match &result {
                Ok((_, saved)) => saved.options(cx),
                Err(_) => window::main_options(cx),
            });
            let opened = match result {
                Ok((data, _)) => cx
                    .update(|cx| {
                        gpui_kit::open_window(options, cx, move |window, cx| {
                            window.set_window_title(window::NAME);
                            let session = Session::attach(data, cx);
                            cx.new(|cx| {
                                let mut shell = Shell::new(session.clone(), window, cx);
                                shell.platform = Some(platform::Platform::attach(
                                    session, tray, sender, receiver, last, window, cx,
                                ));
                                shell
                            })
                        })
                    })
                    .await
                    .map(|(handle, _)| handle),
                Err(err) => cx
                    .update(|cx| {
                        gpui_kit::open_window(options, cx, move |window, cx| {
                            window.set_window_title(window::NAME);
                            cx.new(|cx| window::Failure::new(err, receiver, window, cx))
                        })
                    })
                    .await
                    .map(|(handle, _)| handle),
            };
            if let Err(error) = opened {
                eprintln!("Cannot open L4D2 Server Hub: {error}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
    });
    if let Some((path, state)) = placement.take()
        && state.persist(&path).is_err()
    {
        eprintln!("Could not save the main window position.");
    }
    runtime.shutdown_timeout(std::time::Duration::from_secs(2));
    drop(guard);
    Ok(())
}

async fn load_session(
    isolated: bool,
    requested: Option<std::path::PathBuf>,
    count: usize,
    install_logger: bool,
) -> AppResult<Loaded> {
    let sandbox = if isolated && requested.is_none() {
        Some(
            tempfile::Builder::new()
                .prefix("l4d2-hub-")
                .tempdir()
                .map_err(|_| AppError::Database("No temporary directory".into()))?,
        )
    } else {
        None
    };
    let mut config = None;
    let (pool, logs) = if isolated {
        let (pool, root) = if let Some(temp) = &sandbox {
            let pool = hub_core::create_pool("sqlite::memory:")
                .await
                .map_err(|e| AppError::Database(e.to_string()))?;
            (pool, temp.path().to_owned())
        } else {
            let path =
                requested.ok_or_else(|| AppError::Database("Missing sandbox path".into()))?;
            let path = tokio::fs::canonicalize(path)
                .await
                .map_err(|_| AppError::Database("Invalid sandbox path".into()))?;
            let temp = tokio::fs::canonicalize(std::env::temp_dir())
                .await
                .map_err(|_| AppError::Database("Missing temporary directory".into()))?;
            if path == temp
                || !path.starts_with(&temp)
                || !tokio::fs::try_exists(path.join(".l4d2-sandbox"))
                    .await
                    .unwrap_or(false)
            {
                return Err(AppError::Database(
                    "Expected an isolated test directory".into(),
                ));
            }
            config = Some(path.clone());
            (hub_core::database::open(&path).await?, path)
        };
        (pool, root.join("logs"))
    } else {
        let dir = dirs::data_dir()
            .ok_or_else(|| AppError::Database("No data directory".into()))?
            .join(window::APP_ID);
        config = dirs::config_dir().map(|p| p.join(window::APP_ID));
        let pool = hub_core::database::open(&dir).await?;
        #[cfg(windows)]
        let logs = Some(dir.join("logs"));
        #[cfg(target_os = "macos")]
        let logs = dirs::home_dir().map(|p| p.join("Library/Logs").join(window::APP_ID));
        #[cfg(not(any(windows, target_os = "macos")))]
        let logs = dirs::data_local_dir().map(|p| p.join(window::APP_ID).join("logs"));
        (
            pool,
            logs.ok_or_else(|| AppError::LogOperationFailed("No log directory".into()))?,
        )
    };
    let hub = Hub::start(
        pool,
        isolated.then(|| sandbox::rows(count)),
        install_logger.then(|| logs.clone()),
    )
    .await?;
    Loaded::load(
        hub,
        session::AppFiles {
            logs,
            config,
            sandbox,
        },
    )
    .await
}
