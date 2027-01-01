//! Ping (ICMP echo) without administrator rights: through the helper library of
//! Windows, on Linux through ping sockets, which most distributions allow, and on
//! macOS through the same kind of socket, which every user may open.

use std::net::{IpAddr, Ipv4Addr};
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

/// Whether the system lets this program ping. Linux can keep ping sockets from
/// normal users (`net.ipv4.ping_group_range`); Windows always allows it.
pub(crate) fn allowed() -> bool {
    #[cfg(target_os = "linux")]
    return !matches!(ping_socket(), Err(err) if err.kind() == std::io::ErrorKind::PermissionDenied);
    #[cfg(not(target_os = "linux"))]
    true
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
    #[cfg(target_os = "macos")]
    return macos::ping(ip, packet, limit).await;
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (ip, packet, limit);
        Err(Silence::NoAnswer)
    }
}

#[cfg(windows)]
fn windows_ping(ip: Ipv4Addr, packet: Packet, limit: Duration) -> Result<Duration, Silence> {
    use windows::Win32::NetworkManagement::IpHelper::{IP_PACKET_TOO_BIG, IP_SUCCESS};

    let answer = windows_echo(ip, packet, 128, limit).map_err(|_| Silence::NoAnswer)?;
    // A router's "host unreachable" is a reply too, with another status.
    match answer.status {
        IP_SUCCESS => Ok(answer.time),
        IP_PACKET_TOO_BIG => Err(Silence::TooBig),
        _ => Err(Silence::NoAnswer),
    }
}

/// What Windows says about one echo request.
#[cfg(windows)]
struct WindowsAnswer {
    /// `IP_SUCCESS`, another status of a reply, or the error without one.
    status: u32,
    /// Who sent the reply.
    from: Option<Ipv4Addr>,
    time: Duration,
}

/// Send one echo request that at most `hops` routers pass on. An error means
/// that this computer cannot ping at all.
#[cfg(windows)]
fn windows_echo(
    ip: Ipv4Addr,
    packet: Packet,
    hops: u8,
    limit: Duration,
) -> std::io::Result<WindowsAnswer> {
    use windows::Win32::Foundation::GetLastError;
    use windows::Win32::NetworkManagement::IpHelper::{
        IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho, ICMP_ECHO_REPLY, IP_FLAG_DF,
        IP_OPTION_INFORMATION,
    };

    let data = vec![0u8; packet.size.min(MAX_SIZE).into()];
    let options = IP_OPTION_INFORMATION {
        Ttl: hops,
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
        let handle = IcmpCreateFile()?;
        let start = std::time::Instant::now();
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
        let elapsed = start.elapsed();
        let _ = IcmpCloseHandle(handle);
        if replies == 0 {
            return Ok(WindowsAnswer {
                status: error,
                from: None,
                time: elapsed,
            });
        }
        let reply = buffer.as_ptr().cast::<ICMP_ECHO_REPLY>().read();
        Ok(WindowsAnswer {
            status: reply.Status,
            from: Some(reply.Address.to_ne_bytes().into()),
            time: match reply.RoundTripTime {
                // Windows may leave it out when a router answers.
                0 => elapsed,
                ms => Duration::from_millis(ms.into()),
            },
        })
    }
}

#[cfg(unix)]
const ECHO_REQUEST: u8 = 8;
#[cfg(unix)]
const ECHO_REPLY: u8 = 0;

/// A socket for echo requests. Linux fills in identifier and checksum, and hands
/// over only answers to this socket.
#[cfg(unix)]
fn ping_socket() -> std::io::Result<socket2::Socket> {
    use socket2::{Domain, Protocol, Socket, Type};

    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

#[cfg(unix)]
fn echo_request(packet: Packet) -> Vec<u8> {
    const HEADER: usize = 8;
    let mut data = vec![0u8; HEADER + usize::from(packet.size.min(MAX_SIZE))];
    data[0] = ECHO_REQUEST;
    data
}

/// Set an option of the IP layer to a number.
#[cfg(unix)]
fn set_ip_option(
    socket: &socket2::Socket,
    option: libc::c_int,
    value: libc::c_int,
) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY: the socket is open and `value` lives through the call, which
    // gets its size.
    let done = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_IP,
            option,
            (&raw const value).cast(),
            size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if done == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(target_os = "linux")]
