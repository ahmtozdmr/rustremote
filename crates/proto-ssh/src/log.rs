//! Plain-text session logs: strip ANSI escape sequences from terminal output.

/// Line-buffered filter that removes ANSI/VT escape sequences (CSI, OSC,
/// DCS-style strings, charset selects) and most control characters, so a
/// terminal transcript can be written as readable plain text.
///
/// Carriage returns that are not part of `\r\n` start the line over (as a
/// terminal would redraw it) and backspace removes the previous character.
#[derive(Debug, Default)]
pub struct AnsiStripper {
    state: State,
    line: Vec<u8>,
    pending_cr: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Normal,
    Esc,
    EscIntermediate,
    Csi,
    /// OSC / DCS / SOS / PM / APC string, ended by BEL or ESC `\`.
    Str,
    StrEsc,
}

/// Longest line kept before it is written out anyway.
const MAX_LINE: usize = 64 * 1024;

impl AnsiStripper {
    /// Create an empty stripper.
    pub fn new() -> Self {
        Self::default()
    }

    /// The line that is not complete yet.
    pub fn line(&self) -> &[u8] {
        &self.line
    }

    /// Feed raw terminal output; returns the plain text of every completed line.
    pub fn feed(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        for &b in input {
            match self.state {
                State::Normal => self.normal(b, &mut out),
                State::Esc => {
                    self.state = match b {
                        b'[' => State::Csi,
                        b']' | b'P' | b'X' | b'^' | b'_' => State::Str,
                        0x20..=0x2f => State::EscIntermediate,
                        _ => State::Normal,
                    }
                }
                State::EscIntermediate => {
                    if (0x30..=0x7e).contains(&b) {
                        self.state = State::Normal;
                    }
                }
                State::Csi => {
                    if (0x40..=0x7e).contains(&b) {
                        self.state = State::Normal;
                    }
                }
                State::Str => match b {
                    0x07 => self.state = State::Normal,
                    0x1b => self.state = State::StrEsc,
                    _ => {}
                },
                State::StrEsc => {
                    self.state = if b == b'\\' {
                        State::Normal
                    } else {
                        State::Str
                    }
                }
            }
        }
        out
    }

    /// Text of the unfinished last line (call when the session ends).
    pub fn finish(&mut self) -> Vec<u8> {
        let mut out = std::mem::take(&mut self.line);
        if !out.is_empty() {
            out.push(b'\n');
        }
        out
    }

    fn normal(&mut self, b: u8, out: &mut Vec<u8>) {
        if self.pending_cr {
            self.pending_cr = false;
            if b != b'\n' && b != b'\r' {
                // A bare CR redraws the line from its start.
                self.line.clear();
            }
        }
        match b {
            0x1b => self.state = State::Esc,
            b'\n' => {
                out.append(&mut self.line);
                out.push(b'\n');
            }
            b'\r' => self.pending_cr = true,
            0x08 => self.backspace(),
            b'\t' => self.line.push(b),
            0x00..=0x1f | 0x7f => {}
            _ => {
                self.line.push(b);
                if self.line.len() >= MAX_LINE {
                    out.append(&mut self.line);
                    out.push(b'\n');
                }
            }
        }
    }

    /// Remove the last UTF-8 character of the current line.
    fn backspace(&mut self) {
        while let Some(b) = self.line.pop() {
            if b & 0xc0 != 0x80 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::AnsiStripper;

    fn strip(chunks: &[&[u8]]) -> String {
        let mut s = AnsiStripper::new();
        let mut out = Vec::new();
        for c in chunks {
            out.extend(s.feed(c));
        }
        out.extend(s.finish());
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn removes_colors_titles_and_cursor_moves() {
        let raw: &[u8] = b"\x1b]0;user@host: ~\x07\x1b[01;32muser@host\x1b[00m:~$ ls\r\n\x1b[0m\x1b[01;34mdir\x1b[0m  file.txt\r\n";
        assert_eq!(strip(&[raw]), "user@host:~$ ls\ndir  file.txt\n");
    }

    #[test]
    fn sequences_split_across_chunks() {
        assert_eq!(
            strip(&[b"a\x1b[3", b"1mb\x1b", b"]2;t\x1b", b"\\c\r", b"\n"]),
            "abc\n"
        );
    }

    #[test]
    fn carriage_return_and_backspace() {
        assert_eq!(strip(&[b"10%\r50%\r100%\r\n"]), "100%\n");
        assert_eq!(strip(&["lsx\x08 \x08\x08ş\x08t\r\n".as_bytes()]), "lt\n");
        assert_eq!(strip(&[b"\x1b(Bprompt$ "]), "prompt$ \n");
    }
}
