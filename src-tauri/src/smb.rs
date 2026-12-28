//! Windows share connections through the system's own network API (`mpr.dll`).
//! No `net use`: a password must never be on a command line.

use std::fs::OpenOptions;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;

use rustremote_core::smb::NO_ERROR;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::NetManagement::NetApiBufferFree;
use windows::Win32::NetworkManagement::WNet::{
    WNetAddConnection2W, WNetCancelConnection2W, WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW,
    CONNECT_REQUIRE_PRIVACY, NETRESOURCEW, NET_CONNECT_FLAGS, RESOURCETYPE_ANY, RESOURCETYPE_DISK,
    RESOURCE_CONNECTED, WNET_OPEN_ENUM_USAGE,
};
use windows::Win32::Security::{
    DuplicateTokenEx, GetTokenInformation, ImpersonateLoggedOnUser, RevertToSelf,
    SecurityImpersonation, TokenElevationType, TokenElevationTypeFull, TokenPrimary,
    TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_SESSIONID, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE,
    TOKEN_ELEVATION_TYPE, TOKEN_IMPERSONATE, TOKEN_QUERY,
};
use windows::Win32::Storage::FileSystem::{
    FileRemoteProtocolInfo, GetFileInformationByHandleEx, NetShareEnum, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_READ_ATTRIBUTES, FILE_REMOTE_PROTOCOL_INFO, SHARE_INFO_1, STYPE_DISKTREE, STYPE_MASK,
};
use windows::Win32::System::Threading::{
    CreateProcessWithTokenW, GetCurrentProcess, OpenProcess, OpenProcessToken,
    CREATE_PROCESS_LOGON_FLAGS, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, STARTUPINFOW,
};
use windows::Win32::UI::WindowsAndMessaging::{GetShellWindow, GetWindowThreadProcessId};
use zeroize::Zeroizing;

use crate::error::AppResult;

/// `text` for Windows, wiped when dropped. Allocated once at its final size, so
/// that growing leaves no copies behind.
pub fn wide(text: &str) -> Zeroizing<Vec<u16>> {
    let mut out = Zeroizing::new(Vec::with_capacity(text.len() + 1));
    out.extend(text.encode_utf16());
    out.push(0);
    out
}

/// Connect to `path` without a drive letter, until the user signs out of
/// Windows at the latest. `login` is a user name and its password; `None` uses
/// the Windows session. `encrypt` allows only an encrypted connection, like
/// `net use /requireprivacy`; [`is_encrypted`] tells whether it is one, because
/// a connection that was there before stays as it is. Blocks; returns the Win32
/// error code.
pub fn connect(
    path: &str,
    disk: bool,
    login: Option<(&str, &Zeroizing<Vec<u16>>)>,
    encrypt: bool,
) -> u32 {
    let mut remote = wide(path);
    let resource = NETRESOURCEW {
        dwType: if disk {
            RESOURCETYPE_DISK
        } else {
            RESOURCETYPE_ANY
        },
        lpRemoteName: PWSTR(remote.as_mut_ptr()),
        ..Default::default()
    };
    let user = login.map(|(user, _)| wide(user));
    let user = user.as_ref().map_or(PCWSTR::null(), |u| PCWSTR(u.as_ptr()));
    let password = login.map_or(PCWSTR::null(), |(_, p)| PCWSTR(p.as_ptr()));
    // No flags: nothing is remembered, and Windows shows no window of its own
    // that could wait unseen behind the app.
    let flags = if encrypt {
        CONNECT_REQUIRE_PRIVACY
    } else {
        NET_CONNECT_FLAGS(0)
    };
    // SAFETY: every pointer is null or a NUL-terminated buffer outliving the call.
    unsafe { WNetAddConnection2W(&resource, password, user, flags).0 }
}

/// Whether what is read from and written to the folder `path` of a share is
/// encrypted on its way. False when Windows does not say.
pub fn is_encrypted(path: &str) -> bool {
    /// `REMOTE_PROTOCOL_INFO_FLAG_PRIVACY`
    const PRIVACY: u32 = 8;

    let folder = OpenOptions::new()
        .access_mode(FILE_READ_ATTRIBUTES.0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0)
        .open(path);
    let Ok(folder) = folder else {
        return false;
    };
    let mut info = FILE_REMOTE_PROTOCOL_INFO::default();
    // SAFETY: the handle is open, and the buffer is a structure of the size given.
    let read = unsafe {
        GetFileInformationByHandleEx(
            HANDLE(folder.as_raw_handle()),
            FileRemoteProtocolInfo,
            (&raw mut info).cast(),
            size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32,
        )
    };
    // Windows 7 (version 1) does not know this flag.
    read.is_ok() && info.StructureVersion >= 2 && info.Flags & PRIVACY != 0
}