async fn linux_ping(ip: Ipv4Addr, packet: Packet) -> std::io::Result<Duration> {
    let socket = ping_socket()?;
    if packet.dont_fragment {
        set_ip_option(&socket, libc::IP_MTU_DISCOVER, libc::IP_PMTUDISC_DO)?;
    }
    let socket = tokio::net::UdpSocket::from_std(socket.into())?;
    socket.connect((ip, 0)).await?;
    let start = tokio::time::Instant::now();
    socket.send(&echo_request(packet)).await?;
    wait_for_reply(&socket).await?;
    Ok(start.elapsed())
}

#[cfg(target_os = "linux")]
async fn wait_for_reply(socket: &tokio::net::UdpSocket) -> std::io::Result<()> {
    loop {
        // The rest of a longer answer is dropped.
        let mut answer = [0u8; 128];
        let len = socket.recv(&mut answer).await?;
        if len > 0 && answer[0] == ECHO_REPLY {
            return Ok(());
        }
    }
}

/// Who answered an echo request that only some routers pass on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hop {
    /// The router where the request ran out.
    Router(Ipv4Addr, Duration),
    /// The address itself.
    Target(Duration),
    /// There is no way on from here; without an address this computer says so.
    Blocked(Option<Ipv4Addr>, Duration),
    /// Nothing came.
    Silent,
}

