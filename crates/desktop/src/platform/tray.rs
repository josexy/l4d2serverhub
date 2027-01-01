#[cfg(windows)]
mod windows;

use super::{Command, Sender};
use crate::{locale::TrayLabels, window::NAME};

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

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use super::*;
    use tray_icon::{
        Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
        menu::{Menu, MenuEvent, MenuItem},
    };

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
            super::windows::set_menu_theme(self._icon.window_handle(), dark);
        }
        pub(crate) fn update(&self, labels: TrayLabels) {
            self.show.set_text(labels.open_main);
            self.quit.set_text(labels.quit);
        }
        pub(crate) fn available(&self) -> bool {
            true
        }
    }
}

#[cfg(target_os = "linux")]
mod native {
    use super::*;
    use ksni::{Icon, MenuItem, blocking::TrayMethods, menu::StandardItem};
    struct Status {
        labels: TrayLabels,
        sender: Sender,
        pixels: Vec<u8>,
    }
    impl ksni::Tray for Status {
        fn id(&self) -> String {
            "l4d2-server-hub".into()
        }
        fn title(&self) -> String {
            NAME.into()
        }
        fn icon_pixmap(&self) -> Vec<Icon> {
            vec![Icon {
                width: 32,
                height: 32,
                data: self.pixels.clone(),
            }]
        }
        fn activate(&mut self, _: i32, _: i32) {
            let _ = self.sender.send(Command::Activate);
        }
        fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
            let _ = self.sender.send(Command::Activate);
            false
        }
        fn menu(&self) -> Vec<MenuItem<Self>> {
            vec![
                StandardItem {
                    label: self.labels.open_main.into(),
                    activate: Box::new(|this: &mut Self| {
                        let _ = this.sender.send(Command::Activate);
                    }),
                    ..Default::default()
                }
                .into(),
                StandardItem {
                    label: self.labels.quit.into(),
                    activate: Box::new(|this: &mut Self| {
                        let _ = this.sender.send(Command::Quit);
                    }),
                    ..Default::default()
                }
                .into(),
            ]
        }
    }
    pub(crate) struct Tray {
        handle: ksni::blocking::Handle<Status>,
    }
    impl Tray {
        pub(crate) fn new(labels: TrayLabels, sender: Sender) -> anyhow::Result<Self> {
            let mut pixels = icon()?;
            for pixel in pixels.as_chunks_mut::<4>().0 {
                pixel.rotate_right(1);
            }
            let handle = Status {
                labels,
                sender,
                pixels,
            }
            .spawn()?;
            Ok(Self { handle })
        }
        pub(crate) fn update(&self, labels: TrayLabels) {
            self.handle.update(|status| status.labels = labels);
        }
        pub(crate) fn available(&self) -> bool {
            !self.handle.is_closed()
        }
    }
    impl Drop for Tray {
        fn drop(&mut self) {
            self.handle.shutdown().wait();
        }
    }
}

pub(crate) use native::Tray;

#[test]
fn tray_uses_the_transparent_branded_rgba_icon() {
    let pixels = icon().unwrap();
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] == 0));
    assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel[3] > 200));
}
