//! The clipboard shared with a VNC server.
//!
//! The clipboard of the standard is Latin-1 text (RFC 6143, 7.5.6 and 7.6.4):
//! `ğ`, `ş` and `ı` are not in it. Many servers know the extended clipboard
//! (pseudo-encoding `0xC0A1E5CE`), which is UTF-8 and sends a text only when the
//! other side asks for it. `vnc-rs` knows neither the extension nor Latin-1, so
//! [`ClipboardStream`] sits between it and the server: it takes the server's
//! clipboard messages out and puts ours in between two messages of `vnc-rs`.

use std::io::{self, Read as _, Write as _};
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{ready, Context, Poll, Waker};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::Notify;
use zeroize::Zeroizing;

use crate::frames::{Cut, Frames, MAX_CUT};

const EXTENDED_CLIPBOARD: u32 = 0xC0A1_E5CE;

const TEXT: u32 = 1;
const CAPS: u32 = 1 << 24;
const REQUEST: u32 = 1 << 25;
const PEEK: u32 = 1 << 26;
const NOTIFY: u32 = 1 << 27;
const PROVIDE: u32 = 1 << 28;

/// Longest text that is sent, in bytes. LibVNCServer ends the connection at 1 MiB.
const MAX_OFFER: usize = 1000 * 1000;

/// Clipboard messages that may wait for the server to read.
const MAX_WAITING: usize = 8;

type Text = Zeroizing<String>;
type Bytes = Zeroizing<Vec<u8>>;

/// What the session has to tell its owner.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClipboardNews {
    /// Text copied on the server, with `\n` at the end of a line.
    Text(Text),
    /// The server may not take UTF-8: it also or only got the text in Latin-1, with
    /// other characters replaced.
    Simplified,
    /// The text was not sent: it is too long.
    TooLong,
}

#[derive(Default)]
struct State {
    /// Actions of the server's extended clipboard; `None`: it has not named any.
    server: Option<u32>,
    /// The server has had its chance to name them.
    settled: bool,
    /// The text both sides have, as far as is known. Not sent once more.
    same: Option<Text>,
    /// The text copied on this computer that the server may ask for.
    ours: Option<Text>,
    /// Messages for the server.
    out: Vec<Bytes>,
    /// Wakes the stream when there is something in `out`.
    stream: Option<Waker>,
    /// Newest text of the server; an older one nobody took is of no use.
    received: Option<Text>,
    problem: Option<ClipboardNews>,
}

/// One end for the session, one for its stream.
#[derive(Clone, Default)]
pub(crate) struct Clipboard {
    state: Arc<Mutex<State>>,
    news: Arc<Notify>,
}

impl Clipboard {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Text copied on this computer. Goes out before any input sent after this.
    /// Nothing happens if the server has it, or had it first.
    pub(crate) fn offer(&self, text: &str) {
        let text = Zeroizing::new(unix_lines(text));
        let mut state = self.lock();
        if text.is_empty() {
            return;
        }
        if state.same.as_ref() == Some(&text) {
            // The person pastes it once more. Some servers drop what they get right
            // after the login (x11vnc), and only this kind would not ask for it.
            let asks = state.server.is_some_and(|actions| actions & NOTIFY != 0);
            if state.settled && !asks {
                self.announce(&mut state);
            }
            return;
        }
        // As it is sent: `\r\n` and a zero at the end.
        if text.len() + text.matches('\n').count() >= MAX_OFFER {
            state.problem = Some(ClipboardNews::TooLong);
            self.news.notify_one();
            return;
        }
        state.same = Some(text.clone());
        state.ours = Some(text);
        if state.settled {
            self.announce(&mut state);
        }
    }

    /// Wait for the next thing to report.
    pub(crate) async fn news(&self) -> ClipboardNews {
        loop {
            {
                let mut state = self.lock();
                if let Some(news) = state.problem.take() {
                    return news;
                }
                if let Some(text) = state.received.take() {
                    return ClipboardNews::Text(text);
                }
            }
            self.news.notified().await;
        }
    }

