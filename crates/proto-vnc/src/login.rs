//! The password check of a VNC server, answered here instead of in `vnc-rs`.
//!
//! `vnc-rs` wants the password as a plain `String` and wipes neither that nor
//! the key it makes of it. So it gets an empty one, and this stream puts the
//! right answer in place of the one it sends: the server's question is 16
//! bytes, the answer too (RFC 6143, 7.2.2). Everything else passes unchanged.

use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{ready, Context, Poll};

use des::cipher::{BlockCipherEncrypt as _, KeyInit as _};
use des::Des;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use zeroize::Zeroizing;

const LEN: usize = 16;

/// Holds the password from the moment the server asks for it until the answer
/// is made.
#[derive(Clone, Default)]
pub(crate) struct Asked(Arc<Mutex<Option<Zeroizing<String>>>>);

impl Asked {
    /// The server wants a password; its question is the next thing to be read.
    pub(crate) fn answer_with(&self, password: Zeroizing<String>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(password);
    }

    fn take(&self) -> Option<Zeroizing<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

enum Step {
    /// Not asked for a password (yet).
    Pass,
    Question {
        password: Zeroizing<String>,
        bytes: [u8; LEN],
        read: usize,
    },
    Answer {
        bytes: [u8; LEN],
        written: usize,
    },
    Done,
}

pub(crate) struct LoginStream<S> {
    inner: S,
    asked: Asked,
    step: Step,
}

impl<S> LoginStream<S> {
    pub(crate) fn new(inner: S, asked: Asked) -> Self {
        Self {
            inner,
            asked,
            step: Step::Pass,
        }
    }
}

/// VNC uses the first eight bytes of the password, each with its bits reversed.
fn answer(password: &str, question: &[u8; LEN]) -> [u8; LEN] {
    let mut key = Zeroizing::new([0u8; 8]);
    for (to, from) in key.iter_mut().zip(password.bytes()) {
        *to = from.reverse_bits();
    }
    let des = Des::new((&*key).into());
    let mut out = *question;
    for block in out.chunks_mut(8) {
        des.encrypt_block(block.try_into().expect("two blocks of eight"));
    }
    out
}

impl<S: AsyncRead + Unpin> AsyncRead for LoginStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if matches!(this.step, Step::Pass) {
            if let Some(password) = this.asked.take() {
                this.step = Step::Question {
                    password,
                    bytes: [0; LEN],
                    read: 0,
                };
            }
        }
        let before = buf.filled().len();
        ready!(Pin::new(&mut this.inner).poll_read(cx, buf))?;
        if let Step::Question {
            password,
            bytes,
            read,
        } = &mut this.step
        {
            let new = &buf.filled()[before..];
            let n = new.len().min(LEN - *read);
            bytes[*read..*read + n].copy_from_slice(&new[..n]);
            *read += n;
            if *read == LEN {
                this.step = Step::Answer {
                    bytes: answer(password, bytes),
                    written: 0,
                };
            }
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for LoginStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let Step::Answer { bytes, written } = &mut this.step else {
            return Pin::new(&mut this.inner).poll_write(cx, buf);
        };
        let end = LEN.min(*written + buf.len());
        let n = ready!(Pin::new(&mut this.inner).poll_write(cx, &bytes[*written..end]))?;
        *written += n;
        if *written == LEN {
            this.step = Step::Done;
        }
        Poll::Ready(Ok(n))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, DuplexStream};
    use vnc::{PixelFormat, VncConnector, VncEncoding};

    use super::*;

    const QUESTION: [u8; LEN] = *b"\x00\xff0123456789abcd";

    /// A server that asks for a password, sends its question in pieces and
    /// refuses; returns the answer.
    async fn server(mut end: DuplexStream) -> [u8; LEN] {
        end.write_all(b"RFB 003.008\n").await.unwrap();
        let mut version = [0; 12];
        end.read_exact(&mut version).await.unwrap();
        end.write_all(&[1, 2]).await.unwrap();
        assert_eq!(end.read_u8().await.unwrap(), 2);
        for piece in QUESTION.chunks(5) {
            end.write_all(piece).await.unwrap();
            tokio::task::yield_now().await;
        }
        let mut answer = [0; LEN];
        end.read_exact(&mut answer).await.unwrap();
        end.write_all(&[0, 0, 0, 1, 0, 0, 0, 2, b'n', b'o'])
            .await
            .unwrap();
        answer
    }

    async fn login<S>(stream: S, password: impl FnOnce() -> String + Send + Sync + 'static)
    where
        S: AsyncRead + AsyncWrite + Unpin + Send + Sync + 'static,
    {
        let refused = VncConnector::new(stream)
            .set_auth_method(async move { Ok(password()) })
            .add_encoding(VncEncoding::Raw)
            .set_pixel_format(PixelFormat::rgba())
            .build()
            .unwrap()
            .try_start()
            .await;
        assert!(refused.is_err());
    }

    #[tokio::test]
    async fn the_answer_is_the_one_the_library_would_give() {
        for password in ["", "a", "geheim-1", "longer than eight", "şifreğü"] {
            // Small pipes: the answer goes out in pieces too.
            let (near, far) = tokio::io::duplex(7);
            let (_, expected) = tokio::join!(login(near, || password.to_owned()), server(far));

            let (near, far) = tokio::io::duplex(7);
            let asked = Asked::default();
            let stream = LoginStream::new(near, asked.clone());
            let give = move || {
                asked.answer_with(Zeroizing::new(password.to_owned()));
                String::new()
            };
            let (_, ours) = tokio::join!(login(stream, give), server(far));
            assert_eq!(ours, expected, "{password:?}");
        }
    }
}
