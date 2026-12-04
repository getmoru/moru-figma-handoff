//! Owner: private temporary directory for offline frame tests.
use std::{
    ffi::OsStr,
    fs, io,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

pub(crate) struct SmokeWorkspace(PathBuf);

impl SmokeWorkspace {
    pub(crate) fn figma(parent: &Path) -> io::Result<Self> {
        Self::allocate_template(parent, "figma-smoke-XXXXXX")
    }

    fn allocate_template(parent: &Path, template: &str) -> io::Result<Self> {
        let template = parent.join(template);
        let mut bytes = template.as_os_str().as_bytes().to_vec();
        bytes.push(0);
        // mkdtemp atomically creates a new, owner-only directory and edits the
        // caller-owned NUL-terminated buffer in place.
        if unsafe { libc::mkdtemp(bytes.as_mut_ptr().cast()) }.is_null() {
            return Err(io::Error::last_os_error());
        }
        bytes.pop();
        Ok(Self(PathBuf::from(OsStr::from_bytes(&bytes))))
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for SmokeWorkspace {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