    /// Tell the server of our text, in the best way it understands.
    fn announce(&self, state: &mut State) {
        let Some(ours) = &state.ours else { return };
        let message = match state.server {
            Some(actions) if actions & NOTIFY != 0 => extended(NOTIFY | TEXT, &[]),
            server => {
                let (bytes, changed) = latin1(ours);
                let plain = cut_text(bytes.len() as u32, &bytes);
                // LibVNCServer 0.9.14 names the extension for programs that do
                // nothing with it, x11vnc for one. They need the plain text; the
                // others keep what comes last.
                let extended = server.is_some().then(|| provide(ours));
                if changed {
                    state.problem = Some(ClipboardNews::Simplified);
                    self.news.notify_one();
                }
                send(state, plain);
                let Some(extended) = extended else { return };
                extended
            }
        };
        send(state, message);
    }

    /// The first picture has come: whoever knows the extended clipboard has said so.
    fn settle(&self) {
        let mut state = self.lock();
        if !std::mem::replace(&mut state.settled, true) {
            self.announce(&mut state);
        }
    }

    fn receive(&self, cut: Cut) {
        let mut state = self.lock();
        match cut {
            Cut::Plain(bytes) => self.take_over(&mut state, decode(&bytes)),
            Cut::TooLong => {
                tracing::info!("vnc: a copied text of the server is too long and was left out");
                (state.same, state.ours) = (None, None);
            }
            Cut::Extended(bytes) => {
                let Some((flags, data)) = bytes.split_first_chunk() else {
                    return;
                };
                let flags = u32::from_be_bytes(*flags);
                if flags & CAPS != 0 {
                    if flags & TEXT == 0 {
                        return;
                    }
                    state.server = Some(flags);
                    // Size 0: the server announces its texts, we ask for them.
                    let ours = CAPS | REQUEST | PEEK | NOTIFY | PROVIDE | TEXT;
                    send(&mut state, extended(ours, &0u32.to_be_bytes()));
                    if state.settled {
                        self.announce(&mut state);
                    }
                } else if flags & REQUEST != 0 {
                    if let (true, Some(ours)) = (flags & TEXT != 0, &state.ours) {
                        let message = provide(ours);
                        send(&mut state, message);
                    }
                } else if flags & PEEK != 0 {
                    let has = if state.ours.is_some() { TEXT } else { 0 };
                    send(&mut state, extended(NOTIFY | has, &[]));
                } else if flags & NOTIFY != 0 {
                    // Something else was copied there: ours is no longer wanted.
                    (state.same, state.ours) = (None, None);
                    if flags & TEXT != 0 {
                        send(&mut state, extended(REQUEST | TEXT, &[]));
                    }
                } else if flags & PROVIDE != 0 && flags & TEXT != 0 {
                    match unpack(data) {
                        Some(text) => self.take_over(&mut state, text),
                        None => tracing::info!("vnc: a copied text of the server is unreadable"),
                    }
                }
            }
        }
    }

    fn take_over(&self, state: &mut State, text: Text) {
        // Some servers send back what they got, by then without its `ş`.
        let echo = |ours: &Text| decode(&latin1(ours).0) == text;
        if text.is_empty()
            || state.same.as_ref() == Some(&text)
            || state.ours.as_ref().is_some_and(echo)
        {
            return;
        }
        state.ours = None;
        state.same = Some(text.clone());
        state.received = Some(text);
        self.news.notify_one();
    }
}

fn send(state: &mut State, message: Bytes) {
    // A server that asks and asks but reads nothing gets no more answers.
    if state.out.len() < MAX_WAITING {
        state.out.push(message);
    }
    if let Some(stream) = state.stream.take() {
        stream.wake();
    }
}

