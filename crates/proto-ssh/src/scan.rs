//! IP scan: which addresses of a small list answer, and on which TCP ports.
//!
//! Every address is pinged and every port is asked once, with a limited number
//! of open questions and a pause between two of them: a burst would look like
//! an attack and could fill the tables of a small firewall. The ports go round
//! the addresses, so no host is asked for all of them at once.

use std::collections::{BTreeMap, VecDeque};
use std::future::Future;
use std::io::{ErrorKind, Result as IoResult};
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::{sleep_until, timeout, Instant};

use crate::{icmp, trace::name_of};

/// Questions without an answer yet.
const MAX_OPEN: usize = 128;
/// Pause between two questions.
const PACE: Duration = Duration::from_millis(10);
/// Windows reports a refused connection only after about two seconds.
const PATIENCE: Duration = Duration::from_millis(2500);
/// Names looked up at the same time; each keeps a thread busy.
const MAX_NAMES: usize = 32;
/// How long names are waited for once every address has been asked.
const NAME_PATIENCE: Duration = Duration::from_secs(8);

/// News of a scan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum News {
    /// Questions answered or given up, of [`questions`].
    Asked(usize),
    /// Something new about an address that answers.
    Host {
        /// Its address.
        address: Ipv4Addr,
        /// Open ports, in ascending order.
        open: Vec<u16>,
    },
    /// The name of an address that answers.
    Name(Ipv4Addr, String),
}

/// Number of questions of a scan: one ping per address and one for every port.
pub fn questions(addresses: usize, ports: usize) -> usize {
    addresses * (ports + 1)
}

/// Longest time a scan of that many questions takes, without the names.
pub fn longest(questions: usize) -> Duration {
    let per_question = (PATIENCE / MAX_OPEN as u32).max(PACE);
    per_question * u32::try_from(questions).unwrap_or(u32::MAX) + PATIENCE
}

/// Whether the system lets this program ping. Without it a scan finds only
/// addresses that answer on one of the ports.
pub fn can_ping() -> bool {
    icmp::allowed()
}

/// Ask every address for every port until all have answered, `on_news` returns
/// `false` or the future is dropped.
pub async fn scan(addresses: &[Ipv4Addr], ports: &[u16], on_news: impl FnMut(News) -> bool) {
    let connect = |addr: SocketAddr| async move { TcpStream::connect(addr).await.map(drop) };
    let ping = |ip: Ipv4Addr| async move {
        icmp::ping(ip.into(), icmp::Packet::default(), PATIENCE)
            .await
            .is_ok()
    };
    scan_with(addresses, ports, connect, ping, name_of, on_news).await;
}

enum Answer {
    /// The address answers.
    Alive,
    Open(u16),
    Nothing,
}

