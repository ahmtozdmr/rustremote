//! What an embedded session sends, in two lines: clipboard contents wait while
//! anything else goes. A server asks for up to 8 MiB of a file at once, and mouse
//! and keyboard would otherwise stand still until all of it is through.

use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tokio::io::{AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{mpsc, Notify};
use tokio::task::JoinHandle;
use tokio::time::Duration;

/// Clipboard bytes written before the other line is looked at again.
const PIECE: usize = 16 * 1024;
/// With this much of the clipboard waiting, no more of it is prepared.
const MAX_BULK: usize = 8 * 1024 * 1024;
/// Frames of the other line that may wait; then the session waits too.
const MAX_URGENT: usize = 256;
/// Time for the last frames when the session ends.
const FINISH: Duration = Duration::from_secs(2);

/// Hands frames to the task that writes them.
pub(crate) struct Outbound {
    urgent: mpsc::Sender<Vec<u8>>,
    bulk: mpsc::UnboundedSender<Vec<u8>>,
    /// Clipboard bytes that are not written yet.
    waiting: Arc<AtomicUsize>,
    written: Arc<Notify>,
    /// MCS id of the clipboard channel: its messages come in parts that must stay
    /// in order and together, so every one of them goes in the slow line.
    clipboard: Option<u16>,
    writer: JoinHandle<io::Result<()>>,
}

impl Outbound {
    pub(crate) fn new<W>(stream: W, clipboard: Option<u16>) -> Self
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (urgent, urgent_rx) = mpsc::channel(MAX_URGENT);
        let (bulk, bulk_rx) = mpsc::unbounded_channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let written = Arc::new(Notify::new());
        let writer = tokio::spawn(write(
            stream,
            urgent_rx,
            bulk_rx,
            Arc::clone(&waiting),
            Arc::clone(&written),
        ));
        Self {
            urgent,
            bulk,
            waiting,
            written,
            clipboard,
            writer,
        }
    }

    /// Queue `frame`, one or more whole PDUs. An error means the connection is gone.
    pub(crate) async fn send(&mut self, frame: Vec<u8>) -> io::Result<()> {
        let (mut fast, mut slow) = (Vec::new(), Vec::new());
        if self.clipboard.is_none() || !is_slow_path(&frame) {
            fast = frame;
        } else {
            let mut rest = frame.as_slice();
            while !rest.is_empty() {
                let (pdu, next) = rest.split_at(pdu_len(rest));
                let line = if channel_of(pdu) == self.clipboard {
                    &mut slow
                } else {
                    &mut fast
                };
                line.extend_from_slice(pdu);
                rest = next;
            }
        }
        if !slow.is_empty() {
            self.waiting.fetch_add(slow.len(), Ordering::AcqRel);
            if self.bulk.send(slow).is_err() {
                return Err(self.failure().await);
            }
        }
        if !fast.is_empty() && self.urgent.send(fast).await.is_err() {
            return Err(self.failure().await);
        }
        Ok(())
    }

    /// Whether clipboard contents are still on their way out.
    pub(crate) fn is_busy(&self) -> bool {
        self.waiting.load(Ordering::Acquire) > 0
    }

    /// Whether so much of the clipboard waits that no more should be added.
    pub(crate) fn is_full(&self) -> bool {
        self.waiting.load(Ordering::Acquire) >= MAX_BULK
    }

    /// Resolves after some of the clipboard was written.
    pub(crate) async fn written(&self) {
        self.written.notified().await;
    }

    /// Why the writer stopped.
    async fn failure(&mut self) -> io::Error {
        match (&mut self.writer).await {
            Ok(Err(err)) => err,
            _ => io::ErrorKind::BrokenPipe.into(),
        }
    }

    /// Write what is urgent and stop. Clipboard contents are dropped.
    pub(crate) async fn finish(self) {
        let Self { urgent, writer, .. } = self;
        let stop = writer.abort_handle();
        drop(urgent);
        if tokio::time::timeout(FINISH, writer).await.is_err() {
            stop.abort();
        }
    }
}

async fn write<W: AsyncWrite + Unpin>(
    mut stream: W,
    mut urgent: mpsc::Receiver<Vec<u8>>,
    mut bulk: mpsc::UnboundedReceiver<Vec<u8>>,
    waiting: Arc<AtomicUsize>,
    written: Arc<Notify>,
) -> io::Result<()> {
    let mut current: (Vec<u8>, usize) = (Vec::new(), 0);
    loop {
        let (frame, at) = &mut current;
        let next = tokio::select! {
            biased;
            next = urgent.recv() => match next {
                Some(next) => next,
                None => return Ok(()),
            },
            () = std::future::ready(()), if *at < frame.len() => {
                let end = *at + piece_len(&frame[*at..]);
                stream.write_all(&frame[*at..end]).await?;
                stream.flush().await?;
                waiting.fetch_sub(end - *at, Ordering::AcqRel);
                written.notify_one();
                *at = end;
                continue;
            }
            Some(next) = bulk.recv(), if *at >= frame.len() => {
                current = (next, 0);
                continue;
            }
        };
        stream.write_all(&next).await?;
        stream.flush().await?;
    }
}

