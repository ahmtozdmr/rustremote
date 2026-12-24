//! Asks a host again and again whether it answers, for the time of a maintenance.
//!
//! A ping is used where the device answers one. Many firewalls do not; their
//! service port is asked instead, less often because the device may log every
//! connection.

use std::future::Future;
use std::io::ErrorKind;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::net::TcpStream;
use tokio::time::{interval_at, timeout, Instant, MissedTickBehavior};

use crate::icmp::{self, Silence};
pub use crate::icmp::{Packet, MAX_SIZE};

/// Shortest and longest pause between two questions.
pub const EVERY: (Duration, Duration) = (Duration::from_secs(1), Duration::from_secs(60));
/// Shortest pause between two connections to a service port.
const PORT_EVERY: Duration = Duration::from_secs(10);
/// Longest wait for an answer.
const PATIENCE: Duration = Duration::from_secs(2);
/// Windows reports a refused connection only after about two seconds.
const PORT_PATIENCE: Duration = Duration::from_secs(4);
/// The name is looked up again after this many questions without an answer:
/// a device can come back with another address.
const LOOK_UP_AFTER: u32 = 10;
const LOOK_UP_PATIENCE: Duration = Duration::from_secs(4);

/// How a host was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// ICMP echo.
    Ping,
    /// A TCP connection to its service port.
    Port,
}

/// What came of one question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    /// The device answered; without a time if it only refused the connection.
    Yes(Option<Duration>),
    /// It did not.
    No,
    /// The ping is larger than a line on the way takes in one piece.
    TooBig,
    /// Its name has no address.
    NameNotFound,
}

/// One question and its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    /// When it was asked (ms since 1970).
    pub at_ms: u64,
    /// How it was asked.
    pub method: Method,
    /// What came of it.
    pub answer: Answer,
}

/// Watch a host until `on_sample` returns `false` or the future is dropped.
/// `every` is brought into [`EVERY`]. With a `packet` of another kind than usual
/// the question is whether that one arrives, so the port is no replacement.
pub async fn watch(
    host: &str,
    port: u16,
    every: Duration,
    packet: Packet,
    on_sample: impl FnMut(Sample) -> bool,
) {
    let look_up = || async move {
        let found = timeout(LOOK_UP_PATIENCE, tokio::net::lookup_host((host, port))).await;
        let mut found: Vec<SocketAddr> = found.ok()?.ok()?.collect();
        // Only IPv4 can be pinged.
        found.sort_by_key(|addr| !addr.is_ipv4());
        found.first().copied()
    };
    let ping = |ip, limit| icmp::ping(ip, packet, limit);
    let only_ping = packet != Packet::default();
    watch_with(look_up, ping, connect, only_ping, every, on_sample).await;
}

/// Ask the service port. A refusal is an answer of the device too.
async fn connect(addr: SocketAddr) -> Answer {
    let start = Instant::now();
    match timeout(PORT_PATIENCE, TcpStream::connect(addr)).await {
        Ok(Ok(_)) => Answer::Yes(Some(start.elapsed())),
        Ok(Err(err)) if err.kind() == ErrorKind::ConnectionRefused => Answer::Yes(None),
        _ => Answer::No,
    }
}

async fn watch_with<L, P, C>(
    look_up: impl Fn() -> L,
    ping: impl Fn(IpAddr, Duration) -> P,
    connect: impl Fn(SocketAddr) -> C,
    only_ping: bool,
    every: Duration,
    mut on_sample: impl FnMut(Sample) -> bool,
) where
    L: Future<Output = Option<SocketAddr>>,
    P: Future<Output = Result<Duration, Silence>>,
    C: Future<Output = Answer>,
{
    let every = every.clamp(EVERY.0, EVERY.1);
    let patience = every.min(PATIENCE);
    let mut tick = interval_at(Instant::now(), every);
    // After the computer slept there is nothing to catch up on.
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut addr = None;
    let mut method = None;
    let mut silent = 0u32;
    let mut port_asked: Option<Instant> = None;
    loop {
        tick.tick().await;
        // A host known by its port only is asked less often.
        let port_due = port_asked.is_none_or(|last| last.elapsed() >= PORT_EVERY);
        if method == Some(Method::Port) && !port_due {
            continue;
        }
        let at_ms = now_ms();
        if addr.is_none() || silent >= LOOK_UP_AFTER {
            // The old address stays when the name server is out of reach too.
            addr = look_up().await.or(addr);
            silent = 0;
        }
        let Some(to) = addr else {
            let sample = Sample {
                at_ms,
                method: Method::Ping,
                answer: Answer::NameNotFound,
            };
            if !on_sample(sample) {
                return;
            }
            continue;
        };
        let mut answer = Answer::No;
        if method != Some(Method::Port) {
            match ping(to.ip(), patience).await {
                Ok(time) => {
                    answer = Answer::Yes(Some(time));
                    method = Some(Method::Ping);
                }
                Err(Silence::TooBig) => answer = Answer::TooBig,
                Err(Silence::NoAnswer) => {}
            }
        }
        // As long as no ping was ever answered, the port is tried as well.
        // IPv6 addresses cannot be pinged at all.
        let may_ask_port = !only_ping || !to.ip().to_canonical().is_ipv4();
        if method != Some(Method::Ping) && port_due && may_ask_port {
            port_asked = Some(Instant::now());
            answer = connect(to).await;
            if answer != Answer::No {
                method = Some(Method::Port);
            }
        }
        silent = if matches!(answer, Answer::Yes(_)) {
            0
        } else {
            silent + 1
        };
        let sample = Sample {
            at_ms,
            method: method.unwrap_or(Method::Ping),
            answer,
        };
        if !on_sample(sample) {
            return;
        }
    }
}

