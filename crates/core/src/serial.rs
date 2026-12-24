//! Serial (COM) ports: the console cable of a switch or another device.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Fastest speed that is accepted, in bits per second.
pub const MAX_BAUD: u32 = 4_000_000;

/// Longest accepted port name.
const MAX_NAME: usize = 64;

/// Parity bit of every character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialParity {
    /// No parity bit.
    #[default]
    None,
    /// Odd number of ones.
    Odd,
    /// Even number of ones.
    Even,
}

/// How a side says that it cannot take more data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SerialFlow {
    /// It does not; what a console cable needs.
    #[default]
    None,
    /// XON/XOFF characters.
    Software,
    /// The RTS and CTS lines.
    Hardware,
}

/// How the line is set up. Both ends must agree; most consoles use the default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SerialLine {
    /// Speed in bits per second.
    pub baud: u32,
    /// Data bits of a character, 5 to 8.
    pub data_bits: u8,
    /// Parity bit.
    pub parity: SerialParity,
    /// Stop bits, 1 or 2.
    pub stop_bits: u8,
    /// Flow control.
    pub flow: SerialFlow,
}

impl Default for SerialLine {
    fn default() -> Self {
        Self {
            baud: 9600,
            data_bits: 8,
            parity: SerialParity::None,
            stop_bits: 1,
            flow: SerialFlow::None,
        }
    }
}

/// `9600 8N1`, as consoles are described in manuals; like `lineText` in `ui/src/serial.ts`.
impl fmt::Display for SerialLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let parity = match self.parity {
            SerialParity::None => 'N',
            SerialParity::Odd => 'O',
            SerialParity::Even => 'E',
        };
        let flow = match self.flow {
            SerialFlow::None => "",
            SerialFlow::Software => " XON/XOFF",
            SerialFlow::Hardware => " RTS/CTS",
        };
        let (baud, data, stop) = (self.baud, self.data_bits, self.stop_bits);
        write!(f, "{baud} {data}{parity}{stop}{flow}")
    }
}

impl SerialLine {
    /// Whether a port can be set up like this.
    pub fn is_valid(&self) -> bool {
        (1..=MAX_BAUD).contains(&self.baud)
            && (5..=8).contains(&self.data_bits)
            && (1..=2).contains(&self.stop_bits)
    }
}

/// The name of a port as typed, or `None` if it cannot be one. Hosts come from
/// imports and shared files too, and opening a port opens a file: only `COM3`
/// or `ttyUSB0` and paths under `/dev/` pass.
pub fn port_name(raw: &str) -> Option<String> {
    let name = raw.trim().trim_end_matches(':');
    let bare = name.strip_prefix("/dev/").unwrap_or(name);
    let fits = !bare.is_empty()
        && name.len() <= MAX_NAME
        && bare.split('/').all(|part| !part.is_empty() && part != "..")
        && (bare.len() < name.len() || !bare.contains('/'))
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '/'));
    if !fits {
        return None;
    }
    let is_com = name
        .get(..3)
        .is_some_and(|start| start.eq_ignore_ascii_case("com"))
        && name.len() > 3
        && name[3..].chars().all(|c| c.is_ascii_digit());
    Some(if is_com {
        name.to_ascii_uppercase()
    } else {
        name.to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_names_are_cleaned_and_other_files_refused() {
        assert_eq!(port_name(" com3: ").as_deref(), Some("COM3"));
        assert_eq!(port_name("COM12").as_deref(), Some("COM12"));
        assert_eq!(port_name("ttyUSB0").as_deref(), Some("ttyUSB0"));
        assert_eq!(port_name("/dev/pts/4").as_deref(), Some("/dev/pts/4"));
        for bad in [
            "",
            ":",
            "/dev/",
            "/etc/passwd",
            "/dev/../etc/passwd",
            "/dev//x",
            r"C:\file.txt",
            r"\\.\PhysicalDrive0",
            "pipe/x",
            "COM 3",
            "çom3",
        ] {
            assert_eq!(port_name(bad), None, "{bad}");
        }
        assert_eq!(port_name(&"a".repeat(MAX_NAME + 1)), None);
    }

    #[test]
    fn a_line_is_9600_8n1_unless_it_says_otherwise() {
        let line: SerialLine = serde_json::from_str(r#"{"baud":115200}"#).unwrap();
        assert_eq!(
            line,
            SerialLine {
                baud: 115_200,
                ..SerialLine::default()
            }
        );
        assert!(line.is_valid());
        for bad in [
            SerialLine { baud: 0, ..line },
            SerialLine {
                data_bits: 9,
                ..line
            },
            SerialLine {
                stop_bits: 0,
                ..line
            },
        ] {
            assert!(!bad.is_valid());
        }
    }

    #[test]
    fn a_line_is_written_as_in_manuals() {
        let text = |parity, stop_bits, flow| {
            SerialLine {
                parity,
                stop_bits,
                flow,
                ..SerialLine::default()
            }
            .to_string()
        };
        assert_eq!(text(SerialParity::None, 1, SerialFlow::None), "9600 8N1");
        assert_eq!(
            text(SerialParity::Even, 2, SerialFlow::Software),
            "9600 8E2 XON/XOFF"
        );
        assert_eq!(
            text(SerialParity::Odd, 1, SerialFlow::Hardware),
            "9600 8O1 RTS/CTS"
        );
    }
}
