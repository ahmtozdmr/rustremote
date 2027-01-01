//! Terminal on a serial (COM) port: the console cable of a switch or another device.
//!
//! The port belongs to one thread that reads and writes in turn. A port opened
//! for blocking use handles one request at a time on Windows, so a second
//! thread would only wait for the first one.

use std::io::{ErrorKind as IoKind, Read as _, Write as _};
use std::sync::mpsc as commands;
use std::time::{Duration, Instant};

use rustremote_core::serial::{port_name, SerialFlow, SerialLine, SerialParity};
use serialport::{DataBits, ErrorKind, FlowControl, Parity, SerialPort, SerialPortType, StopBits};
use thiserror::Error;
use tokio::sync::{mpsc, oneshot, watch};

/// Longest wait for a port to open. Bluetooth ports look for their device first.
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);
/// Wait for the first byte; what is typed meanwhile is sent after it.
const READ_WAIT: Duration = Duration::from_millis(10);
/// Wait for more to read while there is something to write.
const READ_WAIT_BUSY: Duration = Duration::from_millis(1);
/// Wait for a device that stops the transfer (flow control).
const WRITE_WAIT: Duration = Duration::from_millis(250);
/// How often a silent port is asked whether it is still there.
const CHECK_INTERVAL: Duration = Duration::from_secs(1);
/// Length of a Break; devices look for a quarter of a second or more.
const BREAK_LENGTH: Duration = Duration::from_millis(400);
/// Read errors in a row on a port that says it is fine.
const MAX_ERRORS: u32 = 5;
/// Longest wait for the port to be free again when a tab closes.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

/// Errors of a serial port.
#[derive(Debug, Error)]
pub enum SerialError {
    /// The name cannot be the name of a port.
    #[error("not the name of a serial port")]
    BadName,
    /// Speed, data bits or stop bits that no port has.
    #[error("unusable line settings")]
    BadLine,
    /// This computer has no such port.
    #[error("there is no port {0} on this computer")]
    NotFound(String),
    /// The port is there but does not open: another program has it, or the
    /// user may not use it.
    #[error("{0} is in use by another program or access is denied")]
    Busy(String),
    /// The port did not open in time.
    #[error("{0} does not answer")]
    Timeout(String),
    /// Anything else the operating system says.
    #[error("{0}")]
    Port(String),
    /// The terminal has ended.
    #[error("the serial port is closed")]
    Closed,
}

/// Result alias of this crate.
pub type Result<T> = std::result::Result<T, SerialError>;

/// A port of this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PortInfo {
    /// Name to connect to, such as `COM3`.
    pub name: String,
    /// What the adapter calls itself, if it is known.
    pub description: Option<String>,
}

/// The ports of this computer, `COM3` before `COM10`. Blocking.
pub fn ports() -> Result<Vec<PortInfo>> {
    let list = serialport::available_ports().map_err(|e| SerialError::Port(e.description))?;
    let mut ports: Vec<PortInfo> = list
        .into_iter()
        // macOS lists every port twice; opening the `tty` one waits for a carrier.
        .filter(|port| !(cfg!(target_os = "macos") && port.port_name.starts_with("/dev/tty.")))
        .map(|port| PortInfo {
            description: match port.port_type {
                SerialPortType::UsbPort(usb) => usb.product.or(usb.manufacturer),
                SerialPortType::BluetoothPort => Some("Bluetooth".into()),
                SerialPortType::PciPort | SerialPortType::Unknown => None,
            },
            name: port.port_name,
        })
        .collect();
    ports.sort_by_cached_key(|port| {
        let digits = port.name.len()
            - port
                .name
                .trim_end_matches(|c: char| c.is_ascii_digit())
                .len();
        let (word, number) = port.name.split_at(port.name.len() - digits);
        (word.to_owned(), number.parse::<u64>().unwrap_or(0))
    });
    Ok(ports)
}

/// What happens on the line. The channel ends when the port is closed.
#[derive(Debug, PartialEq, Eq)]
pub enum SerialEvent {
    /// Bytes from the device.
    Data(Vec<u8>),
    /// The port is gone, e.g. its adapter was unplugged.
    Lost(String),
}

