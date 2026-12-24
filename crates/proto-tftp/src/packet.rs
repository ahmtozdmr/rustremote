//! Packets of TFTP and its options (RFC 1350, 2347, 2348, 2349, 7440).

const RRQ: u16 = 1;
const WRQ: u16 = 2;
const DATA: u16 = 3;
const ACK: u16 = 4;
const ERROR: u16 = 5;
const OACK: u16 = 6;

/// Error codes of RFC 1350 and 2347.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Code {
    Undefined = 0,
    NotFound = 1,
    Denied = 2,
    Illegal = 4,
}

/// What a client sends to the port of the server.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Request {
    Read {
        file: String,
        octet: bool,
        /// Option names in lower case, in the order they came.
        options: Vec<(String, String)>,
    },
    Write {
        file: String,
    },
}

/// Text up to the next zero byte, and what is behind it.
fn text(bytes: &[u8]) -> Option<(String, &[u8])> {
    let end = bytes.iter().position(|b| *b == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    Some((text.to_owned(), &bytes[end + 1..]))
}

fn op(packet: &[u8]) -> Option<(u16, &[u8])> {
    let (op, rest) = packet.split_first_chunk::<2>()?;
    Some((u16::from_be_bytes(*op), rest))
}

pub(crate) fn request(packet: &[u8]) -> Option<Request> {
    let (op, rest) = op(packet)?;
    if op != RRQ && op != WRQ {
        return None;
    }
    let (file, rest) = text(rest)?;
    let (mode, mut rest) = text(rest)?;
    if op == WRQ {
        return Some(Request::Write { file });
    }
    let mut options = Vec::new();
    // Some clients fill the packet up with zeros or garbage after the options.
    while let Some((name, after)) = text(rest) {
        let Some((value, after)) = text(after) else {
            break;
        };
        if !name.is_empty() {
            options.push((name.to_ascii_lowercase(), value));
        }
        rest = after;
    }
    Some(Request::Read {
        file,
        octet: mode.eq_ignore_ascii_case("octet"),
        options,
    })
}

/// What a client sends during a transfer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Ack(u16),
    /// The client gives up, for example because its flash is full.
    Error(String),
}

pub(crate) fn reply(packet: &[u8]) -> Option<Reply> {
    let (op, rest) = op(packet)?;
    let (number, rest) = rest.split_first_chunk::<2>()?;
    match op {
        ACK => Some(Reply::Ack(u16::from_be_bytes(*number))),
        ERROR => {
            let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
            // Shown to the person: one short line without control characters.
            let message: String = String::from_utf8_lossy(&rest[..end])
                .chars()
                .filter(|c| !c.is_control())
                .take(200)
                .collect();
            Some(Reply::Error(message))
        }
        _ => None,
    }
}

pub(crate) fn data(block: u16, bytes: &[u8]) -> Vec<u8> {
    let mut packet = Vec::with_capacity(4 + bytes.len());
    packet.extend(DATA.to_be_bytes());
    packet.extend(block.to_be_bytes());
    packet.extend(bytes);
    packet
}

pub(crate) fn error(code: Code, message: &str) -> Vec<u8> {
    let mut packet = Vec::with_capacity(5 + message.len());
    packet.extend(ERROR.to_be_bytes());
    packet.extend((code as u16).to_be_bytes());
    packet.extend(message.as_bytes());
    packet.push(0);
    packet
}

pub(crate) fn oack(options: &[(&'static str, u64)]) -> Vec<u8> {
    let mut packet = OACK.to_be_bytes().to_vec();
    for (name, value) in options {
        packet.extend(name.as_bytes());
        packet.push(0);
        packet.extend(value.to_string().as_bytes());
        packet.push(0);
    }
    packet
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_read_with_their_options() {
        let read = request(b"\0\x01sw.bin\0OCTET\0BlkSize\x001400\0tsize\x000\0\0\0").unwrap();
        assert_eq!(
            read,
            Request::Read {
                file: "sw.bin".into(),
                octet: true,
                options: vec![
                    ("blksize".into(), "1400".into()),
                    ("tsize".into(), "0".into())
                ],
            }
        );
        let Some(Request::Read { octet, .. }) = request(b"\0\x01a\0netascii\0") else {
            panic!("no read request");
        };
        assert!(!octet);
        assert_eq!(
            request(b"\0\x02run.cfg\0octet\0"),
            Some(Request::Write {
                file: "run.cfg".into()
            })
        );
    }

    #[test]
    fn broken_packets_are_no_requests() {
        for packet in [
            &b""[..],
            b"\0",
            b"\0\x01",
            b"\0\x01file",
            b"\0\x01file\0octet",
            b"\0\x01\xff\xfe\0octet\0",
            b"\0\x04\0\x01",
            b"\x01\0file\0octet\0",
        ] {
            assert_eq!(request(packet), None, "{packet:?}");
        }
    }

    #[test]
    fn replies_of_a_client() {
        assert_eq!(reply(b"\0\x04\x01\x02"), Some(Reply::Ack(0x0102)));
        assert_eq!(
            reply(b"\0\x05\0\x03disk\x1b[2J full\0"),
            Some(Reply::Error("disk[2J full".into()))
        );
        assert_eq!(reply(b"\0\x04\x01"), None);
        assert_eq!(reply(b"\0\x03\0\x01data"), None);
    }
}
