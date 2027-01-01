use crate::locale::Msg;
use gpui_kit::{
    App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, component::TitleBar, px, size,
};

pub(crate) mod placement;

pub(crate) const NAME: &str = "L4D2 Server Hub";
pub(crate) const APP_ID: &str = "com.l4d2serverhub.desktop";

/// Recheck before showing a delayed tooltip or restoring focus to the page.
pub(crate) fn has_modal_overlay(window: &mut gpui_kit::Window, cx: &mut App) -> bool {
    use gpui_kit::component::WindowExt as _;
    crate::detail::panel_visible(window, cx) || window.has_active_dialog(cx)
}

// GPUI's Windows App::hide is a no-op. Only the main window belongs to the tray.
#[cfg(windows)]
pub(crate) fn set_visible(window: &gpui_kit::Window, visible: bool) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, SW_HIDE, SW_RESTORE, SW_SHOW, ShowWindowAsync,
    };
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(raw) = handle.as_raw() else {
        return false;
    };
    // SAFETY: the OS handle is borrowed from this live GPUI window. No handle is retained.
    unsafe {
        let hwnd = raw.hwnd.get() as _;
        let show = if !visible {
            SW_HIDE
        } else if IsIconic(hwnd) != 0 {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        ShowWindowAsync(hwnd, show) != 0
    }
}

// Hiding NSApplication would hide independent detail windows too. GPUI calls
// makeKeyAndOrderFront on activation, so the window only needs to be ordered out.
#[cfg(target_os = "macos")]
pub(crate) fn hide(window: &gpui_kit::Window) -> bool {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
        return false;
    };
    // SAFETY: the live window lends its AppKit NSView on GPUI's main thread.
    let view = unsafe { raw.ns_view.cast::<objc2_app_kit::NSView>().as_ref() };
    let Some(window) = view.window() else {
        return false;
    };
    window.orderOut(None);
    true
}

#[cfg(target_os = "linux")]
pub(crate) fn set_visible(window: &gpui_kit::Window, visible: bool) -> bool {
    use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
    use x11rb::{protocol::xproto::ConnectionExt, xcb_ffi::XCBConnection};
    let (Ok(handle), Ok(display)) = (
        HasWindowHandle::window_handle(window),
        window.display_handle(),
    ) else {
        return false;
    };
    let (RawWindowHandle::Xcb(raw), RawDisplayHandle::Xcb(xcb)) =
        (handle.as_raw(), display.as_raw())
    else {
        return false;
    };
    let Some(connection) = xcb.connection else {
        return false;
    };
    // SAFETY: both handles are borrowed from this GPUI window. The temporary
    // wrapper neither disconnects the shared XCB connection nor outlives it.
    let Ok(xcb) = (unsafe { XCBConnection::from_raw_xcb_connection(connection.as_ptr(), false) })
    else {
        return false;
    };
    let request = if visible {
        xcb.map_window(raw.window.get())
    } else {
        xcb.unmap_window(raw.window.get())
    };
    request.is_ok_and(|cookie| cookie.check().is_ok())
}

#[cfg(target_os = "linux")]
pub(crate) fn icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    static ICON: std::sync::OnceLock<Option<std::sync::Arc<image::RgbaImage>>> =
        std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        image::load_from_memory(include_bytes!("../../../assets/icons/128x128.png"))
            .ok()
            .map(|png| std::sync::Arc::new(png.into_rgba8()))
    })
    .clone()
}

#[cfg(all(windows, feature = "driver"))]
gpui_kit::actions!(hub, [CheckVisibility]);

