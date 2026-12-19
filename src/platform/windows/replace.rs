//! Rename only the handles we own. A late hard link keeps pointing at the old bytes.
use std::ffi::OsStr;
use std::fs::File;
use std::io::{self, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::AsRawHandle;
use crate::platform::{NotSaved, Publication};
use std::path::Path;
use windows_sys::Win32::Storage::FileSystem::*;

pub(super) fn rename(file: &File, dir: &File, name: &OsStr) -> io::Result<()> {
    rename_handle(file, dir, name, false)
}

fn rename_handle(file: &File, dir: &File, name: &OsStr, replace: bool) -> io::Result<()> {
    use windows_sys::Wdk::Storage::FileSystem::{NtSetInformationFile, FileRenameInformation, FILE_RENAME_INFORMATION};
    use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
    let wide: Vec<u16> = name.encode_wide().collect();
    let bytes = wide.len() * 2;
    let len = std::mem::size_of::<FILE_RENAME_INFORMATION>() + bytes;
    let mut buffer = vec![0usize; len.div_ceil(std::mem::size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut status = std::mem::MaybeUninit::uninit();
    // Only downloads replace an existing destination. Project edits and rollback never do.
    let result = unsafe {
        (*info).Anonymous.ReplaceIfExists = replace.into();
        (*info).RootDirectory = dir.as_raw_handle();
        (*info).FileNameLength = bytes as u32;
        std::ptr::copy_nonoverlapping(wide.as_ptr(), std::ptr::addr_of_mut!((*info).FileName).cast(), wide.len());
        NtSetInformationFile(file.as_raw_handle(), status.as_mut_ptr(), info.cast(), len as u32, FileRenameInformation)
    };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(result) } as i32));
    }
    Ok(())
}

/// Exclude writes and renames from the first read through publication or discard.
pub fn publish_download<E: From<io::Error>>(
    part: &Path, dest: &Path, verify: impl FnOnce(&File) -> Result<Publication, E>,
) -> Result<bool, E> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    let dest = std::path::absolute(dest)?;
    let parent = dest.parent().ok_or(io::Error::from(io::ErrorKind::InvalidInput))?.canonicalize()?;
    let dir = super::open_parent(&parent)?;
    let path = parent.join(part.file_name().ok_or(io::Error::from(io::ErrorKind::InvalidInput))?);
    let file = File::options().access_mode(FILE_GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(&path)?;
    let file = super::check_path(file, &path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !super::single_link(&file)? {
        return Err(io::Error::from(io::ErrorKind::PermissionDenied).into());
    }
    let action = verify(&file)?;
    if matches!(action, Publication::Discard) {
        super::discard(&file)?;
        Ok(false)
    } else {
        let name = dest.file_name().ok_or(io::Error::from(io::ErrorKind::InvalidInput))?;
        rename_handle(&file, &dir, name, matches!(action, Publication::Replace))?;
        Ok(true)
    }
}

fn security(file: &File) -> io::Result<Vec<u8>> {
    use windows_sys::Win32::Security::*;
    let requested = OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION;
    let mut size = 0;
    unsafe { GetKernelObjectSecurity(file.as_raw_handle(), requested, std::ptr::null_mut(), 0, &mut size) };
    let mut bytes = vec![0u8; size as usize];
    if size == 0 || unsafe { GetKernelObjectSecurity(file.as_raw_handle(), requested, bytes.as_mut_ptr().cast(), size, &mut size) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(bytes)
}

fn indexing_for_replacement(file: &File) -> Result<u32, NotSaved> {
    let attrs = file.metadata()?.file_attributes();
    if attrs & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_ARCHIVE | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED) != 0 {
        return Err(NotSaved::Attributes);
    }
    // A replacement must not silently discard additional data streams.
    let mut buffer = [0u64; 128];
    let info = buffer.as_mut_ptr().cast::<FILE_STREAM_INFO>();
    if unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileStreamInfo, info.cast(), std::mem::size_of_val(&buffer) as u32) } == 0 {
        return Err(NotSaved::Failed);
    }
    if unsafe { (*info).NextEntryOffset != 0 || (*info).StreamNameLength != 14 } {
        return Err(NotSaved::Metadata);
    }
    Ok(attrs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED)
}

fn check_indexing(file: &File, expected: u32) -> io::Result<()> {
    if file.metadata()?.file_attributes() & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED != expected {
        return Err(io::ErrorKind::Unsupported.into());
    }
    Ok(())
}

// The staging file may inherit the opposite setting. Match it before writing any content.
fn set_indexing(file: &File, expected: u32) -> io::Result<()> {
    let attrs = file.metadata()?.file_attributes();
    if attrs & FILE_ATTRIBUTE_NOT_CONTENT_INDEXED == expected {
        return Ok(());
    }
    let updated = (attrs & !(FILE_ATTRIBUTE_NORMAL | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED)) | expected;
    // Zero timestamps leave them unchanged. Zero attributes would leave the old flag in place.
    let info = FILE_BASIC_INFO {
        CreationTime: 0, LastAccessTime: 0, LastWriteTime: 0, ChangeTime: 0,
        FileAttributes: if updated == 0 { FILE_ATTRIBUTE_NORMAL } else { updated },
    };
    let ok = unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), FileBasicInfo,
            std::ptr::from_ref(&info).cast(), std::mem::size_of_val(&info) as u32)
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    check_indexing(file, expected)
}

pub fn replace_checked(path: &Path, old: &File, bytes: &[u8], verify: impl FnOnce() -> Result<(), NotSaved>) -> Result<(), NotSaved> {
    let dir = super::open_parent(path.parent().ok_or(NotSaved::Failed)?)?;
    let name = path.file_name().ok_or(NotSaved::Failed)?;
    let indexing = indexing_for_replacement(old)?;
    let temp = super::super::staging_name();
    let mut new = super::create_entry(&dir, OsStr::new(&temp), false, true)?;
    let publish = || {
        // Refuse to broaden permissions or silently change ownership.
        if security(old)? != security(&new)? {
            return Err(NotSaved::Access);
        }
        set_indexing(&new, indexing).map_err(|_| NotSaved::Indexing)?;
        new.write_all(bytes)?;
        new.sync_all()?;
        verify()?;
        check_indexing(old, indexing).map_err(|_| NotSaved::Indexing)?;
        check_indexing(&new, indexing).map_err(|_| NotSaved::Indexing)?;
        rename(old, &dir, OsStr::new(&super::super::staging_name()))?;
        if let Err(e) = rename(&new, &dir, name) {
            rename(old, &dir, name).map_err(|_| NotSaved::Uncertain)?;
            return Err(e.into());
        }
        Ok(())
    };
    if let Err(e) = publish() {
        super::discard(&new).map_err(|_| NotSaved::Uncertain)?;
        return Err(e);
    }
    super::discard(old).map_err(|_| NotSaved::Uncertain)
}
