//! Plain text of a terminal: what a person would read after the output ended.

/// Longest line kept; the rest of it is dropped.
const MAX_LINE: usize = 16 * 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum State {
    #[default]
    Normal,
    Esc,
    /// Charset selection and the like: one more character follows.
    EscIntermediate,
    Csi,
    /// OSC / DCS / SOS / PM / APC string, ended by BEL or ESC `\`.
    Str,
    StrEsc,
}

/// Lines of text built from raw output. Unlike [`crate::AnsiStripper`] it moves
/// inside the current line like a terminal, because network devices wipe their
/// `--More--` that way, and it shows the unfinished line at any time.
#[derive(Debug, Default)]
pub struct Screen {
    lines: Vec<String>,
    line: Vec<char>,
    cursor: usize,
    state: State,
    csi: String,
    /// Beginning of a UTF-8 character that is not complete yet.
    partial: Vec<u8>,
    /// Line ends seen, dropped lines included.
    ends: usize,
    stored: usize,
    limit: usize,
    truncated: bool,
}

impl Screen {
    /// Keep at most about `limit` bytes of text.
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    /// Add raw output.
    pub fn feed(&mut self, input: &[u8]) {
        self.partial.extend_from_slice(input);
        let bytes = std::mem::take(&mut self.partial);
        let mut rest = bytes.as_slice();
        loop {
            match std::str::from_utf8(rest) {
                Ok(text) => {
                    text.chars().for_each(|c| self.put(c));
                    return;
                }
                Err(err) => {
                    let (good, bad) = rest.split_at(err.valid_up_to());
                    String::from_utf8_lossy(good)
                        .chars()
                        .for_each(|c| self.put(c));
                    let Some(len) = err.error_len() else {
                        self.partial = bad.to_vec();
                        return;
                    };
                    self.put(char::REPLACEMENT_CHARACTER);
                    rest = &bad[len..];
                }
            }
        }
    }

    fn put(&mut self, c: char) {
        match self.state {
            State::Normal => self.normal(c),
            State::Esc => {
                self.state = match c {
                    '[' => {
                        self.csi.clear();
                        State::Csi
                    }
                    ']' | 'P' | 'X' | '^' | '_' => State::Str,
                    ' '..='/' => State::EscIntermediate,
                    _ => State::Normal,
                }
            }
            State::EscIntermediate => self.state = State::Normal,
            State::Csi => {
                if ('@'..='~').contains(&c) {
                    self.state = State::Normal;
                    self.control(c);
                } else if self.csi.len() < 32 {
                    self.csi.push(c);
                }
            }
            State::Str => match c {
                '\u{7}' => self.state = State::Normal,
                '\u{1b}' => self.state = State::StrEsc,
                _ => {}
            },
            State::StrEsc => {
                self.state = if c == '\\' { State::Normal } else { State::Str };
            }
        }
    }

    /// Movements inside the line; everything else only paints.
    fn control(&mut self, end: char) {
        let count = self.csi.parse::<usize>().unwrap_or(0);
        match end {
            'D' => self.cursor = self.cursor.saturating_sub(count.max(1)),
            'C' => self.cursor = (self.cursor + count.max(1)).min(self.line.len()),
            'G' => self.cursor = count.saturating_sub(1).min(self.line.len()),
            'K' if count == 0 => self.line.truncate(self.cursor),
            'K' if count == 2 => {
                self.line.clear();
                self.cursor = 0;
            }
            _ => {}
        }
    }

    fn normal(&mut self, c: char) {
        match c {
            '\u{1b}' => self.state = State::Esc,
            '\n' => {
                let line = self.current();
                self.line.clear();
                self.cursor = 0;
                self.ends += 1;
                if self.stored + line.len() >= self.limit {
                    self.truncated = true;
                } else if !self.truncated {
                    self.stored += line.len() + 1;
                    self.lines.push(line);
                }
            }
            '\r' => self.cursor = 0,
            '\u{8}' => self.cursor = self.cursor.saturating_sub(1),
            '\t' => self.write('\t'),
            c if c.is_control() => {}
            c => self.write(c),
        }
    }

    fn write(&mut self, c: char) {
        if let Some(cell) = self.line.get_mut(self.cursor) {
            *cell = c;
        } else if self.line.len() < MAX_LINE {
            self.line.push(c);
        } else {
            self.truncated = true;
            return;
        }
        self.cursor += 1;
    }

    /// The unfinished line, without spaces at its end.
    pub fn current(&self) -> String {
        let text: String = self.line.iter().collect();
        text.trim_end().to_owned()
    }

    /// Finished lines that were kept.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Line ends seen so far, also those of lines that were not kept.
    pub fn ends(&self) -> usize {
        self.ends
    }

    /// Something was left out because there was too much.
    pub fn truncated(&self) -> bool {
        self.truncated
    }
}

#[cfg(test)]
mod tests {
    use super::Screen;

    fn read(input: &[u8]) -> Vec<String> {
        let mut screen = Screen::new(1_000);
        // Byte by byte: nothing may depend on how the output was cut.
        input.iter().for_each(|b| screen.feed(&[*b]));
        let mut lines = screen.lines().to_vec();
        lines.push(screen.current());
        lines
    }

    #[test]
    fn wiped_pager_lines_leave_nothing_behind() {
        for wiped in [
            "one\r\n--More--\r        \rtwo\r\n#",
            "one\r\n --More-- \u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}          \u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}two\r\n#",
            "one\r\n  ---- More ----\u{1b}[16D                \u{1b}[16Dtwo\r\n#",
            "one\r\n---(more)---\r\u{1b}[Ktwo\r\n#",
        ] {
            assert_eq!(read(wiped.as_bytes()), ["one", "two", "#"], "{wiped:?}");
        }
    }

    #[test]
    fn colours_titles_and_unicode() {
        let raw = "\u{1b}]0;root@a\u{7}\u{1b}[1;32mşğı\u{1b}[0m €\r\n\u{1b}(Bok";
        assert_eq!(read(raw.as_bytes()), ["şğı €", "ok"]);
        assert_eq!(read(b"a\xffb"), ["a\u{fffd}b"]);
    }

    #[test]
    fn too_much_output_is_cut_but_still_followed() {
        let mut screen = Screen::new(20);
        for _ in 0..100 {
            screen.feed(b"0123456789\n");
        }
        screen.feed(b"sw1#");
        assert!(screen.truncated());
        assert_eq!((screen.lines().len(), screen.ends()), (1, 100));
        assert_eq!(screen.current(), "sw1#");
    }
}