/// Names of the folders `host` (`\\\\host`) shares, `C$` too for its
/// administrators. Blocks; `Err` has the Win32 error code.
pub fn shares(host: &str) -> Result<Vec<String>, u32> {
    /// `ERROR_MORE_DATA`
    const MORE: u32 = 234;

    let server = wide(host);
    let mut names = Vec::new();
    let mut next = 0;
    loop {
        let mut buffer = std::ptr::null_mut();
        let (mut count, mut total) = (0, 0);
        // SAFETY: `server` is NUL-terminated; the other pointers are valid for the call.
        let code = unsafe {
            NetShareEnum(
                PCWSTR(server.as_ptr()),
                1,
                &mut buffer,
                u32::MAX,
                &mut count,
                &mut total,
                Some(&mut next),
            )
        };
        if !buffer.is_null() {
            if code == NO_ERROR || code == MORE {
                // SAFETY: Windows wrote `count` structures of level 1.
                let found = unsafe {
                    std::slice::from_raw_parts(buffer.cast::<SHARE_INFO_1>(), count as usize)
                };
                for share in found {
                    // SAFETY: a NUL-terminated string inside the buffer.
                    let name = unsafe { share.shi1_netname.to_string() };
                    let folder = share.shi1_type.0 & STYPE_MASK.0 == STYPE_DISKTREE.0;
                    names.extend(name.ok().filter(|_| folder));
                }
            }
            // SAFETY: allocated by the call above and not used again.
            unsafe { NetApiBufferFree(Some(buffer.cast())) };
        }
        match code {
            NO_ERROR => return Ok(names),
            MORE if count > 0 => {}
            code => return Err(code),
        }
    }
}

/// Close the connection to `path` unless files are open on it. Mapped drives
/// are not touched. Returns the Win32 error code.
pub fn cancel(path: &str) -> u32 {
    let name = wide(path);
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { WNetCancelConnection2W(PCWSTR(name.as_ptr()), NET_CONNECT_FLAGS(0), false).0 }
}

/// A network connection of this Windows session.
pub struct Connected {
    /// Drive letter (`Z:`), if it has one.
    pub drive: Option<String>,
    /// UNC path.
    pub path: String,
}

/// Every network connection of this Windows session; empty if Windows does not say.
pub fn connections() -> Vec<Connected> {
    let mut found = Vec::new();
    let mut handle = HANDLE::default();
    // SAFETY: `handle` is only used after a successful call.
    let opened = unsafe {
        WNetOpenEnumW(
            RESOURCE_CONNECTED,
            RESOURCETYPE_ANY,
            WNET_OPEN_ENUM_USAGE(0),
            None,
            &mut handle,
        )
    };
    if opened.0 != NO_ERROR {
        return found;
    }
    // `u64` for the alignment of the structures; 16 KB as Microsoft recommends.
    let mut buffer = vec![0u64; 2048];
    loop {
        let mut count = u32::MAX;
        let mut size = (buffer.len() * size_of::<u64>()) as u32;
        // SAFETY: `size` is the size of `buffer` in bytes.
        let code =
            unsafe { WNetEnumResourceW(handle, &mut count, buffer.as_mut_ptr().cast(), &mut size) };
        if code.0 != NO_ERROR {
            break;
        }
        // SAFETY: Windows wrote `count` structures at the start of the buffer.
        let entries = unsafe {
            std::slice::from_raw_parts(buffer.as_ptr().cast::<NETRESOURCEW>(), count as usize)
        };
        for entry in entries {
            // SAFETY: null, or a string inside `buffer`, which is not changed here.
            let text = |s: PWSTR| {
                (!s.is_null())
                    .then(|| unsafe { s.to_string() }.ok())
                    .flatten()
                    .filter(|s| !s.is_empty())
            };
            if let Some(path) = text(entry.lpRemoteName) {
                let drive = text(entry.lpLocalName);
                found.push(Connected { drive, path });
            }
        }
    }
    // SAFETY: opened above and not used again.
    unsafe {
        let _ = WNetCloseEnum(handle);
    }
    found
}

/// Whether the app was started with "Run as administrator". Windows then gives
/// it a logon session apart from the one of File Explorer.
fn split_from_explorer() -> bool {
    let mut token = HANDLE::default();
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let mut size = 0;
    // SAFETY: the buffer is a `TOKEN_ELEVATION_TYPE` of the given size; the
    // token is closed once.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let token = Handle(token);
        let read = GetTokenInformation(
            token.0,
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut size,
        );
        read.is_ok() && kind == TokenElevationTypeFull
    }
}