async fn scan_with<C, P, N>(
    addresses: &[Ipv4Addr],
    ports: &[u16],
    connect: impl Fn(SocketAddr) -> C,
    ping: impl Fn(Ipv4Addr) -> P,
    name: impl Fn(Ipv4Addr) -> N,
    mut on_news: impl FnMut(News) -> bool,
) where
    C: Future<Output = IoResult<()>> + Send + 'static,
    P: Future<Output = bool> + Send + 'static,
    N: Future<Output = Option<String>> + Send + 'static,
{
    let mut waiting = VecDeque::with_capacity(questions(addresses.len(), ports.len()));
    for port in std::iter::once(None).chain(ports.iter().copied().map(Some)) {
        waiting.extend(addresses.iter().map(|ip| (*ip, port)));
    }
    let mut running = JoinSet::new();
    let mut names = JoinSet::new();
    let mut nameless = Vec::new();
    let mut found: BTreeMap<Ipv4Addr, Vec<u16>> = BTreeMap::new();
    let mut asked = 0;
    let mut next = Instant::now();
    let mut end = None;
    loop {
        while names.len() < MAX_NAMES {
            let Some(ip) = nameless.pop() else { break };
            let name = name(ip);
            names.spawn(async move { (ip, name.await) });
        }
        let more = !waiting.is_empty();
        if !more && running.is_empty() {
            if names.is_empty() {
                return;
            }
            end.get_or_insert_with(|| Instant::now() + NAME_PATIENCE);
        }
        tokio::select! {
            Some(done) = running.join_next(), if !running.is_empty() => {
                asked += 1;
                if !on_news(News::Asked(asked)) {
                    return;
                }
                let Ok((ip, answer)) = done else { continue };
                let port = match answer {
                    Answer::Nothing => continue,
                    Answer::Alive => None,
                    Answer::Open(port) => Some(port),
                };
                let first = !found.contains_key(&ip);
                let open = found.entry(ip).or_default();
                open.extend(port);
                open.sort_unstable();
                if first {
                    nameless.push(ip);
                }
                if (first || port.is_some())
                    && !on_news(News::Host { address: ip, open: open.clone() })
                {
                    return;
                }
            }
            Some(done) = names.join_next(), if !names.is_empty() => {
                if let Ok((ip, Some(name))) = done {
                    if !on_news(News::Name(ip, name)) {
                        return;
                    }
                }
            }
            () = sleep_until(next), if more && running.len() < MAX_OPEN => {
                next = Instant::now() + PACE;
                let Some((ip, port)) = waiting.pop_front() else { continue };
                if let Some(port) = port {
                    let attempt = connect(SocketAddr::from((ip, port)));
                    running.spawn(async move {
                        let answer = match timeout(PATIENCE, attempt).await {
                            Ok(Ok(())) => Answer::Open(port),
                            Ok(Err(err)) if err.kind() == ErrorKind::ConnectionRefused => Answer::Alive,
                            _ => Answer::Nothing,
                        };
                        (ip, answer)
                    });
                } else {
                    let reply = ping(ip);
                    running.spawn(async move {
                        let alive = matches!(timeout(PATIENCE, reply).await, Ok(true));
                        (ip, if alive { Answer::Alive } else { Answer::Nothing })
                    });
                }
            }
            () = sleep_until(end.unwrap_or(next)), if end.is_some() => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Error;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;
    use tokio::time::sleep;

    const NEVER: Duration = Duration::from_secs(3600);

    fn ip(last: u8) -> Ipv4Addr {
        Ipv4Addr::new(192, 0, 2, last)
    }

    /// .1 has SSH and a web page, .2 refuses everything, .3 only answers a
    /// ping, the others are silent.
    async fn connect(to: SocketAddr) -> IoResult<()> {
        match (to.ip().to_string().as_str(), to.port()) {
            ("192.0.2.1", 22 | 443) => Ok(()),
            ("192.0.2.2", _) => {
                sleep(Duration::from_millis(2000)).await;
                Err(Error::from(ErrorKind::ConnectionRefused))
            }
            ("192.0.2.4", _) => Err(Error::from(ErrorKind::HostUnreachable)),
            _ => {
                sleep(NEVER).await;
                Ok(())
            }
        }
    }

    async fn ping(to: Ipv4Addr) -> bool {
        to == ip(3)
    }

    async fn name(of: Ipv4Addr) -> Option<String> {
        if of == ip(2) {
            sleep(NEVER).await;
        }
        (of == ip(1)).then(|| "srv1.example".to_owned())
    }

    #[tokio::test]
    async fn the_right_to_ping_agrees_with_a_real_ping() {
        let answer = icmp::answers_ping(Ipv4Addr::LOCALHOST.into()).await;
        assert_eq!(can_ping(), answer);
    }

    #[tokio::test(start_paused = true)]
    async fn finds_what_answers_in_any_way() {
        let addresses: Vec<_> = (1..=254).map(ip).collect();
        let ports = [443, 22, 3389];
        let (mut found, mut names, mut asked) = (BTreeMap::new(), Vec::new(), 0);
        let start = Instant::now();
        scan_with(&addresses, &ports, connect, ping, name, |news| {
            match news {
                News::Asked(n) => {
                    assert_eq!(n, asked + 1);
                    asked = n;
                }
                News::Host { address, open } => {
                    found.insert(address, open);
                }
                News::Name(ip, name) => names.push((ip, name)),
            }
            true
        })
        .await;
        assert_eq!(asked, questions(254, 3));
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            [(ip(1), vec![22, 443]), (ip(2), vec![]), (ip(3), vec![])]
        );
        assert_eq!(names, [(ip(1), "srv1.example".to_owned())]);
        // A name server that does not answer holds the end up only for a while.
        assert!(start.elapsed() <= longest(asked) + NAME_PATIENCE + PACE);
    }

    #[tokio::test(start_paused = true)]
    async fn few_questions_are_open_and_they_leave_one_by_one() {
        let (open, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let addresses: Vec<_> = (1..=254).map(ip).collect();
        let slow = {
            let (open, most) = (open.clone(), most.clone());
            move |_| {
                let open = open.clone();
                most.fetch_max(open.fetch_add(1, Ordering::Relaxed) + 1, Ordering::Relaxed);
                async move {
                    sleep(Duration::from_millis(2400)).await;
                    open.fetch_sub(1, Ordering::Relaxed);
                    Ok(())
                }
            }
        };
        let start = Instant::now();
        scan_with(
            &addresses,
            &[22, 80],
            slow,
            ping,
            |_| async { None },
            |_| true,
        )
        .await;
        assert_eq!(most.load(Ordering::Relaxed), MAX_OPEN);
        assert!(start.elapsed() >= PACE * 762);
        assert!(start.elapsed() <= longest(questions(254, 2)) + PACE);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_asked_once_nobody_listens() {
        let count = Arc::new(AtomicUsize::new(0));
        let counting = {
            let count = count.clone();
            move |_| {
                count.fetch_add(1, Ordering::Relaxed);
                async { Ok(()) }
            }
        };
        let addresses: Vec<_> = (1..=20).map(ip).collect();
        scan_with(&addresses, &[22], counting, ping, name, |_| false).await;
        assert_eq!(count.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn a_real_port_is_found() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let mut last = Vec::new();
        scan(&[Ipv4Addr::LOCALHOST], &[port], |news| {
            if let News::Host { open, .. } = news {
                last = open;
            }
            true
        })
        .await;
        assert_eq!(last, [port]);
    }
}
