//! Windows: processes (Toolhelp), port -> PID (GetExtendedTcpTable), clipboard, windows, single instance.

use super::ProcInfo;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Threading::*;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

mod replace;
pub use replace::{copy_carry, create_private, publish_download, replace_checked};

/// Compare the open handle with the validated canonical path before reading or replacing.
pub fn open_resolved(path: &std::path::Path, write: bool) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    let mut options = std::fs::OpenOptions::new();
    if write {
        use windows_sys::Win32::Storage::FileSystem::*;
        options.share_mode(FILE_SHARE_READ).access_mode(FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE);
    }
    let file = options.read(true).write(write).open(path)?;
    check_path(file, path)
}

pub fn open_parent(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    open_directory(path, windows_sys::Win32::Storage::FileSystem::FILE_TRAVERSE)
}

pub fn open_version(path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use windows_sys::Win32::Storage::FileSystem::{DELETE, FILE_TRAVERSE};
    open_directory(path, FILE_TRAVERSE | DELETE)
}

pub(super) fn move_version(dir: &std::fs::File, parent: &std::fs::File, name: &std::ffi::OsStr) -> std::io::Result<()> {
    replace::rename(dir, parent, name)
}

fn open_directory(path: &std::path::Path, access: u32) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::*;
    let dir = std::fs::OpenOptions::new().access_mode(access | FILE_READ_ATTRIBUTES)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(path)?;
    if !dir.metadata()?.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    check_path(dir, path)
}

pub fn list_resolved(path: &std::path::Path, limit: usize) -> std::io::Result<Vec<super::FolderEntry>> {
    use std::io::{Error, ErrorKind};
    use std::mem::offset_of;
    use windows_sys::Win32::Storage::FileSystem::*;
    let dir = open_directory(path, FILE_LIST_DIRECTORY)?;
    let mut entries = Vec::new();
    // Each call continues from the previous batch on this same checked handle.
    #[repr(align(8))]
    struct Batch([u8; 16384]);
    let mut batch = Batch([0; 16384]);
    while entries.len() < limit {
        let ok = unsafe {
            GetFileInformationByHandleEx(dir.as_raw_handle(), FileIdBothDirectoryInfo,
                batch.0.as_mut_ptr().cast(), batch.0.len() as u32)
        };
        if ok == 0 {
            let e = Error::last_os_error();
            if e.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                break;
            }
            return Err(e);
        }
        let mut record = &batch.0[..];
        loop {
            let header = record.first_chunk::<{ std::mem::size_of::<FILE_ID_BOTH_DIR_INFO>() }>().ok_or(ErrorKind::InvalidData)?;
            // The final field is a variable-length UTF-16 name, measured in bytes.
            let info = unsafe { header.as_ptr().cast::<FILE_ID_BOTH_DIR_INFO>().read_unaligned() };
            let start = offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
            let next = info.NextEntryOffset as usize;
            let end = if next == 0 { record.len() } else { next };
            let raw = record.get(start..end).and_then(|b| b.get(..info.FileNameLength as usize)).ok_or(ErrorKind::InvalidData)?;
            if raw.is_empty() || raw.len() % 2 != 0 {
                return Err(ErrorKind::InvalidData.into());
            }
            let name = String::from_utf16_lossy(&raw.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>());
            if name != "." && name != ".." {
                let directory = (info.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0)
                    .then(|| info.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0);
                entries.push(super::FolderEntry { name, directory });
            }
            if next == 0 || entries.len() == limit {
                break;
            }
            record = &record[next..];
        }
    }
    Ok(entries)
}