enum Command {
    Write(Vec<u8>),
    Break,
    Close,
}

/// Handle of an open port. The port closes with the last one.
#[derive(Debug, Clone)]
pub struct SerialTerminal {
    commands: commands::Sender<Command>,
    done: watch::Receiver<()>,
}

impl SerialTerminal {
    /// Open a port. `port` is its name as typed, see [`port_name`].
    pub async fn open(port: &str, line: SerialLine) -> Result<(Self, mpsc::Receiver<SerialEvent>)> {
        let name = port_name(port).ok_or(SerialError::BadName)?;
        if !line.is_valid() {
            return Err(SerialError::BadLine);
        }
        let (command_tx, command_rx) = commands::channel();
        let (event_tx, event_rx) = mpsc::channel(256);
        let (opened_tx, opened_rx) = oneshot::channel();
        let (done_tx, done) = watch::channel(());
        let shown = name.clone();
        std::thread::Builder::new()
            .name("serial".into())
            .spawn(move || {
                // Dropped last: the port is free again then.
                let _done = done_tx;
                match open_port(&name, line) {
                    Ok(port) => {
                        // Nobody waits any more: the port closes right away.
                        if opened_tx.send(Ok(())).is_ok() {
                            run(port, line, &command_rx, &event_tx);
                        }
                    }
                    Err(err) => {
                        let _ = opened_tx.send(Err(err));
                    }
                }
            })
            .map_err(|err| SerialError::Port(err.to_string()))?;
        match tokio::time::timeout(OPEN_TIMEOUT, opened_rx).await {
            Ok(opened) => opened.map_err(|_| SerialError::Closed)??,
            Err(_) => return Err(SerialError::Timeout(shown)),
        }
        let terminal = Self {
            commands: command_tx,
            done,
        };
        Ok((terminal, event_rx))
    }

    fn command(&self, command: Command) -> Result<()> {
        self.commands.send(command).map_err(|_| SerialError::Closed)
    }

    /// Send bytes to the device.
    pub fn send(&self, bytes: &[u8]) -> Result<()> {
        self.command(Command::Write(bytes.to_vec()))
    }

    /// Send a Break, which interrupts the start of a switch or router.
    pub fn send_break(&self) -> Result<()> {
        self.command(Command::Break)
    }

    /// Close the port and wait until other programs can open it.
    pub async fn close(&self) {
        let _ = self.command(Command::Close);
        let mut done = self.done.clone();
        // Ends with an error once the thread is gone.
        let _ = tokio::time::timeout(CLOSE_TIMEOUT, done.changed()).await;
    }
}

fn open_port(name: &str, line: SerialLine) -> Result<Box<dyn SerialPort>> {
    let path = if cfg!(unix) && !name.starts_with('/') {
        format!("/dev/{name}")
    } else {
        name.to_owned()
    };
    let opened = serialport::new(&path, line.baud)
        .data_bits(match line.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            _ => DataBits::Eight,
        })
        .parity(match line.parity {
            SerialParity::None => Parity::None,
            SerialParity::Odd => Parity::Odd,
            SerialParity::Even => Parity::Even,
        })
        .stop_bits(if line.stop_bits == 2 {
            StopBits::Two
        } else {
            StopBits::One
        })
        .flow_control(match line.flow {
            SerialFlow::None => FlowControl::None,
            SerialFlow::Software => FlowControl::Software,
            SerialFlow::Hardware => FlowControl::Hardware,
        })
        // Some adapters and consoles stay silent until a terminal says it is there.
        .dtr_on_open(true)
        .timeout(READ_WAIT)
        .open();
    let mut port = opened.map_err(|err| match err.kind {
        // Windows says the same for a missing port and for one in use.
        ErrorKind::NoDevice | ErrorKind::Io(IoKind::PermissionDenied | IoKind::WouldBlock) => {
            if exists(name, &path) {
                SerialError::Busy(name.to_owned())
            } else {
                SerialError::NotFound(name.to_owned())
            }
        }
        ErrorKind::Io(IoKind::NotFound) => SerialError::NotFound(name.to_owned()),
        _ => SerialError::Port(err.description),
    })?;
    if line.flow != SerialFlow::Hardware {
        if let Err(err) = port.write_request_to_send(true) {
            tracing::debug!("RTS could not be set: {err}");
        }
    }
    Ok(port)
}

