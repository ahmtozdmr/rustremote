//! The server against a small client, over the loopback interface.

use std::net::{IpAddr, SocketAddr};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustremote_proto_tftp::{Config, Event, Failure, Server, Stop};
use tokio::net::UdpSocket;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::timeout;

const DEVICE: IpAddr = IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);

struct Running {
    folder: PathBuf,
    at: SocketAddr,
    stop: watch::Sender<Stop>,
    events: Arc<Mutex<Vec<Event>>>,
    task: JoinHandle<()>,
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Running {
    async fn start(files: &[(&str, &[u8])], lifetime: Duration) -> Self {
        static COUNT: AtomicUsize = AtomicUsize::new(0);
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let folder = std::env::temp_dir().join(format!("rr-tftpd-{}-{n}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, content) in files {
            std::fs::write(folder.join(name), content).unwrap();
        }
        let config = Config {
            folder: folder.clone(),
            client: DEVICE,
            port: 0,
            lifetime,
        };
        let server = Server::bind(config).await.unwrap();
        let at = server.address();
        let (stop, stopped) = watch::channel(Stop::No);
        let events = Arc::new(Mutex::new(Vec::new()));
        let log = Arc::clone(&events);
        let task = tokio::spawn(server.run(stopped, move |event| log.lock().unwrap().push(event)));
        Self {
            folder,
            at,
            stop,
            events,
            task,
        }
    }

    fn events(&self) -> Vec<Event> {
        let events = self.events.lock().unwrap().clone();
        events
            .into_iter()
            .filter(|e| !matches!(e, Event::Progress { .. }))
            .collect()
    }

    async fn wait_for(&self, wanted: impl Fn(&Event) -> bool) {
        for _ in 0..500 {
            if self.events().iter().any(&wanted) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("event did not come: {:?}", self.events());
    }
}

fn request(op: u8, file: &str, mode: &str, options: &[(&str, &str)]) -> Vec<u8> {
    let mut packet = vec![0, op];
    let options = options.iter().flat_map(|(a, b)| [*a, *b]);
    for text in [file, mode].into_iter().chain(options) {
        packet.extend(text.as_bytes());
        packet.push(0);
    }
    packet
}

struct Client {
    socket: UdpSocket,
    /// Leave this packet number unanswered, as if it was lost.
    lose: Option<usize>,
    options: String,
}

impl Client {
    async fn new() -> Self {
        Self {
            socket: UdpSocket::bind((DEVICE, 0)).await.unwrap(),
            lose: None,
            options: String::new(),
        }
    }

    /// Fetch a file; the error text of the server if it refuses.
    async fn get(
        &mut self,
        at: SocketAddr,
        file: &str,
        options: &[(&str, &str)],
    ) -> Result<Vec<u8>, String> {
        let packet = request(1, file, "octet", options);
        self.socket.send_to(&packet, at).await.unwrap();
        self.receive().await
    }

    async fn receive(&mut self) -> Result<Vec<u8>, String> {
        let mut content = Vec::new();
        let (mut block, mut window) = (512, 1);
        let mut done: u16 = 0;
        let mut since_ack = 0;
        let mut buf = vec![0; 2048];
        let mut count = 0;
        loop {
            let answer = timeout(Duration::from_secs(8), self.socket.recv_from(&mut buf));
            let (n, from) = answer.await.expect("the server is silent").unwrap();
            count += 1;
            if self.lose == Some(count) {
                continue;
            }
            let packet = &buf[..n];
            let number = u16::from_be_bytes([packet[2], packet[3]]);
            match packet[1] {
                3 if number == done.wrapping_add(1) => {
                    content.extend(&packet[4..]);
                    done = number;
                    since_ack += 1;
                    let last = n - 4 < block;
                    if since_ack == window || last {
                        since_ack = 0;
                        self.ack(done, from).await;
                    }
                    if last {
                        return Ok(content);
                    }
                }
                // Something is missing: say what came last.
                3 => {
                    since_ack = 0;
                    self.ack(done, from).await;
                }
                5 => return Err(String::from_utf8_lossy(&packet[4..n - 1]).into_owned()),
                6 => {
                    self.options = String::from_utf8_lossy(&packet[2..]).replace('\0', " ");
                    let words: Vec<_> = self.options.split(' ').collect();
                    let value = |name| {
                        let at = words.iter().position(|w| *w == name)?;
                        words[at + 1].parse::<usize>().ok()
                    };
                    block = value("blksize").unwrap_or(block);
                    window = value("windowsize").unwrap_or(window);
                    self.ack(0, from).await;
                }
                other => panic!("unexpected packet {other}"),
            }
        }
    }

    async fn ack(&self, number: u16, to: SocketAddr) {
        let [a, b] = number.to_be_bytes();
        self.socket.send_to(&[0, 4, a, b], to).await.unwrap();
    }
}

fn content(len: usize) -> Vec<u8> {
    (0..len).map(|n| (n * 7 + n / 251) as u8).collect()
}

const HOUR: Duration = Duration::from_secs(3600);

#[tokio::test]
async fn files_arrive_whole() {
    // Ends inside a block, on its border, and empty.
    let (odd, even) = (content(5000), content(1024));
    let server = Running::start(&[("odd", &odd), ("even", &even), ("empty", b"")], HOUR).await;
    let mut client = Client::new().await;
    assert_eq!(client.get(server.at, "odd", &[]).await.unwrap(), odd);
    let mut client = Client::new().await;
    assert_eq!(client.get(server.at, "/EVEN", &[]).await.unwrap(), even);
    let mut client = Client::new().await;
    assert_eq!(client.get(server.at, "empty", &[]).await.unwrap(), b"");

    let mut client = Client::new().await;
    let options = [("blksize", "1428"), ("tsize", "0"), ("windowsize", "4")];
    assert_eq!(client.get(server.at, "odd", &options).await.unwrap(), odd);
    assert_eq!(client.options, "blksize 1428 tsize 5000 windowsize 4 ");
    server
        .wait_for(|e| matches!(e, Event::Finished { id: 4, .. }))
        .await;
    assert!(server.events().contains(&Event::Started {
        id: 2,
        file: "even".into(),
        size: 1024
    }));
}

#[tokio::test]
async fn lost_packets_are_sent_again() {
    let file = content(20_000);
    let server = Running::start(&[("f", &file)], HOUR).await;
    for lose in [1, 2, 3, 5] {
        for options in [&[][..], &[("blksize", "1000"), ("windowsize", "8")]] {
            let mut client = Client::new().await;
            client.lose = Some(lose);
            let got = client.get(server.at, "f", options).await.unwrap();
            assert!(got == file, "packet {lose}, {options:?}");
        }
    }
}

#[tokio::test]
async fn block_numbers_start_again_in_a_large_file() {
    let file = content(512 * 65_540 + 3);
    let server = Running::start(&[("big.bin", &file)], HOUR).await;
    let mut client = Client::new().await;
    let options = [("windowsize", "16")];
    let got = client.get(server.at, "big.bin", &options).await.unwrap();
    assert!(got == file);
}

#[tokio::test]
async fn only_the_chosen_device_and_only_reading() {
    let server = Running::start(&[("image.bin", b"abc")], HOUR).await;
    let secret = server.folder.with_extension("secret");
    std::fs::write(&secret, "secret").unwrap();
    let name = secret.file_name().unwrap().to_str().unwrap().to_owned();

    let mut client = Client::new().await;
    let missing = client.get(server.at, &format!("../{name}"), &[]).await;
    assert_eq!(missing.unwrap_err(), "File not found");
    let _ = std::fs::remove_file(&secret);

    let mut client = Client::new().await;
    let packet = request(2, "image.bin", "octet", &[]);
    client.socket.send_to(&packet, server.at).await.unwrap();
    assert_eq!(client.receive().await.unwrap_err(), "Read only");
    let packet = request(1, "image.bin", "netascii", &[]);
    let mut client = Client::new().await;
    client.socket.send_to(&packet, server.at).await.unwrap();
    assert!(client.receive().await.unwrap_err().contains("octet"));
    assert_eq!(
        std::fs::read(server.folder.join("image.bin")).unwrap(),
        b"abc"
    );

    // Another address gets no answer at all, not even an error.
    let stranger = UdpSocket::bind("127.0.0.2:0").await.unwrap();
    let packet = request(1, "image.bin", "octet", &[]);
    for _ in 0..3 {
        stranger.send_to(&packet, server.at).await.unwrap();
    }
    let mut buf = [0; 100];
    let silent = timeout(Duration::from_millis(300), stranger.recv_from(&mut buf)).await;
    assert!(silent.is_err());
    let expected = [
        Event::NotFound(format!("../{name}")),
        Event::WriteRefused("image.bin".into()),
        Event::TextMode("image.bin".into()),
        Event::Stranger("127.0.0.2".parse().unwrap()),
    ];
    assert_eq!(server.events(), expected);
}

#[tokio::test]
async fn a_client_that_gives_up_ends_its_transfer() {
    let server = Running::start(&[("f", &content(5000))], HOUR).await;
    let client = Client::new().await;
    let packet = request(1, "f", "octet", &[]);
    client.socket.send_to(&packet, server.at).await.unwrap();
    let mut buf = [0; 1000];
    let (_, from) = client.socket.recv_from(&mut buf).await.unwrap();
    let error = b"\0\x05\0\x03flash full\0";
    client.socket.send_to(error, from).await.unwrap();
    let reason = Failure::Refused("flash full".into());
    server
        .wait_for(|e| {
            *e == Event::Failed {
                id: 1,
                reason: reason.clone(),
            }
        })
        .await;
}

#[tokio::test]
async fn a_repeated_request_is_no_second_transfer() {
    let server = Running::start(&[("f", b"abc")], HOUR).await;
    let mut client = Client::new().await;
    let packet = request(1, "f", "octet", &[]);
    client.socket.send_to(&packet, server.at).await.unwrap();
    client.socket.send_to(&packet, server.at).await.unwrap();
    assert_eq!(client.receive().await.unwrap(), b"abc");
    server
        .wait_for(|e| matches!(e, Event::Finished { .. }))
        .await;
    assert_eq!(server.events().len(), 2);
}

#[tokio::test]
async fn when_the_time_is_up_a_running_transfer_ends_first() {
    let file = content(3000);
    let mut server = Running::start(&[("f", &file)], Duration::from_millis(600)).await;
    let client = Client::new().await;
    let packet = request(1, "f", "octet", &[]);
    client.socket.send_to(&packet, server.at).await.unwrap();
    let mut buf = [0; 1000];
    let (_, from) = client.socket.recv_from(&mut buf).await.unwrap();
    server.wait_for(|e| *e == Event::Closing).await;

    // The port is free, so nobody new gets in, and the file still arrives.
    assert!(UdpSocket::bind(server.at).await.is_ok());
    for block in 1..=6u8 {
        client
            .socket
            .send_to(&[0, 4, 0, block], from)
            .await
            .unwrap();
        if block < 6 {
            // A repetition of the block before may come first.
            loop {
                let (n, _) = client.socket.recv_from(&mut buf).await.unwrap();
                if buf[3] == block + 1 {
                    assert_eq!(n, if block == 5 { 444 } else { 516 });
                    break;
                }
            }
        }
    }
    let end = timeout(Duration::from_secs(5), &mut server.task).await;
    end.expect("the server ends").unwrap();
    assert!(matches!(
        server.events().last(),
        Some(Event::Finished { .. })
    ));
}

#[tokio::test]
async fn stopping_at_once_cuts_a_transfer_off() {
    let mut server = Running::start(&[("f", &content(3000))], HOUR).await;
    let client = Client::new().await;
    let packet = request(1, "f", "octet", &[]);
    client.socket.send_to(&packet, server.at).await.unwrap();
    server
        .wait_for(|e| matches!(e, Event::Started { .. }))
        .await;
    server.stop.send_replace(Stop::Now);
    let end = timeout(Duration::from_secs(2), &mut server.task).await;
    end.expect("the server ends").unwrap();
    let reason = Failure::Stopped;
    assert!(server.events().contains(&Event::Failed { id: 1, reason }));
}

#[tokio::test]
async fn a_port_in_use_is_reported() {
    let server = Running::start(&[], HOUR).await;
    let config = Config {
        folder: server.folder.clone(),
        client: DEVICE,
        port: server.at.port(),
        lifetime: HOUR,
    };
    let err = Server::bind(config.clone()).await.unwrap_err();
    assert!(err.to_string().contains("in use"), "{err}");
    let folder = server.folder.join("missing");
    assert!(Server::bind(Config { folder, ..config }).await.is_err());
}
