//! Rules of the update check: version comparison, trusted links, how often to ask.

/// Every link shown or opened must start with this.
pub const REPOSITORY_URL: &str = "https://github.com/ahmtozdmr/rustremote/";

/// Page of the developer, shown in Settings > About.
pub const DEVELOPER_URL: &str = "https://github.com/ahmtozdmr";

/// Website of the app.
pub const WEBSITE_URL: &str = "https://rustremote.app/";

/// Seconds between two automatic checks.
pub const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;

/// How far a version is. A beta comes before the version it is a beta of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// `-beta.N`, offered only to people who asked for betas.
    Beta(u64),
    /// For everybody.
    Stable,
}

/// A version `major.minor.patch`, or a beta of one: `major.minor.patch-beta.N`.
/// Other suffixes are not accepted. The order of the fields is that of versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version {
    /// Major number.
    pub major: u64,
    /// Minor number.
    pub minor: u64,
    /// Patch number.
    pub patch: u64,
    /// Beta or not.
    pub stage: Stage,
}

impl Version {
    /// Parse `1.2.3`, `v1.2.3`, `V1.2.3` or `1.2.3-beta.4`; anything else is `None`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_prefix(['v', 'V']).unwrap_or(text);
        let (numbers, stage) = match text.split_once('-') {
            None => (text, Stage::Stable),
            Some((numbers, suffix)) => {
                let count = number(suffix.strip_prefix("beta.")?)?;
                (numbers, Stage::Beta(count))
            }
        };
        let mut parts = numbers.split('.').map(number);
        let version = Self {
            major: parts.next()??,
            minor: parts.next()??,
            patch: parts.next()??,
            stage,
        };
        parts.next().is_none().then_some(version)
    }

    /// Whether this is a beta.
    pub fn is_beta(self) -> bool {
        self.stage != Stage::Stable
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        match self.stage {
            Stage::Beta(count) => write!(f, "-beta.{count}"),
            Stage::Stable => Ok(()),
        }
    }
}

/// A SemVer number: digits only, no leading zero.
fn number(part: &str) -> Option<u64> {
    let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    (digits && (part == "0" || !part.starts_with('0')))
        .then(|| part.parse().ok())
        .flatten()
}

/// Whether `url` is a page or file of the project's own repository.
///
/// Only plain path characters are accepted, so the address cannot leave the
/// repository (`..`, `%2e`, `\`) or carry extra arguments.
pub fn is_repository_url(url: &str) -> bool {
    let Some(path) = url.strip_prefix(REPOSITORY_URL) else {
        return false;
    };
    path.split('/').all(|segment| {
        !matches!(segment, "" | "." | "..")
            && segment
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'+'))
    })
}

/// Whether the app may open `url`: the website, the pages of the repository, its
/// front page and the page of the developer.
pub fn is_project_url(url: &str) -> bool {
    url == WEBSITE_URL
        || url == DEVELOPER_URL
        || Some(url) == REPOSITORY_URL.strip_suffix('/')
        || is_repository_url(url)
}

/// Whether an automatic check may run. A `last` in the future (the clock was
/// set back) does not block it.
pub fn check_due(last: Option<i64>, now: i64) -> bool {
    last.is_none_or(|last| last > now || now - last >= CHECK_INTERVAL_SECS)
}

/// Whether a release file fits this copy: on Windows the zip for the portable
/// app and an installer (`.msi`, `-setup.exe`) for the installed one, on macOS
/// the `.dmg`, on Linux the `.deb`. `os` as in [`std::env::consts::OS`].
pub fn is_matching_package(file_name: &str, portable: bool, os: &str) -> bool {
    let name = file_name.to_ascii_lowercase();
    match (os, portable) {
        ("windows", true) => name.ends_with(".zip"),
        ("windows", false) => name.ends_with(".msi") || name.ends_with("-setup.exe"),
        ("macos", _) => name.ends_with(".dmg"),
        _ => name.ends_with(".deb"),
    }
}

/// Name of the one file the app can install by itself. Releases must keep
/// these names, see `docs/releasing.md`.
pub fn self_update_file(version: Version, portable: bool) -> String {
    if portable {
        format!("RustRemote-Portable-{version}-x64.zip")
    } else {
        format!("RustRemote_{version}_x64-setup.exe")
    }
}

/// The release file with the signatures of the others.
pub fn signature_file(version: Version) -> String {
    format!("RustRemote_{version}_signatures.txt")
}