pub(super) fn check_path(file: std::fs::File, path: &std::path::Path) -> std::io::Result<std::fs::File> {
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    // Backup paths can use ordinary drive or UNC spelling. Normalize the spelling
    // without resolving links again. GetFinalPathNameByHandleW uses verbatim paths.
    let path = std::path::absolute(path)?;
    let mut expected = path.as_os_str().encode_wide().collect::<Vec<_>>();
    if let Some(std::path::Component::Prefix(prefix)) = path.components().next() {
        match prefix.kind() {
            std::path::Prefix::UNC(..) => { expected.splice(..2, r"\\?\UNC\".encode_utf16()); }
            std::path::Prefix::Disk(_) => { expected.splice(..0, r"\\?\".encode_utf16()); }
            _ => {}
        }
    }
    let mut buffer = vec![0u16; expected.len() + 1];
    let len = unsafe {
        GetFinalPathNameByHandleW(file.as_raw_handle(), buffer.as_mut_ptr(), buffer.len() as u32, 0)
    } as usize;
    if len == 0 {
        return Err(std::io::Error::last_os_error());
    }
    if len != expected.len() || buffer[..len] != expected {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    Ok(file)
}

/// FILE_CREATE returns a handle to the new entry and fails if the name is taken.
pub(super) fn create_child(parent: &std::fs::File, name: &std::ffi::OsStr, directory: bool) -> std::io::Result<std::fs::File> {
    create_entry(parent, name, directory, false)
}

fn create_entry(parent: &std::fs::File, name: &std::ffi::OsStr, directory: bool, staging: bool) -> std::io::Result<std::fs::File> {
    use windows_sys::Wdk::Foundation::OBJECT_ATTRIBUTES;
    use windows_sys::Wdk::Storage::FileSystem::{NtCreateFile, FILE_CREATE, FILE_DIRECTORY_FILE, FILE_NON_DIRECTORY_FILE, FILE_SYNCHRONOUS_IO_NONALERT};
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::Kernel::{OBJ_CASE_INSENSITIVE, OBJ_DONT_REPARSE};
    let mut wide: Vec<u16> = name.encode_wide().collect();
    let len = u16::try_from(wide.len() * 2).map_err(|_| std::io::ErrorKind::InvalidInput)?;
    let name = UNICODE_STRING { Length: len, MaximumLength: len, Buffer: wide.as_mut_ptr() };
    let attrs = OBJECT_ATTRIBUTES {
        Length: std::mem::size_of::<OBJECT_ATTRIBUTES>() as u32,
        RootDirectory: parent.as_raw_handle(),
        ObjectName: &name,
        Attributes: (OBJ_CASE_INSENSITIVE | OBJ_DONT_REPARSE) as u32,
        SecurityDescriptor: std::ptr::null_mut(),
        SecurityQualityOfService: std::ptr::null_mut(),
    };
    let (access, kind) = if directory {
        (FILE_TRAVERSE | FILE_READ_ATTRIBUTES, FILE_DIRECTORY_FILE)
    } else if staging {
        (FILE_GENERIC_READ | FILE_GENERIC_WRITE | DELETE, FILE_NON_DIRECTORY_FILE)
    } else {
        (FILE_GENERIC_WRITE, FILE_NON_DIRECTORY_FILE)
    };
    let mut handle = std::ptr::null_mut();
    let mut io = std::mem::MaybeUninit::uninit();
    // The parent and single component stay alive through this synchronous call.
    let status = unsafe {
        NtCreateFile(&mut handle, access | SYNCHRONIZE, &attrs, io.as_mut_ptr(), std::ptr::null(),
            FILE_ATTRIBUTE_NORMAL, if staging { 0 } else { FILE_SHARE_READ | FILE_SHARE_WRITE }, FILE_CREATE,
            kind | FILE_SYNCHRONOUS_IO_NONALERT, std::ptr::null(), 0)
    };
    if status < 0 {
        return Err(std::io::Error::from_raw_os_error(unsafe { RtlNtStatusToDosError(status) } as i32));
    }
    Ok(unsafe { std::fs::File::from_raw_handle(handle) })
}

pub fn single_link(file: &std::fs::File) -> std::io::Result<bool> {
    Ok(file_info(file)?.nNumberOfLinks == 1)
}

pub fn backup_id(file: &std::fs::File) -> std::io::Result<u128> {
    let info = file_info(file)?;
    Ok((u128::from(info.dwVolumeSerialNumber) << 64)
        | (u128::from(info.nFileIndexHigh) << 32) | u128::from(info.nFileIndexLow))
}

fn file_info(file: &std::fs::File) -> std::io::Result<windows_sys::Win32::Storage::FileSystem::BY_HANDLE_FILE_INFORMATION> {
    use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
    let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(info)
}

pub const CAN_UNDO_CREATION: bool = true;

pub fn recovery_path() -> Option<PathBuf> {
    None
}

pub fn recovery_folder(_: &std::path::Path) -> bool {
    false
}

/// Check and mark the same file for deletion, excluding writers and renames.
pub fn remove_resolved(path: &std::path::Path, matches: impl FnOnce(&std::fs::File) -> bool) -> std::io::Result<()> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use windows_sys::Win32::Storage::FileSystem::*;
    let file = std::fs::OpenOptions::new().access_mode(FILE_GENERIC_READ | DELETE)
        .share_mode(FILE_SHARE_READ).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
    let file = check_path(file, path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !matches(&file) {
        return Err(std::io::ErrorKind::PermissionDenied.into());
    }
    discard(&file)
}

fn discard(file: &std::fs::File) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::*;
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: 1 };
    let ok = unsafe {
        SetFileInformationByHandle(file.as_raw_handle(), FileDispositionInfo,
            std::ptr::from_ref(&disposition).cast(), std::mem::size_of_val(&disposition) as u32)
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// Move within the update folder only if the destination is free.
pub fn rename_new(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let path = |p: &std::path::Path| p.as_os_str().encode_wide().chain(Some(0)).collect::<Vec<_>>();
    // Both paths come from the program path. Omit MOVEFILE_REPLACE_EXISTING.
    if unsafe { MoveFileExW(path(from).as_ptr(), path(to).as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(Some(0))
        .collect()
}

/// No console window for child processes.
pub fn no_window(cmd: &mut Command) {
    cmd.creation_flags(CREATE_NO_WINDOW);
}

/// Basalt started by the app: no window and in its own group (it does not get the Ctrl+C of a console that starts it).
/// Also, this app's std handles stop being inheritable: otherwise Basalt would inherit the pipe of whoever
/// ran `Magma.exe start` (a .bat, PowerShell) and that console would wait until Basalt exits.
pub fn detach(cmd: &mut Command) {
    use windows_sys::Win32::System::Console::*;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    unsafe {
        for std in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            let h = GetStdHandle(std);
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0);
            }
        }
    }
    cmd.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
}

pub fn processes() -> Vec<ProcInfo> {
    let mut out = vec![];
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut e) != 0 {
            loop {
                out.push(ProcInfo {
                    pid: e.th32ProcessID,
                    ppid: e.th32ParentProcessID,
                });
                if Process32NextW(snap, &mut e) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snap);
    }
    out
}

pub fn exe_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(h);
        ok.then(|| PathBuf::from(String::from_utf16_lossy(&buf[..len as usize])))
    }
}

/// The venv redirector and the interpreter both carry the server arguments.
/// Their parent chain must also lead to the configured Basalt executable.
pub fn python_server(pid: u32, _dir: &std::path::Path) -> bool {
    let Some(exe) = exe_path(pid) else { return false };
    if !exe.file_name().is_some_and(|n| n.eq_ignore_ascii_case("python.exe")) {
        return false;
    }
    command_line(pid).is_some_and(|line| server_command(&line))
}

fn server_command(line: &str) -> bool {
    let line = line.trim_start();
    let args = if let Some(quoted) = line.strip_prefix('"') {
        quoted.split_once('"')
    } else {
        line.split_once(char::is_whitespace)
    };
    let Some((_, args)) = args else { return false };
    let mut args = args.split_whitespace().map(|s| s.trim_matches('"'));
    args.next() == Some("-m") && args.next() == Some("serve.server")
}

fn command_line(pid: u32) -> Option<String> {
    use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};

    // A UNICODE_STRING followed by up to 32767 UTF-16 code units. Keep the buffer aligned.
    let mut buf = vec![0usize; 65536 / size_of::<usize>() + 2];
    let mut len = 0;
    let status = unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let status = NtQueryInformationProcess(
            h, ProcessCommandLineInformation, buf.as_mut_ptr().cast(),
            std::mem::size_of_val(buf.as_slice()) as u32, &mut len,
        );
        CloseHandle(h);
        status
    };
    if status < 0 || (len as usize) < size_of::<UNICODE_STRING>() {
        return None;
    }
    // Validate the returned address before reading any text.
    let line = unsafe { &*buf.as_ptr().cast::<UNICODE_STRING>() };
    let offset = (line.Buffer as usize).checked_sub(buf.as_ptr() as usize)?;
    let end = offset.checked_add(line.Length as usize)?;
    if offset % 2 != 0 || line.Length % 2 != 0 || end > len as usize || end > std::mem::size_of_val(buf.as_slice()) {
        return None;
    }
    let units = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u16>(), end / 2) };
    String::from_utf16(&units[offset / 2..]).ok()
}

