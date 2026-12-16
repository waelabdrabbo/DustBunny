//! Recursive removal that never resolves a name through a directory it has
//! not pinned itself, so a directory swapped for a link mid-delete costs only
//! the link. Unix opens every directory with `O_NOFOLLOW` and removes entries
//! relative to that descriptor. Windows holds each directory on the way down
//! open without `FILE_SHARE_DELETE`, which keeps it from being renamed or
//! replaced, and opens every entry with `FILE_FLAG_OPEN_REPARSE_POINT` so a
//! link is deleted rather than entered. Only the components above `path` are
//! resolved normally, as in `std::fs::remove_dir_all`.

use std::io;
use std::path::Path;

/// Remove `path` and everything below it, calling `on_entry` once for every
/// entry removed, `path` included. Entries that vanish on their own count as
/// removed without a call; entries created during the removal are removed too.
pub fn remove_tree(path: &Path, on_entry: &mut dyn FnMut()) -> io::Result<()> {
    imp::remove_tree(path, on_entry)
}

const NOT_EMPTY_RETRIES: u32 = 3;

fn is_missing(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::NotFound
}

#[cfg(unix)]
mod imp {
    use super::{NOT_EMPTY_RETRIES, is_missing};
    use std::ffi::{CStr, CString};
    use std::io;
    use std::mem::MaybeUninit;
    use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    const BATCH: usize = 1024;
    const DIR_FLAGS: libc::c_int =
        libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;

    struct Entry {
        name: CString,
        is_dir: Option<bool>,
    }

    fn cvt(ret: libc::c_int) -> io::Result<libc::c_int> {
        if ret == -1 {
            Err(io::Error::last_os_error())
        } else {
            Ok(ret)
        }
    }

    fn open_dir_at(parent: RawFd, name: &CStr) -> io::Result<OwnedFd> {
        let fd = cvt(unsafe { libc::openat(parent, name.as_ptr(), DIR_FLAGS) })?;
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    fn unlink_at(parent: RawFd, name: &CStr, flags: libc::c_int) -> io::Result<()> {
        cvt(unsafe { libc::unlinkat(parent, name.as_ptr(), flags) }).map(drop)
    }

    /// Up to [`BATCH`] names from a fresh stream, closed before any of them
    /// is removed: unlinking while a stream is open can make it skip entries.
    fn list_batch(dir: RawFd) -> io::Result<Vec<Entry>> {
        let fd = open_dir_at(dir, c".")?;
        let stream = unsafe { libc::fdopendir(fd.as_raw_fd()) };
        if stream.is_null() {
            return Err(io::Error::last_os_error());
        }
        let _ = fd.into_raw_fd();
        let mut entries = Vec::new();
        while entries.len() < BATCH {
            let entry = unsafe { libc::readdir(stream) };
            if entry.is_null() {
                break;
            }
            let name = unsafe { CStr::from_ptr((*entry).d_name.as_ptr()) };
            if name == c"." || name == c".." {
                continue;
            }
            let is_dir = match unsafe { (*entry).d_type } {
                libc::DT_DIR => Some(true),
                libc::DT_UNKNOWN => None,
                _ => Some(false),
            };
            entries.push(Entry {
                name: name.to_owned(),
                is_dir,
            });
        }
        unsafe { libc::closedir(stream) };
        Ok(entries)
    }

    fn is_dir_at(parent: RawFd, name: &CStr) -> io::Result<bool> {
        let mut stat = MaybeUninit::<libc::stat>::uninit();
        cvt(unsafe {
            libc::fstatat(
                parent,
                name.as_ptr(),
                stat.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        })?;
        let mode = unsafe { stat.assume_init() }.st_mode;
        Ok(mode & libc::S_IFMT == libc::S_IFDIR)
    }

    fn remove_contents(dir: RawFd, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        loop {
            let batch = list_batch(dir)?;
            if batch.is_empty() {
                return Ok(());
            }
            for entry in batch {
                remove_entry(dir, &entry, on_entry)?;
            }
        }
    }

    fn remove_entry(parent: RawFd, entry: &Entry, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        let is_dir = match entry.is_dir {
            Some(is_dir) => is_dir,
            None => match is_dir_at(parent, &entry.name) {
                Ok(is_dir) => is_dir,
                Err(err) if is_missing(&err) => return Ok(()),
                Err(err) => return Err(err),
            },
        };
        if !is_dir {
            match unlink_at(parent, &entry.name, 0) {
                Ok(()) => {
                    on_entry();
                    return Ok(());
                }
                Err(err) if is_missing(&err) => return Ok(()),
                Err(err) if matches!(err.raw_os_error(), Some(libc::EISDIR | libc::EPERM)) => {}
                Err(err) => return Err(err),
            }
        }
        remove_dir_at(parent, &entry.name, on_entry)
    }

    fn remove_dir_at(parent: RawFd, name: &CStr, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        let mut attempt = 0;
        loop {
            let dir = match open_dir_at(parent, name) {
                Ok(dir) => dir,
                Err(err) if is_missing(&err) => return Ok(()),
                Err(err)
                    if matches!(
                        err.raw_os_error(),
                        Some(libc::ENOTDIR | libc::ELOOP | libc::EMLINK)
                    ) =>
                {
                    return match unlink_at(parent, name, 0) {
                        Ok(()) => {
                            on_entry();
                            Ok(())
                        }
                        Err(err) if is_missing(&err) => Ok(()),
                        Err(err) => Err(err),
                    };
                }
                Err(err) => return Err(err),
            };
            remove_contents(dir.as_raw_fd(), on_entry)?;
            drop(dir);
            match unlink_at(parent, name, libc::AT_REMOVEDIR) {
                Ok(()) => {
                    on_entry();
                    return Ok(());
                }
                Err(err) if is_missing(&err) => return Ok(()),
                Err(err)
                    if err.kind() == io::ErrorKind::DirectoryNotEmpty
                        && attempt < NOT_EMPTY_RETRIES =>
                {
                    attempt += 1;
                }
                Err(err) if err.raw_os_error() == Some(libc::ENOTDIR) => {
                    attempt += 1;
                    if attempt > NOT_EMPTY_RETRIES {
                        return Err(err);
                    }
                }
                Err(err) => return Err(err),
            }
        }
    }

    pub fn remove_tree(path: &Path, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        let name = CString::new(path.as_os_str().as_bytes())?;
        remove_dir_at(libc::AT_FDCWD, &name, on_entry)
    }
}

#[cfg(windows)]
mod imp {
    use super::{NOT_EMPTY_RETRIES, is_missing};
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::path::Path;
    use windows_sys::Win32::Foundation::{
        ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
        ERROR_SHARING_VIOLATION, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE,
        FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
        FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_INFO_BY_HANDLE_CLASS, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_MODE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        FILE_WRITE_ATTRIBUTES, FileBasicInfo, FileDispositionInfo, FileDispositionInfoEx,
        GetFileInformationByHandle, OPEN_EXISTING, SYNCHRONIZE, SetFileInformationByHandle,
    };

    const ACCESS: u32 = DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES | SYNCHRONIZE;
    const PINNED: FILE_SHARE_MODE = FILE_SHARE_READ | FILE_SHARE_WRITE;
    const SHARED: FILE_SHARE_MODE = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;

    fn wide(path: &Path) -> Vec<u16> {
        let text: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .map(|unit| {
                if unit == u16::from(b'/') {
                    u16::from(b'\\')
                } else {
                    unit
                }
            })
            .collect();
        let verbatim: Vec<u16> = r"\\?\".encode_utf16().collect();
        let mut out = if text.starts_with(&verbatim) {
            text
        } else if text.starts_with(&[u16::from(b'\\'), u16::from(b'\\')]) {
            let mut out: Vec<u16> = r"\\?\UNC".encode_utf16().collect();
            out.extend_from_slice(&text[1..]);
            out
        } else {
            let mut out = verbatim;
            out.extend(text);
            out
        };
        out.push(0);
        out
    }

    fn open(path: &Path, share: FILE_SHARE_MODE) -> io::Result<OwnedHandle> {
        let name = wide(path);
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                ACCESS,
                share,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                std::ptr::null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(handle.cast()) })
    }

