//! Write an unnamed file, then exchange it with the checked project entry.
//! Never truncate the original or unlink a project filename.
use std::ffi::{CStr, CString};
use std::fs::{File, Metadata};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use crate::platform::{NotSaved, Publication};
use std::path::Path;

fn check(ok: bool) -> io::Result<()> {
    ok.then_some(()).ok_or_else(|| io::ErrorKind::PermissionDenied.into())
}

fn syscall(status: i32) -> io::Result<()> {
    if status < 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

fn open_at(dir: &File, name: &CStr, flags: i32) -> io::Result<File> {
    let fd = unsafe {
        libc::openat(dir.as_raw_fd(), name.as_ptr(), flags | libc::O_NOFOLLOW | libc::O_CLOEXEC, 0o600 as libc::mode_t)
    };
    syscall(fd)?;
    Ok(unsafe { File::from_raw_fd(fd) })
}

fn same(dir: &File, name: &CStr, expected: &Metadata) -> io::Result<bool> {
    let m = open_at(dir, name, libc::O_PATH)?.metadata()?;
    Ok(m.dev() == expected.dev() && m.ino() == expected.ino())
}

/// Isolate the completed part before hashing. A new entry at the public part
/// name cannot be published, discarded or overwritten by rollback.
pub fn publish_download<E: From<io::Error>>(
    part: &Path, dest: &Path, verify: impl FnOnce(&File) -> Result<Publication, E>,
) -> Result<bool, E> {
    let dest = std::path::absolute(dest)?;
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let name = |p: &Path| CString::new(p.file_name().ok_or_else(invalid)?.as_bytes()).map_err(io::Error::from);
    let dir = super::open_parent(&dest.parent().ok_or_else(invalid)?.canonicalize()?)?;
    let source = name(part)?;
    let target = name(&dest)?;
    let file = open_at(&dir, &source, libc::O_RDONLY | libc::O_NONBLOCK)?;
    let original = file.metadata()?;
    check(original.is_file() && original.nlink() == 1)?;
    let temp = CString::new(super::super::staging_name()).map_err(io::Error::from)?;
    syscall(unsafe { libc::mkdirat(dir.as_raw_fd(), temp.as_ptr(), 0o700) })?;
    let stage = open_at(&dir, &temp, libc::O_RDONLY | libc::O_DIRECTORY)?;
    let private = stage.metadata()?;
    check(private.uid() == unsafe { libc::geteuid() } && private.mode() & 0o777 == 0o700)?;
    let move_entry = |from: &File, old: &CStr, to: &File, new: &CStr, flags| {
        syscall(unsafe { libc::renameat2(from.as_raw_fd(), old.as_ptr(), to.as_raw_fd(), new.as_ptr(), flags) })
    };
    let entry = c"entry";
    let publish = || -> Result<bool, E> {
        check(same(&stage, entry, &original)?)?;
        let before = file.metadata()?;
        let action = verify(&file)?;
        let after = file.metadata()?;
        check(after.nlink() == 1 && before.len() == after.len()
            && before.ctime() == after.ctime() && before.ctime_nsec() == after.ctime_nsec()
            && before.modified()? == after.modified()? && same(&stage, entry, &original)?)?;
        if matches!(action, Publication::Discard) {
            syscall(unsafe { libc::unlinkat(stage.as_raw_fd(), entry.as_ptr(), 0) })?;
            Ok(false)
        } else {
            let flags = if matches!(action, Publication::Create) { libc::RENAME_NOREPLACE } else { 0 };
            move_entry(&stage, entry, &dir, &target, flags)?;
            Ok(true)
        }
    };
    let result = match move_entry(&dir, &source, &stage, entry, libc::RENAME_NOREPLACE) {
        Ok(()) => {
            let result = publish();
            if result.is_err() {
                let _ = move_entry(&stage, entry, &dir, &source, libc::RENAME_NOREPLACE);
            }
            result
        }
        Err(e) => Err(e.into()),
    };
    if same(&dir, &temp, &private).unwrap_or(false) {
        unsafe { libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), libc::AT_REMOVEDIR); }
    }
    result
}

