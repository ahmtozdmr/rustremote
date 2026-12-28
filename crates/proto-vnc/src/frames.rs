//! Finds the clipboard messages in what a VNC server sends.
//!
//! A message says how long it is only in its own way (RFC 6143, 7.6 and 7.7),
//! so every one has to be followed. Only the lengths are read here, and only
//! for the encodings this client asks for; pictures are decoded by `vnc-rs`.

use zeroize::Zeroizing;

/// Longest clipboard message that is kept; longer ones are skipped.
pub(crate) const MAX_CUT: usize = 4 * 1024 * 1024;

/// A clipboard message of the server.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Cut {
    /// Text without a named character set, Latin-1 by the standard.
    Plain(Zeroizing<Vec<u8>>),
    /// A message of the extended clipboard: flags and data.
    Extended(Zeroizing<Vec<u8>>),
    /// Longer than [`MAX_CUT`].
    TooLong,
}

/// What the next header is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    Message,
    Update,
    Rect,
    ZrleLength,
    TightControl,
    TightFilter,
    TightPalette,
    TightLength,
    CutLength,
    /// Something this client did not ask for: from here on nothing is looked at.
    Lost,
}

impl Next {
    fn header_len(self) -> usize {
        match self {
            Self::Rect => 12,
            Self::CutLength => 7,
            Self::ZrleLength => 4,
            Self::Update => 3,
            _ => 1,
        }
    }
}

pub(crate) struct Frames {
    next: Next,
    /// The header that is being read, as far as it has arrived.
    head: Vec<u8>,
    want: usize,
    /// Bytes to go before the next header, and whether they are passed on.
    skip: usize,
    pass: bool,
    /// Rectangles left in the update.
    rects: u16,
    width: usize,
    height: usize,
    cut: Option<(bool, usize, Zeroizing<Vec<u8>>)>,
    /// A picture update has begun: the server has read what it was sent first.
    pub(crate) update_seen: bool,
}

impl Frames {
    pub(crate) fn new() -> Self {
        Self {
            next: Next::Message,
            head: Vec::with_capacity(12),
            want: 1,
            skip: 0,
            pass: true,
            rects: 0,
            width: 0,
            height: 0,
            cut: None,
            update_seen: false,
        }
    }

    /// Follow `data`: everything but clipboard messages goes to `rest`.
    pub(crate) fn feed(&mut self, mut data: &[u8], rest: &mut Vec<u8>, cuts: &mut Vec<Cut>) {
        while !data.is_empty() {
            if self.next == Next::Lost {
                rest.extend_from_slice(data);
                return;
            }
            if let Some((extended, len, mut body)) = self.cut.take() {
                let (now, later) = data.split_at(data.len().min(len - body.len()));
                body.extend_from_slice(now);
                data = later;
                if body.len() < len {
                    self.cut = Some((extended, len, body));
                } else {
                    cuts.push(if extended {
                        Cut::Extended(body)
                    } else {
                        Cut::Plain(body)
                    });
                }
                continue;
            }
            if self.skip > 0 {
                let (now, later) = data.split_at(data.len().min(self.skip));
                if self.pass {
                    rest.extend_from_slice(now);
                }
                self.skip -= now.len();
                data = later;
                continue;
            }
            self.head.push(data[0]);
            data = &data[1..];
            if self.head.len() == self.want {
                let head = std::mem::take(&mut self.head);
                self.header(head, rest, cuts);
            }
        }
    }