/// What finds the libraries of a program besides its own folder.
pub const LIBRARY_PATH: &str = "PATH";

/// Where the system looks for libraries.
pub fn library_folders(_library: &str) -> Vec<PathBuf> {
    std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default()
}

/// Before anything else in the program.
pub fn begin() {}

/// The file of this program: the one that is started, updated and has the settings beside it.
pub fn program_file() -> Option<PathBuf> {
    std::env::current_exe().ok()
}

/// Can a new version take the place of this one?
pub fn can_update() -> bool {
    cfg!(target_arch = "x86_64")
}

pub struct CheckedDownload {
    pub file: std::fs::File,
    path: PathBuf,
    _parent: std::fs::File,
}

impl CheckedDownload {
    pub fn open(path: &std::path::Path) -> std::io::Result<Self> {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        use windows_sys::Win32::Storage::FileSystem::*;
        let parent = open_parent(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
        let file = std::fs::File::options().read(true).share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path)?;
        let file = check_path(file, path)?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !single_link(&file)? {
            return Err(std::io::ErrorKind::PermissionDenied.into());
        }
        Ok(Self { file, path: path.into(), _parent: parent })
    }

    pub fn command(&self) -> std::io::Result<Command> {
        check_path(self.file.try_clone()?, &self.path)?;
        Ok(Command::new(&self.path))
    }

    pub fn still_present(&self) -> std::io::Result<bool> {
        Ok(check_path(self.file.try_clone()?, &self.path).is_ok())
    }
}

/// Name of a Linux, and version of its C library.
pub fn linux() -> Option<(String, (u32, u32))> {
    None
}

/// Where a font of the system is.
pub fn font_file(name: &str) -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("WINDIR")?).join("Fonts").join(name))
}

pub fn process_alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return false;
        }
        let mut code = 0u32;
        let ok = GetExitCodeProcess(h, &mut code) != 0;
        CloseHandle(h);
        ok && code == STILL_ACTIVE as u32
    }
}

pub struct StopTarget(OwnedHandle);

impl StopTarget {
    pub fn open(pid: u32) -> Option<Self> {
        let h = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid) };
        (!h.is_null()).then(|| Self(unsafe { OwnedHandle::from_raw_handle(h) }))
    }

    pub fn alive(&self) -> bool {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }

    pub fn kill(&self) -> bool {
        unsafe { TerminateProcess(self.0.as_raw_handle(), 1) != 0 }
    }
}

/// PID listening on the TCP port (IPv4).
pub fn listener_pid(port: u16) -> Option<u32> {
    find_listener(port, None)
}

