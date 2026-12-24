//! One file on its way to the device.

use std::collections::VecDeque;
use std::io::Read;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::{timeout_at, Instant};

use crate::packet::{self, Reply};

/// Block size without the option.
const BLOCK: usize = 512;
/// Larger blocks would be split into several packets on the way, and firewalls
/// often drop those. RFC 2348 lets the server answer with a smaller size.
const BLOCK_MAX: usize = 1428;
/// Blocks sent without waiting, at most.
const WINDOW_MAX: u64 = 16;
/// Wait for an answer before a block is sent again; doubles up to [`WAIT_MAX`].
const WAIT: Duration = Duration::from_secs(1);
const WAIT_MAX: Duration = Duration::from_secs(5);
/// A device that writes to its flash may be silent for a while; this many
/// attempts are about 40 seconds.
const ATTEMPTS: u32 = 10;

/// Why a file did not arrive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The device stopped answering.
    NoAnswer,
    /// The device gave up and said why.
    Refused(String),
    /// The server was stopped.
    Stopped,
    /// The file could not be read, or the network failed.
    Io(String),
}

impl From<std::io::Error> for Failure {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

/// How a file is sent, as agreed with the client.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Terms {
    block: usize,
    window: u64,
    wait: Option<Duration>,
    /// Options the client is told about; empty = none, the first block follows at once.
    accepted: Vec<(&'static str, u64)>,
}

impl Terms {
    pub(crate) fn new(options: &[(String, String)], size: u64) -> Self {
        let mut terms = Self {
            block: BLOCK,
            window: 1,
            wait: None,
            accepted: Vec::new(),
        };
        for (name, value) in options {
            // An option that makes no sense is left out of the answer, as if unknown.
            let Ok(value) = value.trim().parse::<u64>() else {
                continue;
            };
            let accepted = match (name.as_str(), value) {
                ("blksize", 8..=65464) => {
                    terms.block = usize::try_from(value).map_or(BLOCK_MAX, |v| v.min(BLOCK_MAX));
                    ("blksize", terms.block as u64)
                }
                ("windowsize", 1..=65535) => {
                    terms.window = value.min(WINDOW_MAX);
                    ("windowsize", terms.window)
                }
                ("timeout", 1..=255) => {
                    terms.wait = Some(Duration::from_secs(value));
                    ("timeout", value)
                }
                ("tsize", _) => ("tsize", size),
                _ => continue,
            };
            if !terms.accepted.iter().any(|(known, _)| *known == accepted.0) {
                terms.accepted.push(accepted);
            }
        }
        terms
    }
}

/// Fill a block; shorter only at the end of the file.
fn read_block(file: &mut impl Read, size: usize) -> std::io::Result<Vec<u8>> {
    let mut block = Vec::with_capacity(size);
    file.take(size as u64).read_to_end(&mut block)?;
    Ok(block)
}

/// Send `file` over a socket that is connected to the client.
///
/// `sent` hears how many bytes the client has confirmed.
pub(crate) async fn send(
    socket: &UdpSocket,
    mut file: impl Read,
    terms: &Terms,
    mut sent: impl FnMut(u64),
) -> Result<(), Failure> {
    let mut buf = [0u8; 1024];
    if !terms.accepted.is_empty() {
        let oack = packet::oack(&terms.accepted);
        exchange(socket, &[oack], 0, 0, terms.wait, &mut buf).await?;
    }
    // Block numbers have 16 bits and start again at 0 in a large file; here they go on.
    let mut acked: u64 = 0;
    let mut bytes: u64 = 0;
    let mut window: VecDeque<Vec<u8>> = VecDeque::new();
    let mut complete = false;
    loop {
        while !complete && (window.len() as u64) < terms.window {
            // A few blocks at most, from a local file.
            let data = read_block(&mut file, terms.block)?;
            complete = data.len() < terms.block;
            let number = acked + window.len() as u64 + 1;
            window.push_back(packet::data(number as u16, &data));
        }
        if window.is_empty() {
            return Ok(());
        }
        let packets = window.make_contiguous();
        let count = packets.len() as u64;
        let confirmed = exchange(socket, packets, acked, count, terms.wait, &mut buf).await?;
        for packet in window.drain(..confirmed as usize) {
            bytes += packet.len() as u64 - 4;
        }
        acked += confirmed;
        sent(bytes);
    }
}

/// Send packets until the client confirms some of them; returns how many.
/// With `count` 0 (answer to the options) the confirmation is block 0 itself.
async fn exchange(
    socket: &UdpSocket,
    packets: &[Vec<u8>],
    acked: u64,
    count: u64,
    wait: Option<Duration>,
    buf: &mut [u8],
) -> Result<u64, Failure> {
    let mut patience = wait.unwrap_or(WAIT);
    // A lost block in a window makes the client repeat its last confirmation.
    let mut may_repeat = count > 1;
    'send: for _ in 0..ATTEMPTS {
        for packet in packets {
            // A full send buffer or an error that passes: the client asks again by staying silent.
            let _ = socket.send(packet).await;
        }
        let deadline = Instant::now() + patience;
        loop {
            let packet = match timeout_at(deadline, socket.recv(buf)).await {
                Err(_) => break,
                Ok(Ok(n)) => &buf[..n],
                // Nobody listens at the other end any more.
                Ok(Err(err))
                    if matches!(
                        err.kind(),
                        std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::ConnectionReset
                    ) =>
                {
                    return Err(Failure::NoAnswer)
                }
                Ok(Err(err)) => return Err(err.into()),
            };
            match packet::reply(packet) {
                Some(Reply::Error(message)) => return Err(Failure::Refused(message)),
                Some(Reply::Ack(number)) => {
                    let ahead = u64::from(number.wrapping_sub(acked as u16));
                    if count == 0 && ahead == 0 {
                        return Ok(0);
                    }
                    if (1..=count).contains(&ahead) {
                        return Ok(ahead);
                    }
                    if ahead == 0 && may_repeat {
                        may_repeat = false;
                        continue 'send;
                    }
                    // An old confirmation. Answering it would double every packet from here on.
                }
                None => {}
            }
        }
        if wait.is_none() {
            patience = (patience * 2).min(WAIT_MAX);
        }
    }
    Err(Failure::NoAnswer)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(list: &[(&str, &str)]) -> Vec<(String, String)> {
        list.iter()
            .map(|(a, b)| ((*a).into(), (*b).into()))
            .collect()
    }

    #[test]
    fn options_are_answered_within_limits() {
        let terms = Terms::new(
            &options(&[
                ("tsize", "0"),
                ("blksize", "8192"),
                ("windowsize", "64"),
                ("timeout", "3"),
                ("multicast", "1"),
                ("blksize", "9"),
            ]),
            1234,
        );
        assert_eq!(
            terms.accepted,
            [
                ("tsize", 1234),
                ("blksize", 1428),
                ("windowsize", 16),
                ("timeout", 3)
            ]
        );
        let plain = Terms::new(&options(&[("blksize", "4"), ("timeout", "x")]), 1);
        assert!(plain.accepted.is_empty());
        assert_eq!((plain.block, plain.window), (BLOCK, 1));
    }

    #[test]
    fn old_confirmations_are_not_new_ones() {
        // The arithmetic across the 16 bit border, as used in `exchange`.
        let ahead = |number: u16, acked: u64| number.wrapping_sub(acked as u16);
        assert_eq!(ahead(0, 65535), 1);
        assert_eq!(ahead(65535, 65536), 65535);
        assert_eq!(ahead(2, 65534), 4);
    }
}
