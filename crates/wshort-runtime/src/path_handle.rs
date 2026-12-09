//! Handle-based final path verification used by the plugin module loader.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

pub(crate) struct VerifiedRoot {
    file: File,
    final_path: PathBuf,
}

impl VerifiedRoot {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let file = open_root_handle(path)?;
        let final_path = final_path(&file)?;
        Ok(Self { file, final_path })
    }

    pub(crate) fn open_child(&self, path: &Path) -> io::Result<(File, PathBuf)> {
        let file = open_file_handle(path)?;
        let final_path = final_path(&file)?;
        if !is_within(&self.final_path, &final_path) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "opened module is outside plugin root",
            ));
        }
        Ok((file, final_path))
    }

    pub(crate) fn keep_alive(&self) {
        let _ = self.file.metadata();
    }
}

#[cfg(windows)]
fn open_root_handle(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

#[cfg(not(windows))]
fn open_root_handle(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn open_file_handle(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    };
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .open(path)
}

#[cfg(not(windows))]
fn open_file_handle(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(windows)]
fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        GetFinalPathNameByHandleW, FILE_NAME_NORMALIZED, VOLUME_NAME_DOS,
    };
    let handle = file.as_raw_handle() as windows_sys::Win32::Foundation::HANDLE;
    let mut buffer = vec![0_u16; 512];
    loop {
        // SAFETY: the file owns a live HANDLE and buffer is writable for `buffer.len()` UTF-16 units.
        let len = unsafe {
            GetFinalPathNameByHandleW(
                handle,
                buffer.as_mut_ptr(),
                buffer.len() as u32,
                FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
            )
        } as usize;
        if len == 0 {
            return Err(io::Error::last_os_error());
        }
        if len < buffer.len() {
            return Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..len])));
        }
        buffer.resize(len + 1, 0);
    }
}

#[cfg(target_os = "linux")]
fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd()))
}

#[cfg(target_os = "macos")]
fn final_path(file: &File) -> io::Result<PathBuf> {
    use std::os::fd::AsRawFd;
    use std::os::unix::ffi::OsStrExt;
    let mut buffer = [0_i8; 1024];
    // SAFETY: buffer is writable and F_GETPATH writes a nul-terminated path into it.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, buffer.as_mut_ptr()) };
    if result == -1 {
        return Err(io::Error::last_os_error());
    }
    let bytes = unsafe { std::ffi::CStr::from_ptr(buffer.as_ptr()) }.to_bytes();
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn final_path(_file: &File) -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "handle final-path verification is unavailable on this platform",
    ))
}

#[cfg(windows)]
fn is_within(root: &Path, child: &Path) -> bool {
    fn normalize(path: &Path) -> String {
        path.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    }
    let root = normalize(root);
    let child = normalize(child);
    child == root
        || child
            .strip_prefix(&root)
            .is_some_and(|rest| rest.starts_with('\\'))
}

#[cfg(not(windows))]
fn is_within(root: &Path, child: &Path) -> bool {
    child == root || child.starts_with(root)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod jail_tests {
    use super::*;
    use std::fs;

    #[cfg(windows)]
    fn link_dir(link: &Path, target: &Path) {
        // Junctions can be created without elevation on Windows runners.
        let status = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .status()
            .expect("run mklink");
        assert!(status.success(), "mklink /J failed");
    }

    #[cfg(unix)]
    fn link_dir(link: &Path, target: &Path) {
        std::os::unix::fs::symlink(target, link).expect("symlink");
    }

    #[test]
    fn opens_a_file_inside_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("main.js"), "export const ok = 1;").unwrap();
        let verified = VerifiedRoot::open(&root).unwrap();
        let (_file, path) = verified.open_child(&root.join("main.js")).unwrap();
        assert!(path.ends_with("main.js"));
    }

    #[test]
    fn rejects_a_link_that_escapes_the_root() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("root");
        let outside = temp.path().join("outside");
        fs::create_dir(&root).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(outside.join("evil.js"), "export const pwn = 1;").unwrap();
        link_dir(&root.join("link"), &outside);

        let verified = VerifiedRoot::open(&root).unwrap();
        let error = verified
            .open_child(&root.join("link").join("evil.js"))
            .expect_err("a link outside the root must be rejected");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}

#[cfg(test)]
mod tests {
    use super::is_within;
    use std::path::Path;

    #[test]
    fn path_comparison_checks_component_boundary() {
        assert!(is_within(
            Path::new("/plugins/a"),
            Path::new("/plugins/a/main.js")
        ));
        assert!(!is_within(
            Path::new("/plugins/a"),
            Path::new("/plugins/ab/main.js")
        ));
    }

    #[cfg(windows)]
    #[test]
    fn windows_prefix_forms_are_compared_consistently() {
        assert!(is_within(
            Path::new(r"\\?\C:\plugins\a"),
            Path::new(r"\\?\C:\plugins\a\main.js")
        ));
        assert!(is_within(
            Path::new(r"\\?\UNC\host\share\a"),
            Path::new(r"\\?\UNC\host\share\a\main.js")
        ));
    }
}
