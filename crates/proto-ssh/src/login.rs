//! Keyboard-interactive login (RFC 4256): the server asks, the client answers.
//!
//! Some servers, ESXi among them, offer nothing else for passwords. The stored
//! password answers one hidden question for it and nothing more; one-time codes,
//! password changes and everything else go to the person.

use std::fmt;
use std::future::Future;
use std::time::Duration;

use russh::client::{Handle, Handler, KeyboardInteractiveAuthResponse as Reply, Prompt};
use tokio::sync::{mpsc, oneshot};
use zeroize::Zeroizing;

use crate::error::{ProtoSshError, Result};

/// A server that keeps asking is given up on.
const MAX_ROUNDS: usize = 20;
const MAX_PROMPTS: usize = 10;
/// Longest texts taken from the server, in characters.
const MAX_PROMPT: usize = 300;
const MAX_TEXT: usize = 2_000;
/// How long the server may take to answer one step of the login. Long, because it
/// can wait for an approval on a phone meanwhile; sshd ends a login after two
/// minutes itself.
const ANSWER: Duration = Duration::from_secs(if cfg!(test) { 3 } else { 120 });
/// How often the connection is checked while a person thinks.
const CHECK: Duration = Duration::from_secs(1);

/// One question of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoginPrompt {
    /// What the server asks, printable text only.
    pub text: String,
    /// The answer must not be shown while it is typed.
    pub hidden: bool,
}

/// Questions the person has to answer to log in.
pub struct LoginQuestion {
    /// Title given by the server, often empty.
    pub title: String,
    /// Explanation given by the server, often empty.
    pub text: String,
    /// What to ask for, in this order.
    pub prompts: Vec<LoginPrompt>,
    answer: oneshot::Sender<Vec<Zeroizing<String>>>,
}

impl fmt::Debug for LoginQuestion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginQuestion")
            .field("prompts", &self.prompts)
            .finish_non_exhaustive()
    }
}

impl LoginQuestion {
    /// Where the answers go, one per prompt. Dropping it cancels the login.
    pub fn into_answer(self) -> oneshot::Sender<Vec<Zeroizing<String>>> {
        self.answer
    }
}

/// Receives the questions of one login.
pub type LoginQuestions = mpsc::Sender<LoginQuestion>;

/// Text of a server without control characters: it could draw or hide something.
fn printable(text: &str, max: usize) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .take(max)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Whether a prompt asks for the password of the account and nothing else.
fn asks_password(prompt: &Prompt) -> bool {
    if prompt.echo {
        return false;
    }
    let text = prompt.prompt.to_lowercase();
    const PASSWORD: &[&str] = &[
        "password",
        "passwort",
        "kennwort",
        "parola",
        "şifre",
        "sifre",
        "contraseña",
        "mot de passe",
        "senha",
    ];
    if !PASSWORD.iter().any(|word| text.contains(word)) {
        return false;
    }
    // "One-time password", "New password", "(current) UNIX password" when it has
    // expired, "Password + token".
    const OTHER: &[&str] = &[
        "one",
        "time",
        "onetime",
        "otp",
        "code",
        "kod",
        "kodu",
        "token",
        "pin",
        "passcode",
        "verification",
        "authenticator",
        "kullanımlık",
        "new",
        "yeni",
        "current",
        "mevcut",
        "old",
        "eski",
        "again",
        "retype",
        "confirm",
        "tekrar",
        "neues",
        "aktuelles",
        "altes",
        "einmalpasswort",
        "einmalkennwort",
        "wiederholen",
        "bestätigen",
        "nueva",
        "actual",
        "antigua",
        "repita",
        "confirme",
        "código",
        "uso",
        "único",
        "nouveau",
        "actuel",
        "ancien",
        "retapez",
        "confirmez",
        "usage",
        "unique",
        "nova",
        "atual",
        "antiga",
        "redigite",
    ];
    !text
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| OTHER.contains(&word))
}

fn failed(err: russh::Error) -> ProtoSshError {
    ProtoSshError::Ssh(err.to_string())
}

/// Wait for the server's answer to one step of the login, but not for ever.
pub(crate) async fn answered<T>(step: impl Future<Output = T>) -> Result<T> {
    answered_within(ANSWER, step).await
}

/// [`answered`] with `more` time for what happens on this side meanwhile.
pub(crate) async fn answered_after<T>(more: Duration, step: impl Future<Output = T>) -> Result<T> {
    answered_within(ANSWER + more, step).await
}

async fn answered_within<T>(limit: Duration, step: impl Future<Output = T>) -> Result<T> {
    tokio::time::timeout(limit, step)
        .await
        .map_err(|_| ProtoSshError::Timeout)
}