fn exists(name: &str, path: &str) -> bool {
    if cfg!(unix) {
        return std::path::Path::new(path).exists();
    }
    ports().is_ok_and(|list| list.iter().any(|p| p.name.eq_ignore_ascii_case(name)))
}

/// Whether nothing happened within the time limit.
fn is_timeout(kind: IoKind) -> bool {
    matches!(
        kind,
        IoKind::TimedOut | IoKind::WouldBlock | IoKind::Interrupted
    )
}

/// Move bytes until the port is closed, by the user or by losing it.
fn run(
    mut port: Box<dyn SerialPort>,
    line: SerialLine,
    commands: &commands::Receiver<Command>,
    events: &mpsc::Sender<SerialEvent>,
) {
    let lost = |port: Box<dyn SerialPort>, reason: String| {
        drop(port);
        let _ = events.blocking_send(SerialEvent::Lost(reason));
    };
    // What the line carries in about 50 ms, so that reading is never kept waiting.
    let chunk = (line.baud as usize / 200).clamp(1, 1024);
    let mut out: Vec<u8> = Vec::new();
    let mut sent = 0;
    let mut buf = [0_u8; 4096];
    let mut errors = 0;
    let mut checked = Instant::now();
    loop {
        loop {
            match commands.try_recv() {
                Ok(Command::Write(bytes)) => out.extend_from_slice(&bytes),
                Ok(Command::Break) => {
                    if let Err(err) = port.set_break() {
                        tracing::warn!("Break could not be sent: {err}");
                    }
                    std::thread::sleep(BREAK_LENGTH);
                    let _ = port.clear_break();
                }
                Ok(Command::Close) | Err(commands::TryRecvError::Disconnected) => return,
                Err(commands::TryRecvError::Empty) => break,
            }
        }
        if sent < out.len() {
            let _ = port.set_timeout(WRITE_WAIT);
            let end = out.len().min(sent + chunk);
            match port.write(&out[sent..end]) {
                Ok(n) => sent += n,
                Err(err) if is_timeout(err.kind()) => {}
                Err(err) => return lost(port, err.to_string()),
            }
            if sent == out.len() {
                out.clear();
                sent = 0;
            }
            let _ = port.set_timeout(if out.is_empty() {
                READ_WAIT
            } else {
                READ_WAIT_BUSY
            });
        }
        match port.read(&mut buf) {
            Ok(0) => return lost(port, "end of file".into()),
            Ok(n) => {
                errors = 0;
                if events
                    .blocking_send(SerialEvent::Data(buf[..n].to_vec()))
                    .is_err()
                {
                    return;
                }
            }
            Err(err) if is_timeout(err.kind()) => {
                if checked.elapsed() >= CHECK_INTERVAL {
                    checked = Instant::now();
                    // Some drivers only say here that the adapter is unplugged.
                    if let Err(err) = port.bytes_to_read() {
                        return lost(port, err.description);
                    }
                }
            }
            Err(err) => {
                errors += 1;
                // Asking for the state also clears an error of the line.
                if errors > MAX_ERRORS || port.bytes_to_read().is_err() {
                    return lost(port, err.to_string());
                }
            }
        }
    }
}