fn cut_text(length: u32, body: &[u8]) -> Bytes {
    let mut out = Zeroizing::new(Vec::with_capacity(8 + body.len()));
    out.extend_from_slice(&[6, 0, 0, 0]);
    out.extend_from_slice(&length.to_be_bytes());
    out.extend_from_slice(body);
    out
}

/// A negative length marks a message of the extended clipboard.
fn extended(flags: u32, data: &[u8]) -> Bytes {
    let mut body = Zeroizing::new(Vec::with_capacity(4 + data.len()));
    body.extend_from_slice(&flags.to_be_bytes());
    body.extend_from_slice(data);
    cut_text((body.len() as u32).wrapping_neg(), &body)
}

/// The text itself: length, UTF-8 with `\r\n` and a zero at the end, packed.
fn provide(text: &str) -> Bytes {
    let text = Zeroizing::new(text.replace('\n', "\r\n"));
    let packed = Vec::with_capacity(text.len() + 64);
    let mut packer = flate2::write::ZlibEncoder::new(packed, flate2::Compression::default());
    let written = packer
        .write_all(&(text.len() as u32 + 1).to_be_bytes())
        .and_then(|()| packer.write_all(text.as_bytes()))
        .and_then(|()| packer.write_all(&[0]))
        // Not `finish`: LibVNCServer takes the end of the packed data for an error
        // and ends the connection.
        .and_then(|()| packer.flush());
    let packed = Zeroizing::new(std::mem::take(packer.get_mut()));
    debug_assert!(written.is_ok(), "writing to memory does not fail");
    extended(PROVIDE | TEXT, &packed)
}

fn unpack(data: &[u8]) -> Option<Text> {
    let mut unpacker = flate2::read::ZlibDecoder::new(data);
    let mut length = [0; 4];
    unpacker.read_exact(&mut length).ok()?;
    let length = u32::from_be_bytes(length) as usize;
    if length > MAX_CUT {
        return None;
    }
    let mut bytes = Zeroizing::new(vec![0; length]);
    // Servers do not end the packed data, so only what was named is read.
    unpacker.read_exact(&mut bytes).ok()?;
    Some(decode(&bytes))
}

/// UTF-8 if it is that (some servers send it although they should not),
/// otherwise Latin-1. A zero ends the text.
fn decode(bytes: &[u8]) -> Text {
    let bytes = bytes.split(|byte| *byte == 0).next().unwrap_or_default();
    let text = Zeroizing::new(match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    });
    Zeroizing::new(unix_lines(&text))
}

fn unix_lines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Latin-1 with the nearest letter for what it does not have, and whether there
/// was any.
fn latin1(text: &str) -> (Bytes, bool) {
    let mut out = Zeroizing::new(Vec::with_capacity(text.len()));
    let mut changed = false;
    for c in text.chars() {
        if let Ok(byte) = u8::try_from(u32::from(c)) {
            out.push(byte);
            continue;
        }
        changed = true;
        out.extend_from_slice(match c {
            'ğ' => b"g",
            'Ğ' => b"G",
            'ş' => b"s",
            'Ş' => b"S",
            'ı' => b"i",
            'İ' => b"I",
            '\u{2018}' | '\u{2019}' => b"'",
            '\u{201c}' | '\u{201d}' => b"\"",
            '\u{2010}'..='\u{2015}' => b"-",
            '\u{2026}' => b"...",
            '\u{20ac}' => b"EUR",
            _ => b"?",
        });
    }
    (out, changed)
}

/// `SetPixelFormat`, the first message after the login. What comes before is
/// shorter, and the server's side of the login has been read by then.
const SET_PIXEL_FORMAT: usize = 20;

