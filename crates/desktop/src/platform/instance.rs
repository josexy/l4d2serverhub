#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::Instance;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(crate) use unix::Instance;
