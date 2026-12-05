//! owner: atomic file replacement for Figma bundle publication; allowed imports:
//! descriptor-relative filesystem I/O and JSON; forbidden imports: credentials,
//! network and subprocesses; callers/tests: extract and bundle-output fixtures;
//! verification: output bytes and symlink containment.
use crate::bundle_directory::BundleDirectory;
use serde_json::Value;
use std::{
    ffi::{CStr, CString},
    fs::File,
    io::{self, Write},
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::fs::PermissionsExt,
    },
    path::Path,
    sync::atomic::{AtomicUsize, Ordering},
};

pub(super) struct BundleFile;

impl BundleFile {
    pub(crate) fn write_json(directory: &Path, name: &CStr, value: &Value) -> io::Result<()> {
        let directory = BundleDirectory::open_directory(directory)
            .ok_or_else(|| io::Error::other("invalid bundle directory"))?;
        let text = serde_json::to_string_pretty(value)?;
        Self::replace(&directory, name, &text)
    }

    pub(super) fn replace(directory: &File, name: &CStr, content: &str) -> io::Result<()> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        let temporary = CString::new(format!(".figma-write-{}-{id}", std::process::id()))?;
        let previous_mode = BundleDirectory::open_relative(directory, name, libc::O_RDONLY)
            .and_then(|file| file.metadata().ok())
            .filter(|metadata| metadata.is_file())
            .map(|metadata| metadata.permissions().mode() & 0o777);
        let directory = directory.as_raw_fd();
        let descriptor = unsafe {
            libc::openat(
                directory,
                temporary.as_ptr(),
                libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_CLOEXEC,
                if previous_mode.is_some() {
                    0o600
                } else {
                    0o666
                } as libc::c_int,
            )
        };
        if descriptor < 0 {
            return Err(io::Error::last_os_error());
        }
        let mut file = unsafe { File::from_raw_fd(descriptor) };
        let result = file.write_all(content.as_bytes()).and_then(|()| {
            if let Some(mode) = previous_mode {
                file.set_permissions(std::fs::Permissions::from_mode(mode))?;
            }
            let status =
                unsafe { libc::renameat(directory, temporary.as_ptr(), directory, name.as_ptr()) };
            if status == 0 {
                Ok(())
            } else {
                Err(io::Error::last_os_error())
            }
        });
        if result.is_err() {
            unsafe { libc::unlinkat(directory, temporary.as_ptr(), 0) };
        }
        result
    }
}
