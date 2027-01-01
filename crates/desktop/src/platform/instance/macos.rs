use super::super::{Command, Sender};
use hub_core::errors::{AppError, AppResult};
use std::{
    fs,
    io::ErrorKind,
    os::unix::{
        fs::{FileTypeExt, MetadataExt, PermissionsExt},
        net::UnixStream,
    },
    path::PathBuf,
};

pub(crate) struct Instance {
    path: PathBuf,
    inode: u64,
    task: tokio::task::JoinHandle<()>,
}

impl Instance {
    pub(crate) fn acquire(id: &str, sender: Sender) -> AppResult<Option<Self>> {
        // A connection signals activation. Never interpret arguments or paths from the peer.
        let id = id.replace(['.', '-'], "_");
        let path = PathBuf::from(format!("/tmp/{id}_si.sock"));
        match UnixStream::connect(&path) {
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
                let meta = fs::symlink_metadata(&path).map_err(|_| AppError::DataInUse)?;
                if !meta.file_type().is_socket() || meta.uid() != uid() {
                    return Err(AppError::DataInUse);
                }
                fs::remove_file(&path).map_err(|_| AppError::DataInUse)?;
            }
            Err(_) => return Err(AppError::DataInUse),
        }
        let listener = tokio::net::UnixListener::bind(&path).map_err(|_| AppError::DataInUse)?;
        let inode = fs::symlink_metadata(&path)
            .map_err(|_| AppError::DataInUse)?
            .ino();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .map_err(|_| AppError::DataInUse)?;
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let _ = sender.send(Command::Activate);
                // Allow the sender to finish writing without retaining any input.
                tokio::spawn(async move {
                    let mut stream = stream;
                    let _ = tokio::time::timeout(
                        std::time::Duration::from_secs(1),
                        tokio::io::copy(&mut stream, &mut tokio::io::sink()),
                    )
                    .await;
                });
            }
        });
        Ok(Some(Self { path, inode, task }))
    }
}

fn uid() -> u32 {
    // SAFETY: geteuid has no arguments or preconditions.
    unsafe { libc::geteuid() }
}

impl Drop for Instance {
    fn drop(&mut self) {
        self.task.abort();
        if fs::symlink_metadata(&self.path)
            .is_ok_and(|m| m.ino() == self.inode && m.file_type().is_socket())
        {
            let _ = fs::remove_file(&self.path);
        }
    }
}