/// The connection to the server as `vnc-rs` sees it. After the login `vnc-rs`
/// hands over every message in one piece, which makes room for others between them.
pub(crate) struct ClipboardStream<S> {
    inner: S,
    clipboard: Clipboard,
    /// `None` until the login is over.
    frames: Option<Frames>,
    /// Bytes for `vnc-rs` that it has not taken yet.
    ready: Vec<u8>,
    taken: usize,
    /// Whole messages on their way to the server.
    out: Bytes,
    written: usize,
    buffer: Box<[u8]>,
}

impl<S> ClipboardStream<S> {
    pub(crate) fn new(inner: S, clipboard: Clipboard) -> Self {
        Self {
            inner,
            clipboard,
            frames: None,
            ready: Vec::new(),
            taken: 0,
            out: Bytes::default(),
            written: 0,
            buffer: vec![0; 64 * 1024].into(),
        }
    }
}

impl<S: AsyncWrite + Unpin> ClipboardStream<S> {
    /// Write what is on its way. Only then may more be added to it.
    fn poll_out(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.written < self.out.len() {
            let n = ready!(Pin::new(&mut self.inner).poll_write(cx, &self.out[self.written..]))?;
            if n == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.written += n;
        }
        self.out = Bytes::default();
        self.written = 0;
        Poll::Ready(Ok(()))
    }

    /// The clipboard's messages, then `message`.
    fn queue(&mut self, waiting: &[Bytes], message: &[u8]) {
        let len = waiting.iter().map(|m| m.len()).sum::<usize>() + message.len();
        let mut out = Zeroizing::new(Vec::with_capacity(len));
        for message in waiting {
            out.extend_from_slice(message);
        }
        out.extend_from_slice(message);
        self.out = out;
    }
}

