//! tray-icon tracks its HMENU on a hidden HWND, outside the GPUI tree.
//! Use the same optional UxTheme hooks as Kit's native Windows popup menus.
use std::{ptr, sync::OnceLock};
use windows_sys::{
    Wdk::System::SystemServices::RtlGetVersion,
    Win32::{
        Foundation::HWND,
        System::{
            LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
            SystemInformation::OSVERSIONINFOW,
        },
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            WindowsAndMessaging::{SPI_GETHIGHCONTRAST, SystemParametersInfoW},
        },
    },
    core::w,
};

type Export = unsafe extern "system" fn() -> isize;

struct MenuTheme {
    allow_window: unsafe extern "system" fn(HWND, i32) -> i32,
    prefer_app: unsafe extern "system" fn(i32) -> i32,
    flush: unsafe extern "system" fn(),
}

impl MenuTheme {
    fn load() -> Option<Self> {
        let mut version = OSVERSIONINFOW {
            dwOSVersionInfoSize: size_of::<OSVERSIONINFOW>() as u32,
            ..Default::default()
        };
        // SAFETY: the output structure is initialized and sized for RtlGetVersion.
        // Ordinal 135 had a different signature before Windows 10 1903.
        if unsafe { RtlGetVersion(&mut version) } != 0 || version.dwBuildNumber < 18362 {
            return None;
        }
        // SAFETY: load only from System32 and retain the module for the life of
        // these process-wide function pointers. Require all three exports.
        unsafe {
            let module = LoadLibraryExW(
                w!("uxtheme.dll"),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            );
            if module.is_null() {
                return None;
            }
            let allow = GetProcAddress(module, 133usize as *const u8)?;
            let prefer = GetProcAddress(module, 135usize as *const u8)?;
            let flush = GetProcAddress(module, 136usize as *const u8)?;
            Some(Self {
                allow_window: std::mem::transmute::<
                    Export,
                    unsafe extern "system" fn(HWND, i32) -> i32,
                >(allow),
                prefer_app: std::mem::transmute::<Export, unsafe extern "system" fn(i32) -> i32>(
                    prefer,
                ),
                flush: std::mem::transmute::<Export, unsafe extern "system" fn()>(flush),
            })
        }
    }
}

pub(super) fn set_menu_theme(hwnd: HWND, dark: bool) {
    static MENU: OnceLock<Option<MenuTheme>> = OnceLock::new();
    let Some(api) = MENU.get_or_init(MenuTheme::load) else {
        return;
    };
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    // SAFETY: the tray owns this HWND on the current UI thread throughout
    // the calls. No handle or pointer to the stack buffer is retained.
    unsafe {
        if SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            (&raw mut contrast).cast(),
            0,
        ) == 0
            || contrast.dwFlags & HCF_HIGHCONTRASTON != 0
        {
            return;
        }
        const FORCE_DARK: i32 = 2;
        const FORCE_LIGHT: i32 = 3;
        (api.prefer_app)(if dark { FORCE_DARK } else { FORCE_LIGHT });
        (api.allow_window)(hwnd, dark.into());
        (api.flush)();
    }
}
