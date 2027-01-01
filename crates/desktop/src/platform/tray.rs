#[cfg(windows)]
mod windows;

use super::{Command, Sender};
use crate::{locale::TrayLabels, window::NAME};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

fn icon() -> anyhow::Result<Vec<u8>> {
    let bytes = include_bytes!("../../../../assets/icons/32x32.png");
    let mut reader = png::Decoder::new(std::io::Cursor::new(bytes.as_slice())).read_info()?;
    let mut rgba = vec![0; 32 * 32 * 4];
    let info = reader.next_frame(&mut rgba)?;
    anyhow::ensure!(
        info.width == 32
            && info.height == 32
            && info.color_type == png::ColorType::Rgba
            && info.bit_depth == png::BitDepth::Eight
    );
    Ok(rgba)
}

pub(crate) struct Tray {
    _icon: TrayIcon,
    show: MenuItem,
    quit: MenuItem,
}

impl Tray {
    pub(crate) fn new(labels: TrayLabels, sender: Sender) -> anyhow::Result<Self> {
        let icon = Icon::from_rgba(icon()?, 32, 32)?;
        let show = MenuItem::with_id("hub-show", labels.open_main, true, None);
        let quit = MenuItem::with_id("hub-quit", labels.quit, true, None);
        let menu = Menu::with_items(&[&show, &quit])?;
        let tray = TrayIconBuilder::new()
            .with_tooltip(NAME)
            .with_icon(icon)
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_menu_on_right_click(true)
            .build()?;
        let clicked = sender.clone();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                let _ = clicked.send(Command::Activate);
            }
        }));
        MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
            let command = match event.id.0.as_str() {
                "hub-show" => Command::Activate,
                "hub-quit" => Command::Quit,
                _ => return,
            };
            let _ = sender.send(command);
        }));
        Ok(Self {
            _icon: tray,
            show,
            quit,
        })
    }

    #[cfg(windows)]
    pub(crate) fn set_dark(&self, dark: bool) {
        windows::set_menu_theme(self._icon.window_handle(), dark);
    }

    pub(crate) fn update(&self, labels: TrayLabels) {
        self.show.set_text(labels.open_main);
        self.quit.set_text(labels.quit);
    }
}

#[test]
fn tray_uses_the_transparent_branded_rgba_icon() {
    let pixels = icon().unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 200));
}
