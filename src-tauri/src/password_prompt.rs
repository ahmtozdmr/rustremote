//! Sending the stored password to a prompt in a terminal (`sudo`, `enable`,
//! `su`): only when the last line asks for one, and without it coming back
//! into the terminal or the session log.

use std::time::{Duration, Instant};

use rustremote_proto_ssh::AnsiStripper;
use zeroize::Zeroizing;

/// How long the password is kept out of the output after it was sent.
const MASK_FOR: Duration = Duration::from_secs(10);
/// What is shown instead of it. The same for every length.
const MASK: &[u8] = b"********";
/// A longer line is no prompt.
const MAX_PROMPT: usize = 200;
/// Words of a password prompt in the languages servers are found in.
const WORDS: [&str; 12] = [
    "password",
    "passwd",
    "passphrase",
    "passcode",
    "parola",
    "şifre",
    "sifre",
    "passwort",
    "kennwort",
    "mot de passe",
    "contraseña",
    "senha",
];

/// Whether `line` asks for a password.
fn asks_for_password(line: &str) -> bool {
    let line = line.trim_end();
    if line.len() > MAX_PROMPT || !line.ends_with([':', '：']) {
        return false;
    }
    let line = line.to_lowercase();
    WORDS.iter().any(|word| line.contains(word))
}

/// The password that was just sent.
struct Sent {
    password: Zeroizing<Vec<u8>>,
    until: Instant,
    /// End of the output so far that could be the start of the password.
    held: Vec<u8>,
}

/// Follows the output of one terminal.
#[derive(Default)]
pub struct PromptWatch {
    line: AnsiStripper,
    sent: Option<Sent>,
}

impl PromptWatch {
    /// Whether the terminal waits for a password.
    pub fn waits(&self) -> bool {
        asks_for_password(&String::from_utf8_lossy(self.line.line()))
    }

    /// The password goes to the prompt now.
    pub fn sent(&mut self, password: &str, now: Instant) {
        // The prompt is answered: a second click must not type into the shell.
        self.line = AnsiStripper::new();
        self.sent = Some(Sent {
            password: Zeroizing::new(password.as_bytes().to_vec()),
            until: now + MASK_FOR,
            held: Vec::new(),
        });
    }

    /// Whether output is kept back; [`Self::flush`] must follow soon.
    pub fn holds(&self) -> bool {
        self.sent.as_ref().is_some_and(|sent| !sent.held.is_empty())
    }

    /// Output that was kept back and turned out not to go on.
    pub fn flush(&mut self) -> Vec<u8> {
        let held = self
            .sent
            .as_mut()
            .map(|sent| std::mem::take(&mut sent.held));
        held.unwrap_or_default()
    }

    /// New output; returns what may be shown and logged now.
    pub fn output(&mut self, bytes: Vec<u8>, now: Instant) -> Vec<u8> {
        self.line.feed(&bytes);
        let Some(sent) = &mut self.sent else {
            return bytes;
        };
        let mut all = std::mem::take(&mut sent.held);
        all.extend(bytes);
        let mut shown = mask(&all, &sent.password);
        if now >= sent.until {
            self.sent = None;
            return shown;
        }
        let start = shown.len() - unfinished(&shown, &sent.password);
        sent.held = shown.split_off(start);
        shown
    }
}

/// `text` with every `secret` in it replaced.
fn mask(text: &[u8], secret: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        if !secret.is_empty() && rest.starts_with(secret) {
            out.extend_from_slice(MASK);
            rest = &rest[secret.len()..];
        } else {
            out.push(rest[0]);
            rest = &rest[1..];
        }
    }
    out
}

/// Length of the end of `text` that is the start of `secret`.
fn unfinished(text: &[u8], secret: &[u8]) -> usize {
    let longest = secret.len().saturating_sub(1).min(text.len());
    (1..=longest)
        .rev()
        .find(|len| text.ends_with(&secret[..*len]))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(chunks: &[&str]) -> PromptWatch {
        let mut watch = PromptWatch::default();
        for chunk in chunks {
            watch.output(chunk.as_bytes().to_vec(), Instant::now());
        }
        watch
    }

    #[test]
    fn prompts_of_common_programs_are_known() {
        for prompt in [
            "[sudo] password for oper: ",
            "[sudo] oper için parola: ",
            "Password:",
            "\x1b[1mPASSWORD\x1b[0m: ",
            "Şifre: ",
            "[sudo] Passwort für oper: ",
            "[sudo] contraseña para oper: ",
            "[sudo] Mot de passe de oper : ",
            "[sudo] senha para oper: ",
            "Enter passphrase for key '/root/.ssh/id': ",
        ] {
            assert!(after(&["$ sudo id\r\n", prompt]).waits(), "{prompt}");
        }
        // The prompt comes in pieces.
        assert!(after(&["Pass", "word", ": "]).waits());
    }

    #[test]
    fn a_shell_or_an_answered_prompt_does_not_wait() {
        assert!(!PromptWatch::default().waits());
        for output in [
            "oper@host:~$ ",
            "Password: \r\noper@host:~$ ",
            "echo password",
            "password: x",
            "Username:",
            &format!("password {}:", "x".repeat(200)),
        ] {
            assert!(!after(&[output]).waits(), "{output}");
        }
        let mut watch = after(&["Password:"]);
        watch.sent("geheim", Instant::now());
        assert!(!watch.waits());
        watch.output(
            b"\r\nSorry, try again.\r\nPassword:".to_vec(),
            Instant::now(),
        );
        assert!(watch.waits());
    }

    #[test]
    fn a_password_that_comes_back_is_not_shown() {
        let now = Instant::now();
        let mut watch = after(&["Password:"]);
        watch.sent("ge-heim", now);
        assert_eq!(
            watch.output(b"x ge-heim ge-heim\r\n".to_vec(), now),
            b"x ******** ********\r\n"
        );
        // In two pieces.
        assert_eq!(watch.output(b"is ge-".to_vec(), now), b"is ");
        assert!(watch.holds());
        assert_eq!(watch.output(b"heim!".to_vec(), now), b"********!");
        assert!(!watch.holds());
        // Only the start of it: comes a moment later.
        assert_eq!(watch.output(b"$ g".to_vec(), now), b"$ ");
        assert_eq!(watch.flush(), b"g");
        assert!(!watch.holds());
    }

    #[test]
    fn output_is_left_alone_again_after_a_while() {
        let now = Instant::now();
        let mut watch = after(&["Password:"]);
        watch.sent("geheim", now);
        assert_eq!(watch.output(b"ge".to_vec(), now), b"");
        let later = now + MASK_FOR;
        assert_eq!(watch.output(b"heim".to_vec(), later), b"********");
        assert_eq!(watch.output(b"geheim".to_vec(), later), b"geheim");
        assert!(watch.sent.is_none());
    }
}
