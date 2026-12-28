//! Replacing the program of a portable or installed copy with a newer one.
//!
//! Portable: only `rustremote.exe` changes. The new program is written beside it
//! as `rustremote.new.exe` and has to answer a trial start. Then the running
//! program is renamed to `rustremote.old.exe` (Windows allows that, overwriting
//! it is refused) and the new one takes its name. Up to the two renames nothing
//! has changed, and the old program stays until the new one has shown its
//! window. The `data` folder is never touched.
//!
//! Installed: the setup file is checked again right before it is started and
//! does the rest.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read as _, Write as _};
use std::path::{Component, Path, PathBuf, Prefix};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use ed25519_dalek::{Signature, VerifyingKey};
use rustremote_core::update::{signature_of, signed_text};
use serde::Serialize;
use sha2::{Digest as _, Sha256};

/// Set for a trial start, to the version the program should have.
const TRIAL_VAR: &str = "RUSTREMOTE_UPDATE_TRIAL";
/// Set for the start after an update.
const RESTART_VAR: &str = "RUSTREMOTE_AFTER_UPDATE";
/// Longest wait for a trial start; a virus scanner may look at the file first.
const TRIAL_TIME: Duration = Duration::from_secs(60);
/// Largest program accepted out of a package.
const MAX_PROGRAM_BYTES: u64 = 300 * 1024 * 1024;
/// The program inside the portable package.
const PROGRAM_IN_PACKAGE: &str = "rustremote.exe";
/// What else the package may hold; an update leaves these alone.
const KNOWN_IN_PACKAGE: [&str; 3] = [crate::portable::FLAG_FILE, "README.txt", "data/.keep"];
/// How long a rename is repeated while a virus scanner holds the file.
const RENAME_TRIES: u32 = 15;
const RENAME_PAUSE: Duration = Duration::from_millis(200);

pub type Sha = [u8; 32];

/// Whether this copy can update itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InApp {
    /// Yes.
    Ready,
    /// The program's folder is on a network drive, where others may use it too.
    NetworkFolder,
    /// The program's folder cannot be written to.
    ReadOnly,
    /// Not a copy this works for, for example one built from source.
    Manual,
}

/// How a step of the update ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Finished. After the installation the app closes.
    Done,
    /// The release is no longer the one that was offered.
    Changed,
    /// GitHub gives no checksum for the file.
    Unverifiable,
    /// The file does not have the signature of the developer.
    Unsigned,
    /// The file is not the one GitHub describes.
    Damaged,
    /// The package holds more than a new program.
    UnknownPackage,
    /// The new program or the setup file could not be started.
    DoesNotStart,
    /// No connection, or it broke off.
    Unreachable,
    /// The disk is full.
    NoSpace,
    /// Anything else; the log has the details.
    Failed,
}

impl From<io::Error> for Outcome {
    fn from(err: io::Error) -> Self {
        tracing::warn!("update: {err}");
        match err.kind() {
            io::ErrorKind::StorageFull => Self::NoSpace,
            _ => Self::Failed,
        }
    }
}

/// The program and its two companions during an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    program: PathBuf,
    new: PathBuf,
    old: PathBuf,
    /// The running program is the one put aside: an update broke off, or the
    /// user went back to it.
    aside: bool,
}

impl Files {
    pub fn of(exe: &Path) -> Option<Self> {
        let dir = exe.parent()?;
        let stem = exe.file_stem()?.to_str()?;
        let ending = match exe.extension() {
            Some(ending) => format!(".{}", ending.to_str()?),
            None => String::new(),
        };
        let base = stem.strip_suffix(".old");
        let name = base.unwrap_or(stem);
        Some(Self {
            program: dir.join(format!("{name}{ending}")),
            new: dir.join(format!("{name}.new{ending}")),
            old: dir.join(format!("{name}.old{ending}")),
            aside: base.is_some(),
        })
    }
}