/// Log in by answering the server's questions. `password` is given out once.
pub(crate) async fn keyboard_interactive<H: Handler>(
    handle: &mut Handle<H>,
    username: &str,
    password: Option<&Zeroizing<String>>,
    questions: Option<&LoginQuestions>,
) -> Result<()> {
    let mut stored = password;
    let mut reply = answered(handle.authenticate_keyboard_interactive_start(username, None))
        .await?
        .map_err(failed)?;
    for _ in 0..MAX_ROUNDS {
        let (name, instructions, prompts) = match reply {
            Reply::Success => return Ok(()),
            Reply::Failure { .. } => {
                return Err(ProtoSshError::AuthFailed("server rejected credentials"))
            }
            Reply::InfoRequest {
                name,
                instructions,
                prompts,
            } => (name, instructions, prompts),
        };
        let answers = match prompts.as_slice() {
            // Only a message, the server waits for an empty answer.
            [] => Vec::new(),
            [only] if stored.is_some() && asks_password(only) => {
                stored.take().cloned().into_iter().collect()
            }
            _ => {
                let question = |answer| LoginQuestion {
                    title: printable(&name, MAX_PROMPT),
                    text: printable(&instructions, MAX_TEXT),
                    prompts: prompts
                        .iter()
                        .map(|p| LoginPrompt {
                            text: printable(&p.prompt, MAX_PROMPT),
                            hidden: !p.echo,
                        })
                        .collect(),
                    answer,
                };
                ask(handle, prompts.len(), question, questions).await?
            }
        };
        // russh keeps its own copy of the answers and does not wipe it.
        let answers = answers.iter().map(|a| a.as_str().to_owned()).collect();
        reply = answered(handle.authenticate_keyboard_interactive_respond(answers))
            .await?
            .map_err(failed)?;
    }
    Err(ProtoSshError::AuthFailed("the server asks without end"))
}

/// Let the person answer; an error if they cancel or the server hangs up.
async fn ask<H: Handler>(
    handle: &Handle<H>,
    count: usize,
    question: impl FnOnce(oneshot::Sender<Vec<Zeroizing<String>>>) -> LoginQuestion,
    questions: Option<&LoginQuestions>,
) -> Result<Vec<Zeroizing<String>>> {
    if count > MAX_PROMPTS {
        return Err(ProtoSshError::AuthFailed("the server asks too much"));
    }
    let Some(questions) = questions else {
        return Err(ProtoSshError::AuthFailed("the server asks a question"));
    };
    let (answer, mut answered) = oneshot::channel();
    questions
        .send(question(answer))
        .await
        .map_err(|_| ProtoSshError::LoginCancelled)?;
    let answers = loop {
        match tokio::time::timeout(CHECK, &mut answered).await {
            Ok(answers) => break answers.map_err(|_| ProtoSshError::LoginCancelled)?,
            // Servers allow about two minutes for a login.
            Err(_) if handle.is_closed() => return Err(ProtoSshError::LoginExpired),
            Err(_) => {}
        }
    };
    if answers.len() != count {
        return Err(ProtoSshError::InvalidConfig("one answer per question"));
    }
    Ok(answers)
}

#[cfg(test)]
mod tests {
    use super::{asks_password, printable, Prompt};

    #[test]
    fn only_a_hidden_password_prompt_gets_the_password() {
        let hidden = |text: &str| {
            asks_password(&Prompt {
                prompt: text.into(),
                echo: false,
            })
        };
        for text in [
            "Password: ",
            "(root@esxi-3) Password:",
            "oper's password:",
            "Parola:",
            "Şifre: ",
            "Passwort: ",
            "Contraseña: ",
            "Mot de passe : ",
            "Senha: ",
        ] {
            assert!(hidden(text), "{text}");
        }
        for text in [
            "Verification code: ",
            "One-time password (OATH) for `oper': ",
            "OTP Password:",
            "New password: ",
            "(current) UNIX password: ",
            "Retype new password:",
            "Password + token:",
            "PIN:",
            "Yeni parola:",
            "Neues Passwort: ",
            "Einmalpasswort: ",
            "Nueva contraseña: ",
            "Nouveau mot de passe : ",
            "Mot de passe à usage unique : ",
            "Nova senha: ",
            "Continue?",
            "",
        ] {
            assert!(!hidden(text), "{text}");
        }
        assert!(!asks_password(&Prompt {
            prompt: "Password:".into(),
            echo: true
        }));
    }

    #[test]
    fn server_texts_are_cleaned() {
        assert_eq!(printable(" a\x1b[8mb\r\nc\x07 ", 100), "a[8mb\nc");
        assert_eq!(printable("çok uzun", 3), "çok");
    }
}