/// `SetEncodings` with the extended clipboard as one more.
fn with_extended_clipboard(message: &[u8]) -> Vec<u8> {
    let count = u16::from_be_bytes([message[2], message[3]]) + 1;
    let mut out = message.to_vec();
    out[2..4].copy_from_slice(&count.to_be_bytes());
    out.extend_from_slice(&EXTENDED_CLIPBOARD.to_be_bytes());
    out
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncRead for ClipboardStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.frames.is_none() {
            return Pin::new(&mut this.inner).poll_read(cx, buf);
        }
        loop {
            // Whoever waits here also sends what the clipboard has to say.
            while this.poll_out(cx)?.is_ready() {
                let waiting = {
                    let mut state = this.clipboard.lock();
                    state.stream = Some(cx.waker().clone());
                    std::mem::take(&mut state.out)
                };
                if waiting.is_empty() {
                    break;
                }
                this.queue(&waiting, &[]);
            }
            if this.taken < this.ready.len() {
                let n = buf.remaining().min(this.ready.len() - this.taken);
                buf.put_slice(&this.ready[this.taken..this.taken + n]);
                this.taken += n;
                return Poll::Ready(Ok(()));
            }
            this.ready.clear();
            this.taken = 0;
            let mut raw = ReadBuf::new(&mut this.buffer);
            ready!(Pin::new(&mut this.inner).poll_read(cx, &mut raw))?;
            let raw = raw.filled();
            if raw.is_empty() {
                return Poll::Ready(Ok(()));
            }
            let mut cuts = Vec::new();
            if let Some(frames) = &mut this.frames {
                frames.feed(raw, &mut this.ready, &mut cuts);
                for cut in cuts {
                    this.clipboard.receive(cut);
                }
                if frames.update_seen {
                    this.clipboard.settle();
                }
            }
        }
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> AsyncWrite for ClipboardStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        if this.frames.is_none() {
            if buf.len() != SET_PIXEL_FORMAT {
                return Pin::new(&mut this.inner).poll_write(cx, buf);
            }
            this.frames = Some(Frames::new());
        }
        ready!(this.poll_out(cx))?;
        let waiting = std::mem::take(&mut this.clipboard.lock().out);
        if buf.first() == Some(&2) && buf.len() >= 4 {
            this.queue(&waiting, &with_extended_clipboard(buf));
        } else {
            this.queue(&waiting, buf);
        }
        // What does not go out now goes with the next read or write.
        let _ = this.poll_out(cx)?;
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_out(cx))?;
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_out(cx))?;
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
    use tokio::time::timeout;
    use vnc::{ClientKeyEvent, PixelFormat, VncClient, VncConnector, VncEncoding, X11Event};

    use super::*;

    const TURKISH: &str = "ğüşıöç ĞÜŞİÖÇ\nikinci satır €";
    const SERVER_CAPS: u32 = CAPS | REQUEST | PEEK | NOTIFY | PROVIDE | TEXT;

    struct Server(DuplexStream);

    impl Server {
        /// Log in, read the settings; returns the encodings that were asked for.
        async fn start(&mut self) -> Vec<u32> {
            let end = &mut self.0;
            end.write_all(b"RFB 003.008\n").await.unwrap();
            end.read_exact(&mut [0; 12]).await.unwrap();
            end.write_all(&[1, 1]).await.unwrap();
            end.read_exact(&mut [0; 1]).await.unwrap();
            end.write_all(&[0; 4]).await.unwrap();
            end.read_exact(&mut [0; 1]).await.unwrap();
            let format: Vec<u8> = PixelFormat::rgba().into();
            let init = [&[0, 2, 0, 1][..], &format, &[0, 0, 0, 1, b'n']].concat();
            end.write_all(&init).await.unwrap();
            end.read_exact(&mut [0; 20]).await.unwrap();
            let mut head = [0; 4];
            end.read_exact(&mut head).await.unwrap();
            let mut encodings = Vec::new();
            for _ in 0..u16::from_be_bytes([head[2], head[3]]) {
                encodings.push(end.read_u32().await.unwrap());
            }
            encodings
        }

        async fn cut(&mut self, message: Bytes) {
            // The same layout in both directions, only the type differs.
            let mut message = message.to_vec();
            message[0] = 3;
            self.0.write_all(&message).await.unwrap();
        }

        async fn picture(&mut self) {
            let rect = [0, 0, 0, 1, 0, 0, 0, 0, 0, 2, 0, 1, 0, 0, 0, 0];
            self.0.write_all(&rect).await.unwrap();
            self.0.write_all(&[3; 8]).await.unwrap();
        }

        /// Next message that is not a request for a picture: type and content.
        async fn next(&mut self) -> (u8, Vec<u8>) {
            timeout(Duration::from_secs(5), async {
                loop {
                    let kind = self.0.read_u8().await.unwrap();
                    let mut head = vec![0; if kind == 3 { 9 } else { 7 }];
                    self.0.read_exact(&mut head).await.unwrap();
                    if kind == 6 {
                        let len = i32::from_be_bytes(head[3..7].try_into().unwrap());
                        let mut body = vec![0; len.unsigned_abs() as usize];
                        self.0.read_exact(&mut body).await.unwrap();
                        return (if len < 0 { 60 } else { 6 }, body);
                    }
                    if kind != 3 {
                        return (kind, head);
                    }
                }
            })
            .await
            .expect("a message")
        }

        async fn next_flags(&mut self) -> (u32, Vec<u8>) {
            let (kind, body) = self.next().await;
            assert_eq!(kind, 60);
            let (flags, data) = body.split_first_chunk().unwrap();
            (u32::from_be_bytes(*flags), data.to_vec())
        }
    }

    /// Small pipes: every message goes through in pieces.
    async fn connect() -> (VncClient, Clipboard, Server) {
        let (near, far) = tokio::io::duplex(11);
        let clipboard = Clipboard::default();
        let mut server = Server(far);
        let client = VncConnector::new(ClipboardStream::new(near, clipboard.clone()))
            .set_auth_method(async { Ok(String::new()) })
            .add_encoding(VncEncoding::Raw)
            .set_pixel_format(PixelFormat::rgba())
            .build()
            .unwrap()
            .try_start();
        let (client, encodings) = tokio::join!(client, server.start());
        assert_eq!(encodings, [0, EXTENDED_CLIPBOARD]);
        (client.unwrap().finish().unwrap(), clipboard, server)
    }

    async fn news(clipboard: &Clipboard) -> ClipboardNews {
        timeout(Duration::from_secs(5), clipboard.news())
            .await
            .expect("news")
    }

    fn text(text: &str) -> ClipboardNews {
        ClipboardNews::Text(Zeroizing::new(text.to_owned()))
    }

    fn key() -> X11Event {
        X11Event::KeyEvent(ClientKeyEvent::from((0x76, true)))
    }

    async fn picture_arrives(client: &VncClient) {
        timeout(Duration::from_secs(5), async {
            loop {
                if let vnc::VncEvent::RawImage(_, data) = client.recv_event().await.unwrap() {
                    assert_eq!(data, [3; 8]);
                    return;
                }
            }
        })
        .await
        .expect("a picture");
    }

    #[tokio::test]
    async fn turkish_text_goes_both_ways_with_the_extended_clipboard() {
        let (client, clipboard, mut server) = connect().await;
        // Copied before the server has said what it knows: waits for that.
        clipboard.offer(TURKISH);
        server.cut(extended(SERVER_CAPS, &0u32.to_be_bytes())).await;
        assert_eq!(server.next_flags().await.0, SERVER_CAPS);
        server.picture().await;
        assert_eq!(server.next_flags().await, (NOTIFY | TEXT, vec![]));
        picture_arrives(&client).await;

        server.cut(extended(REQUEST | TEXT, &[])).await;
        let (flags, data) = server.next_flags().await;
        assert_eq!(flags, PROVIDE | TEXT);
        assert_eq!(unpack(&data).unwrap().as_str(), TURKISH);

        let copied = "sunucuda kopyalandı: ışık\nşğ";
        server.cut(extended(NOTIFY | TEXT, &[])).await;
        assert_eq!(server.next_flags().await, (REQUEST | TEXT, vec![]));
        server.cut(provide(copied)).await;
        assert_eq!(news(&clipboard).await, text(copied));

        // The local clipboard has it now; it must not go back.
        clipboard.offer("sunucuda kopyalandı: ışık\r\nşğ");
        client.input(key()).await.unwrap();
        assert_eq!(server.next().await.0, 4);
        // Our old text is no longer there to be asked for.
        server.cut(extended(PEEK, &[])).await;
        assert_eq!(server.next_flags().await, (NOTIFY, vec![]));
        server.picture().await;
        picture_arrives(&client).await;
    }

    #[tokio::test]
    async fn a_text_goes_out_before_the_key_that_pastes_it() {
        let (client, clipboard, mut server) = connect().await;
        server.picture().await;
        picture_arrives(&client).await;
        for n in 0..20 {
            clipboard.offer(&format!("text {n}"));
            client.input(key()).await.unwrap();
            assert_eq!(server.next().await, (6, format!("text {n}").into_bytes()));
            assert_eq!(server.next().await.0, 4);
        }
    }

    #[tokio::test]
    async fn an_old_server_gets_latin_1_and_the_person_a_notice() {
        let (client, clipboard, mut server) = connect().await;
        server.picture().await;
        picture_arrives(&client).await;
        clipboard.offer("çöü\r\n");
        assert_eq!(server.next().await, (6, b"\xe7\xf6\xfc\n".to_vec()));
        clipboard.offer("ağ şifresi: ışık");
        assert_eq!(server.next().await, (6, b"ag sifresi: isik".to_vec()));
        assert_eq!(news(&clipboard).await, ClipboardNews::Simplified);

        // Pasted: sent again, in case the server dropped it.
        clipboard.offer("ağ şifresi: ışık");
        assert_eq!(server.next().await, (6, b"ag sifresi: isik".to_vec()));
        assert_eq!(news(&clipboard).await, ClipboardNews::Simplified);

        // Sent back by the server: the text here keeps its letters.
        server.cut(cut_text(16, b"ag sifresi: isik")).await;
        server.cut(cut_text(3, b"\xe7\xf6\xfc")).await;
        assert_eq!(news(&clipboard).await, text("çöü"));
        server.cut(cut_text(4, "şı".as_bytes())).await;
        assert_eq!(news(&clipboard).await, text("şı"));
    }

    #[tokio::test]
    async fn a_server_that_cannot_be_notified_gets_the_text_in_both_ways() {
        let (_client, clipboard, mut server) = connect().await;
        let caps = extended(CAPS | REQUEST | PEEK | PROVIDE | TEXT, &[0, 0x10, 0, 0]);
        server.cut(caps).await;
        server.next_flags().await;
        server.picture().await;
        clipboard.offer("ışık");
        assert_eq!(server.next().await, (6, b"isik".to_vec()));
        let (flags, data) = server.next_flags().await;
        assert_eq!(flags, PROVIDE | TEXT);
        assert_eq!(unpack(&data).unwrap().as_str(), "ışık");
        assert_eq!(news(&clipboard).await, ClipboardNews::Simplified);
    }

    /// LibVNCServer reads first the length, then the text, and takes the end of the
    /// packed data for an error.
    #[test]
    fn packed_text_has_no_end_mark() {
        let packed = provide("abc");
        let mut unpacker = flate2::Decompress::new(true);
        let mut out = [0; 8];
        let mut read = 0;
        for to in [4, 8] {
            let (from, done) = (unpacker.total_in() as usize, read);
            let status = unpacker
                .decompress(
                    &packed[12 + from..],
                    &mut out[done..to],
                    flate2::FlushDecompress::None,
                )
                .unwrap();
            assert_eq!(status, flate2::Status::Ok);
            read = unpacker.total_out() as usize;
            assert_eq!(read, to);
        }
        assert_eq!(&out, b"\0\0\0\x04abc\0");
    }

    #[test]
    fn broken_or_huge_data_is_refused() {
        let packed = provide("abc");
        let data = &packed[12..];
        assert_eq!(unpack(data).unwrap().as_str(), "abc");
        // Ended, as some servers send it; ours is not.
        let mut packer =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        packer.write_all(b"\0\0\0\x04abc\0").unwrap();
        assert_eq!(unpack(&packer.finish().unwrap()).unwrap().as_str(), "abc");
        assert_eq!(unpack(&data[..6]), None);
        assert_eq!(unpack(b"nonsense"), None);
        let mut packer =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        packer.write_all(&u32::MAX.to_be_bytes()).unwrap();
        assert_eq!(unpack(&packer.finish().unwrap()), None);

        let clipboard = Clipboard::default();
        for body in [&[][..], &[1], &[0; 4], &[0x10, 0, 0, 1], &[0xff; 9]] {
            clipboard.receive(Cut::Extended(Zeroizing::new(body.to_vec())));
        }
        assert!(clipboard.lock().received.is_none());
    }

    #[test]
    fn a_server_that_only_asks_does_not_fill_the_memory() {
        let clipboard = Clipboard::default();
        clipboard.offer("abc");
        for _ in 0..1000 {
            let ask = (REQUEST | TEXT).to_be_bytes().to_vec();
            clipboard.receive(Cut::Extended(Zeroizing::new(ask)));
        }
        assert_eq!(clipboard.lock().out.len(), MAX_WAITING);
    }

    #[tokio::test]
    async fn a_text_that_is_too_long_is_reported() {
        let clipboard = Clipboard::default();
        clipboard.offer(&"\n".repeat(MAX_OFFER / 2));
        assert_eq!(news(&clipboard).await, ClipboardNews::TooLong);
        assert!(clipboard.lock().ours.is_none());
    }
}