    fn header(&mut self, mut head: Vec<u8>, rest: &mut Vec<u8>, cuts: &mut Vec<Cut>) {
        let be32 =
            |at: usize| u32::from_be_bytes([head[at], head[at + 1], head[at + 2], head[at + 3]]);
        let be16 = |at: usize| u16::from_be_bytes([head[at], head[at + 1]]);
        self.pass = true;
        let next = match self.next {
            Next::Message => match head[0] {
                0 => Next::Update,
                2 => Next::Message,
                3 => {
                    // Held back: `vnc-rs` must not see it.
                    self.expect(Next::CutLength);
                    return;
                }
                _ => Next::Lost,
            },
            Next::Update => {
                self.update_seen = true;
                self.rects = be16(1);
                self.next_rect()
            }
            Next::Rect => {
                self.width = be16(4).into();
                self.height = be16(6).into();
                self.rects -= 1;
                match be32(8) {
                    0 => {
                        self.skip = self.width * self.height * 4;
                        self.next_rect()
                    }
                    1 => {
                        self.skip = 4;
                        self.next_rect()
                    }
                    7 => Next::TightControl,
                    16 => Next::ZrleLength,
                    _ => Next::Lost,
                }
            }
            Next::ZrleLength => {
                self.skip = be32(0) as usize;
                self.next_rect()
            }
            Next::TightControl => match head[0] >> 4 {
                8 => {
                    self.skip = 3;
                    self.next_rect()
                }
                9 => Next::TightLength,
                10.. => Next::Lost,
                kind if kind & 4 != 0 => Next::TightFilter,
                _ => self.tight_data(0, self.width * self.height * 3),
            },
            Next::TightFilter => match head[0] {
                0 | 2 => self.tight_data(0, self.width * self.height * 3),
                1 => Next::TightPalette,
                _ => Next::Lost,
            },
            Next::TightPalette => {
                let colors = usize::from(head[0]) + 1;
                let row = if colors <= 2 {
                    self.width.div_ceil(8)
                } else {
                    self.width
                };
                self.tight_data(colors * 3, row * self.height)
            }
            Next::TightLength => {
                if head.len() < 3 && head[head.len() - 1] & 0x80 != 0 {
                    self.want = head.len() + 1;
                    self.head = std::mem::take(&mut head);
                    return;
                }
                self.skip = head.iter().enumerate().fold(0, |len, (i, byte)| {
                    let bits = if i < 2 { byte & 0x7f } else { *byte };
                    len | usize::from(bits) << (7 * i)
                });
                self.next_rect()
            }
            Next::CutLength => {
                let len = be32(3) as i32;
                let bytes = len.unsigned_abs() as usize;
                if bytes > MAX_CUT {
                    self.skip = bytes;
                    self.pass = false;
                    cuts.push(Cut::TooLong);
                } else if bytes > 0 {
                    let body = Zeroizing::new(Vec::with_capacity(bytes));
                    self.cut = Some((len < 0, bytes, body));
                }
                self.expect(Next::Message);
                return;
            }
            Next::Lost => Next::Lost,
        };
        rest.extend_from_slice(&head);
        self.expect(next);
    }

    fn expect(&mut self, next: Next) {
        self.next = next;
        self.want = next.header_len();
    }

    fn next_rect(&self) -> Next {
        if self.rects == 0 {
            Next::Message
        } else {
            Next::Rect
        }
    }