/// Send an echo request that at most `hops` routers pass on. An error means that
/// this computer cannot ping at all.
pub(crate) async fn probe(ip: Ipv4Addr, hops: u8, limit: Duration) -> std::io::Result<Hop> {
    #[cfg(windows)]
    return tokio::task::spawn_blocking(move || windows_probe(ip, hops, limit)).await?;
    #[cfg(target_os = "linux")]
    return linux_probe(ip, hops, limit).await;
    #[cfg(target_os = "macos")]
    return macos::probe(ip, hops, limit).await;
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = (ip, hops, limit);
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

#[cfg(windows)]
fn windows_probe(ip: Ipv4Addr, hops: u8, limit: Duration) -> std::io::Result<Hop> {
    use windows::Win32::NetworkManagement::IpHelper::{
        IP_DEST_HOST_UNREACHABLE, IP_DEST_NET_UNREACHABLE, IP_DEST_PORT_UNREACHABLE,
        IP_DEST_PROT_UNREACHABLE, IP_REQ_TIMED_OUT, IP_SUCCESS, IP_TTL_EXPIRED_TRANSIT,
    };

    let answer = windows_echo(ip, Packet::default(), hops, limit)?;
    Ok(match (answer.status, answer.from) {
        (IP_SUCCESS, _) => Hop::Target(answer.time),
        (IP_TTL_EXPIRED_TRANSIT, Some(router)) => Hop::Router(router, answer.time),
        (
            IP_DEST_NET_UNREACHABLE
            | IP_DEST_HOST_UNREACHABLE
            | IP_DEST_PROT_UNREACHABLE
            | IP_DEST_PORT_UNREACHABLE,
            from,
        ) => Hop::Blocked(from, answer.time),
        // Without a reply only a time-out means silence; else nothing was sent.
        (error, None) if error != IP_REQ_TIMED_OUT => Hop::Blocked(None, answer.time),
        _ => Hop::Silent,
    })
}

#[cfg(target_os = "linux")]
async fn linux_probe(ip: Ipv4Addr, hops: u8, limit: Duration) -> std::io::Result<Hop> {
    let no_way = |err: &std::io::Error| {
        matches!(
            err.raw_os_error(),
            Some(libc::ENETUNREACH | libc::EHOSTUNREACH)
        )
    };
    let socket = ping_socket()?;
    set_ip_option(&socket, libc::IP_TTL, hops.into())?;
    // The message of a router is kept with its address.
    set_ip_option(&socket, libc::IP_RECVERR, 1)?;
    let socket = tokio::net::UdpSocket::from_std(socket.into())?;
    let start = tokio::time::Instant::now();
    let sent = async {
        socket.connect((ip, 0)).await?;
        socket.send(&echo_request(Packet::default())).await
    };
    match sent.await {
        Err(err) if no_way(&err) => return Ok(Hop::Blocked(None, start.elapsed())),
        sent => sent?,
    };
    match tokio::time::timeout(limit, wait_for_reply(&socket)).await {
        Err(_) => Ok(Hop::Silent),
        Ok(Ok(())) => Ok(Hop::Target(start.elapsed())),
        Ok(Err(_)) => Ok(router_message(&socket, start.elapsed())),
    }
}

/// The ICMP error that ended the wait on this socket.
#[cfg(target_os = "linux")]
fn router_message(socket: &tokio::net::UdpSocket, time: Duration) -> Hop {
    use std::os::fd::AsRawFd;

    const UNREACHABLE: u8 = 3;
    const TIME_EXCEEDED: u8 = 11;
    let mut control = [0u64; 32];
    // SAFETY: all fields are numbers or pointers, for which zeros are valid.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = size_of_val(&control) as _;
    // SAFETY: `message` points to `control` with its size, both live through the
    // block; the kernel writes whole headers, the macros stay inside of them, and
    // an IP_RECVERR record is an error followed by the address of its sender.
    unsafe {
        let flags = libc::MSG_ERRQUEUE | libc::MSG_DONTWAIT;
        if libc::recvmsg(socket.as_raw_fd(), &raw mut message, flags) < 0 {
            return Hop::Silent;
        }
        let mut header = libc::CMSG_FIRSTHDR(&raw const message);
        while !header.is_null() {
            if (*header).cmsg_level == libc::IPPROTO_IP && (*header).cmsg_type == libc::IP_RECVERR {
                let data = libc::CMSG_DATA(header).cast::<libc::sock_extended_err>();
                let error = data.read_unaligned();
                let sender = data.add(1).cast::<libc::sockaddr_in>().read_unaligned();
                let router = Ipv4Addr::from(sender.sin_addr.s_addr.to_ne_bytes());
                return match (error.ee_origin, error.ee_type) {
                    (libc::SO_EE_ORIGIN_ICMP, TIME_EXCEEDED) => Hop::Router(router, time),
                    (libc::SO_EE_ORIGIN_ICMP, UNREACHABLE) => Hop::Blocked(Some(router), time),
                    (libc::SO_EE_ORIGIN_LOCAL, _) => Hop::Blocked(None, time),
                    _ => Hop::Silent,
                };
            }
            header = libc::CMSG_NXTHDR(&raw const message, header);
        }
    }
    Hop::Silent
}

/// macOS hands a ping socket every ICMP message that arrives, with its IP header:
/// the answer to a request is found by the numbers in it.
#[cfg(any(target_os = "macos", all(test, unix)))]
mod macos {
    #[cfg(target_os = "macos")]
    use std::time::Duration;
    use std::{net::Ipv4Addr, ops::Range};

    #[cfg(target_os = "macos")]
    use super::{echo_request, ping_socket, set_ip_option, Hop, Packet, Silence};
    use super::{ECHO_REPLY, ECHO_REQUEST};

    const UNREACHABLE: u8 = 3;
    const TIME_EXCEEDED: u8 = 11;
    /// Code of [`UNREACHABLE`]: too big for the next line and not to be split.
    const TOO_BIG: u8 = 4;

    /// Identifier and sequence number of a request.
    const NUMBERS: Range<usize> = 4..8;

    /// What came back for a request.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Answer {
        Echo,
        Expired,
        TooBig,
        Unreachable,
    }

    /// Where the data of an IPv4 packet begins.
    fn header_len(packet: &[u8]) -> Option<usize> {
        let first = *packet.first()?;
        let len = usize::from(first & 15) * 4;
        (first >> 4 == 4 && len >= 20).then_some(len)
    }

    /// The answer in `packet` to the request with `numbers` for `target`, and who
    /// sent it. `None` for everything that belongs to others.
    pub(super) fn read(
        packet: &[u8],
        target: Ipv4Addr,
        numbers: [u8; 4],
    ) -> Option<(Answer, Ipv4Addr)> {
        let message = packet.get(header_len(packet)?..)?;
        let from = address(packet, 12)?;
        let answer = match *message.first()? {
            ECHO_REPLY if message.get(NUMBERS)? == numbers => return Some((Answer::Echo, from)),
            TIME_EXCEEDED => Answer::Expired,
            UNREACHABLE if *message.get(1)? == TOO_BIG => Answer::TooBig,
            UNREACHABLE => Answer::Unreachable,
            _ => return None,
        };
        // A router sends back the beginning of what it got.
        let sent = message.get(8..)?;
        let request = sent.get(header_len(sent)?..)?;
        let ours = address(sent, 16)? == target
            && *request.first()? == ECHO_REQUEST
            && request.get(NUMBERS)? == numbers;
        ours.then_some((answer, from))
    }

    fn address(packet: &[u8], at: usize) -> Option<Ipv4Addr> {
        let bytes: [u8; 4] = packet.get(at..at + 4)?.try_into().ok()?;
        Some(bytes.into())
    }

    /// Fill in the numbers and the checksum, which macOS leaves to the program.
    pub(super) fn finish(request: &mut [u8], numbers: [u8; 4]) {
        request[NUMBERS].copy_from_slice(&numbers);
        request[2..4].fill(0);
        let sum = checksum(request);
        request[2..4].copy_from_slice(&sum.to_be_bytes());
    }

    /// The checksum of RFC 1071; 0 over a message that holds its right one.
    pub(super) fn checksum(data: &[u8]) -> u16 {
        let mut sum: u32 = data
            .chunks(2)
            .map(|pair| u32::from(pair[0]) << 8 | u32::from(*pair.get(1).unwrap_or(&0)))
            .sum();
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        !(sum as u16)
    }

    /// Send one request that at most `hops` routers pass on. `None`: silence.
    #[cfg(target_os = "macos")]
    async fn ask(
        ip: Ipv4Addr,
        packet: Packet,
        hops: Option<u8>,
        limit: Duration,
    ) -> std::io::Result<Option<(Answer, Ipv4Addr, Duration)>> {
        use std::sync::atomic::{AtomicU16, Ordering};

        static NEXT: AtomicU16 = AtomicU16::new(0);
        let [a, b] = (std::process::id() as u16).to_be_bytes();
        let [c, d] = NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes();
        let numbers = [a, b, c, d];
        let mut request = echo_request(packet);
        finish(&mut request, numbers);

        let socket = ping_socket()?;
        // The system takes only 8 KB at a time otherwise.
        let room = request.len() + 1024;
        if room > 8192 {
            socket.set_send_buffer_size(room)?;
            socket.set_recv_buffer_size(room * 2)?;
        }
        if packet.dont_fragment {
            set_ip_option(&socket, libc::IP_DONTFRAG, 1)?;
        }
        if let Some(hops) = hops {
            set_ip_option(&socket, libc::IP_TTL, hops.into())?;
        }
        // Not connected: then only the host itself would be heard.
        let socket = tokio::net::UdpSocket::from_std(socket.into())?;
        let start = tokio::time::Instant::now();
        socket.send_to(&request, (ip, 0)).await?;
        let wait = async {
            // The rest of a longer answer is dropped.
            let mut answer = [0u8; 256];
            loop {
                let len = socket.recv(&mut answer).await?;
                if let Some((answer, from)) = read(&answer[..len], ip, numbers) {
                    return Ok(Some((answer, from, start.elapsed())));
                }
            }
        };
        tokio::time::timeout(limit, wait).await.unwrap_or(Ok(None))
    }

    #[cfg(target_os = "macos")]
    pub(super) async fn ping(
        ip: Ipv4Addr,
        packet: Packet,
        limit: Duration,
    ) -> Result<Duration, Silence> {
        match ask(ip, packet, None, limit).await {
            Ok(Some((Answer::Echo, _, time))) => Ok(time),
            Ok(Some((Answer::TooBig, ..))) => Err(Silence::TooBig),
            Err(err) if err.raw_os_error() == Some(libc::EMSGSIZE) => Err(Silence::TooBig),
            _ => Err(Silence::NoAnswer),
        }
    }

    #[cfg(target_os = "macos")]
    pub(super) async fn probe(ip: Ipv4Addr, hops: u8, limit: Duration) -> std::io::Result<Hop> {
        let start = tokio::time::Instant::now();
        Ok(match ask(ip, Packet::default(), Some(hops), limit).await {
            Ok(Some((Answer::Echo, _, time))) => Hop::Target(time),
            Ok(Some((Answer::Expired, from, time))) => Hop::Router(from, time),
            Ok(Some((_, from, time))) => Hop::Blocked(Some(from), time),
            Ok(None) => Hop::Silent,
            Err(err)
                if matches!(
                    err.raw_os_error(),
                    Some(libc::ENETUNREACH | libc::EHOSTUNREACH | libc::EHOSTDOWN)
                ) =>
            {
                Hop::Blocked(None, start.elapsed())
            }
            Err(err) => return Err(err),
        })
    }
}