pub(crate) fn main_options(cx: &App) -> WindowOptions {
    let mut options = WindowOptions {
        app_id: Some(APP_ID.into()),
        #[cfg(target_os = "linux")]
        icon: crate::window::icon(),
        titlebar: Some(TitlebarOptions {
            title: Some(NAME.into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    };
    if let Some(display) = cx.primary_display() {
        let area = display.visible_bounds();
        if let Some(layout) = calculate_startup_window_layout(
            area.size.width.as_f32() as f64,
            area.size.height.as_f32() as f64,
        ) {
            let dimensions = size(px(layout.width as f32), px(layout.height as f32));
            options.window_bounds = Some(WindowBounds::Windowed(Bounds::centered_at(
                area.center(),
                dimensions,
            )));
            options.window_min_size = Some(size(
                px(layout.min_width as f32),
                px(layout.min_height as f32),
            ));
        }
    }
    options
}

pub(crate) struct Failure {
    error: hub_core::errors::AppError,
    _listener: gpui_kit::Task<()>,
}

impl Failure {
    pub(crate) fn new(
        error: hub_core::errors::AppError,
        receiver: crate::platform::Receiver,
        window: &gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> Self {
        Self {
            error,
            _listener: crate::platform::listen(receiver, window, cx, |w, _| w.remove_window()),
        }
    }
}

impl gpui_kit::Render for Failure {
    fn render(
        &mut self,
        _: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        use gpui_kit::{
            ParentElement, Styled,
            component::{
                ActiveTheme,
                button::{Button, ButtonVariants},
                v_flex,
            },
        };
        let locale =
            crate::locale::Locale::from_preference(&crate::models::LanguagePreference::System);
        v_flex()
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(TitleBar::new().child(NAME))
            .child(
                v_flex()
                    .p_6()
                    .gap_3()
                    .items_start()
                    .child(locale.tr(Msg::LocalDataError))
                    .child(locale.error(&self.error))
                    .child(
                        Button::new("quit")
                            .primary()
                            .label(locale.tr(Msg::Quit))
                            .on_click(|_, window, _| window.remove_window()),
                    ),
            )
    }
}

// Work-area and minimum size limits use logical pixels.
const WINDOW_MAX_WORK_AREA_RATIO: f64 = 0.9;
const STARTUP_WIDTH_WORK_AREA_RATIO: f64 = 0.72;
const STARTUP_HEIGHT_WORK_AREA_RATIO: f64 = 0.78;
const MIN_WIDTH_WORK_AREA_RATIO: f64 = 0.5;
const MIN_HEIGHT_WORK_AREA_RATIO: f64 = 0.55;
const MIN_WIDTH_FLOOR: f64 = 720.0;
const MIN_HEIGHT_FLOOR: f64 = 520.0;
const MIN_WIDTH_CAP: f64 = 900.0;
const MIN_HEIGHT_CAP: f64 = 700.0;
const STARTUP_WIDTH_CAP: f64 = 1400.0;
const STARTUP_HEIGHT_CAP: f64 = 900.0;
#[derive(Debug, PartialEq, Eq)]
struct StartupWindowLayout {
    width: u32,
    height: u32,
    min_width: u32,
    min_height: u32,
}

fn calculate_startup_window_layout(
    work_width: f64,
    work_height: f64,
) -> Option<StartupWindowLayout> {
    if !work_width.is_finite()
        || !work_height.is_finite()
        || work_width <= 0.0
        || work_height <= 0.0
    {
        return None;
    }

    let max_width = (work_width * WINDOW_MAX_WORK_AREA_RATIO).max(1.0);
    let max_height = (work_height * WINDOW_MAX_WORK_AREA_RATIO).max(1.0);
    let min_width = clamp_window_dimension(
        work_width * MIN_WIDTH_WORK_AREA_RATIO,
        MIN_WIDTH_FLOOR,
        MIN_WIDTH_CAP.min(max_width),
    );
    let min_height = clamp_window_dimension(
        work_height * MIN_HEIGHT_WORK_AREA_RATIO,
        MIN_HEIGHT_FLOOR,
        MIN_HEIGHT_CAP.min(max_height),
    );
    let width = clamp_window_dimension(
        work_width * STARTUP_WIDTH_WORK_AREA_RATIO,
        f64::from(min_width),
        STARTUP_WIDTH_CAP.min(max_width),
    );
    let height = clamp_window_dimension(
        work_height * STARTUP_HEIGHT_WORK_AREA_RATIO,
        f64::from(min_height),
        STARTUP_HEIGHT_CAP.min(max_height),
    );

    Some(StartupWindowLayout {
        width,
        height,
        min_width,
        min_height,
    })
}

fn clamp_window_dimension(preferred: f64, min: f64, max: f64) -> u32 {
    let bounded = if max < min {
        max
    } else {
        preferred.clamp(min, max)
    };

    bounded.round().max(1.0) as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_window_layout_scales_for_full_hd_work_area() {
        assert_eq!(
            calculate_startup_window_layout(1920.0, 1040.0),
            Some(StartupWindowLayout {
                width: 1382,
                height: 811,
                min_width: 900,
                min_height: 572,
            })
        );
    }

    #[test]
    fn startup_window_layout_caps_large_displays() {
        assert_eq!(
            calculate_startup_window_layout(3840.0, 2160.0),
            Some(StartupWindowLayout {
                width: 1400,
                height: 900,
                min_width: 900,
                min_height: 700,
            })
        );
    }

    #[test]
    fn startup_window_layout_fits_small_work_area() {
        assert_eq!(
            calculate_startup_window_layout(1024.0, 560.0),
            Some(StartupWindowLayout {
                width: 737,
                height: 504,
                min_width: 720,
                min_height: 504,
            })
        );
    }

    #[test]
    fn startup_window_layout_ignores_invalid_work_area() {
        assert_eq!(calculate_startup_window_layout(0.0, 1080.0), None);
        assert_eq!(calculate_startup_window_layout(1920.0, f64::NAN), None);
    }
}
