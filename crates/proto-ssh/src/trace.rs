//! The way to a host, router by router, like `tracert` of Windows.
//!
//! Routers answer when a packet runs out at them. Several distances are asked at
//! the same time, so a router that stays silent does not hold up the rest.

use std::collections::HashSet;
use std::future::Future;
use std::io;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::timeout;

use crate::icmp::{self, Hop};

/// Longest way that is followed, as with `tracert`.
const MAX_HOPS: u8 = 30;
/// Questions to every hop.
const TRIES: u8 = 3;
/// Distances asked at the same time.
const AT_ONCE: usize = 10;
/// Longest wait for an answer.
const PATIENCE: Duration = Duration::from_secs(2);
const LOOK_UP_PATIENCE: Duration = Duration::from_secs(8);
/// Names that are not known this long after the last answer are given up.
const NAME_PATIENCE: Duration = Duration::from_secs(8);

/// How the way ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// The host answered.
    Reached,
    /// A router, or this computer, has no way to it.
    Blocked,
    /// The host did not answer, or is farther away than [`MAX_HOPS`].
    Lost,
}

/// Why there is no trace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The name has no address.
    NameNotFound,
    /// It has only IPv6 addresses.
    OnlyIpv6,
    /// This computer cannot ping.
    CannotPing,
}

/// News of a trace, in the order in which they happen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// The address of the host.
    Address(Ipv4Addr),
    /// One answer, or none, of the hop at this distance. Hops behind the one
    /// that has `last` do not belong to the way.
    Answer {
        /// Distance from this computer, from 1.
        hop: u8,
        /// Which question, from 0.
        question: u8,
        /// Who answered.
        from: Option<Ipv4Addr>,
        /// Time until the answer.
        time: Option<Duration>,
        /// The way ends here.
        last: bool,
    },
    /// The name of an address on the way.
    Name(Ipv4Addr, String),
    /// All answers are in; only names can still follow.
    End(End),
    /// There is no trace.
    Failed(Failure),
}

/// Follow the way to a host until `on_event` returns `false` or the future is
/// dropped.
pub async fn trace(host: &str, mut on_event: impl FnMut(Event) -> bool) {
    let target = match look_up(host).await {
        Ok(target) => target,
        Err(failure) => {
            on_event(Event::Failed(failure));
            return;
        }
    };
    if !on_event(Event::Address(target)) {
        return;
    }
    let ask = move |hop| icmp::probe(target, hop, PATIENCE);
    trace_with(target, ask, name_of, on_event).await;
}

async fn look_up(host: &str) -> Result<Ipv4Addr, Failure> {
    // For Windows, no name is the name of this computer.
    if host.trim().is_empty() {
        return Err(Failure::NameNotFound);
    }
    let found = timeout(LOOK_UP_PATIENCE, tokio::net::lookup_host((host, 0))).await;
    let Ok(Ok(found)) = found else {
        return Err(Failure::NameNotFound);
    };
    let mut any = false;
    for addr in found {
        any = true;
        if let IpAddr::V4(ip) = addr.ip().to_canonical() {
            return Ok(ip);
        }
    }
    Err(if any {
        Failure::OnlyIpv6
    } else {
        Failure::NameNotFound
    })
}

async fn trace_with<A, N>(
    target: Ipv4Addr,
    ask: impl Fn(u8) -> A,
    name_of: impl Fn(Ipv4Addr) -> N,
    mut on_event: impl FnMut(Event) -> bool,
) where
    A: Future<Output = io::Result<Hop>> + Send + 'static,
    N: Future<Output = Option<String>> + Send + 'static,
{
    let question = |hop: u8, question: u8| {
        let answer = ask(hop);
        async move { (hop, question, answer.await) }
    };
    let mut questions = JoinSet::new();
    let mut names = JoinSet::new();
    let mut named = HashSet::new();
    // Distances with an open question, one each.
    let mut open = HashSet::new();
    let mut next = 1;
    let mut last = MAX_HOPS;
    let mut end = End::Lost;
    loop {
        while open.len() < AT_ONCE && next <= last {
            open.insert(next);
            questions.spawn(question(next, 0));
            next += 1;
        }
        if !open.iter().any(|hop| *hop <= last) {
            break;
        }
        tokio::select! {
            Some(done) = questions.join_next() => {
                let Ok((hop, number, answer)) = done else {
                    on_event(Event::Failed(Failure::CannotPing));
                    return;
                };
                open.remove(&hop);
                if hop > last {
                    continue;
                }
                let (from, time, ends) = match answer {
                    Ok(Hop::Router(router, time)) => (Some(router), Some(time), None),
                    Ok(Hop::Target(time)) => (Some(target), Some(time), Some(End::Reached)),
                    Ok(Hop::Blocked(router, time)) => (router, Some(time), Some(End::Blocked)),
                    Ok(Hop::Silent) => (None, None, None),
                    Err(err) => {
                        tracing::warn!("cannot trace a route: {err}");
                        on_event(Event::Failed(Failure::CannotPing));
                        return;
                    }
                };
                if let Some(how) = ends {
                    // The host itself has the last word at this distance.
                    if hop < last || end != End::Reached {
                        end = how;
                    }
                    last = hop;
                }
                let event = Event::Answer { hop, question: number, from, time, last: ends.is_some() };
                if !on_event(event) {
                    return;
                }
                if number + 1 < TRIES {
                    open.insert(hop);
                    questions.spawn(question(hop, number + 1));
                }
                if let Some(ip) = from {
                    if named.insert(ip) {
                        let name = name_of(ip);
                        names.spawn(async move { (ip, name.await) });
                    }
                }
            }
            Some(done) = names.join_next() => {
                if !tell_name(done, &mut on_event) {
                    return;
                }
            }
        }
    }
    // Whoever is asked beyond the end does not matter any more.
    questions.abort_all();
    if !on_event(Event::End(end)) {
        return;
    }
    let _ = timeout(NAME_PATIENCE, async {
        while let Some(done) = names.join_next().await {
            if !tell_name(done, &mut on_event) {
                return;
            }
        }
    })
    .await;
}