fn exchange(dir: &File, name: &CStr, stage: &File) -> io::Result<()> {
    syscall(unsafe {
        libc::renameat2(dir.as_raw_fd(), name.as_ptr(), stage.as_raw_fd(), c"entry".as_ptr(), libc::RENAME_EXCHANGE)
    })
}

pub fn replace_checked(path: &Path, old: &File, bytes: &[u8], verify: impl FnOnce() -> Result<(), NotSaved>) -> Result<(), NotSaved> {
    let parent = path.parent().ok_or(NotSaved::Failed)?;
    let dir = super::open_without_links(parent, libc::O_DIRECTORY | libc::O_RDONLY)?;
    let name = CString::new(path.file_name().ok_or(NotSaved::Failed)?.as_bytes()).map_err(io::Error::from)?;
    let original = old.metadata()?;
    let mut new = open_at(&dir, c".", libc::O_RDWR | libc::O_TMPFILE)?;
    let fresh = new.metadata()?;
    // Do not discard ACLs, extended attributes, ownership or special permissions.
    if original.uid() != fresh.uid() || original.gid() != fresh.gid() || original.mode() & 0o7000 != 0 {
        return Err(NotSaved::Access);
    }
    for file in [old, &new] {
        match unsafe { libc::flistxattr(file.as_raw_fd(), std::ptr::null_mut(), 0) } {
            0 => (),
            -1 => return Err(NotSaved::Failed),
            _ => return Err(NotSaved::Metadata),
        }
    }
    new.write_all(bytes)?;
    new.set_permissions(original.permissions())?;
    new.sync_all()?;
    let temp = CString::new(super::super::staging_name()).map_err(io::Error::from)?;
    syscall(unsafe { libc::mkdirat(dir.as_raw_fd(), temp.as_ptr(), 0o700) })?;
    let stage = open_at(&dir, &temp, libc::O_RDONLY | libc::O_DIRECTORY)?;
    let private = stage.metadata()?;
    check(private.uid() == unsafe { libc::geteuid() } && private.mode() & 0o777 == 0o700)?;
    let publish = || {
        let from = CString::new(format!("/proc/self/fd/{}", new.as_raw_fd())).map_err(io::Error::from)?;
        syscall(unsafe {
            libc::linkat(libc::AT_FDCWD, from.as_ptr(), stage.as_raw_fd(), c"entry".as_ptr(), libc::AT_SYMLINK_FOLLOW)
        })?;
        let ready = || {
            check(same(&dir, &name, &original)? && same(&stage, c"entry", &fresh)?)?;
            verify()?;
            exchange(&dir, &name, &stage).map_err(NotSaved::from)
        };
        if let Err(e) = ready() {
            if !same(&stage, c"entry", &fresh).unwrap_or(false)
                || unsafe { libc::unlinkat(stage.as_raw_fd(), c"entry".as_ptr(), 0) } != 0
            {
                return Err(NotSaved::Uncertain);
            }
            return Err(e);
        }
        // The source may have been substituted just before the exchange. Restore
        // it if our new file is still in place. Otherwise retain both for review.
        let finish = || {
            check(same(&dir, &name, &fresh)?)?;
            let displaced = open_at(&stage, c"entry", libc::O_PATH)?.metadata()?;
            let expected = displaced.dev() == original.dev() && displaced.ino() == original.ino()
                && displaced.mtime() == original.mtime() && displaced.mtime_nsec() == original.mtime_nsec()
                && displaced.len() == original.len();
            if !expected {
                exchange(&dir, &name, &stage)?;
            }
            dir.sync_all()?;
            check(same(&stage, c"entry", if expected { &original } else { &fresh })?)?;
            syscall(unsafe { libc::unlinkat(stage.as_raw_fd(), c"entry".as_ptr(), 0) })?;
            Ok::<_, io::Error>(expected)
        };
        if !finish().map_err(|_| NotSaved::Uncertain)? {
            return Err(NotSaved::Changed);
        }
        Ok(())
    };
    let result = publish();
    if !same(&dir, &temp, &private).unwrap_or(false)
        || unsafe { libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), libc::AT_REMOVEDIR) } != 0
    {
        return Err(NotSaved::Uncertain);
    }
    result
}
