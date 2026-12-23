//! Tells whether a host's service answers and, when it does not, why.
//!
//! One lost packet must not mark a host as down, and one dead host must not
//! hold up the others: a silent port gets fresh connection attempts while the
//! earlier ones keep waiting, and the first answer of any of them counts.

use std::collections::HashSet;
use std::future::Future;
use std::io::{ErrorKind, Result as IoResult};
use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{sleep_until, timeout, Instant};

/// What a host check found out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// The service port accepted a connection.
    Online {
        /// Connect time of the attempt that got through.
        latency_ms: u32,
    },
    /// The device refused the connection: it is on, the service is not running.
    PortClosed,
    /// The device answers ping, its service port does not.
    PortSilent,
    /// Nothing answered.
    NoReply,
    /// The host name has no address.
    NameNotFound,
}

/// Starts of the connection attempts; a later one only starts while none was answered.
const ATTEMPTS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_millis(1000),
    Duration::from_millis(2000),
];
/// End of the check. Windows reports a refused connection only after about
/// two seconds, because it tries again by itself.
const DEADLINE: Duration = Duration::from_millis(4000);
/// A name with more addresses than this is checked on the first ones only.
const MAX_ADDRESSES: usize = 4;

/// Check whether the service on `(host, port)` answers. Takes at most
/// [`DEADLINE`], after an equally long limit for finding the name.
pub async fn check_host(host: &str, port: u16) -> Reach {
    // Windows would take an empty name for this computer.
    if host.is_empty() {
        return Reach::NameNotFound;
    }
    let mut addrs: Vec<SocketAddr> = Vec::new();
    if let Ok(Ok(found)) = timeout(DEADLINE, tokio::net::lookup_host((host, port))).await {
        for addr in found {
            if !addrs.contains(&addr) && addrs.len() < MAX_ADDRESSES {
                addrs.push(addr);
            }
        }
    }
    if addrs.is_empty() {
        return Reach::NameNotFound;
    }
    let connect = |addr| async move { TcpStream::connect(addr).await.map(drop) };
    check_addresses(&addrs, connect, crate::icmp::answers_ping).await
}

enum Event {
    Connect(SocketAddr, IoResult<()>, Duration),
    Ping(bool),
}