/// Whether a portable copy can replace its program.
pub fn portable_place(exe: &Path) -> InApp {
    let Some(files) = Files::of(exe) else {
        return InApp::Manual;
    };
    if files.aside {
        return InApp::Manual;
    }
    let Some(dir) = exe.parent() else {
        return InApp::Manual;
    };
    match fs::canonicalize(dir) {
        // Drive letters of network drives are resolved to their share here.
        Ok(real) if on_network(&real) => return InApp::NetworkFolder,
        Ok(_) => {}
        Err(err) => {
            tracing::debug!("update: {}: {err}", dir.display());
            return InApp::NetworkFolder;
        }
    }
    let probe = dir.join(format!(".rustremote-{}", uuid::Uuid::new_v4()));
    match File::create_new(&probe).and_then(|_| fs::remove_file(&probe)) {
        Ok(()) => InApp::Ready,
        Err(err) => {
            tracing::debug!("update: {}: {err}", dir.display());
            InApp::ReadOnly
        }
    }
}

/// Whether an installed copy came from the setup file.
pub fn installed_place(exe: &Path) -> InApp {
    match exe.parent() {
        Some(dir) if dir.join("uninstall.exe").is_file() => InApp::Ready,
        _ => InApp::Manual,
    }
}

fn on_network(path: &Path) -> bool {
    matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
    )
}

/// Public keys of the developer. With none, only the checksum would count.
const UPDATE_KEYS: &str = include_str!("../../packaging/signing/update-keys.txt");

/// Who may sign an update.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signers(Vec<VerifyingKey>);

impl Signers {
    /// The keys this version was built with; `None` when it asks for no signature.
    pub fn known() -> Result<Option<Self>, Outcome> {
        Self::parse(UPDATE_KEYS)
    }

    /// A line that is no key is an error, or a slip would switch the check off.
    fn parse(text: &str) -> Result<Option<Self>, Outcome> {
        let lines = text.lines().map(str::trim);
        let keys: Vec<_> = lines
            .filter(|line| !line.is_empty() && !line.starts_with('#'))
            .map(|line| {
                let bytes = BASE64.decode(line).ok()?;
                VerifyingKey::from_bytes(&bytes.try_into().ok()?).ok()
            })
            .collect::<Option<_>>()
            .ok_or(Outcome::Unsigned)?;
        Ok((!keys.is_empty()).then_some(Self(keys)))
    }

    /// Whether one of them signed the release file `name` with this checksum.
    pub fn check(&self, signatures: &str, name: &str, sha: &Sha) -> Result<(), Outcome> {
        let signature = signature_of(signatures, name)
            .and_then(|text| BASE64.decode(text).ok())
            .and_then(|bytes| Signature::from_slice(&bytes).ok());
        let text = signed_text(name, sha);
        let signed = signature.is_some_and(|signature| {
            let mut keys = self.0.iter();
            keys.any(|key| key.verify_strict(text.as_bytes(), &signature).is_ok())
        });
        if signed {
            Ok(())
        } else {
            tracing::warn!("update: {name} is not signed by the developer");
            Err(Outcome::Unsigned)
        }
    }
}

pub fn sha256(bytes: &[u8]) -> Sha {
    Sha256::digest(bytes).into()
}

fn sha256_of_file(file: &mut File) -> io::Result<Sha> {
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hash.finalize().into()),
            n => hash.update(&buffer[..n]),
        }
    }
}

/// The new program out of the portable package. A package with files this
/// version does not know needs a person: copying only the program could leave
/// half an update.
pub fn program_from_package(package: &[u8]) -> Result<Vec<u8>, Outcome> {
    let unreadable = |err: zip::result::ZipError| {
        tracing::warn!("update package: {err}");
        Outcome::Damaged
    };
    let mut archive = zip::ZipArchive::new(io::Cursor::new(package)).map_err(unreadable)?;
    let mut program = None;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(unreadable)?;
        // Windows PowerShell writes backslashes.
        let path = entry.name().map_err(unreadable)?.replace('\\', "/");
        // Everything is in one folder named after the version.
        let name = path.split_once('/').map_or(path.as_str(), |(_, rest)| rest);
        if path.ends_with('/') || KNOWN_IN_PACKAGE.contains(&name) {
            continue;
        }
        if name != PROGRAM_IN_PACKAGE || program.is_some() {
            tracing::warn!("update package: unknown file {path:?}");
            return Err(Outcome::UnknownPackage);
        }
        let mut bytes = Vec::new();
        entry.take(MAX_PROGRAM_BYTES + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_PROGRAM_BYTES {
            return Err(Outcome::UnknownPackage);
        }
        program = Some(bytes);
    }
    program.ok_or(Outcome::UnknownPackage)
}

