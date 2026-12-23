//! Logins at servers that ask questions, against a real server in this process.

use std::borrow::Cow;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use russh::keys::ssh_key::rand_core::OsRng;
use russh::keys::{Algorithm, PrivateKey};
use russh::server::{self, Auth, Response, Server as _};
use russh::{MethodKind, MethodSet};
use rustremote_proto_ssh::{
    HostKeyPolicy, LoginQuestion, ProtoSshError, SshConnectConfig, SshCredentials, SshSession,
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

/// Rounds of questions with the answers the server wants.
type Rounds = Vec<Vec<(&'static str, bool, &'static str)>>;

#[derive(Clone)]
struct AskingServer {
    /// Whether the server takes a password directly, as a first step or not at all.
    password: Password,
    rounds: Rounds,
    round: usize,
    /// Everything a client sent, for all connections.
    seen: Arc<Mutex<Vec<String>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Password {
    NotOffered,
    Rejected,
    FirstStep,
}

impl server::Server for AskingServer {
    type Handler = Self;
    fn new_client(&mut self, _: Option<std::net::SocketAddr>) -> Self {
        self.clone()
    }
}

impl AskingServer {
    fn see(&self, text: &str) {
        self.seen.lock().unwrap().push(text.to_owned());
    }

    fn ask(&self) -> Auth {
        let Some(round) = self.rounds.get(self.round) else {
            return Auth::Accept;
        };
        Auth::Partial {
            name: "Login \u{1b}[8m".into(),
            instructions: "".into(),
            prompts: round
                .iter()
                .map(|(text, echo, _)| (Cow::Borrowed(*text), *echo))
                .collect::<Vec<_>>()
                .into(),
        }
    }
}

impl server::Handler for AskingServer {
    type Error = russh::Error;

    async fn auth_password(&mut self, _: &str, password: &str) -> Result<Auth, Self::Error> {
        self.see(&format!("password:{password}"));
        let methods = match self.password {
            Password::Rejected => vec![MethodKind::Password, MethodKind::KeyboardInteractive],
            _ => vec![MethodKind::KeyboardInteractive],
        };
        Ok(Auth::Reject {
            proceed_with_methods: Some(MethodSet::from(methods.as_slice())),
            partial_success: self.password == Password::FirstStep,
        })
    }

    async fn auth_keyboard_interactive<'a>(
        &'a mut self,
        _: &str,
        _: &str,
        response: Option<Response<'a>>,
    ) -> Result<Auth, Self::Error> {
        let Some(response) = response else {
            self.round = 0;
            return Ok(self.ask());
        };
        let given: Vec<String> = response
            .map(|answer| String::from_utf8_lossy(&answer).into_owned())
            .collect();
        for answer in &given {
            self.see(answer);
        }
        let wanted = &self.rounds[self.round];
        if !given.iter().eq(wanted.iter().map(|(_, _, answer)| answer)) {
            return Ok(Auth::reject());
        }
        self.round += 1;
        Ok(self.ask())
    }
}

/// Start a server; the result connects to it with the stored password `stored`.
async fn serve(password: Password, rounds: Rounds) -> (SshConnectConfig, Arc<Mutex<Vec<String>>>) {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let config = Arc::new(server::Config {
        keys: vec![PrivateKey::random(&mut OsRng, Algorithm::Ed25519).unwrap()],
        auth_rejection_time: Duration::ZERO,
        ..server::Config::default()
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let mut server = AskingServer {
        password,
        rounds,
        round: 0,
        seen: Arc::clone(&seen),
    };
    tokio::spawn(async move {
        let _ = server.run_on_socket(config, &listener).await;
    });
    let config = SshConnectConfig {
        host: "127.0.0.1".into(),
        port,
        username: "root".into(),
        credentials: SshCredentials::Password(Zeroizing::new("stored".into())),
        host_key_policy: HostKeyPolicy::AcceptAny,
        connect_timeout: Duration::from_secs(10),
        keepalive_interval: None,
    };
    (config, seen)
}

/// Connect and answer every question with `answers`, one list per question.
async fn login(
    config: SshConnectConfig,
    answers: &[&[&str]],
) -> (Result<SshSession, ProtoSshError>, Vec<LoginQuestionText>) {
    let (tx, mut rx) = mpsc::channel::<LoginQuestion>(1);
    let mut answers = answers.iter();
    let mut asked = Vec::new();
    let connect = SshSession::connect_asking(config, Some(tx));
    tokio::pin!(connect);
    loop {
        tokio::select! {
            result = &mut connect => return (result, asked),
            Some(question) = rx.recv() => {
                asked.push((
                    question.title.clone(),
                    question.prompts.iter().map(|p| (p.text.clone(), p.hidden)).collect(),
                ));
                let sender = question.into_answer();
                if let Some(list) = answers.next() {
                    let list = list.iter().map(|a| Zeroizing::new((*a).to_owned())).collect();
                    let _ = sender.send(list);
                }
            }
        }
    }
}

type LoginQuestionText = (String, Vec<(String, bool)>);

#[tokio::test]
async fn the_stored_password_answers_the_password_prompt() {
    let rounds: Rounds = vec![vec![("Password: ", false, "stored")], vec![]];
    let (config, _) = serve(Password::NotOffered, rounds).await;
    // Without anyone to ask, as nothing is left to ask.
    SshSession::connect(config).await.expect("login");
}

#[tokio::test]
async fn a_one_time_code_is_asked_for() {
    let rounds: Rounds = vec![
        vec![("Password:", false, "stored")],
        vec![("Verification code:\u{7}", false, "123456")],
    ];
    let (config, seen) = serve(Password::NotOffered, rounds).await;
    let (result, asked) = login(config.clone(), &[&["123456"]]).await;
    result.expect("login");
    // Control characters of the server do not get through.
    assert_eq!(
        asked,
        [(
            "Login [8m".to_owned(),
            vec![("Verification code:".to_owned(), true)]
        )]
    );
    assert_eq!(
        *seen.lock().unwrap(),
        ["password:stored", "stored", "123456"]
    );

    // Nobody there to ask: an error, and the password does not go into the code.
    let refused = SshSession::connect(config).await;
    assert!(matches!(refused, Err(ProtoSshError::AuthFailed(_))));
    assert_eq!(seen.lock().unwrap().len(), 5);
}

#[tokio::test]
async fn the_password_is_given_out_once() {
    let rounds: Rounds = vec![
        vec![("Password:", false, "stored")],
        vec![("Password:", false, "other")],
    ];
    let (config, _) = serve(Password::NotOffered, rounds).await;
    let (result, asked) = login(config, &[&["other"]]).await;
    result.expect("login");
    assert_eq!(asked.len(), 1);
}

#[tokio::test]
async fn a_rejected_password_is_not_tried_again() {
    let rounds: Rounds = vec![vec![("Password:", false, "stored")]];
    let (config, seen) = serve(Password::Rejected, rounds).await;
    let (result, asked) = login(config, &[]).await;
    assert!(matches!(result, Err(ProtoSshError::AuthFailed(_))));
    assert!(asked.is_empty());
    assert_eq!(*seen.lock().unwrap(), ["password:stored"]);
}

#[tokio::test]
async fn the_second_step_asks_for_everything() {
    let rounds: Rounds = vec![vec![
        ("User:", true, "root"),
        ("Password:", false, "second"),
    ]];
    let (config, _) = serve(Password::FirstStep, rounds).await;
    let (result, asked) = login(config, &[&["root", "second"]]).await;
    result.expect("login");
    assert_eq!(asked[0].1[0], ("User:".to_owned(), false));
}

#[tokio::test]
async fn cancelling_ends_the_login() {
    let rounds: Rounds = vec![vec![("Verification code:", false, "1")]];
    let (config, _) = serve(Password::NotOffered, rounds.clone()).await;
    let (result, _) = login(config, &[]).await;
    assert!(matches!(result, Err(ProtoSshError::LoginCancelled)));

    let (config, _) = serve(Password::NotOffered, rounds).await;
    let (result, _) = login(config, &[&["1", "2"]]).await;
    assert!(matches!(result, Err(ProtoSshError::InvalidConfig(_))));
}