pub fn local_listener(port: u16, address: std::net::Ipv4Addr) -> Option<u32> {
    find_listener(port, Some(address))
}

fn find_listener(port: u16, address: Option<std::net::Ipv4Addr>) -> Option<u32> {
    tcp_rows(TCP_TABLE_OWNER_PID_LISTENER, |rows| {
        let mut matching = rows.iter().filter(|r| u16::from_be((r.dwLocalPort & 0xffff) as u16) == port);
        let row = matching.next()?;
        if let Some(addr) = address {
            if matching.next().is_some() || (row.dwLocalAddr != 0 && row.dwLocalAddr.to_ne_bytes() != addr.octets()) {
                return None;
            }
        }
        Some(row.dwOwningPid)
    })
}

pub fn connection_peer(server: std::net::SocketAddrV4, client: std::net::SocketAddrV4) -> Option<super::Peer> {
    let endpoint = |ip: u32, port: u32, addr: std::net::SocketAddrV4| {
        ip.to_ne_bytes() == addr.ip().octets() && u16::from_be(port as u16) == addr.port()
    };
    tcp_rows(TCP_TABLE_OWNER_PID_CONNECTIONS, |rows| {
        let mut matching = rows.iter().filter(|r| {
            r.dwState == MIB_TCP_STATE_ESTAB as u32
                && endpoint(r.dwLocalAddr, r.dwLocalPort, server)
                && endpoint(r.dwRemoteAddr, r.dwRemotePort, client)
        });
        let Some(row) = matching.next() else { return Some(super::Peer::AwaitingAccept) };
        matching.next().is_none().then_some(super::Peer::Process(row.dwOwningPid))
    })
}

fn tcp_rows<T>(class: TCP_TABLE_CLASS, select: impl FnOnce(&[MIB_TCPROW_OWNER_PID]) -> Option<T>) -> Option<T> {
    unsafe {
        let mut size = 0u32;
        let af = windows_sys::Win32::Networking::WinSock::AF_INET as u32;
        GetExtendedTcpTable(
            std::ptr::null_mut(),
            &mut size,
            0,
            af,
            class,
            0,
        );
        if size == 0 {
            return None;
        }
        // The IPv4 owner table is a DWORD count followed by DWORD-aligned rows.
        let mut buf = vec![0u32; (size as usize).div_ceil(4) + 256];
        size = u32::try_from(buf.len() * 4).ok()?;
        if GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            0,
            af,
            class,
            0,
        ) != 0
        {
            return None;
        }
        let count = buf[0] as usize;
        if count > std::mem::size_of_val(&buf[1..]) / std::mem::size_of::<MIB_TCPROW_OWNER_PID>() {
            return None;
        }
        select(std::slice::from_raw_parts(buf[1..].as_ptr().cast(), count))
    }
}

/// (for file names "20261211-203912", for the log "2026-12-11 20:39:12")
pub fn local_timestamp() -> (String, String) {
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    (
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        ),
        format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
        ),
    )
}

/// Physical RAM in MiB: (total, available).
pub fn ram_mib() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::*;
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    const MIB: u64 = 1024 * 1024;
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then(|| (m.ullTotalPhys / MIB, m.ullAvailPhys / MIB))
}

/// Memory Windows can promise to the programs (RAM plus page file) in MiB: (limit, available).
pub fn commit_mib() -> Option<(u64, u64)> {
    use windows_sys::Win32::System::SystemInformation::*;
    let mut m: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
    const MIB: u64 = 1024 * 1024;
    (unsafe { GlobalMemoryStatusEx(&mut m) } != 0).then(|| (m.ullTotalPageFile / MIB, m.ullAvailPageFile / MIB))
}

/// A file to read without copying it: only the parts that are used take memory. It stays open until the program ends.
pub fn map_file(path: &std::path::Path) -> Option<&'static [u8]> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Memory::*;
    let file = std::fs::File::open(path).ok()?;
    let len = usize::try_from(file.metadata().ok()?.len()).ok().filter(|n| *n > 0)?;
    unsafe {
        let map = CreateFileMappingW(file.as_raw_handle(), std::ptr::null(), PAGE_READONLY, 0, 0, std::ptr::null());
        if map.is_null() {
            return None;
        }
        let view = MapViewOfFile(map, FILE_MAP_READ, 0, 0, 0);
        CloseHandle(map); // the view keeps it
        (!view.Value.is_null()).then(|| std::slice::from_raw_parts(view.Value as *const u8, len))
    }
}

/// The rows of the fonts of Windows are good as they are.
pub fn map_font(path: &std::path::Path, _row: (f32, f32)) -> Option<&'static [u8]> {
    map_file(path)
}

/// Build of Windows: 18362 is 10 1903, 22000 the first 11.
pub fn system_build() -> Option<u32> {
    use windows_sys::Win32::System::SystemInformation::OSVERSIONINFOW;
    let mut v: OSVERSIONINFOW = unsafe { std::mem::zeroed() };
    v.dwOSVersionInfoSize = std::mem::size_of::<OSVERSIONINFOW>() as u32;
    // GetVersionEx says what the manifest of the program allows
    (unsafe { windows_sys::Wdk::System::SystemServices::RtlGetVersion(&mut v) } == 0).then_some(v.dwBuildNumber)
}