#[cfg(all(test, unix))]
mod message_tests {
    use super::macos::{checksum, finish, read, Answer};
    use super::*;

    const TARGET: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 9);
    const ROUTER: Ipv4Addr = Ipv4Addr::new(10, 0, 0, 1);
    const NUMBERS: [u8; 4] = [1, 2, 3, 4];

    fn packet(from: Ipv4Addr, to: Ipv4Addr, data: &[u8]) -> Vec<u8> {
        let mut packet = vec![0u8; 20];
        packet[0] = 0x45;
        packet[12..16].copy_from_slice(&from.octets());
        packet[16..20].copy_from_slice(&to.octets());
        packet.extend(data);
        packet
    }

    fn request() -> Vec<u8> {
        let mut request = echo_request(Packet::default());
        finish(&mut request, NUMBERS);
        request
    }

    #[test]
    fn a_request_has_the_right_checksum() {
        assert_eq!(checksum(&request()), 0);
        // The example of RFC 1071.
        let example = [0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7];
        assert_eq!(checksum(&example), !0xddf2);
        assert_eq!(checksum(&[0xff]), 0x00ff);
    }

    #[test]
    fn only_the_answer_to_the_own_request_counts() {
        let mut reply = request();
        reply[0] = ECHO_REPLY;
        let reply = packet(TARGET, ROUTER, &reply);
        assert_eq!(read(&reply, TARGET, NUMBERS), Some((Answer::Echo, TARGET)));
        assert_eq!(read(&reply, TARGET, [1, 2, 3, 5]), None);
        // The request itself, seen on the way to this computer.
        assert_eq!(
            read(&packet(ROUTER, TARGET, &request()), TARGET, NUMBERS),
            None
        );
    }

    #[test]
    fn routers_answer_with_the_beginning_of_the_request() {
        let message = |kind, code, to| {
            let mut data = vec![kind, code, 0, 0, 0, 0, 0, 0];
            data.extend(&packet(Ipv4Addr::LOCALHOST, to, &request())[..28]);
            packet(ROUTER, Ipv4Addr::LOCALHOST, &data)
        };
        for (kind, code, answer) in [
            (11, 0, Answer::Expired),
            (3, 4, Answer::TooBig),
            (3, 1, Answer::Unreachable),
        ] {
            let found = read(&message(kind, code, TARGET), TARGET, NUMBERS);
            assert_eq!(found, Some((answer, ROUTER)));
            assert_eq!(read(&message(kind, code, ROUTER), TARGET, NUMBERS), None);
        }
        // Cut off anywhere, it is not an answer and no panic.
        let whole = message(11, 0, TARGET);
        for len in 0..whole.len() {
            assert_eq!(read(&whole[..len], TARGET, NUMBERS), None, "{len}");
        }
    }
}

#[cfg(all(test, any(windows, target_os = "macos")))]
mod tests {
    use super::*;

    #[tokio::test]
    async fn this_computer_answers_ping() {
        assert!(answers_ping([127, 0, 0, 1].into()).await);
        assert!(!answers_ping([203, 0, 113, 77].into()).await);
    }

    #[tokio::test]
    async fn this_computer_is_the_first_hop_to_itself() {
        let hop = probe(Ipv4Addr::LOCALHOST, 1, CHECK_TIMEOUT).await;
        assert!(matches!(hop, Ok(Hop::Target(_))), "{hop:?}");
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
