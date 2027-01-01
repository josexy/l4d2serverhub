use super::super::{Command, Sender};
use hub_core::errors::{AppError, AppResult};
use std::{
    cell::RefCell,
    collections::HashMap,
    ptr::{null, null_mut},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM,
    },
    System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW,
        GetPropW, GetWindowThreadProcessId, PostMessageW, RegisterClassW, RemovePropW, SetPropW,
        UnregisterClassW, WM_APP, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    },
};

const ACTIVATE: u32 = WM_APP + 37;
const PROPERTY: windows_sys::core::PCWSTR = windows_sys::w!("L4D2ServerHub.GPUI");

// Window procedures run on the owning thread. Releasing the window must also
// release its channel so a later acquisition cannot signal a stale receiver.
thread_local! {
    static SIGNALS: RefCell<HashMap<HWND, Sender>> = RefCell::default();
}

/// Keep the mutex and hidden window names stable across upgrades.
/// Never interpret command-line arguments or working directories sent by another process.
pub(crate) struct Instance {
    mutex: HANDLE,
    hwnd: HWND,
    class: Vec<u16>,
    registered: bool,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn receiver(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == ACTIVATE {
        if let Some(sender) = SIGNALS.with_borrow(|signals| signals.get(&hwnd).cloned()) {
            let _ = sender.send(Command::Activate);
        }
        return 1;
    }
    // SAFETY: forward the unchanged arguments supplied by Windows.
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

impl Instance {
    pub(crate) fn acquire(id: &str, sender: Sender) -> AppResult<Option<Self>> {
        let class = wide(&format!("{id}-sic"));
        let title = wide(&format!("{id}-siw"));
        let mutex_name = wide(&format!("{id}-sim"));
        // SAFETY: only NUL-terminated UTF-16 strings are passed, lifetime local to each call.
        // The mutex is an existence guard, not thread-owned. The receiver is created,
        // pumped and destroyed on the GPUI main thread.
        unsafe {
            let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
            let existing = GetLastError() == ERROR_ALREADY_EXISTS;
            if mutex.is_null() {
                return Err(AppError::DataInUse);
            }
            if existing {
                CloseHandle(mutex);
                for _ in 0..100 {
                    let hwnd = FindWindowW(class.as_ptr(), title.as_ptr());
                    if !hwnd.is_null() && !GetPropW(hwnd, PROPERTY).is_null() {
                        let mut pid = 0;
                        GetWindowThreadProcessId(hwnd, &mut pid);
                        if pid != 0 {
                            AllowSetForegroundWindow(pid);
                        }
                        if PostMessageW(hwnd, ACTIVATE, 0, 0) != 0 {
                            return Ok(None);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
                return Err(AppError::DataInUse);
            }
            let mut guard = Self {
                mutex,
                hwnd: null_mut(),
                class,
                registered: false,
            };
            let module = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                hInstance: module,
                lpszClassName: guard.class.as_ptr(),
                lpfnWndProc: Some(receiver),
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(AppError::DataInUse);
            }
            guard.registered = true;
            guard.hwnd = CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                guard.class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                module,
                null(),
            );
            if guard.hwnd.is_null()
                || SetPropW(guard.hwnd, PROPERTY, std::ptr::dangling_mut::<u8>().cast()) == 0
            {
                return Err(AppError::DataInUse);
            }
            SIGNALS.with_borrow_mut(|signals| signals.insert(guard.hwnd, sender));
            Ok(Some(guard))
        }
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: these handles and the class belong to this instance on this thread.
        unsafe {
            if !self.hwnd.is_null() {
                SIGNALS.with_borrow_mut(|signals| signals.remove(&self.hwnd));
                RemovePropW(self.hwnd, PROPERTY);
                DestroyWindow(self.hwnd);
            }
            if self.registered {
                UnregisterClassW(self.class.as_ptr(), GetModuleHandleW(null()));
            }
            CloseHandle(self.mutex);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, GetClassInfoW, MSG, PM_REMOVE, PeekMessageW,
    };

    #[test]
    fn second_instance_signals_the_current_owner_and_drop_allows_reacquisition() {
        let id = format!("L4D2Hub.instance-test.{}", std::process::id());
        for _ in 0..2 {
            let (sender, mut commands) = tokio::sync::mpsc::unbounded_channel();
            let guard = Instance::acquire(&id, sender.clone()).unwrap().unwrap();
            assert!(Instance::acquire(&id, sender).unwrap().is_none());
            let class = guard.class.clone();
            // SAFETY: the hidden test window and its message queue are owned by this thread.
            unsafe {
                assert!(!GetPropW(guard.hwnd, PROPERTY).is_null());
                let mut msg = MSG::default();
                assert_ne!(
                    PeekMessageW(&mut msg, guard.hwnd, ACTIVATE, ACTIVATE, PM_REMOVE),
                    0
                );
                DispatchMessageW(&msg);
                assert!(matches!(commands.try_recv(), Ok(Command::Activate)));
                drop(guard);
                assert!(commands.is_closed());
                assert_eq!(
                    GetClassInfoW(
                        GetModuleHandleW(null()),
                        class.as_ptr(),
                        &mut WNDCLASSW::default()
                    ),
                    0
                );
            }
        }
    }

    #[test]
    fn failed_registration_preserves_the_existing_window_class() {
        let id = format!("L4D2Hub.class-test.{}", std::process::id());
        let class = wide(&format!("{id}-sic"));
        let (sender, _) = tokio::sync::mpsc::unbounded_channel();
        // SAFETY: class storage stays valid through registration and cleanup.
        unsafe {
            let module = GetModuleHandleW(null());
            let wc = WNDCLASSW {
                hInstance: module,
                lpszClassName: class.as_ptr(),
                lpfnWndProc: Some(DefWindowProcW),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&wc), 0);
            let result = Instance::acquire(&id, sender);
            assert_ne!(UnregisterClassW(class.as_ptr(), module), 0);
            assert!(matches!(result, Err(AppError::DataInUse)));
        }
    }
}