/// Bytes the user can still write on the disk of an existing folder.
pub fn disk_free(dir: &std::path::Path) -> Option<u64> {
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    let (total, all) = (std::ptr::null_mut(), std::ptr::null_mut());
    let ok = unsafe { windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, total, all) };
    (ok != 0).then_some(free)
}

pub fn system_is_spanish() -> bool {
    let id = unsafe { windows_sys::Win32::Globalization::GetUserDefaultUILanguage() };
    (id & 0x3ff) == 0x0a
}

/// Can a window wait for the screen each time it is drawn (vsync)?
pub fn waits_for_screen() -> bool {
    true
}

pub fn copy_text(text: &str) -> bool {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    use windows_sys::Win32::System::Ole::CF_UNICODETEXT;
    let data: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let bytes = data.len() * 2;
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        let ok = !mem.is_null() && transfer_clipboard(
            || {
                let p = GlobalLock(mem) as *mut u16;
                if p.is_null() {
                    return false;
                }
                std::ptr::copy_nonoverlapping(data.as_ptr(), p, data.len());
                GlobalUnlock(mem);
                true
            },
            || !SetClipboardData(CF_UNICODETEXT as u32, mem).is_null(),
            || { GlobalFree(mem); },
        );
        CloseClipboard();
        ok
    }
}

fn transfer_clipboard(
    fill: impl FnOnce() -> bool,
    publish: impl FnOnce() -> bool,
    free: impl FnOnce(),
) -> bool {
    // Windows takes ownership only when SetClipboardData succeeds.
    let transferred = fill() && publish();
    if !transferred {
        free();
    }
    transferred
}

/// Runs `read` with the data of the clipboard in that format.
fn clipboard_data<T>(format: u32, read: impl FnOnce(HANDLE, &[u8]) -> Option<T>) -> Option<T> {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    unsafe {
        if IsClipboardFormatAvailable(format) == 0 || OpenClipboard(std::ptr::null_mut()) == 0 {
            return None;
        }
        let data = GetClipboardData(format);
        let mut out = None;
        if !data.is_null() {
            let p = GlobalLock(data) as *const u8;
            if !p.is_null() {
                out = read(data, std::slice::from_raw_parts(p, GlobalSize(data)));
                GlobalUnlock(data);
            }
        }
        CloseClipboard();
        out
    }
}

pub fn clipboard_has_files() -> bool {
    use windows_sys::Win32::System::{DataExchange::IsClipboardFormatAvailable, Ole::CF_HDROP};
    unsafe { IsClipboardFormatAvailable(CF_HDROP as u32) != 0 }
}

/// Files copied in the Explorer.
pub fn clipboard_files() -> Vec<PathBuf> {
    use windows_sys::Win32::UI::Shell::DragQueryFileW;
    let files = clipboard_data(windows_sys::Win32::System::Ole::CF_HDROP as u32, |data, _| {
        let count = unsafe { DragQueryFileW(data as _, u32::MAX, std::ptr::null_mut(), 0) };
        let name = |i| {
            let mut buf = vec![0u16; unsafe { DragQueryFileW(data as _, i, std::ptr::null_mut(), 0) } as usize + 1];
            let n = unsafe { DragQueryFileW(data as _, i, buf.as_mut_ptr(), buf.len() as u32) } as usize;
            PathBuf::from(String::from_utf16_lossy(&buf[..n]))
        };
        Some((0..count).map(name).collect())
    });
    files.unwrap_or_default()
}

fn png_format() -> u32 {
    unsafe { windows_sys::Win32::System::DataExchange::RegisterClipboardFormatW(wide("PNG").as_ptr()) }
}

/// Is there an image, and not a text that also comes as one (a table of Excel)?
pub fn clipboard_has_image() -> bool {
    use windows_sys::Win32::System::DataExchange::IsClipboardFormatAvailable;
    use windows_sys::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
    let has = |format| unsafe { IsClipboardFormatAvailable(format) != 0 };
    !has(CF_UNICODETEXT as u32) && (has(png_format()) || has(CF_DIB as u32))
}

/// The image of the clipboard, as PNG.
pub fn clipboard_image() -> Option<Vec<u8>> {
    if !clipboard_has_image() {
        return None;
    }
    clipboard_data(png_format(), |_, b| Some(b.to_vec()))
        .or_else(|| clipboard_data(windows_sys::Win32::System::Ole::CF_DIB as u32, |_, b| crate::attach::dib_to_png(b)))
}

/// Can files be dropped on a window?
pub fn takes_drops() -> bool {
    true
}

/// Are Ctrl and V pressed? (egui only tells about pasted texts)
pub fn pasting() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL};
    unsafe { GetKeyState(VK_CONTROL as i32) < 0 && GetKeyState(b'V' as i32) < 0 }
}

