//! Ping (ICMP echo) without administrator rights: through the helper library of
//! Windows, on Linux through ping sockets, which most distributions allow.

use std::net::IpAddr;
use std::time::Duration;

/// How long a host check waits; fits into the time that is left when it pings.
const CHECK_TIMEOUT: Duration = Duration::from_millis(2500);

/// Most bytes a ping can carry, as with `ping -l` of Windows.
pub const MAX_SIZE: u16 = 65500;

/// The packet of a ping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Packet {
    /// Bytes of data; the headers of IP and ICMP add 28.
    pub size: u16,
    /// Routers must not split it: finds the largest packet a path takes.
    pub dont_fragment: bool,
}

impl Default for Packet {
    /// What `ping` of Windows sends.
    fn default() -> Self {
        Self {
            size: 32,
            dont_fragment: false,
        }
    }
}

/// Why a ping has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Silence {
    /// Nothing came, or the address cannot be asked.
    NoAnswer,
    /// A line on the way does not take a packet of this size in one piece.
    TooBig,
}

/// Whether the device answers a ping; false when it cannot be asked.
pub(crate) async fn answers_ping(ip: IpAddr) -> bool {
    ping(ip, Packet::default(), CHECK_TIMEOUT).await.is_ok()
}

/// Ping an IPv4 address once; the time until the answer.
pub(crate) async fn ping(ip: IpAddr, packet: Packet, limit: Duration) -> Result<Duration, Silence> {
    let IpAddr::V4(ip) = ip.to_canonical() else {
        return Err(Silence::NoAnswer);
    };
    #[cfg(windows)]
    return tokio::task::spawn_blocking(move || windows_ping(ip, packet, limit))
        .await
        .unwrap_or(Err(Silence::NoAnswer));
    #[cfg(target_os = "linux")]
    return match tokio::time::timeout(limit, linux_ping(ip, packet)).await {
        Ok(Ok(time)) => Ok(time),
        Ok(Err(err)) if err.raw_os_error() == Some(libc::EMSGSIZE) => Err(Silence::TooBig),
        _ => Err(Silence::NoAnswer),
    };
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = (ip, packet, limit);
        Err(Silence::NoAnswer)
    }
}

#[cfg(windows)]
fn windows_ping(
    ip: std::net::Ipv4Addr,
    packet: Packet,
    limit: Duration,
) -> Result<Duration, Silence> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_FLAG_DF,
        IP_OPTION_INFORMATION, IP_PACKET_TOO_BIG, IP_SUCCESS,
    };

    let data = vec![0u8; packet.size.min(MAX_SIZE).into()];
    let options = IP_OPTION_INFORMATION {
        Ttl: 128,
        Flags: if packet.dont_fragment {
            IP_FLAG_DF as u8
        } else {
            0
        },
        ..Default::default()
    };
    // The reply, the echoed data and an ICMP error message with some room to
    // spare; `u64` for the alignment of the pointers in the reply.
    let bytes = size_of::<ICMP_ECHO_REPLY>() + data.len() + 64;
    let mut buffer = vec![0u64; bytes.div_ceil(8)];
    // SAFETY: `data`, `options` and `buffer` outlive the synchronous call and
    // their sizes are passed with them; the buffer is larger than a reply,
    // aligned for it and filled with zeros, which is a valid reply; the handle
    // is closed exactly once.
    unsafe {
        let handle = IcmpCreateFile().map_err(|_| Silence::NoAnswer)?;
        let replies = IcmpSendEcho(
            handle,
            u32::from_ne_bytes(ip.octets()),
            data.as_ptr().cast(),
            data.len() as u16,
            Some(&raw const options),
            buffer.as_mut_ptr().cast(),
            bytes as u32,
            u32::try_from(limit.as_millis()).unwrap_or(u32::MAX),
        );
        // Without a reply the reason is the last error, with the same numbers.
        let error = GetLastError().0;
        let _ = IcmpCloseHandle(handle);
        let reply = buffer.as_ptr().cast::<ICMP_ECHO_REPLY>().read();
        // A router's "host unreachable" is a reply too, with another status.
        match if replies > 0 { reply.Status } else { error } {
            IP_SUCCESS if replies > 0 => Ok(Duration::from_millis(reply.RoundTripTime.into())),
            IP_PACKET_TOO_BIG => Err(Silence::TooBig),
            _ => Err(Silence::NoAnswer),
        }
    }
}

/// The kernel fills in identifier and checksum, and hands over only answers to
/// this socket.
#[cfg(target_os = "linux")]
async fn linux_ping(ip: std::net::Ipv4Addr, packet: Packet) -> std::io::Result<Duration> {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::os::fd::AsRawFd;

    const ECHO_REQUEST: u8 = 8;
    const ECHO_REPLY: u8 = 0;
    const HEADER: usize = 8;

    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?;
    socket.set_nonblocking(true)?;
    if packet.dont_fragment {
        let how: libc::c_int = libc::IP_PMTUDISC_DO;
        // SAFETY: the socket is open and `how` lives through the call, which
        // gets its size.
        let done = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_MTU_DISCOVER,
                (&raw const how).cast(),
                size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        if done != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    let socket = tokio::net::UdpSocket::from_std(socket.into())?;
    socket.connect((ip, 0)).await?;
    let mut data = vec![0u8; HEADER + usize::from(packet.size.min(MAX_SIZE))];
    data[0] = ECHO_REQUEST;
    let start = tokio::time::Instant::now();
    socket.send(&data).await?;
    loop {
        // The rest of a longer answer is dropped.
        let mut answer = [0u8; 128];
        let len = socket.recv(&mut answer).await?;
        if len > 0 && answer[0] == ECHO_REPLY {
            return Ok(start.elapsed());
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn this_computer_answers_ping() {
        assert!(answers_ping([127, 0, 0, 1].into()).await);
        assert!(!answers_ping([203, 0, 113, 77].into()).await);
    }

    #[tokio::test]
    async fn packets_of_every_size_are_answered() {
        for (size, dont_fragment) in [(0, false), (32, true), (1472, true), (MAX_SIZE, false)] {
            let packet = Packet {
                size,
                dont_fragment,
            };
            let answer = ping([127, 0, 0, 1].into(), packet, CHECK_TIMEOUT).await;
            assert!(answer.is_ok(), "{packet:?}: {answer:?}");
        }
    }
}