    /// Less than twelve bytes are sent as they are, more with their packed length.
    fn tight_data(&mut self, before: usize, bytes: usize) -> Next {
        self.skip = before;
        if bytes < 12 {
            self.skip += bytes;
            self.next_rect()
        } else {
            Next::TightLength
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn rect(w: u16, h: u16, encoding: u32) -> Vec<u8> {
        let mut out = vec![0, 1, 0, 2];
        out.extend(w.to_be_bytes());
        out.extend(h.to_be_bytes());
        out.extend(encoding.to_be_bytes());
        out
    }

    pub(crate) fn cut(len: i32, body: &[u8]) -> Vec<u8> {
        let mut out = vec![3, 0, 0, 0];
        out.extend(len.to_be_bytes());
        out.extend(body);
        out
    }

    /// One update with every kind of rectangle. The data is made of threes, which
    /// would be taken for a clipboard message as soon as a length was wrong.
    fn picture() -> Vec<u8> {
        let mut rects: Vec<Vec<u8>> = Vec::new();
        let mut add = |w, h, encoding, data: &[&[u8]]| {
            rects.push([rect(w, h, encoding), data.concat()].concat());
        };
        add(3, 2, 0, &[&[3; 24]]);
        add(9, 9, 1, &[&[3; 4]]);
        add(64, 64, 16, &[&[0, 0, 1, 0], &[3; 256]]);
        add(50, 50, 7, &[&[0x80], &[3; 3]]); // one colour
        add(50, 50, 7, &[&[0x90, 0x05], &[3; 5]]); // JPEG
        add(50, 50, 7, &[&[0x00, 0x83, 0x02], &[3; 259]]); // two byte length
        add(50, 50, 7, &[&[0x10, 0x83, 0x80, 0x01], &[3; 16387]]); // three bytes
        add(1, 3, 7, &[&[0x00], &[3; 9]]); // too short to be packed
        add(50, 50, 7, &[&[0x40, 0, 0x03], &[3; 3]]); // named copy filter
        add(50, 50, 7, &[&[0x60, 2, 0x03], &[3; 3]]); // gradient
        add(9, 5, 7, &[&[0x50, 1, 1], &[3; 6], &[3; 10]]); // two colours, short
        add(9, 6, 7, &[&[0x50, 1, 1], &[3; 6], &[0x07], &[3; 7]]); // packed
        add(4, 3, 7, &[&[0x50, 1, 3], &[3; 12], &[0x02], &[3; 2]]); // four colours
        let mut out = vec![0, 0];
        out.extend((rects.len() as u16).to_be_bytes());
        out.extend(rects.concat());
        out
    }

    fn run(stream: &[u8], piece: usize) -> (Vec<u8>, Vec<Cut>, Frames) {
        let (mut rest, mut cuts, mut frames) = (Vec::new(), Vec::new(), Frames::new());
        for part in stream.chunks(piece) {
            frames.feed(part, &mut rest, &mut cuts);
        }
        (rest, cuts, frames)
    }

    #[test]
    fn clipboard_messages_are_taken_out_and_pictures_stay_whole() {
        let stream = [
            vec![2],
            cut(3, b"abc"),
            picture(),
            cut(-6, &[1, 0, 0, 1, 9, 9]),
            cut(0, b""),
            picture(),
            vec![2],
            cut(1, b"z"),
            vec![0, 0, 0, 0],
        ]
        .concat();
        let expected = [vec![2], picture(), picture(), vec![2], vec![0, 0, 0, 0]].concat();
        for piece in [1, 2, 3, 7, 1000, stream.len()] {
            let (rest, cuts, frames) = run(&stream, piece);
            assert!(rest == expected, "pieces of {piece}");
            assert_eq!(
                cuts,
                [
                    Cut::Plain(Zeroizing::new(b"abc".to_vec())),
                    Cut::Extended(Zeroizing::new(vec![1, 0, 0, 1, 9, 9])),
                    Cut::Plain(Zeroizing::new(b"z".to_vec())),
                ]
            );
            assert!(frames.update_seen);
        }
    }

    #[test]
    fn a_text_that_is_too_long_is_skipped() {
        for len in [MAX_CUT as i32 + 1, -(MAX_CUT as i32) - 1] {
            let stream = [cut(len, &vec![3; MAX_CUT + 1]), vec![2], cut(1, b"a")].concat();
            let (rest, cuts, _) = run(&stream, 65535);
            assert_eq!(rest, [2]);
            assert_eq!(
                cuts,
                [Cut::TooLong, Cut::Plain(Zeroizing::new(b"a".to_vec()))]
            );
        }
        // The most negative length must not overflow.
        assert_eq!(run(&cut(i32::MIN, &[3; 50]), 9).1, [Cut::TooLong]);
    }

    #[test]
    fn after_an_unknown_message_everything_is_passed_on() {
        let stream = [vec![150, 1, 2], cut(1, b"a")].concat();
        let (rest, cuts, _) = run(&stream, 2);
        assert_eq!(rest, stream);
        assert!(cuts.is_empty());
        let odd = [vec![0, 0, 0, 1], rect(5, 5, 5), cut(1, b"a")].concat();
        assert_eq!(run(&odd, 4).0, odd);
    }
}