/// Where the Camera app leaves the photos. It is not there until the first one, and without that flag Windows does not say.
fn camera_folder() -> Option<PathBuf> {
    use windows_sys::Win32::UI::Shell::{FOLDERID_CameraRoll, SHGetKnownFolderPath, KF_FLAG_DONT_VERIFY};
    let mut path: *mut u16 = std::ptr::null_mut();
    unsafe {
        let ok = SHGetKnownFolderPath(&FOLDERID_CameraRoll, KF_FLAG_DONT_VERIFY as u32, std::ptr::null_mut(), &mut path) == 0;
        let len = (0..).take_while(|i| ok && *path.add(*i) != 0).count();
        let dir = ok.then(|| PathBuf::from(String::from_utf16_lossy(std::slice::from_raw_parts(path, len))));
        windows_sys::Win32::System::Com::CoTaskMemFree(path as *const c_void);
        dir
    }
}

/// Opens the Camera app and returns the folder where it leaves the photos.
pub fn open_camera() -> Option<PathBuf> {
    camera_folder().filter(|_| open("microsoft.windows.camera:"))
}

/// Opens a URL or a path with the associated program.
pub fn open(target: &str) -> bool {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let (verb, file) = (wide("open"), wide(target));
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    r as isize > 32
}

/// Console mode (start/stop/status) in a "windows" subsystem executable: uses the redirected output if there is one;
/// otherwise attaches to the console of whoever launched it.
pub fn attach_console() {
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::Console::*;
    unsafe {
        let out = GetStdHandle(STD_OUTPUT_HANDLE);
        if !out.is_null() && out != INVALID_HANDLE_VALUE {
            return; // output redirected to a file or pipe: good as is
        }
        if AttachConsole(ATTACH_PARENT_PROCESS) == 0 {
            return;
        }
        let name = wide("CONOUT$");
        let h = CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        );
        if h != INVALID_HANDLE_VALUE {
            SetStdHandle(STD_OUTPUT_HANDLE, h);
            SetStdHandle(STD_ERROR_HANDLE, h);
        }
    }
}

// ---------------------------------------------------------------- window and single instance

use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const WINDOW_TITLE: &str = "Magma";

/// Named mutex. None if another instance already exists.
pub struct InstanceGuard(HANDLE);
unsafe impl Send for InstanceGuard {}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn single_instance() -> Option<InstanceGuard> {
    let name = wide("Local\\Magma.SingleInstance");
    unsafe {
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if h.is_null() {
            return Some(InstanceGuard(h)); // without a mutex nothing is blocked
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            CloseHandle(h);
            return None;
        }
        Some(InstanceGuard(h))
    }
}

struct Search {
    exe: Option<PathBuf>,
    found: HWND,
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let s = &mut *(lparam as *mut Search);
    let mut buf = [0u16; 64];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
    if n <= 0 || String::from_utf16_lossy(&buf[..n as usize]) != WINDOW_TITLE {
        return 1;
    }
    let mut pid = 0u32;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid == std::process::id() {
        return 1;
    }
    let same_exe = match (&s.exe, exe_path(pid)) {
        (Some(a), Some(b)) => a
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.to_string_lossy()),
        _ => false,
    };
    if same_exe {
        s.found = hwnd;
        return 0;
    }
    1
}

/// Brings the other instance's window to the front (even if hidden in the tray).
pub fn show_other_instance() -> bool {
    let mut s = Search {
        exe: std::env::current_exe().ok(),
        found: std::ptr::null_mut(),
    };
    unsafe {
        EnumWindows(Some(enum_cb), &mut s as *mut Search as LPARAM);
        if s.found.is_null() {
            return false;
        }
        // only its own process can take it out of the tray: it is left a note, which it reads when it next draws
        let mut pid = 0u32;
        GetWindowThreadProcessId(s.found, &mut pid);
        AllowSetForegroundWindow(pid);
        SetPropW(s.found, wide(SHOW_NOTE).as_ptr(), 1 as HANDLE);
        windows_sys::Win32::Graphics::Gdi::RedrawWindow(s.found, std::ptr::null(), std::ptr::null_mut(), windows_sys::Win32::Graphics::Gdi::RDW_INTERNALPAINT);
    }
    true
}

const SHOW_NOTE: &str = "Magma.Show";

/// Did another instance ask for this window? (see `show_other_instance`)
pub fn asked_to_show(hwnd: isize) -> bool {
    unsafe { !RemovePropW(hwnd as HWND, wide(SHOW_NOTE).as_ptr()).is_null() }
}

/// Can the window go to the tray?
pub fn has_tray() -> bool {
    true
}

static IN_TRAY: AtomicBool = AtomicBool::new(false);

pub fn in_tray() -> bool {
    IN_TRAY.load(Ordering::SeqCst)
}

/// A cloaked window is not seen nor clicked, but it is still drawn.
fn cloak(h: HWND, on: bool) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let on = on as i32;
    unsafe { DwmSetWindowAttribute(h, DWMWA_CLOAK as u32, &on as *const i32 as *const c_void, 4) };
}

/// Tool windows have no button in the taskbar nor a place in Alt+Tab, and the other style keeps Windows from giving it the
/// keyboard when the window in front closes.
fn tool_window(h: HWND, on: bool) {
    unsafe {
        let style = GetWindowLongPtrW(h, GWL_EXSTYLE);
        let tool = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize;
        SetWindowLongPtrW(h, GWL_EXSTYLE, if on { style | tool } else { style & !tool });
    }
}

