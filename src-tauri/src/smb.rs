//! Windows share connections through the system's own network API (`mpr.dll`).
//! No `net use`: a password must never be on a command line.

use rustremote_core::smb::NO_ERROR;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::NetworkManagement::WNet::{
    WNetAddConnection2W, WNetCancelConnection2W, WNetCloseEnum, WNetEnumResourceW, WNetOpenEnumW,
    NETRESOURCEW, NET_CONNECT_FLAGS, RESOURCETYPE_ANY, RESOURCETYPE_DISK, RESOURCE_CONNECTED,
    WNET_OPEN_ENUM_USAGE,
};
use windows::Win32::Security::{
    GetTokenInformation, TokenElevationType, TokenElevationTypeFull, TOKEN_ELEVATION_TYPE,
    TOKEN_QUERY,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
use zeroize::Zeroizing;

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
/// the Windows session. Blocks; returns the Win32 error code.
pub fn connect(path: &str, disk: bool, login: Option<(&str, &Zeroizing<Vec<u16>>)>) -> u32 {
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
    // SAFETY: every pointer is null or a NUL-terminated buffer outliving the call.
    unsafe { WNetAddConnection2W(&resource, password, user, NET_CONNECT_FLAGS(0)).0 }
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

/// Whether the app was started with "Run as administrator". Windows keeps
/// network connections of such a program apart from those of File Explorer.
pub fn split_from_explorer() -> bool {
    let mut token = HANDLE::default();
    let mut kind = TOKEN_ELEVATION_TYPE::default();
    let mut size = 0;
    // SAFETY: the buffer is a `TOKEN_ELEVATION_TYPE` of the given size; the
    // token is closed once.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let read = GetTokenInformation(
            token,
            TokenElevationType,
            Some((&raw mut kind).cast()),
            size_of::<TOKEN_ELEVATION_TYPE>() as u32,
            &mut size,
        );
        let _ = CloseHandle(token);
        read.is_ok() && kind == TokenElevationTypeFull
    }
}
