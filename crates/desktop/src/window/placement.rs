//! Window state uses physical pixels on disk and per-display logical pixels in GPUI.
use super::{calculate_startup_window_layout, main_options};
use gpui_kit::{
    App, Bounds, DisplayId, Pixels, Window, WindowBounds, WindowOptions, point, px, size,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

const FILE: &str = "window-placement.json";

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Placement {
    width: u32,
    height: u32,
    x: i32,
    y: i32,
    maximized: bool,
    scale: f32,
}

impl Placement {
    pub(crate) fn capture(w: &Window) -> Option<Self> {
        let bounds = w.window_bounds();
        let b = bounds.get_bounds();
        let scale = w.scale_factor();
        let x = (b.origin.x.as_f32() * scale).round() as i32;
        let y = (b.origin.y.as_f32() * scale).round() as i32;
        let width = (b.size.width.as_f32() * scale).round() as u32;
        let height = (b.size.height.as_f32() * scale).round() as u32;
        if width == 0 || height == 0 || x <= -32000 || y <= -32000 {
            return None;
        }
        Some(Self {
            width,
            height,
            x,
            y,
            maximized: matches!(bounds, WindowBounds::Maximized(_)),
            scale,
        })
    }

    fn fit(
        &self,
        area: Bounds<Pixels>,
        scale: f32,
    ) -> Option<(WindowBounds, gpui_kit::Size<Pixels>)> {
        let width = area.size.width.as_f32();
        let height = area.size.height.as_f32();
        let layout = calculate_startup_window_layout(width as f64, height as f64)?;
        let min = size(px(layout.min_width as f32), px(layout.min_height as f32)).min(&area.size);
        let dimensions = size(
            px(self.width as f32 / self.scale).clamp(min.width, area.size.width),
            px(self.height as f32 / self.scale).clamp(min.height, area.size.height),
        );
        let origin = point(
            px(self.x as f32 / scale).clamp(
                area.left(),
                (area.right() - dimensions.width).max(area.left()),
            ),
            px(self.y as f32 / scale).clamp(
                area.top(),
                (area.bottom() - dimensions.height).max(area.top()),
            ),
        );
        let b = Bounds::new(origin, dimensions);
        Some((
            if self.maximized {
                WindowBounds::Maximized(b)
            } else {
                WindowBounds::Windowed(b)
            },
            min,
        ))
    }

    pub(crate) fn options(&self, cx: &App) -> WindowOptions {
        let mut options = main_options(cx);
        if self.width == 0 || self.height == 0 || !(0.5..=8.).contains(&self.scale) {
            return options;
        }
        let (x, y) = (self.x as f32, self.y as f32);
        let display = cx
            .displays()
            .into_iter()
            .find(|d| {
                let scale = scale(d.id(), self);
                d.bounds().contains(&point(px(x / scale), px(y / scale)))
            })
            .or_else(|| cx.primary_display());
        if let Some(d) = display
            && let Some((bounds, min)) = self.fit(d.visible_bounds(), scale(d.id(), self))
        {
            options.display_id = Some(d.id());
            options.window_bounds = Some(bounds);
            options.window_min_size = Some(min);
        }
        options
    }

    pub(crate) async fn load(config: &Path) -> Self {
        let Ok(bytes) = tokio::fs::read(config.join(FILE)).await else {
            return Self::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    /// Never overwrite unreadable state.
    pub(crate) fn persist(&self, config: &Path) -> anyhow::Result<()> {
        use std::io::Write;
        std::fs::create_dir_all(config)?;
        let path = config.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => {
                serde_json::from_slice::<Self>(&bytes)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => return Err(err.into()),
        }
        let mut temp = tempfile::NamedTempFile::new_in(config)?;
        serde_json::to_writer(&mut temp, self)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }
}

#[cfg(windows)]
fn scale(id: DisplayId, _: &Placement) -> f32 {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
    let (mut x, mut y) = (0, 0);
    // SAFETY: GPUI Windows 0.3.0 creates DisplayId from the live HMONITOR.
    // A monitor disappearing during the call yields an error and a safe fallback.
    let result = unsafe {
        GetDpiForMonitor(
            u64::from(id) as usize as _,
            MDT_EFFECTIVE_DPI,
            &mut x,
            &mut y,
        )
    };
    if result >= 0 && x > 0 {
        x as f32 / 96.
    } else {
        1.
    }
}

#[cfg(target_os = "macos")]
fn scale(_: DisplayId, saved: &Placement) -> f32 {
    saved.scale
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn maximized_placement_round_trips_and_scales() {
        let dir = tempfile::tempdir().unwrap();
        let placement = Placement {
            width: 1500,
            height: 900,
            x: -2250,
            y: 30,
            maximized: true,
            scale: 1.5,
        };
        placement.persist(dir.path()).unwrap();
        let saved = Placement::load(dir.path()).await;
        assert_eq!(saved, placement);
        let area = Bounds::new(point(px(-1920.), px(0.)), size(px(1920.), px(1080.)));
        let (bounds, _) = saved.fit(area, 1.5).unwrap();
        assert!(matches!(bounds, WindowBounds::Maximized(_)));
        assert_eq!(bounds.get_bounds().origin, point(px(-1500.), px(20.)));
        assert_eq!(bounds.get_bounds().size, size(px(1000.), px(600.)));
    }

    #[tokio::test]
    async fn unreadable_placement_is_ignored_and_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE);
        std::fs::write(&path, "invalid").unwrap();
        let saved = Placement::load(dir.path()).await;
        assert_eq!(saved, Placement::default());
        assert!(saved.persist(dir.path()).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "invalid");
    }

    #[test]
    fn disconnected_screen_or_dpi_change_stays_within_the_visible_work_area() {
        let saved = Placement {
            width: 1840,
            height: 1190,
            x: 5500,
            y: -950,
            scale: 2.,
            ..Default::default()
        };
        let area = Bounds::new(point(px(10.), px(30.)), size(px(1024.), px(768.)));
        let (bounds, _) = saved.fit(area, 1.25).unwrap();
        assert_eq!(
            bounds.get_bounds(),
            Bounds::new(point(px(114.), px(30.)), size(px(920.), px(595.)))
        );
    }
}
