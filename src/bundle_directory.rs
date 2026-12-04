//! owner: descriptor-relative bundle access; allowed imports: std/libc;
//! forbidden imports: writes and providers; callers/tests: offline smoke;
//! verification: symlink and path-normalization tests.
use std::{
    ffi::{CStr, CString},
    fs::File,
    io,
    os::{
        fd::{AsRawFd, FromRawFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path},
};

pub(crate) struct BundleDirectory;

impl BundleDirectory {
    pub(crate) fn open_directory(path: &Path) -> Option<File> {
        let mut directory = File::open("/").ok()?;
        for component in path.strip_prefix("/").ok()?.components() {
            let Component::Normal(name) = component else {
                return None;
            };
            let name = CString::new(name.as_bytes()).ok()?;
            directory = Self::open_relative(&directory, &name, libc::O_RDONLY | libc::O_DIRECTORY)?;
        }
        Some(directory)
    }

    pub(crate) fn open_relative(dir: &File, name: &CStr, flags: libc::c_int) -> Option<File> {
        Self::open_relative_result(dir, name, flags).ok()
    }

    pub(crate) fn open_relative_result(
        dir: &File,
        name: &CStr,
        flags: libc::c_int,
    ) -> io::Result<File> {
        let fd = unsafe {
            libc::openat(
                dir.as_raw_fd(),
                name.as_ptr(),
                flags | libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { File::from_raw_fd(fd) })
    }
}