/// Closed when dropped.
pub struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: owned, and closed only here.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// Copy of the token of the running File Explorer (desktop and taskbar).
fn shell_token() -> windows::core::Result<Handle> {
    let mut pid = 0;
    // SAFETY: no pointers but `pid`; without a shell window it stays 0.
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut pid)) };
    process_token(pid)
}

fn process_token(pid: u32) -> windows::core::Result<Handle> {
    let mut token = HANDLE::default();
    let mut copy = HANDLE::default();
    // SAFETY: every handle is owned by a `Handle` as soon as it is open.
    unsafe {
        let process = Handle(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
        OpenProcessToken(process.0, TOKEN_QUERY | TOKEN_DUPLICATE, &mut token)?;
        let token = Handle(token);
        // The rights `CreateProcessWithTokenW` and impersonation ask for.
        let access = TOKEN_QUERY
            | TOKEN_DUPLICATE
            | TOKEN_IMPERSONATE
            | TOKEN_ASSIGN_PRIMARY
            | TOKEN_ADJUST_DEFAULT
            | TOKEN_ADJUST_SESSIONID;
        DuplicateTokenEx(
            token.0,
            access,
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut copy,
        )?;
    }
    Ok(Handle(copy))
}

/// Ends the impersonation of this thread, also after a panic.
pub struct Impersonation;

impl Impersonation {
    /// Act as the user of `token` from now on.
    pub fn start(token: &Handle) -> windows::core::Result<Self> {
        // SAFETY: the token is open.
        unsafe { ImpersonateLoggedOnUser(token.0)? };
        Ok(Self)
    }
}

impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: no arguments.
        if let Err(err) = unsafe { RevertToSelf() } {
            tracing::error!("the thread keeps the token of another login: {err}");
        }
    }
}

/// The logon session File Explorer runs in. Network connections belong to a
/// logon session, so one made as administrator is of no use to File Explorer.
pub struct ExplorerSession {
    /// Set when the app itself runs in another session.
    token: Option<Handle>,
    /// The session differs and cannot be used: File Explorer will not see the
    /// connections made here.
    pub out_of_reach: bool,
}

impl ExplorerSession {
    pub fn find() -> Self {
        let mut session = Self {
            token: None,
            out_of_reach: false,
        };
        if split_from_explorer() {
            match shell_token() {
                Ok(token) => session.token = Some(token),
                Err(err) => session.lost(&err),
            }
        }
        session
    }

    fn lost(&mut self, err: &windows::core::Error) {
        tracing::warn!("smb: the session of File Explorer cannot be used: {err}");
        self.token = None;
        self.out_of_reach = true;
    }

    /// Run `work`, which makes, lists or closes connections, in this session.
    pub fn run<T>(&mut self, work: impl FnOnce() -> T) -> T {
        let guard = match self.token.as_ref().map(Impersonation::start) {
            Some(Ok(guard)) => Some(guard),
            Some(Err(err)) => {
                self.lost(&err);
                None
            }
            None => None,
        };
        let result = work();
        drop(guard);
        result
    }

    /// Show `path` in File Explorer. The caller must have checked the path.
    pub fn open(&self, path: &str) -> AppResult<()> {
        if let Some(token) = &self.token {
            match start_explorer(token, path) {
                Ok(()) => return Ok(()),
                // For example without the "Secondary Logon" service. File
                // Explorer started from here usually passes the path on.
                Err(err) => tracing::warn!("smb: explorer.exe with its own token: {err}"),
            }
        }
        crate::shell::open(path)
    }
}

/// Start `explorer.exe` without the administrator rights of the app.
fn start_explorer(token: &Handle, path: &str) -> windows::core::Result<()> {
    // Asked from Windows: the environment of this process could name another folder.
    let program = rustremote_proto_rdp::explorer();
    let folder = program.parent().unwrap_or(&program).display().to_string();
    let program = program.display().to_string();
    let mut command = wide(&format!(r#""{program}" "{path}""#));
    let (program, folder) = (wide(&program), wide(&folder));
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: all strings are NUL-terminated and outlive the call; the returned
    // handles are closed once.
    unsafe {
        CreateProcessWithTokenW(
            token.0,
            CREATE_PROCESS_LOGON_FLAGS(0),
            PCWSTR(program.as_ptr()),
            Some(PWSTR(command.as_mut_ptr())),
            PROCESS_CREATION_FLAGS(0),
            None,
            PCWSTR(folder.as_ptr()),
            &startup,
            &mut started,
        )?;
    }
    drop((Handle(started.hProcess), Handle(started.hThread)));
    Ok(())
}