pub fn show_window(hwnd: isize) {
    let h = hwnd as HWND;
    unsafe {
        if IN_TRAY.swap(false, Ordering::SeqCst) {
            ShowWindow(h, SW_HIDE); // the taskbar only looks at the style when a window appears
            tool_window(h, false);
            cloak(h, false);
        }
        ShowWindow(
            h,
            if IsIconic(h) != 0 {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        SetForegroundWindow(h);
    }
}

/// Leaves only the tray icon. The window is not really hidden: Windows does not let a hidden one draw, and the event loop of
/// eframe waits for that drawing without resting (a whole CPU core, up to 0.5.0).
pub fn hide_window(hwnd: isize) {
    let h = hwnd as HWND;
    if IN_TRAY.swap(true, Ordering::SeqCst) {
        return;
    }
    unsafe {
        let minimized = IsIconic(h) != 0;
        ShowWindow(h, SW_HIDE);
        cloak(h, true);
        tool_window(h, true);
        ShowWindow(h, if minimized { SW_SHOWNOACTIVATE } else { SW_SHOWNA });
    }
}

/// While a menu of Windows is open, it is Windows that takes the messages of the thread, and it throws away the drawings that
/// winit asks for (a WM_PAINT without an area: see PeekMessage). egui goes on waiting for the one it asked for, without asking
/// again: what was chosen in the menu was not seen, with a whole core busy, until something else drew the window (in the tray,
/// nothing). So, when a menu of `owner` closes, the windows of this thread are drawn. With an area: that one is not lost.
pub fn draw_after_menus(owner: isize) {
    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
    unsafe { SetWindowSubclass(owner as HWND, Some(after_menu), 1, 0) };
}

unsafe extern "system" fn after_menu(h: HWND, msg: u32, w: WPARAM, l: LPARAM, id: usize, _: usize) -> LRESULT {
    use windows_sys::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    match msg {
        WM_EXITMENULOOP => {
            EnumThreadWindows(GetCurrentThreadId(), Some(draw), 0);
        }
        WM_NCDESTROY => {
            RemoveWindowSubclass(h, Some(after_menu), id);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, w, l)
}

unsafe extern "system" fn draw(h: HWND, _: LPARAM) -> BOOL {
    use windows_sys::Win32::Graphics::Gdi::{RedrawWindow, RDW_INTERNALPAINT, RDW_INVALIDATE};
    RedrawWindow(h, std::ptr::null(), std::ptr::null_mut(), RDW_INVALIDATE | RDW_INTERNALPAINT);
    1
}

/// Gives back the memory that is not being used. Most of it is what the graphics driver needs only to start (about 80 MB);
/// what is needed again comes back by itself.
pub fn free_memory() {
    unsafe { SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX) };
}

/// Borderless window: Windows 11 rounded corners and shadow (extending the frame by 1 px brings back the DWM shadow).
pub fn borderless_chrome(hwnd: isize) {
    use windows_sys::Win32::Graphics::Dwm::*;
    use windows_sys::Win32::UI::Controls::MARGINS;
    let round: i32 = DWMWCP_ROUND;
    let margins = MARGINS { cxLeftWidth: 1, cxRightWidth: 1, cyTopHeight: 1, cyBottomHeight: 1 };
    unsafe {
        DwmSetWindowAttribute(hwnd as HWND, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &round as *const i32 as *const c_void, 4);
        DwmExtendFrameIntoClientArea(hwnd as HWND, &margins);
    }
}

/// The same rounded look for another window of this process, found by its title.
pub fn round_own_window(title: &str, dark: bool) {
    let name = wide(title);
    let mut pid = 0u32;
    unsafe {
        let h = FindWindowW(std::ptr::null(), name.as_ptr());
        if !h.is_null() {
            GetWindowThreadProcessId(h, &mut pid);
            if pid == std::process::id() {
                dark_title_bar(h as isize, dark);
                borderless_chrome(h as isize);
            }
        }
    }
}

/// Left and right ends of the screen where a window of this process is, without the taskbar, in pixels.
pub fn screen_of_own_window(title: &str) -> Option<(f32, f32)> {
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
    let name = wide(title);
    let mut pid = 0u32;
    unsafe {
        let h = FindWindowW(std::ptr::null(), name.as_ptr());
        if h.is_null() {
            return None;
        }
        GetWindowThreadProcessId(h, &mut pid);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        let known = pid == std::process::id() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) != 0;
        known.then_some((info.rcWork.left as f32, info.rcWork.right as f32))
    }
}

/// Whether Windows draws its part of the window (edge, shadow) for a dark one.
pub fn dark_title_bar(hwnd: isize, dark: bool) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let on = dark as i32;
    unsafe {
        DwmSetWindowAttribute(
            hwnd as HWND,
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &on as *const i32 as *const c_void,
            4,
        );
    }
}

fn shortcut_file(place: super::Shortcut) -> Option<PathBuf> {
    use super::Shortcut::*;
    let programs = || dirs::data_dir().map(|d| d.join(r"Microsoft\Windows\Start Menu\Programs"));
    let dir = match place {
        Desktop => dirs::desktop_dir(),
        StartMenu => programs(),
        SignIn => programs().map(|d| d.join("Startup")),
    };
    Some(dir?.join("Magma.lnk"))
}

