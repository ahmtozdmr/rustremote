//! Web links from terminal output, opened in the default browser.
//!
//! The text comes from a server, so nothing but a plain web address gets through.

use tauri::Url;

use crate::error::{AppError, AppResult};

/// Longest link taken; browsers and servers stop at about the same.
const MAX_LEN: usize = 8_000;

/// The address in its normal form (escaped, host in ASCII), or an error.
fn checked(link: &str) -> AppResult<Url> {
    let refused = || AppError::Invalid("only http and https links are opened".into());
    if link.len() > MAX_LEN || link.chars().any(char::is_control) {
        return Err(refused());
    }
    let url = Url::parse(link).map_err(|_| refused())?;
    let web = matches!(url.scheme(), "http" | "https") && url.host_str().is_some();
    // `https://bank.example@evil.example` shows one host and opens another.
    if !web || !url.username().is_empty() || url.password().is_some() {
        return Err(refused());
    }
    Ok(url)
}

/// Open a link from a terminal after Ctrl+click.
#[tauri::command]
pub fn link_open(url: String) -> AppResult<()> {
    let url = checked(&url)?;
    // `explorer.exe` takes a comma in the address for the end of its argument.
    #[cfg(windows)]
    let mut command = {
        let program = rustremote_proto_rdp::system_program("rundll32.exe");
        let mut command = std::process::Command::new(program);
        command.arg("url.dll,FileProtocolHandler");
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("/usr/bin/open");
    #[cfg(not(any(windows, target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command
        .arg(url.as_str())
        .spawn()
        .map_err(|err| AppError::Io(err.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::checked;

    #[test]
    fn web_addresses_are_normalized() {
        let ok = |link: &str| checked(link).unwrap().to_string();
        assert_eq!(ok("https://192.0.2.5:8006"), "https://192.0.2.5:8006/");
        assert_eq!(
            ok("HTTP://Example.org/a b?q=\"x\"&y=1,2"),
            "http://example.org/a%20b?q=%22x%22&y=1,2"
        );
    }

    #[test]
    fn everything_else_is_refused() {
        for link in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "ssh://root@192.0.2.5",
            "calc.exe",
            "\\\\192.0.2.5\\share",
            "https://bank.example@evil.example/",
            "https://user:pass@192.0.2.5/",
            "https://a.example/\u{1b}[8m",
            "https://",
            "",
        ] {
            assert!(checked(link).is_err(), "{link}");
        }
        assert!(checked(&format!("https://a.example/{}", "x".repeat(9_000))).is_err());
    }
}