fn tell_name(
    done: Result<(Ipv4Addr, Option<String>), tokio::task::JoinError>,
    on_event: &mut impl FnMut(Event) -> bool,
) -> bool {
    match done {
        Ok((ip, Some(name))) => on_event(Event::Name(ip, name)),
        _ => true,
    }
}

/// The name the name server has for an address.
pub(crate) async fn name_of(ip: Ipv4Addr) -> Option<String> {
    let name = tokio::task::spawn_blocking(move || system_name(ip))
        .await
        .ok()??;
    let name = name.trim_end_matches('.');
    (!name.is_empty()).then(|| name.to_owned())
}

#[cfg(windows)]
fn system_name(ip: Ipv4Addr) -> Option<String> {
    use windows::Win32::Networking::WinSock::{
        GetNameInfoW, AF_INET, IN_ADDR, IN_ADDR_0, NI_NAMEREQD, SOCKADDR_IN,
    };

    let address = SOCKADDR_IN {
        sin_family: AF_INET,
        sin_addr: IN_ADDR {
            S_un: IN_ADDR_0 {
                S_addr: u32::from_ne_bytes(ip.octets()),
            },
        },
        ..Default::default()
    };
    // Starts the sockets of Windows for this program, which the standard library
    // does with its first one; an address as text was looked up without any.
    let _started = std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0));
    // Longest name with its end, as in NI_MAXHOST.
    let mut name = [0u16; 1025];
    // SAFETY: the address lives through the call, its size is that of its type;
    // the buffer is passed with its length. The sockets are started.
    let failed = unsafe {
        GetNameInfoW(
            (&raw const address).cast(),
            windows::Win32::Networking::WinSock::socklen_t(size_of::<SOCKADDR_IN>() as i32),
            Some(&mut name),
            None,
            NI_NAMEREQD as i32,
        )
    };
    let end = name.iter().position(|c| *c == 0)?;
    (failed == 0).then(|| String::from_utf16_lossy(&name[..end]))
}

#[cfg(unix)]
fn system_name(ip: Ipv4Addr) -> Option<String> {
    // SAFETY: all fields are numbers, for which zeros are valid.
    let mut address: libc::sockaddr_in = unsafe { std::mem::zeroed() };
    #[cfg(target_os = "macos")]
    {
        address.sin_len = size_of::<libc::sockaddr_in>() as u8;
    }
    address.sin_family = libc::AF_INET as libc::sa_family_t;
    address.sin_addr.s_addr = u32::from_ne_bytes(ip.octets());
    let mut name = [0u8; libc::NI_MAXHOST as usize];
    // SAFETY: the address and the buffer live through the call and are passed
    // with their sizes.
    let failed = unsafe {
        libc::getnameinfo(
            (&raw const address).cast(),
            size_of::<libc::sockaddr_in>() as libc::socklen_t,
            name.as_mut_ptr().cast(),
            name.len() as libc::socklen_t,
            std::ptr::null_mut(),
            0,
            libc::NI_NAMEREQD,
        )
    };
    let name = std::ffi::CStr::from_bytes_until_nul(&name).ok()?;
    (failed == 0).then(|| name.to_string_lossy().into_owned())
}