/// Remove a file that may not exist.
fn remove(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Write `bytes` to a new file, down to the disk.
fn write_new(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// A program that is ready to take the place of the running one.
#[derive(Debug)]
pub struct Portable {
    files: Files,
    sha: Sha,
}

impl Portable {
    /// Put the new program beside the running one and see whether it starts.
    pub fn prepare(files: Files, program: &[u8], version: &str) -> Result<Self, Outcome> {
        let sha = sha256(program);
        let ready = Self { files, sha };
        let result = ready.write(program).and_then(|()| {
            if try_start(&ready.files.new, version, TRIAL_TIME) {
                Ok(())
            } else {
                Err(Outcome::DoesNotStart)
            }
        });
        if let Err(outcome) = result {
            let _ = remove(&ready.files.new);
            return Err(outcome);
        }
        Ok(ready)
    }

    fn write(&self, program: &[u8]) -> Result<(), Outcome> {
        remove(&self.files.new)?;
        write_new(&self.files.new, program)?;
        // Linux: the right to run it.
        #[cfg(not(windows))]
        fs::set_permissions(
            &self.files.new,
            fs::metadata(&self.files.program)?.permissions(),
        )?;
        self.check()
    }

    /// Whether the file on the disk still is the checked one.
    fn check(&self) -> Result<(), Outcome> {
        if sha256_of_file(&mut File::open(&self.files.new)?)? == self.sha {
            Ok(())
        } else {
            Err(Outcome::Damaged)
        }
    }

    /// Change the programs and start the new one. The caller closes the app.
    /// After an error the old program is back in its place.
    pub fn install(&self, args: &[std::ffi::OsString]) -> Result<(), Outcome> {
        self.check()?;
        self.swap()?;
        let started = Command::new(&self.files.program)
            .args(args)
            .env(RESTART_VAR, "1")
            .spawn();
        if let Err(err) = started {
            tracing::warn!("update: the new program does not start: {err}");
            self.swap_back()?;
            return Err(Outcome::DoesNotStart);
        }
        Ok(())
    }

    fn swap(&self) -> io::Result<()> {
        let Files {
            program, new, old, ..
        } = &self.files;
        remove(old)?;
        rename(program, old)?;
        rename(new, program).inspect_err(|_| {
            if let Err(err) = rename(old, program) {
                tracing::error!("update: the old program is now {}: {err}", old.display());
            }
        })
    }

    fn swap_back(&self) -> io::Result<()> {
        let Files {
            program, new, old, ..
        } = &self.files;
        rename(program, new)?;
        rename(old, program)
    }
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = 1;
    loop {
        match fs::rename(from, to) {
            Err(err) if err.kind() != io::ErrorKind::NotFound && tries < RENAME_TRIES => {
                tracing::debug!("update: {} is held: {err}", from.display());
                tries += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
            result => return result,
        }
    }
}

/// Start `program` only to hear whether it runs on this computer, see [`answer_trial`].
fn try_start(program: &Path, version: &str, patience: Duration) -> bool {
    let child = Command::new(program)
        .env(TRIAL_VAR, version)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    let mut child = match child {
        Ok(child) => child,
        Err(err) => {
            tracing::warn!("update: trial start: {err}");
            return false;
        }
    };
    let start = Instant::now();
    while start.elapsed() < patience {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    tracing::warn!("update: trial start ended with {status}");
                }
                return status.success();
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(err) => {
                tracing::warn!("update: trial start: {err}");
                break;
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}

/// Exit code when this is a trial start by an older version, else `None`.
/// Must stay in every later version, or older ones refuse to update to it.
pub fn answer_trial(version: &str) -> Option<i32> {
    let wanted = std::env::var(TRIAL_VAR).ok()?;
    Some(if wanted == version { 0 } else { 3 })
}

/// Whether an older version started this one after an update. Call once, before
/// any thread starts: programs opened by the app must not inherit the mark.
pub fn started_by_update() -> bool {
    let marked = std::env::var_os(RESTART_VAR).is_some();
    std::env::remove_var(RESTART_VAR);
    marked
}

/// Remove what an update left behind, once the running program has shown that
/// it works. Repeats for a while: the old program may still be closing.
/// An old program that was left alone by a broken update gets its name back.
pub fn clean_portable(exe: &Path, patience: Duration) {
    let Some(files) = Files::of(exe) else { return };
    if files.aside {
        if !files.program.exists() {
            match rename(&files.old, &files.program) {
                Ok(()) => tracing::info!("update: broke off, the old program is back"),
                Err(err) => tracing::warn!("update: {err}"),
            }
        }
        return;
    }
    clean(patience, || {
        remove(&files.new)?;
        remove(&files.old)
    });
}

fn clean(patience: Duration, attempt: impl Fn() -> io::Result<()>) {
    let start = Instant::now();
    while let Err(err) = attempt() {
        if start.elapsed() >= patience {
            tracing::debug!("update: left for the next start: {err}");
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// A downloaded setup file.
#[derive(Debug)]
pub struct Setup {
    file: PathBuf,
    sha: Sha,
}

impl Setup {
    /// Store the checked setup file in a folder of its own: a setup file loads
    /// libraries that lie beside it.
    pub fn prepare(dir: &Path, name: &str, bytes: &[u8]) -> Result<Self, Outcome> {
        remove_dir(dir)?;
        if let Some(parent) = dir.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::create_dir(dir)?;
        let file = dir.join(name);
        write_new(&file, bytes)?;
        Ok(Self {
            file,
            sha: sha256(bytes),
        })
    }

    /// Start the setup file. The caller closes the app.
    pub fn install(&self) -> Result<(), Outcome> {
        // Held until the setup runs, so that nobody can exchange it after the check.
        let mut held = open_locked(&self.file)?;
        if sha256_of_file(&mut held)? != self.sha {
            return Err(Outcome::Damaged);
        }
        // Progress window without questions, shortcuts stay as they are, start the app after it.
        let started = Command::new(&self.file)
            .args(["/P", "/UPDATE", "/R"])
            .spawn();
        if let Err(err) = started {
            tracing::warn!("update: the setup does not start: {err}");
            return Err(Outcome::DoesNotStart);
        }
        Ok(())
    }
}

/// Open for reading; on Windows nobody can change or remove the file meanwhile.
fn open_locked(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        const FILE_SHARE_READ: u32 = 1;
        options.share_mode(FILE_SHARE_READ);
    }
    options.open(path)
}

fn remove_dir(dir: &Path) -> io::Result<()> {
    match fs::remove_dir_all(dir) {
        Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Remove the setup file of an earlier update; the setup may still be closing.
pub fn clean_setup(dir: &Path, patience: Duration) {
    clean(patience, || remove_dir(dir));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Folder(PathBuf);

    impl Folder {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("rustremote-update-{}", uuid::Uuid::new_v4()));
            fs::create_dir_all(dir.join("data")).unwrap();
            fs::write(dir.join("rustremote.exe"), b"old program").unwrap();
            fs::write(dir.join("data/rustremote.db"), b"vault").unwrap();
            Self(dir)
        }

        fn exe(&self) -> PathBuf {
            self.0.join("rustremote.exe")
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(&self.0)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect();
            names.sort();
            names
        }

        fn ready(&self, program: &[u8]) -> Portable {
            let ready = Portable {
                files: Files::of(&self.exe()).unwrap(),
                sha: sha256(program),
            };
            ready.write(program).unwrap();
            ready
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            assert_eq!(
                fs::read(self.0.join("data/rustremote.db")).unwrap(),
                b"vault"
            );
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        for (name, bytes) in files {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(bytes).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// Made by scripts/update-signature.mjs with a key that is gone.
    const KEY: &str = "FmhHGe0U5loFHDPOKQpErZvVpUUEk/qK8TRY+25/DDQ=";
    const SIGNATURES: &str = "\
VJ/67kJFDNpF2snW4TfrUmaf+LtgkrCOIVVifegb4D43hxBL+068+N9trwrRKmAsemTofaFwJ7p6DFAlYGNCDA==  RustRemote-Portable-0.3.6-x64.zip
qeg0kV18agDsC/P5eH40bVIEKgIw6bXcZOADNyEnh3UkBYwTGZ/ItlBRxqGzI36fi+ET3pcCWrIAZIt0LlSKBQ==  RustRemote_0.3.6_x64-setup.exe
";

    #[test]
    fn only_files_of_the_developer_are_accepted() {
        const ZIP: &str = "RustRemote-Portable-0.3.6-x64.zip";
        const SETUP: &str = "RustRemote_0.3.6_x64-setup.exe";
        let other = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo=";
        let signers = |text: &str| Signers::parse(text).unwrap().unwrap();
        let ours = signers(&format!("# a comment\r\n{other}\r\n{KEY}\r\n"));
        assert_eq!(ours.check(SIGNATURES, ZIP, &sha256(b"zip")), Ok(()));
        assert_eq!(ours.check(SIGNATURES, SETUP, &sha256(b"setup")), Ok(()));
        let renamed = SIGNATURES.replace("0.3.6", "0.3.7");
        for (signatures, name, content) in [
            (SIGNATURES, ZIP, "evil"),
            (SIGNATURES, SETUP, "zip"),
            (SIGNATURES, "RustRemote_0.3.7_x64-setup.exe", "setup"),
            (&renamed, "RustRemote_0.3.7_x64-setup.exe", "setup"),
            ("", ZIP, "zip"),
            ("AAAA  RustRemote-Portable-0.3.6-x64.zip", ZIP, "zip"),
        ] {
            let checked = ours.check(signatures, name, &sha256(content.as_bytes()));
            assert_eq!(checked, Err(Outcome::Unsigned), "{name} {content}");
        }
        let stranger = signers(other).check(SIGNATURES, ZIP, &sha256(b"zip"));
        assert_eq!(stranger, Err(Outcome::Unsigned));
    }

    #[test]
    fn the_list_of_keys_is_complete_or_refused() {
        // Without a key the check would be off, unnoticed.
        assert!(Signers::known().unwrap().is_some());
        assert_eq!(Signers::parse("# nothing\n\n"), Ok(None));
        for broken in ["abc", &KEY[1..], &format!("{KEY}\nabc")] {
            assert_eq!(Signers::parse(broken), Err(Outcome::Unsigned), "{broken}");
        }
    }

    #[test]
    fn the_program_comes_out_of_the_package() {
        // Both spellings: PowerShell 7 and Windows PowerShell.
        for slash in ["/", "\\"] {
            let path = |name: &str| format!("RustRemote-Portable-0.3.1/{name}").replace('/', slash);
            let zip = package(&[
                (&path("data/.keep"), b""),
                (&path("portable.flag"), b"x"),
                (&path("README.txt"), b"x"),
                (&path("rustremote.exe"), b"new program"),
            ]);
            assert_eq!(program_from_package(&zip).unwrap(), b"new program");
            // Cut off in the middle.
            assert_eq!(
                program_from_package(&zip[..zip.len() / 2]),
                Err(Outcome::Damaged)
            );
        }
    }

    #[test]
    fn a_package_with_other_files_needs_a_person() {
        let exe: (&str, &[u8]) = ("P/rustremote.exe", b"new");
        for files in [
            vec![("P/README.txt", &b"x"[..])],
            vec![exe, ("P/helper.dll", b"x")],
            vec![exe, ("P/data/rustremote.db", b"x")],
            vec![exe, ("P/../rustremote.exe", b"x")],
            vec![exe, ("Q/rustremote.exe", b"x")],
        ] {
            assert_eq!(
                program_from_package(&package(&files)),
                Err(Outcome::UnknownPackage),
                "{files:?}"
            );
        }
    }

    #[test]
    fn the_new_program_takes_the_name_and_the_old_one_stays() {
        let folder = Folder::new();
        folder.ready(b"new program").swap().unwrap();
        assert_eq!(fs::read(folder.exe()).unwrap(), b"new program");
        assert_eq!(
            fs::read(folder.0.join("rustremote.old.exe")).unwrap(),
            b"old program"
        );
        // The new program cleans up after its start.
        clean_portable(&folder.exe(), Duration::ZERO);
        assert_eq!(folder.names(), ["data", "rustremote.exe"]);
    }

    #[test]
    fn a_broken_swap_leaves_the_old_program() {
        let folder = Folder::new();
        let ready = folder.ready(b"new program");
        fs::remove_file(&ready.files.new).unwrap();
        assert!(ready.swap().is_err());
        assert_eq!(fs::read(folder.exe()).unwrap(), b"old program");
        assert_eq!(folder.names(), ["data", "rustremote.exe"]);
    }

    #[test]
    fn a_changed_file_is_not_installed() {
        let folder = Folder::new();
        let ready = folder.ready(b"new program");
        fs::write(&ready.files.new, b"something else").unwrap();
        assert_eq!(ready.install(&[]), Err(Outcome::Damaged));
        assert_eq!(fs::read(folder.exe()).unwrap(), b"old program");
    }

    #[test]
    fn a_program_that_does_not_start_changes_nothing() {
        let folder = Folder::new();
        let files = Files::of(&folder.exe()).unwrap();
        let result = Portable::prepare(files, b"not a program", "0.3.1");
        assert_eq!(result.unwrap_err(), Outcome::DoesNotStart);
        assert_eq!(folder.names(), ["data", "rustremote.exe"]);
        // Found out only at the real start: everything is put back.
        assert_eq!(
            folder.ready(b"not a program").install(&[]),
            Err(Outcome::DoesNotStart)
        );
        assert_eq!(fs::read(folder.exe()).unwrap(), b"old program");
        assert!(!folder.0.join("rustremote.old.exe").exists());
    }

    #[test]
    fn an_update_that_broke_off_between_the_renames_heals() {
        let folder = Folder::new();
        let old = folder.0.join("rustremote.old.exe");
        fs::rename(folder.exe(), &old).unwrap();
        clean_portable(&old, Duration::ZERO);
        assert_eq!(folder.names(), ["data", "rustremote.exe"]);
        // Started on purpose while the new program is there: nothing changes.
        fs::write(&old, b"older").unwrap();
        clean_portable(&old, Duration::ZERO);
        assert_eq!(
            folder.names(),
            ["data", "rustremote.exe", "rustremote.old.exe"]
        );
        assert_eq!(portable_place(&old), InApp::Manual);
    }

    #[test]
    fn only_a_writable_local_folder_is_updated() {
        let folder = Folder::new();
        assert_eq!(portable_place(&folder.exe()), InApp::Ready);
        assert_eq!(folder.names(), ["data", "rustremote.exe"]);
        assert_eq!(installed_place(&folder.exe()), InApp::Manual);
        fs::write(folder.0.join("uninstall.exe"), b"").unwrap();
        assert_eq!(installed_place(&folder.exe()), InApp::Ready);
    }

    #[cfg(windows)]
    #[test]
    fn network_folders_are_recognised() {
        assert!(on_network(Path::new(r"\\server\share\RustRemote")));
        assert!(on_network(Path::new(r"\\?\UNC\server\share\RustRemote")));
        assert!(!on_network(Path::new(r"\\?\D:\RustRemote")));
        assert!(!on_network(Path::new(r"D:\RustRemote")));
    }

    #[test]
    fn the_setup_file_is_alone_and_checked_again() {
        let folder = Folder::new();
        let dir = folder.0.join("data").join("update");
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("version.dll"), b"planted").unwrap();
        let setup = Setup::prepare(&dir, "setup.exe", b"setup").unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        fs::write(&setup.file, b"other").unwrap();
        assert_eq!(setup.install(), Err(Outcome::Damaged));
        clean_setup(&dir, Duration::ZERO);
        assert!(!dir.exists());
    }
}