    fn raw(handle: &OwnedHandle) -> HANDLE {
        handle.as_raw_handle().cast()
    }

    fn attributes(handle: &OwnedHandle) -> io::Result<u32> {
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        if unsafe { GetFileInformationByHandle(raw(handle), &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.dwFileAttributes)
    }

    fn set_info<T>(
        handle: &OwnedHandle,
        class: FILE_INFO_BY_HANDLE_CLASS,
        info: &T,
    ) -> io::Result<()> {
        let size = u32::try_from(std::mem::size_of::<T>()).unwrap_or(u32::MAX);
        let ok = unsafe {
            SetFileInformationByHandle(raw(handle), class, (info as *const T).cast(), size)
        };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    fn delete(handle: &OwnedHandle, attributes: u32) -> io::Result<()> {
        let posix = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_DELETE
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        };
        let err = match set_info(handle, FileDispositionInfoEx, &posix) {
            Ok(()) => return Ok(()),
            Err(err) => err,
        };
        let unsupported = err.raw_os_error().is_some_and(|code| {
            [
                ERROR_INVALID_PARAMETER,
                ERROR_NOT_SUPPORTED,
                ERROR_INVALID_FUNCTION,
            ]
            .contains(&(code as u32))
        });
        if !unsupported {
            return Err(err);
        }
        if attributes & FILE_ATTRIBUTE_READONLY != 0 {
            let cleared = attributes & !FILE_ATTRIBUTE_READONLY;
            let basic = FILE_BASIC_INFO {
                CreationTime: 0,
                LastAccessTime: 0,
                LastWriteTime: 0,
                ChangeTime: 0,
                FileAttributes: if cleared == 0 {
                    FILE_ATTRIBUTE_NORMAL
                } else {
                    cleared
                },
            };
            set_info(handle, FileBasicInfo, &basic)?;
        }
        set_info(
            handle,
            FileDispositionInfo,
            &FILE_DISPOSITION_INFO { DeleteFile: true },
        )
    }

    fn remove_children(dir: &Path, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        loop {
            let names = std::fs::read_dir(dir)?
                .map(|entry| entry.map(|entry| entry.file_name()))
                .collect::<io::Result<Vec<OsString>>>()?;
            if names.is_empty() {
                return Ok(());
            }
            for name in names {
                remove_path(&dir.join(name), on_entry)?;
            }
        }
    }

    /// A directory is held without `FILE_SHARE_DELETE` while its children are
    /// removed by path, so no component of those paths can be swapped. A file
    /// someone else holds with delete access is reopened shared; a directory in
    /// that state is refused rather than entered unpinned.
    fn remove_path(path: &Path, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        let (handle, pinned) = match open(path, PINNED) {
            Ok(handle) => (handle, true),
            Err(err) if is_missing(&err) => return Ok(()),
            Err(err) if err.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {
                match open(path, SHARED) {
                    Ok(handle) => (handle, false),
                    Err(err) if is_missing(&err) => return Ok(()),
                    Err(err) => return Err(err),
                }
            }
            Err(err) => return Err(err),
        };
        let attributes = attributes(&handle)?;
        let real_dir = attributes & FILE_ATTRIBUTE_DIRECTORY != 0
            && attributes & FILE_ATTRIBUTE_REPARSE_POINT == 0;
        if real_dir && !pinned {
            return Err(io::Error::from_raw_os_error(ERROR_SHARING_VIOLATION as i32));
        }
        let mut attempt = 0;
        loop {
            if real_dir {
                remove_children(path, on_entry)?;
            }
            match delete(&handle, attributes) {
                Ok(()) => break,
                Err(err)
                    if real_dir
                        && err.kind() == io::ErrorKind::DirectoryNotEmpty
                        && attempt < NOT_EMPTY_RETRIES =>
                {
                    attempt += 1;
                }
                Err(err) => return Err(err),
            }
        }
        drop(handle);
        on_entry();
        Ok(())
    }

    pub fn remove_tree(path: &Path, on_entry: &mut dyn FnMut()) -> io::Result<()> {
        remove_path(path, on_entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "dustbunny-safe-remove-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        crate::paths::strip_verbatim(&fs::canonicalize(&root).unwrap())
    }

    #[test]
    fn removes_a_tree_and_counts_every_entry() {
        let root = temp_root("count");
        let tree = root.join("tree");
        fs::create_dir_all(tree.join("a/b")).unwrap();
        fs::write(tree.join("one"), b"1").unwrap();
        fs::write(tree.join("a/two"), b"2").unwrap();
        fs::write(tree.join("a/b/three"), b"3").unwrap();
        for index in 0..1500 {
            fs::write(tree.join("a").join(format!("bulk{index}")), b"x").unwrap();
        }
        let mut count = 0u64;

        remove_tree(&tree, &mut || count += 1).unwrap();

        assert!(!tree.exists());
        assert_eq!(count, 1506);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn removes_read_only_entries() {
        let root = temp_root("readonly");
        let tree = root.join("tree");
        fs::create_dir_all(&tree).unwrap();
        let file = tree.join("locked");
        fs::write(&file, b"x").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();

        remove_tree(&tree, &mut || {}).unwrap();

        assert!(!tree.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_missing_tree_is_already_removed() {
        let root = temp_root("missing");
        let mut count = 0u64;

        remove_tree(&root.join("absent"), &mut || count += 1).unwrap();

        assert_eq!(count, 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_directory_swapped_for_a_symlink_mid_delete_is_unlinked_not_entered() {
        let root = temp_root("swap");
        let tree = root.join("tree");
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep"), b"keep").unwrap();
        for index in 0..8 {
            let dir = tree.join(format!("d{index}")).join("inner");
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("victim"), b"x").unwrap();
            fs::write(tree.join(format!("f{index}")), b"x").unwrap();
        }
        let mut swapped = false;
        let mut swap = || {
            if swapped {
                return;
            }
            swapped = true;
            for index in 0..8 {
                let dir = tree.join(format!("d{index}"));
                if dir.is_dir() && !dir.is_symlink() {
                    fs::rename(&dir, root.join(format!("moved{index}"))).unwrap();
                    std::os::unix::fs::symlink(&outside, &dir).unwrap();
                }
            }
        };

        remove_tree(&tree, &mut swap).unwrap();

        assert!(swapped);
        assert!(!tree.exists());
        assert!(outside.join("keep").is_file());
        fs::remove_dir_all(root).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_root_that_is_a_symlink_is_unlinked_not_entered() {
        let root = temp_root("root-link");
        let outside = root.join("outside");
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("keep"), b"keep").unwrap();
        let link = root.join("link");
        std::os::unix::fs::symlink(&outside, &link).unwrap();

        remove_tree(&link, &mut || {}).unwrap();

        assert!(fs::symlink_metadata(&link).is_err());
        assert!(outside.join("keep").is_file());
        fs::remove_dir_all(root).unwrap();
    }
}