#[cfg(not(any(windows, unix)))]
fn system_name(_: Ipv4Addr) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use tokio::time::{sleep, Instant};

    use super::*;

    const TARGET: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 9);
    const MS: Duration = Duration::from_millis(1);

    fn router(hop: u8) -> Ipv4Addr {
        Ipv4Addr::new(10, 0, 0, hop)
    }

    /// Run a trace on a way where `at` says what is found at a distance.
    async fn run(at: impl Fn(u8) -> io::Result<Hop>, names: bool) -> (Vec<Event>, Duration) {
        let start = Instant::now();
        let mut events = Vec::new();
        let ask = |hop| {
            let answer = at(hop);
            async move {
                let silent = matches!(answer, Ok(Hop::Silent));
                sleep(if silent {
                    PATIENCE
                } else {
                    MS * u32::from(hop)
                })
                .await;
                answer
            }
        };
        let name_of = |ip: Ipv4Addr| async move {
            sleep(MS * 5000).await;
            names.then(|| format!("name-{ip}"))
        };
        trace_with(TARGET, ask, name_of, |event| {
            events.push(event);
            true
        })
        .await;
        (events, start.elapsed())
    }

    fn way(length: u8) -> impl Fn(u8) -> io::Result<Hop> {
        move |hop| {
            Ok(if hop < length {
                Hop::Router(router(hop), MS)
            } else {
                Hop::Target(MS)
            })
        }
    }

    /// Distances that belong to the way, with their number of answers.
    fn hops(events: &[Event]) -> Vec<(u8, usize)> {
        let answers = events.iter().filter_map(|event| match event {
            Event::Answer { hop, last, .. } => Some((*hop, *last)),
            _ => None,
        });
        let answers: Vec<(u8, bool)> = answers.collect();
        let end = answers.iter().filter(|a| a.1).map(|a| a.0).min();
        (1..=end.unwrap_or(MAX_HOPS))
            .map(|hop| (hop, answers.iter().filter(|a| a.0 == hop).count()))
            .collect()
    }

    fn end(events: &[Event]) -> Option<End> {
        events.iter().find_map(|event| match event {
            Event::End(end) => Some(*end),
            _ => None,
        })
    }

    #[tokio::test(start_paused = true)]
    async fn every_hop_is_asked_three_times() {
        for length in [1, 4, 9, 30] {
            let (events, _) = run(way(length), false).await;
            let expected: Vec<_> = (1..=length).map(|hop| (hop, 3)).collect();
            assert_eq!(hops(&events), expected);
            assert_eq!(end(&events), Some(End::Reached), "{length}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_router_does_not_hold_up_the_others() {
        let at = |hop| {
            if hop == 2 {
                Ok(Hop::Silent)
            } else {
                way(4)(hop)
            }
        };
        let (events, took) = run(at, false).await;
        assert_eq!(hops(&events), [(1, 3), (2, 3), (3, 3), (4, 3)]);
        let silent = |e: &Event| matches!(e, Event::Answer { hop: 2, .. });
        let first = events.iter().position(silent).unwrap();
        let before = &events[..first];
        assert!(before
            .iter()
            .any(|e| matches!(e, Event::Answer { last: true, .. })));
        // The names are still awaited after the three questions.
        assert!(took <= PATIENCE * 3 + NAME_PATIENCE, "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_host_that_never_answers_ends_after_thirty_hops() {
        let at = |hop| {
            if hop > 3 {
                Ok(Hop::Silent)
            } else {
                way(9)(hop)
            }
        };
        let (events, took) = run(at, false).await;
        assert_eq!(hops(&events).len(), 30);
        assert_eq!(end(&events), Some(End::Lost));
        assert!(took < Duration::from_secs(20), "{took:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_router_without_a_way_ends_the_trace() {
        let at = |hop| {
            if hop < 3 {
                way(9)(hop)
            } else {
                Ok(Hop::Blocked(Some(router(3)), MS))
            }
        };
        let (events, _) = run(at, false).await;
        assert_eq!(hops(&events), [(1, 3), (2, 3), (3, 3)]);
        assert_eq!(end(&events), Some(End::Blocked));
    }

    #[tokio::test(start_paused = true)]
    async fn names_come_after_the_answers_and_only_once() {
        let (events, _) = run(way(3), true).await;
        let ended = events.iter().position(|e| matches!(e, Event::End(_)));
        let names: Vec<_> = events[ended.unwrap()..]
            .iter()
            .filter_map(|event| match event {
                Event::Name(ip, name) => Some((*ip, name.as_str())),
                _ => None,
            })
            .collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&(TARGET, "name-192.0.2.9")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_computer_that_cannot_ping_says_so_once() {
        let (events, _) = run(|_| Err(io::ErrorKind::PermissionDenied.into()), false).await;
        assert_eq!(events, [Event::Failed(Failure::CannotPing)]);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_asked_once_nobody_listens() {
        let mut count = 0;
        let ask = |hop| {
            let answer = way(9)(hop);
            async move { answer }
        };
        trace_with(
            TARGET,
            ask,
            |_| async { None },
            |_| {
                count += 1;
                false
            },
        )
        .await;
        assert_eq!(count, 1);
    }

    #[tokio::test]
    async fn an_ipv6_address_is_told_apart_from_an_unknown_name() {
        assert_eq!(look_up("192.0.2.9").await, Ok(TARGET));
        assert_eq!(look_up("::ffff:192.0.2.9").await, Ok(TARGET));
        assert_eq!(look_up("2001:db8::1").await, Err(Failure::OnlyIpv6));
        assert!(look_up("").await.is_err());
    }
}