async fn check_addresses<C, P>(
    addrs: &[SocketAddr],
    connect: impl Fn(SocketAddr) -> C,
    ping: impl Fn(IpAddr) -> P,
) -> Reach
where
    C: Future<Output = IoResult<()>> + Send + 'static,
    P: Future<Output = bool> + Send + 'static,
{
    let start = Instant::now();
    let mut running = JoinSet::new();
    let mut refused = HashSet::new();
    let mut device_on = false;
    let mut started = 0;
    loop {
        let next = ATTEMPTS.get(started).copied();
        if next.is_none() && running.is_empty() {
            break;
        }
        tokio::select! {
            Some(done) = running.join_next(), if !running.is_empty() => match done {
                Ok(Event::Connect(_, Ok(()), took)) => {
                    return Reach::Online {
                        latency_ms: u32::try_from(took.as_millis()).unwrap_or(u32::MAX),
                    };
                }
                Ok(Event::Connect(addr, Err(err), _)) => {
                    if err.kind() == ErrorKind::ConnectionRefused {
                        refused.insert(addr);
                    }
                    if refused.len() == addrs.len() {
                        break;
                    }
                }
                Ok(Event::Ping(answered)) => device_on |= answered,
                Err(_) => {}
            },
            () = sleep_until(start + next.unwrap_or(DEADLINE)), if next.is_some() => {
                for &addr in addrs.iter().filter(|addr| !refused.contains(*addr)) {
                    let attempt = connect(addr);
                    running.spawn(async move {
                        let begun = Instant::now();
                        let result = attempt.await;
                        Event::Connect(addr, result, begun.elapsed())
                    });
                    // Only hosts that did not answer at once are pinged.
                    if started == 1 {
                        let reply = ping(addr.ip());
                        running.spawn(async move { Event::Ping(reply.await) });
                    }
                }
                started += 1;
            }
            () = sleep_until(start + DEADLINE) => break,
        }
    }
    if !refused.is_empty() {
        Reach::PortClosed
    } else if device_on {
        Reach::PortSilent
    } else {
        Reach::NoReply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};
    use std::net::{IpAddr, SocketAddr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::time::{sleep, Instant};

    const NEVER: Duration = Duration::from_secs(3600);

    fn addr(last: u8) -> SocketAddr {
        SocketAddr::from(([192, 0, 2, last], 22))
    }

    fn refused() -> std::io::Result<()> {
        Err(Error::from(ErrorKind::ConnectionRefused))
    }

    /// Run a check in which attempt `n` (from 0) ends as `script` says; returns
    /// the result, the time it took and the number of attempts.
    async fn run(
        script: impl Fn(usize, SocketAddr) -> (Duration, std::io::Result<()>),
        ping: Option<Duration>,
        addrs: &[SocketAddr],
    ) -> (Reach, Duration, usize) {
        let count = AtomicUsize::new(0);
        let start = Instant::now();
        let reach = check_addresses(
            addrs,
            |to| {
                let (after, result) = script(count.fetch_add(1, Ordering::Relaxed), to);
                async move {
                    sleep(after).await;
                    result
                }
            },
            |_: IpAddr| async move {
                sleep(ping.unwrap_or(NEVER)).await;
                true
            },
        )
        .await;
        (reach, start.elapsed(), count.into_inner())
    }

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[tokio::test(start_paused = true)]
    async fn an_answering_host_gets_one_connection() {
        let (reach, took, attempts) = run(|_, _| (ms(20), Ok(())), None, &[addr(1)]).await;
        assert_eq!(reach, Reach::Online { latency_ms: 20 });
        assert_eq!((took, attempts), (ms(20), 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_lost_first_packet_does_not_make_a_host_offline() {
        let script = |n, _| {
            if n == 0 {
                (NEVER, Ok(()))
            } else {
                (ms(30), Ok(()))
            }
        };
        let (reach, took, _) = run(script, None, &[addr(1)]).await;
        // The latency is the connect time, without the wait for the lost attempt.
        assert_eq!(reach, Reach::Online { latency_ms: 30 });
        assert_eq!(took, ms(1030));
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_line_is_online_through_its_first_attempt() {
        let (reach, took, _) = run(|_, _| (ms(3500), Ok(())), None, &[addr(1)]).await;
        assert_eq!(reach, Reach::Online { latency_ms: 3500 });
        assert_eq!(took, ms(3500));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_connection_is_an_answer_at_once() {
        let (reach, took, attempts) = run(|_, _| (ms(5), refused()), None, &[addr(1)]).await;
        assert_eq!(reach, Reach::PortClosed);
        assert_eq!((took, attempts), (ms(5), 1));
    }

    #[tokio::test(start_paused = true)]
    async fn silence_ends_at_the_deadline() {
        let (reach, took, attempts) = run(|_, _| (NEVER, Ok(())), None, &[addr(1)]).await;
        assert_eq!(reach, Reach::NoReply);
        assert_eq!((took, attempts), (ms(4000), 3));
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_port_on_a_device_that_answers_ping() {
        let (reach, _, _) = run(|_, _| (NEVER, Ok(())), Some(ms(10)), &[addr(1)]).await;
        assert_eq!(reach, Reach::PortSilent);
    }

    #[tokio::test(start_paused = true)]
    async fn ping_never_hides_an_open_port() {
        let (reach, _, _) = run(|_, _| (ms(2500), Ok(())), Some(ms(10)), &[addr(1)]).await;
        assert_eq!(reach, Reach::Online { latency_ms: 2500 });
    }

    #[tokio::test(start_paused = true)]
    async fn a_network_error_is_tried_again() {
        let script = |n, _| {
            if n == 0 {
                (ms(1), Err(Error::from(ErrorKind::NetworkUnreachable)))
            } else {
                (ms(8), Ok(()))
            }
        };
        let (reach, took, _) = run(script, None, &[addr(1)]).await;
        assert_eq!(reach, Reach::Online { latency_ms: 8 });
        assert_eq!(took, ms(1008));
    }

    #[tokio::test(start_paused = true)]
    async fn a_dead_address_does_not_hold_up_the_other_one() {
        let script = |_, to| {
            if to == addr(1) {
                (NEVER, Ok(()))
            } else {
                (ms(15), Ok(()))
            }
        };
        let (reach, took, _) = run(script, None, &[addr(1), addr(2)]).await;
        assert_eq!(reach, Reach::Online { latency_ms: 15 });
        assert_eq!(took, ms(15));
    }

    #[tokio::test(start_paused = true)]
    async fn one_refusing_address_does_not_decide_for_the_other_one() {
        let script = |_, to| {
            if to == addr(1) {
                (ms(1), refused())
            } else {
                (ms(1500), Ok(()))
            }
        };
        let (reach, _, _) = run(script, None, &[addr(1), addr(2)]).await;
        assert_eq!(reach, Reach::Online { latency_ms: 1500 });
        let silent = |_, to| {
            if to == addr(1) {
                (ms(1), refused())
            } else {
                (NEVER, Ok(()))
            }
        };
        assert_eq!(
            run(silent, None, &[addr(1), addr(2)]).await.0,
            Reach::PortClosed
        );
    }

    #[tokio::test]
    async fn real_ports_and_names() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(matches!(
            check_host("127.0.0.1", port).await,
            Reach::Online { .. }
        ));
        assert!(matches!(
            check_host("localhost", port).await,
            Reach::Online { .. }
        ));
        drop(listener);
        assert_eq!(check_host("127.0.0.1", port).await, Reach::PortClosed);
        assert_eq!(
            check_host("no-such-host.invalid", 22).await,
            Reach::NameNotFound
        );
        assert_eq!(check_host("", 22).await, Reach::NameNotFound);
    }
}
