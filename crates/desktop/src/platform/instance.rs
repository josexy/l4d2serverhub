#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::Instance;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub(crate) use macos::Instance;
