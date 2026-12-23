//! Rules for editing small remote text files: what may be opened, and how line
//! endings are detected and written back. No I/O.
//!
//! The text can hold passwords and API keys: it must never get into a log or an
//! error message, so the `Debug` output of [`RemoteText`] leaves it out.

use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::error::{ProtoSshError, Result};

/// Largest file the editor opens or writes.
pub const MAX_TEXT_FILE_BYTES: u64 = 2 * 1024 * 1024;

/// Line ending of a text file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineEnding {
    /// `\n`, Unix.
    Lf,
    /// `\r\n`, Windows.
    Crlf,
}

/// A remote text file opened for editing.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteText {
    /// The text with `\n` line endings, whatever the file uses.
    pub content: String,
    /// Size of the file in bytes.
    pub size: u64,
    /// The ending most lines have; `Lf` for a file with a single line.
    pub line_ending: LineEnding,
    /// The file uses more than one kind of line ending; saving makes them equal.
    pub mixed: bool,
    /// Identifies this content; see [`version`].
    pub version: String,
}

/// What the server has after a save.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedText {
    /// Size of the file in bytes.
    pub size: u64,
    /// Identifies the written content; see [`version`].
    pub version: String,
}

/// Fingerprint of a file's bytes, to notice that someone else changed it. The
/// time stamp would miss a change within the same second. Only comparable
/// within one run of the app, and no protection against forged content.
pub fn version(bytes: &[u8]) -> String {
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

impl fmt::Debug for RemoteText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteText")
            .field("size", &self.size)
            .field("line_ending", &self.line_ending)
            .field("mixed", &self.mixed)
            .finish_non_exhaustive()
    }
}

/// Refuse a file of `bytes` that is over the limit of the editor.
pub fn check_size(bytes: u64) -> Result<()> {
    if bytes > MAX_TEXT_FILE_BYTES {
        return Err(ProtoSshError::FileTooLarge);
    }
    Ok(())
}

/// Read the bytes of a file as text. Binary files and other encodings than
/// UTF-8 are refused: saving them as text would damage them.
pub fn decode(bytes: Vec<u8>) -> Result<RemoteText> {
    let size = bytes.len() as u64;
    let version = version(&bytes);
    if bytes.contains(&0) {
        return Err(ProtoSshError::BinaryFile);
    }
    // The error would carry the bytes along; drop it.
    let raw = String::from_utf8(bytes).map_err(|_| ProtoSshError::BinaryFile)?;
    let crlf = raw.matches("\r\n").count();
    let lf = raw.matches('\n').count() - crlf;
    let cr = raw.matches('\r').count() - crlf;
    Ok(RemoteText {
        size,
        line_ending: if crlf > lf {
            LineEnding::Crlf
        } else {
            LineEnding::Lf
        },
        mixed: cr > 0 || (crlf > 0 && lf > 0),
        content: to_lf(&raw),
        version,
    })
}

/// The bytes to write for `content`, with every line ending turned into `ending`.
pub fn encode(content: &str, ending: LineEnding) -> Result<Vec<u8>> {
    let text = to_lf(content);
    let text = match ending {
        LineEnding::Lf => text,
        LineEnding::Crlf => text.replace('\n', "\r\n"),
    };
    check_size(text.len() as u64)?;
    Ok(text.into_bytes())
}

/// Turn `\r\n` and a lone `\r` into `\n`.
fn to_lf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::{check_size, decode, encode, LineEnding, MAX_TEXT_FILE_BYTES};
    use crate::error::ProtoSshError;

    #[test]
    fn detects_the_line_ending_of_a_file() {
        for (raw, ending, mixed, content) in [
            ("a\nb\n", LineEnding::Lf, false, "a\nb\n"),
            ("a\r\nb\r\n", LineEnding::Crlf, false, "a\nb\n"),
            ("one line", LineEnding::Lf, false, "one line"),
            ("", LineEnding::Lf, false, ""),
            ("a\r\nb\r\nc\n", LineEnding::Crlf, true, "a\nb\nc\n"),
            ("a\r\nb\nc\n", LineEnding::Lf, true, "a\nb\nc\n"),
            ("a\rb\n", LineEnding::Lf, true, "a\nb\n"),
        ] {
            let text = decode(raw.as_bytes().to_vec()).unwrap();
            assert_eq!(text.line_ending, ending, "{raw:?}");
            assert_eq!(text.mixed, mixed, "{raw:?}");
            assert_eq!(text.content, content, "{raw:?}");
            assert_eq!(text.size, raw.len() as u64, "{raw:?}");
        }
    }

    #[test]
    fn writes_the_chosen_line_ending() {
        for raw in ["a\nb\n", "a\r\nb\r\n", "a\r\nb\n", "a\rb\r"] {
            assert_eq!(encode(raw, LineEnding::Lf).unwrap(), b"a\nb\n", "{raw:?}");
            assert_eq!(
                encode(raw, LineEnding::Crlf).unwrap(),
                b"a\r\nb\r\n",
                "{raw:?}"
            );
        }
    }

    #[test]
    fn an_unchanged_file_is_written_back_byte_for_byte() {
        for raw in ["şifre=1\r\n\r\nson", "\u{feff}[a]\nb=ğ\n", "\n\n", "x"] {
            let text = decode(raw.as_bytes().to_vec()).unwrap();
            assert_eq!(
                encode(&text.content, text.line_ending).unwrap(),
                raw.as_bytes()
            );
        }
    }

    #[test]
    fn refuses_binary_files_and_other_encodings() {
        let late_nul = [vec![b'a'; 100_000], vec![0]].concat();
        for raw in [
            b"\x7fELF\x02\x01\x00".to_vec(),
            late_nul,
            b"caf\xe9\n".to_vec(),
            "a\n".encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ] {
            assert!(matches!(decode(raw), Err(ProtoSshError::BinaryFile)));
        }
    }

    #[test]
    fn refuses_files_over_the_limit() {
        assert!(check_size(MAX_TEXT_FILE_BYTES).is_ok());
        assert!(matches!(
            check_size(MAX_TEXT_FILE_BYTES + 1),
            Err(ProtoSshError::FileTooLarge)
        ));
        // CRLF makes this one too large, although the text itself fits.
        let lines = "\n".repeat(MAX_TEXT_FILE_BYTES as usize);
        assert!(encode(&lines, LineEnding::Lf).is_ok());
        assert!(matches!(
            encode(&lines, LineEnding::Crlf),
            Err(ProtoSshError::FileTooLarge)
        ));
    }

    #[test]
    fn debug_output_hides_the_content() {
        let text = decode(b"password=hunter2\n".to_vec()).unwrap();
        assert!(!format!("{text:?}").contains("hunter2"));
    }
}