/// TPKT, not a fast-path PDU (mouse and keyboard).
fn is_slow_path(frame: &[u8]) -> bool {
    frame.first() == Some(&3)
}

/// Length of the first PDU of `frame`; all of it when that cannot be told.
fn pdu_len(frame: &[u8]) -> usize {
    match frame {
        [3, _, high, low, ..] => match u16::from_be_bytes([*high, *low]) {
            0 => frame.len(),
            len => usize::from(len).min(frame.len()),
        },
        _ => frame.len(),
    }
}

/// Whole PDUs of about [`PIECE`] bytes.
fn piece_len(frame: &[u8]) -> usize {
    let mut len = 0;
    while len < frame.len() && len < PIECE {
        len += pdu_len(&frame[len..]);
    }
    len
}

/// MCS channel of a PDU: TPKT (4), X.224 data (3), then SendDataRequest with the
/// sender (2) and the channel (2).
fn channel_of(pdu: &[u8]) -> Option<u16> {
    match pdu {
        [3, _, _, _, 2, 0xF0, 0x80, 0x64, _, _, high, low, ..] => {
            Some(u16::from_be_bytes([*high, *low]))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{channel_of, piece_len, Outbound, PIECE};
    use tokio::io::AsyncReadExt as _;

    const CLIPBOARD: u16 = 1005;

    /// A PDU of `len` bytes on `channel`, filled with `mark`.
    fn pdu(channel: u16, len: u16, mark: u8) -> Vec<u8> {
        let mut pdu = vec![3, 0];
        pdu.extend(len.to_be_bytes());
        pdu.extend([2, 0xF0, 0x80, 0x64, 0, 6]);
        pdu.extend(channel.to_be_bytes());
        pdu.resize(usize::from(len), mark);
        pdu
    }

    #[test]
    fn pieces_end_where_a_pdu_ends() {
        let frame = pdu(CLIPBOARD, 1600, 1).repeat(100);
        let len = piece_len(&frame);
        assert!((PIECE..PIECE + 1600).contains(&len));
        assert_eq!(len % 1600, 0);
        assert_eq!(piece_len(&pdu(CLIPBOARD, 40, 1)), 40);
        // Nothing that cannot be read may stop the writer.
        assert_eq!(piece_len(&[3, 0, 0, 0, 9]), 5);
        assert_eq!(piece_len(&[7, 7]), 2);
        assert_eq!(channel_of(&frame), Some(CLIPBOARD));
        assert_eq!(channel_of(&[0x10, 7, 0]), None);
    }

    #[tokio::test]
    async fn a_mouse_move_overtakes_a_file_but_the_clipboard_stays_in_order() {
        let (ours, mut theirs) = tokio::io::duplex(1024);
        let mut out = Outbound::new(ours, Some(CLIPBOARD));
        let file = pdu(CLIPBOARD, 1600, b'f').repeat(200);
        out.send(file.clone()).await.unwrap();
        let mut got = vec![0; 1600];
        theirs.read_exact(&mut got).await.unwrap();
        assert!(out.is_busy() && !out.is_full());

        // An answer of the clipboard with one of another channel behind it.
        let list = pdu(CLIPBOARD, 20, b'l');
        let sound = pdu(1006, 30, b's');
        out.send([list.clone(), sound.clone()].concat())
            .await
            .unwrap();
        let mouse = vec![0x04, 7, 1, 2, 3, 4, 5];
        out.send(mouse.clone()).await.unwrap();
        let total = file.len() + list.len() + sound.len() + mouse.len();
        got.resize(total, 0);
        theirs.read_exact(&mut got[1600..]).await.unwrap();

        let find = |what: &[u8]| got.windows(what.len()).position(|w| w == what).unwrap();
        assert!(find(&sound) <= 2 * PIECE, "at {}", find(&sound));
        assert_eq!(find(&mouse), find(&sound) + sound.len());
        let rest: Vec<u8> = [&got[..find(&sound)], &got[find(&mouse) + mouse.len()..]].concat();
        assert_eq!(rest, [file, list].concat());
        assert!(!out.is_busy());
    }

    #[tokio::test]
    async fn the_last_frame_goes_out_without_the_rest_of_a_file() {
        let (ours, mut theirs) = tokio::io::duplex(1024);
        let mut out = Outbound::new(ours, Some(CLIPBOARD));
        out.send(pdu(CLIPBOARD, 1600, b'f').repeat(6000))
            .await
            .unwrap();
        assert!(out.is_full());
        out.send(pdu(1003, 20, b'q')).await.unwrap();
        let read = tokio::spawn(async move {
            let mut got = Vec::new();
            theirs.read_to_end(&mut got).await.unwrap();
            got
        });
        out.finish().await;
        let got = read.await.unwrap();
        assert!(got.len() < 3 * PIECE && got.ends_with(&pdu(1003, 20, b'q')));
    }

    #[tokio::test]
    async fn a_lost_connection_is_reported() {
        let (ours, theirs) = tokio::io::duplex(64);
        drop(theirs);
        let mut out = Outbound::new(ours, None);
        let mut failed = None;
        for _ in 0..10 {
            if let Err(err) = out.send(vec![1; 10]).await {
                failed = Some(err);
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(failed.unwrap().kind(), std::io::ErrorKind::BrokenPipe);
    }
}