fn now_ms() -> u64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const MS: Duration = Duration::from_millis(1);
    const ADDR: SocketAddr = SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1)), 22);

    /// Watch for `samples` answers; `ping` and `port` say what the n-th question gets.
    /// Returns the samples with the seconds since the start, and the look-ups.
    async fn run(
        samples: usize,
        ping: impl Fn(usize) -> Option<Duration>,
        port: impl Fn(usize) -> Answer,
        address: impl Fn(usize) -> Option<SocketAddr>,
    ) -> (Vec<(u64, Method, Answer)>, usize) {
        let ping = |n| ping(n).ok_or(Silence::NoAnswer);
        run_with(samples, false, ping, port, address).await
    }

    async fn run_with(
        samples: usize,
        only_ping: bool,
        ping: impl Fn(usize) -> Result<Duration, Silence>,
        port: impl Fn(usize) -> Answer,
        address: impl Fn(usize) -> Option<SocketAddr>,
    ) -> (Vec<(u64, Method, Answer)>, usize) {
        let (pings, ports, names) = (Cell::new(0), Cell::new(0), Cell::new(0));
        let next = |cell: &Cell<usize>| cell.replace(cell.get() + 1);
        let start = Instant::now();
        let got = RefCell::new(Vec::new());
        watch_with(
            || std::future::ready(address(next(&names))),
            |_, _| std::future::ready(ping(next(&pings))),
            |_| std::future::ready(port(next(&ports))),
            only_ping,
            Duration::from_secs(2),
            |sample| {
                let at = start.elapsed().as_secs();
                got.borrow_mut().push((at, sample.method, sample.answer));
                got.borrow().len() < samples
            },
        )
        .await;
        (got.into_inner(), names.get())
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_answers_ping_is_only_pinged() {
        let yes = Answer::Yes(Some(MS));
        let (got, _) = run(
            4,
            |n| (n != 1).then_some(MS),
            |_| panic!("the port was asked"),
            |_| Some(ADDR),
        )
        .await;
        assert_eq!(
            got,
            [
                (0, Method::Ping, yes),
                (2, Method::Ping, Answer::No),
                (4, Method::Ping, yes),
                (6, Method::Ping, yes)
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_device_is_asked_on_its_port_and_less_often() {
        let answer = |n| {
            if n == 1 {
                Answer::No
            } else {
                Answer::Yes(None)
            }
        };
        let (got, _) = run(4, |_| None, answer, |_| Some(ADDR)).await;
        let port = |at, answer| (at, Method::Port, answer);
        assert_eq!(
            got,
            [
                port(0, Answer::Yes(None)),
                port(10, Answer::No),
                port(20, Answer::Yes(None)),
                port(30, Answer::Yes(None))
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_device_that_is_off_at_the_start_is_found_by_ping_later() {
        let (got, _) = run(
            8,
            |n| (n >= 7).then_some(MS),
            |_| Answer::No,
            |_| Some(ADDR),
        )
        .await;
        assert!(got[..7].iter().all(|s| s.2 == Answer::No));
        assert_eq!(got[7], (14, Method::Ping, Answer::Yes(Some(MS))));
    }

    #[tokio::test(start_paused = true)]
    async fn names_are_looked_up_again() {
        let name = |n| (n == 1).then_some(ADDR);
        let (got, asked) = run(13, |n| (n == 0).then_some(MS), |_| Answer::No, name).await;
        assert_eq!(got[0].2, Answer::NameNotFound);
        assert_eq!(got[1].2, Answer::Yes(Some(MS)));
        // After ten silent answers; the old address is kept when that fails.
        assert!(got[2..].iter().all(|s| s.2 == Answer::No));
        assert_eq!(asked, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_chosen_packet_is_not_replaced_by_the_port() {
        let ping = |n| match n {
            0 => Err(Silence::TooBig),
            1 => Err(Silence::NoAnswer),
            _ => Ok(MS),
        };
        let port = |_| panic!("the port was asked");
        let (got, _) = run_with(3, true, ping, port, |_| Some(ADDR)).await;
        let answers: Vec<_> = got.iter().map(|s| s.2).collect();
        assert_eq!(answers, [Answer::TooBig, Answer::No, Answer::Yes(Some(MS))]);
    }

    #[tokio::test]
    async fn a_real_port_answers() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(matches!(connect(addr).await, Answer::Yes(Some(_))));
        drop(listener);
        assert_eq!(connect(addr).await, Answer::Yes(None));
    }
}