/// What is signed for a release file. Its name holds the version, so an old
/// file cannot pass for a new one. The same text as in
/// `scripts/update-signature.mjs`; versions in use depend on it.
pub fn signed_text(name: &str, sha256: &[u8; 32]) -> String {
    let hex: String = sha256.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("rustremote-update-v1\n{name}\n{hex}\n")
}

/// The signature (Base64) of the file `name` in the text of [`signature_file`].
pub fn signature_of<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once("  "))
        .find(|(_, file)| *file == name)
        .map(|(signature, _)| signature)
}

/// The SHA-256 GitHub gives for a release file (`sha256:<64 hex digits>`).
pub fn parse_digest(text: &str) -> Option<[u8; 32]> {
    let hex = text.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut digest = [0; 32];
    for (i, byte) in digest.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(digest)
}

/// Whether a download may be redirected to `host`: GitHub and its file servers.
pub fn is_download_host(host: &str) -> bool {
    host == "github.com" || host.ends_with(".githubusercontent.com")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn newer(latest: &str, current: &str) -> bool {
        Version::parse(latest).unwrap() > Version::parse(current).unwrap()
    }

    #[test]
    fn versions_compare_by_number() {
        assert!(newer("0.2.1", "0.2.0"));
        assert!(!newer("0.1.10", "0.2.0"));
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("v0.10.0", "v0.2.0"));
        assert!(newer("V1.0.0", "0.99.99"));
        assert!(!newer("v0.2.0", "0.2.0"));
        assert_eq!(Version::parse("v0.2.1").unwrap().to_string(), "0.2.1");
    }

    #[test]
    fn a_beta_comes_before_its_version() {
        let order = [
            "0.3.6",
            "0.3.7-beta.1",
            "0.3.7-beta.2",
            "0.3.7-beta.10",
            "0.3.7",
            "0.3.8-beta.1",
        ];
        for pair in order.windows(2) {
            assert!(newer(pair[1], pair[0]), "{pair:?}");
            assert!(!newer(pair[0], pair[1]), "{pair:?}");
        }
        for text in order {
            let version = Version::parse(text).unwrap();
            assert_eq!(version.to_string(), text);
            assert_eq!(version.is_beta(), text.contains("beta"));
        }
        assert_eq!(
            Version::parse("v0.3.7-beta.2"),
            Version::parse("0.3.7-beta.2")
        );
    }

    #[test]
    fn invalid_tags_are_refused() {
        for tag in [
            "",
            "v",
            "latest",
            "0.2",
            "0.2.0.1",
            "0.2.x",
            "0.2.0-beta",
            "0.2.0-beta.",
            "0.2.0-beta.01",
            "0.2.0-beta.1.2",
            "0.2.0-beta.x",
            "0.2.0-Beta.1",
            "0.2.0-beta-1",
            "0.2.0-rc.1",
            "0.2.0-",
            "0.2-beta.1",
            "0.2.0-beta.1+5",
            "0.2.0+5",
            "vv0.2.0",
            " 0.2.0",
            "0.02.0",
            "0.+2.0",
            "0.2.",
            "0.2.99999999999999999999",
        ] {
            assert_eq!(Version::parse(tag), None, "{tag:?}");
        }
    }

    #[test]
    fn automatic_check_waits_a_day() {
        let now = 1_800_000_000;
        assert!(check_due(None, now));
        assert!(!check_due(Some(now), now));
        assert!(!check_due(Some(now - CHECK_INTERVAL_SECS + 1), now));
        assert!(check_due(Some(now - CHECK_INTERVAL_SECS), now));
        assert!(check_due(Some(now + 60), now));
    }

    #[test]
    fn only_repository_links_are_trusted() {
        for url in [
            "https://github.com/ahmtozdmr/rustremote/releases/tag/v0.2.1",
            "https://github.com/ahmtozdmr/rustremote/releases/download/v0.2.1/RustRemote-Portable-0.2.1-x64.zip",
            "https://github.com/ahmtozdmr/rustremote/releases/download/v0.2.1/RustRemote_0.2.1_x64_en-US.msi",
        ] {
            assert!(is_repository_url(url), "{url}");
        }
        for url in [
            "",
            "https://github.com/ahmtozdmr/rustremote/",
            "http://github.com/ahmtozdmr/rustremote/releases",
            "https://github.com/ahmtozdmr/rustremote-fake/releases",
            "https://github.com/someone/rustremote/releases",
            "https://github.com.example.com/ahmtozdmr/rustremote/releases",
            "https://github.com@example.com/ahmtozdmr/rustremote/releases",
            "https://github.com/ahmtozdmr/rustremote/../../someone/tool/releases",
            "https://github.com/ahmtozdmr/rustremote/%2e%2e/%2e%2e/someone",
            "https://github.com/ahmtozdmr/rustremote/..\\..\\someone",
            "https://github.com/ahmtozdmr/rustremote/releases?next=https://example.com",
            "https://github.com/ahmtozdmr/rustremote/releases#x",
            "https://github.com/ahmtozdmr/rustremote/releases tag",
            "javascript:alert(1)",
            "file:///C:/Windows/System32/calc.exe",
        ] {
            assert!(!is_repository_url(url), "{url}");
        }
    }

    #[test]
    fn packages_match_the_running_copy() {
        let zip = "RustRemote-Portable-0.2.1-x64.zip";
        let msi = "RustRemote_0.2.1_x64_tr-TR.msi";
        let setup = "RustRemote_0.2.1_x64-setup.exe";
        assert!(
            is_matching_package(zip, true, "windows")
                && !is_matching_package(zip, false, "windows")
        );
        for installer in [msi, setup] {
            assert!(is_matching_package(installer, false, "windows"));
            assert!(!is_matching_package(installer, true, "windows"));
            assert!(!is_matching_package(installer, false, "linux"));
        }
        let deb = "RustRemote_0.2.1_amd64.deb";
        assert!(
            is_matching_package(deb, false, "linux") && !is_matching_package(deb, false, "windows")
        );
        assert!(!is_matching_package(zip, false, "linux"));
        let dmg = "RustRemote_0.2.1_aarch64.dmg";
        assert!(
            is_matching_package(dmg, false, "macos") && !is_matching_package(deb, false, "macos")
        );
        assert!(!is_matching_package(dmg, false, "linux"));
        assert!(!is_matching_package("SHA256SUMS.txt", false, "windows"));
        assert!(!is_matching_package("SHA256SUMS.txt", false, "linux"));
    }

    #[test]
    fn the_app_opens_only_pages_of_the_project() {
        for url in [
            "https://rustremote.app/",
            "https://github.com/ahmtozdmr",
            "https://github.com/ahmtozdmr/rustremote",
            "https://github.com/ahmtozdmr/rustremote/releases",
        ] {
            assert!(is_project_url(url), "{url}");
        }
        for url in [
            "http://rustremote.app/",
            "https://rustremote.app.example/",
            "https://github.com/ahmtozdmr/",
            "https://github.com/ahmtozdmr2",
            "https://github.com/ahmtozdmr/other",
            "https://github.com/ahmtozdmr/rustremote2",
            "https://github.com/ahmtozdmr@evil.example",
            "",
        ] {
            assert!(!is_project_url(url), "{url}");
        }
    }

    #[test]
    fn the_app_installs_only_files_with_the_known_names() {
        let version = Version::parse("0.3.1").unwrap();
        let zip = self_update_file(version, true);
        let setup = self_update_file(version, false);
        assert_eq!(zip, "RustRemote-Portable-0.3.1-x64.zip");
        assert_eq!(setup, "RustRemote_0.3.1_x64-setup.exe");
        assert!(
            is_matching_package(&zip, true, "windows")
                && is_matching_package(&setup, false, "windows")
        );
        let beta = self_update_file(Version::parse("0.3.7-beta.1").unwrap(), false);
        assert_eq!(beta, "RustRemote_0.3.7-beta.1_x64-setup.exe");
        assert!(is_repository_url(&format!(
            "{REPOSITORY_URL}releases/download/0.3.7-beta.1/{beta}"
        )));
    }

    #[test]
    fn digests_are_complete_or_refused() {
        let hex = "00ff".repeat(16);
        let digest = parse_digest(&format!("sha256:{hex}")).unwrap();
        assert_eq!(digest[..4], [0, 255, 0, 255]);
        assert_eq!(
            parse_digest(&format!("sha256:{}", hex.to_uppercase())),
            Some(digest)
        );
        for text in [
            "",
            "sha256:",
            &hex,
            &format!("sha512:{hex}"),
            &format!("sha256:{}", &hex[1..]),
            &format!("sha256:{hex}00"),
            &format!("sha256:+{}", &hex[1..]),
            &format!("sha256:ğ{}", &hex[2..]),
        ] {
            assert_eq!(parse_digest(text), None, "{text:?}");
        }
    }

    #[test]
    fn downloads_stay_on_the_servers_of_github() {
        for host in ["github.com", "release-assets.githubusercontent.com"] {
            assert!(is_download_host(host), "{host}");
        }
        for host in [
            "",
            "example.com",
            "github.com.example.com",
            "evilgithubusercontent.com",
            "githubusercontent.com.example.com",
        ] {
            assert!(!is_download_host(host), "{host}");
        }
    }
}