// A pseudo terminal stands in for the cable; there is no such thing on Windows.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use serialport::TTYPort;

    /// The device's end of a cable and the name of the other end.
    fn cable() -> (TTYPort, String) {
        let (mut device, ours) = TTYPort::pair().unwrap();
        device.set_timeout(Duration::from_secs(5)).unwrap();
        let name = ours.name().unwrap();
        (device, name)
    }

    async fn text(events: &mut mpsc::Receiver<SerialEvent>, len: usize) -> Vec<u8> {
        let mut got = Vec::new();
        while got.len() < len {
            match tokio::time::timeout(Duration::from_secs(5), events.recv()).await {
                Ok(Some(SerialEvent::Data(bytes))) => got.extend(bytes),
                other => panic!("{other:?} after {} bytes", got.len()),
            }
        }
        got
    }

    #[tokio::test]
    #[cfg_attr(
        target_os = "macos",
        ignore = "no speed can be set on a pseudo terminal"
    )]
    async fn bytes_go_both_ways_unchanged() {
        let (mut device, name) = cable();
        let (terminal, mut events) = SerialTerminal::open(&name, SerialLine::default())
            .await
            .unwrap();
        device.write_all(b"\r\nSwitch>\xff\x00\x11").unwrap();
        assert_eq!(text(&mut events, 12).await, b"\r\nSwitch>\xff\x00\x11");
        terminal.send(b"enable\r\x03\x1a").unwrap();
        let mut got = [0; 9];
        device.read_exact(&mut got).unwrap();
        assert_eq!(&got, b"enable\r\x03\x1a");
        terminal.send_break().unwrap();
        terminal.send(b"x").unwrap();
        device.read_exact(&mut got[..1]).unwrap();
        assert_eq!(got[0], b'x');
        terminal.close().await;
        assert_eq!(events.recv().await, None);
        assert!(matches!(terminal.send(b"x"), Err(SerialError::Closed)));
    }

    #[tokio::test]
    #[cfg_attr(
        target_os = "macos",
        ignore = "no speed can be set on a pseudo terminal"
    )]
    async fn a_device_that_does_not_read_stops_only_the_sending() {
        let (mut device, name) = cable();
        let line = SerialLine {
            baud: 921_600,
            ..SerialLine::default()
        };
        let (terminal, mut events) = SerialTerminal::open(&name, line).await.unwrap();
        let config: Vec<u8> = (0..60_000_u32).map(|i| b'a' + (i % 26) as u8).collect();
        terminal.send(&config).unwrap();
        tokio::time::sleep(Duration::from_millis(400)).await;
        device.write_all(b"log line").unwrap();
        assert_eq!(text(&mut events, 8).await, b"log line");
        let mut got = vec![0; config.len()];
        device.read_exact(&mut got).unwrap();
        assert!(got == config);
    }

    #[tokio::test]
    #[cfg_attr(
        target_os = "macos",
        ignore = "no speed can be set on a pseudo terminal"
    )]
    async fn an_unplugged_adapter_ends_the_terminal_with_a_reason() {
        let (device, name) = cable();
        let (_terminal, mut events) = SerialTerminal::open(&name, SerialLine::default())
            .await
            .unwrap();
        drop(device);
        assert!(matches!(events.recv().await, Some(SerialEvent::Lost(_))));
        assert_eq!(events.recv().await, None);
    }

    #[tokio::test]
    #[cfg_attr(
        target_os = "macos",
        ignore = "no speed can be set on a pseudo terminal"
    )]
    async fn a_port_is_free_again_after_closing() {
        let (_device, name) = cable();
        let open = || SerialTerminal::open(&name, SerialLine::default());
        let (first, _events) = open().await.unwrap();
        assert!(matches!(open().await, Err(SerialError::Busy(_))));
        first.close().await;
        open().await.unwrap();
    }

    #[tokio::test]
    async fn what_is_no_port_is_told_apart() {
        let open = |name: &'static str, line| async move {
            SerialTerminal::open(name, line).await.map(|_| ()).err()
        };
        let line = SerialLine::default();
        assert!(matches!(
            open("ttyNONE7", line).await,
            Some(SerialError::NotFound(name)) if name == "ttyNONE7"
        ));
        assert!(matches!(
            open("/etc/passwd", line).await,
            Some(SerialError::BadName)
        ));
        assert!(matches!(
            open("COM3", SerialLine { baud: 0, ..line }).await,
            Some(SerialError::BadLine)
        ));
        assert!(matches!(
            open("null", line).await,
            Some(SerialError::Port(_))
        ));
        ports().unwrap();
    }
}
