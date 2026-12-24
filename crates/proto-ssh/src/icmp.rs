//! Ping (ICMP echo) without administrator rights: through the helper library of
//! Windows, on Linux through ping sockets, which most distributions allow.

use std::net::IpAddr;
use std::time::Duration;

/// How long a host check waits; fits into the time that is left when it pings.
const CHECK_TIMEOUT: Duration = Duration::from_millis(2500);

/// Whether the device answers a ping; false when it cannot be asked.
pub(crate) async fn answers_ping(ip: IpAddr) -> bool {
    ping(ip, CHECK_TIMEOUT).await.is_some()
}

/// Ping an IPv4 address once; the time until the answer, or `None` when none
/// came or the address cannot be asked.
pub(crate) async fn ping(ip: IpAddr, limit: Duration) -> Option<Duration> {
    let IpAddr::V4(ip) = ip.to_canonical() else {
        return None;
    };
    #[cfg(windows)]
    return tokio::task::spawn_blocking(move || windows_ping(ip, limit))
        .await
        .ok()?;
    #[cfg(target_os = "linux")]
    return tokio::time::timeout(limit, linux_ping(ip)).await.ok()?.ok();
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (ip, limit);
        None
    }
}

#[cfg(windows)]
fn windows_ping(ip: std::net::Ipv4Addr, limit: Duration) -> Option<Duration> {
    use windows::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_SUCCESS,
    };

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
        let handle = IcmpCreateFile().ok()?;
        let replies = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(ip.octets()),
            data.as_ptr().cast(),
            data.len() as u16,
            None,
            (&raw mut reply).cast(),
            size_of::<Reply>() as u32,
            u32::try_from(limit.as_millis()).unwrap_or(u32::MAX),
        );
        let _ = IcmpCloseHandle(handle);
        // A router's "host unreachable" is a reply too, with another status.
        (replies > 0 && reply.header.Status == IP_SUCCESS)
            .then(|| Duration::from_millis(reply.header.RoundTripTime.into()))
    }
}

/// The kernel fills in identifier and checksum, and hands over only answers to
/// this socket.
#[cfg(target_os = "linux")]
async fn linux_ping(ip: std::net::Ipv4Addr) -> std::io::Result<Duration> {
    use socket2::{Domain, Protocol, Socket, Type};

    const ECHO_REQUEST: u8 = 8;
    const ECHO_REPLY: u8 = 0;

    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?;
    socket.set_nonblocking(true)?;
    let socket = tokio::net::UdpSocket::from_std(socket.into())?;
    socket.connect((ip, 0)).await?;
    let mut packet = [0u8; 40];
    packet[0] = ECHO_REQUEST;
    let start = tokio::time::Instant::now();
    socket.send(&packet).await?;
    loop {
        let mut answer = [0u8; 128];
        let len = socket.recv(&mut answer).await?;
        if len > 0 && answer[0] == ECHO_REPLY {
            return Ok(start.elapsed());
        }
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
