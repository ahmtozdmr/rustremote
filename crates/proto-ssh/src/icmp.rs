//! Ping (ICMP echo) through the Windows helper library, which needs no
//! administrator rights. Elsewhere a ping needs them, so none is sent.

use std::net::IpAddr;

/// Whether the device answers a ping; false when it cannot be asked.
#[cfg(windows)]
pub(crate) async fn answers_ping(ip: IpAddr) -> bool {
    let IpAddr::V4(ip) = ip else {
        return false;
    };
    tokio::task::spawn_blocking(move || windows_ping(ip))
        .await
        .unwrap_or(false)
}

/// Whether the device answers a ping; false when it cannot be asked.
#[cfg(not(windows))]
pub(crate) async fn answers_ping(_ip: IpAddr) -> bool {
    false
}

#[cfg(windows)]
fn windows_ping(ip: std::net::Ipv4Addr) -> bool {
    use windows::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_SUCCESS,
    };

    /// Fits into the time that is left when the ping starts.
    const TIMEOUT_MS: u32 = 2500;
    /// The reply, the echoed data and the 8 bytes of an ICMP error message.
    #[repr(C)]
    #[derive(Default)]
    struct Reply {
        header: ICMP_ECHO_REPLY,
        rest: [u64; 8],
    }

    let data = [0u8; 32];
    let mut reply = Reply::default();
    // SAFETY: `data` and `reply` outlive the synchronous call, their sizes are
    // passed with them, and the handle is closed exactly once.
    unsafe {
        let Ok(handle) = IcmpCreateFile() else {
            return false;
        };
        let replies = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(ip.octets()),
            data.as_ptr().cast(),
            data.len() as u16,
            None,
            (&raw mut reply).cast(),
            size_of::<Reply>() as u32,
            TIMEOUT_MS,
        );
        let _ = IcmpCloseHandle(handle);
        // A router's "host unreachable" is a reply too, with another status.
        replies > 0 && reply.header.Status == IP_SUCCESS
    }
}

#[cfg(all(test, windows))]
mod tests {
    #[tokio::test]
    async fn this_computer_answers_ping() {
        assert!(super::answers_ping([127, 0, 0, 1].into()).await);
        assert!(!super::answers_ping([203, 0, 113, 77].into()).await);
    }
}