/// Can it be made here?
pub fn offers(_: super::Shortcut) -> bool {
    true
}

pub fn has_shortcut(place: super::Shortcut) -> bool {
    shortcut_file(place).is_some_and(|f| f.is_file())
}

/// Makes it, or takes it away.
pub fn set_shortcut(place: super::Shortcut, on: bool) -> Result<(), String> {
    let file = shortcut_file(place).ok_or("there is no such folder")?;
    if !on {
        return match std::fs::remove_file(&file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        };
    }
    let exe = program_file().ok_or("the program does not know where it is")?;
    let arguments = if place == super::Shortcut::SignIn { super::TO_TRAY } else { "" };
    if let Some(d) = file.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    link(&file, &exe, arguments).map_err(|code| format!("Windows: {code:#010x}"))
}

/// Writes a .lnk. `windows-sys` has no COM interfaces: here are the two that are needed, with the functions that are used in
/// their place of the table.
fn link(file: &std::path::Path, to: &std::path::Path, arguments: &str) -> Result<(), i32> {
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::*;
    const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const I_SHELL_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const I_PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    type Object = *mut *const [*const c_void; 21];
    type SetText = unsafe extern "system" fn(Object, *const u16) -> i32;
    type Query = unsafe extern "system" fn(Object, *const GUID, *mut Object) -> i32;
    type Release = unsafe extern "system" fn(Object) -> u32;
    type Save = unsafe extern "system" fn(Object, *const u16, i32) -> i32;
    // IUnknown: 0 QueryInterface, 2 Release. IShellLinkW: 7 SetDescription, 9 SetWorkingDirectory, 11 SetArguments, 20 SetPath.
    // IPersistFile: 6 Save
    const RELEASE: usize = 2;
    let ok = |code: i32| if code < 0 { Err(code) } else { Ok(()) };
    let text = |p: &std::path::Path| -> Vec<u16> { p.as_os_str().encode_wide().chain(Some(0)).collect() };
    unsafe {
        // (it may already be started in this thread, in this way or in another: both are good)
        let started = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let result = (|| {
            let mut link: Object = std::ptr::null_mut();
            ok(CoCreateInstance(&SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &I_SHELL_LINK, &mut link as *mut Object as *mut *mut c_void))?;
            let table = &**link;
            let set = |at: usize, value: &[u16]| ok(std::mem::transmute::<*const c_void, SetText>(table[at])(link, value.as_ptr()));
            let result = (|| {
                set(20, &text(to))?;
                set(9, &text(to.parent().unwrap_or(to)))?;
                set(11, &wide(arguments))?;
                set(7, &wide("Magma"))?;
                let mut disk: Object = std::ptr::null_mut();
                ok(std::mem::transmute::<*const c_void, Query>(table[0])(link, &I_PERSIST_FILE, &mut disk))?;
                // (this table is shorter: only its first functions are looked at)
                let first = *disk as *const *const c_void;
                let saved = ok(std::mem::transmute::<*const c_void, Save>(*first.add(6))(disk, text(file).as_ptr(), 1));
                std::mem::transmute::<*const c_void, Release>(*first.add(RELEASE))(disk);
                saved
            })();
            std::mem::transmute::<*const c_void, Release>(table[RELEASE])(link);
            result
        })();
        if started {
            CoUninitialize();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipboard_frees_only_untransferred_memory() {
        for (locked, accepted) in [(false, false), (true, false), (true, true)] {
            let mut published = false;
            let mut freed = false;
            let ok = transfer_clipboard(
                || locked,
                || {
                    published = true;
                    accepted
                },
                || freed = true,
            );
            assert_eq!(published, locked);
            assert_eq!(ok, accepted);
            assert_eq!(freed, !accepted, "locked={locked}, accepted={accepted}");
        }
    }

    #[test]
    fn only_the_server_command_matches() {
        let line = command_line(std::process::id()).unwrap();
        assert!(line.contains("Magma"));
        assert!(!server_command(&line));
        assert!(server_command(r#""C:\Program Files\python.exe" -m serve.server --port 8080"#));
        assert!(!server_command("python.exe other.py -m serve.server"));
        assert!(!server_command("python.exe -m serve.other"));
    }

    #[test]
    fn the_folder_of_the_camera_before_the_first_photo() {
        // (in a computer without photos it does not exist)
        assert!(camera_folder().is_some_and(|d| d.is_absolute() && d.parent().is_some()));
    }

    /// What Windows itself reads in it.
    #[test]
    fn a_shortcut() {
        let dir = std::env::temp_dir().join(format!("magma-test-ñ-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (file, exe) = (dir.join("Magma.lnk"), std::env::current_exe().unwrap());
        link(&file, &exe, "--tray").unwrap();
        link(&file, &exe, "--tray").unwrap();
        let bytes = std::fs::read(&file).unwrap();
        assert_eq!(bytes[..4], [0x4c, 0, 0, 0]);
        let has = |t: &str| bytes.windows(t.len() * 2).any(|w| w == t.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>());
        assert!(has("--tray") && has(&exe.file_name().unwrap().to_string_lossy()));
        assert!(link(&dir.join("missing").join("x.lnk"), &exe, "").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
