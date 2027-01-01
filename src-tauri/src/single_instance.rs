//! One running copy per data folder (Settings > General > "Allow only one copy").
//!
//! A second start brings the open window to the front and ends. Copies with
//! other data (installed, portable, Microsoft Store) do not affect each other,
//! and `npm run dev` takes no part, so it can run beside the installed app.

use std::io;
use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use rustremote_storage::Vault;
use tauri::Manager as _;

/// How long a second start waits for the open copy to answer. A copy that is
/// still starting needs a moment; one that hangs must not keep the user out.
const PATIENCE: Duration = Duration::from_secs(10);
/// How long a freshly updated copy waits for the old one to end.
const HANDOVER: Duration = Duration::from_secs(20);
/// Time between two questions to the open copy.
const RETRY: Duration = Duration::from_millis(250);

/// Held until the process ends, which is how other starts notice this copy.
static GATE: OnceLock<Gate> = OnceLock::new();

/// Whether this process should go on starting. `false`: the copy that is
/// already open came to the front instead. `after_update`: the copy that started
/// this one is closing, so it is waited for and not asked to come to the front.
pub fn claim(data_dir: &Path, after_update: bool) -> bool {
    if tauri::is_dev() {
        return true;
    }
    // The name comes from the real path, which only an existing folder has.
    if let Err(err) = std::fs::create_dir_all(data_dir) {
        tracing::warn!("data folder: {err}");
    }
    let wanted = || only_one_allowed(&data_dir.join("rustremote.db"));
    let name = gate_name(data_dir);
    let result = if after_update {
        take_over(&name, wanted, HANDOVER).map(Some)
    } else {
        enter(&name, wanted, PATIENCE)
    };
    match result {
        Ok(Some(gate)) => {
            let _ = GATE.set(gate);
            true
        }
        Ok(None) => false,
        Err(err) => {
            tracing::warn!("cannot look for a running copy: {err}");
            true
        }
    }
}

/// Bring the main window to the front whenever another start asks for it.
pub fn listen(app: tauri::AppHandle) {
    let Some(gate) = GATE.get() else { return };
    std::thread::spawn(move || {
        let result = gate.listen(|reply| {
            let handle = app.clone();
            // Answered from the UI thread: a copy that hangs or is closing
            // stays silent, and the other start opens its own window.
            let _ = app.run_on_main_thread(move || {
                if let Some(window) = handle.get_window("main") {
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                    reply.send();
                }
            });
        });
        if let Err(err) = result {
            tracing::warn!("no longer listening for other starts: {err}");
        }
    });
}

/// `None` when the open copy answered. The setting is only read when there is one.
fn enter(
    name: &str,
    only_one: impl FnOnce() -> bool,
    patience: Duration,
) -> io::Result<Option<Gate>> {
    let (mut gate, alone) = Gate::open(name)?;
    if alone || !only_one() {
        return Ok(Some(gate));
    }
    let start = Instant::now();
    while start.elapsed() < patience {
        if gate.ask(RETRY) {
            return Ok(None);
        }
        // The other copy may have been closing: look again.
        drop(gate);
        let (again, alone) = Gate::open(name)?;
        gate = again;
        if alone {
            return Ok(Some(gate));
        }
    }
    tracing::warn!("the running copy does not answer, starting another one");
    Ok(Some(gate))
}

/// Wait until the other copy has ended; go on regardless after `patience`.
fn take_over(name: &str, only_one: impl FnOnce() -> bool, patience: Duration) -> io::Result<Gate> {
    let (mut gate, mut alone) = Gate::open(name)?;
    if !alone && only_one() {
        let start = Instant::now();
        while !alone && start.elapsed() < patience {
            // Two waiting gates would keep each other from being alone.
            drop(gate);
            std::thread::sleep(RETRY);
            (gate, alone) = Gate::open(name)?;
        }
        if !alone {
            tracing::warn!("the copy from before the update is still open");
        }
    }
    Ok(gate)
}

/// The saved setting; on when there is no vault yet or it cannot be read.
fn only_one_allowed(database: &Path) -> bool {
    match Vault::peek_app_settings(database) {
        Ok(settings) => settings.general.single_instance,
        Err(err) => {
            tracing::warn!("single copy setting not readable: {err}");
            true
        }
    }
}

/// Same data folder, same name, whichever version of the app asks.
fn gate_name(data_dir: &Path) -> String {
    let dir = std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_owned());
    // FNV-1a: the hasher of the standard library may change between compilers.
    let hash = dir
        .to_string_lossy()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("RustRemote-{hash:016x}")
}

#[cfg(windows)]
use windows_gate::Gate;

/// Named kernel objects. They exist as long as any copy holds them.
#[cfg(windows)]
mod windows_gate {
    use std::io;
    use std::time::Duration;

    use windows::core::{w, HSTRING};
    use windows::Win32::Foundation::{
        CloseHandle, GetLastError, LocalFree, ERROR_ALREADY_EXISTS, HANDLE, HLOCAL, WAIT_OBJECT_0,
    };
    use windows::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
    use windows::Win32::System::Threading::{
        CreateEventW, CreateMutexW, ResetEvent, SetEvent, WaitForSingleObject, INFINITE,
    };
    use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

    struct Object(HANDLE);

    // SAFETY: kernel object handles may be used from any thread.
    unsafe impl Send for Object {}
    // SAFETY: as above.
    unsafe impl Sync for Object {}

    impl Drop for Object {
        fn drop(&mut self) {
            // SAFETY: the handle is owned by this value.
            let _ = unsafe { CloseHandle(self.0) };
        }
    }

    /// Security descriptor that lets normal and administrator copies of the
    /// logged-on user reach each other: without it, a normal start could not
    /// open the objects of a copy that runs as administrator.
    struct Access(PSECURITY_DESCRIPTOR);

    impl Access {
        fn new() -> windows::core::Result<Self> {
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            // SAFETY: the text is a constant and `descriptor` outlives the call.
            unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    w!("D:(A;;GA;;;IU)(A;;GA;;;SY)S:(ML;;NW;;;ME)"),
                    SDDL_REVISION_1,
                    &mut descriptor,
                    None,
                )?;
            }
            Ok(Self(descriptor))
        }
    }

    impl Drop for Access {
        fn drop(&mut self) {
            // SAFETY: allocated by the conversion above, freed once.
            let _ = unsafe { LocalFree(Some(HLOCAL(self.0 .0))) };
        }
    }

    pub struct Gate {
        _presence: Object,
        /// Set by a second start: come to the front.
        show: Object,
        /// Set by the open copy: done.
        shown: Object,
    }

    pub struct Reply<'a>(&'a Object);

    impl Reply<'_> {
        pub fn send(self) {
            // SAFETY: the handle is open.
            let _ = unsafe { SetEvent(self.0 .0) };
        }
    }

    impl Gate {
        /// Announce this copy. The flag tells whether it is the only one.
        pub fn open(name: &str) -> io::Result<(Self, bool)> {
            let access = Access::new()?;
            let attributes = SECURITY_ATTRIBUTES {
                nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: access.0 .0,
                bInheritHandle: false.into(),
            };
            let named = |part: &str| HSTRING::from(format!("Local\\{name}{part}"));
            // SAFETY: names and attributes outlive the calls. The error code is
            // read right after the call that sets it.
            unsafe {
                let presence = CreateMutexW(Some(&attributes), false, &named(""))?;
                let alone = GetLastError() != ERROR_ALREADY_EXISTS;
                let presence = Object(presence);
                let show = CreateEventW(Some(&attributes), false, false, &named("-show"))?;
                let show = Object(show);
                let shown = CreateEventW(Some(&attributes), false, false, &named("-shown"))?;
                let shown = Object(shown);
                let gate = Self {
                    _presence: presence,
                    show,
                    shown,
                };
                Ok((gate, alone))
            }
        }

        /// Ask the open copy to come to the front; `true` once it did.
        pub fn ask(&self, wait: Duration) -> bool {
            // SAFETY: the handles are open.
            unsafe {
                // This start was the user's last action, so Windows lets it hand
                // over the right to take the front.
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                let _ = ResetEvent(self.shown.0);
                SetEvent(self.show.0).is_ok()
                    && WaitForSingleObject(self.shown.0, wait.as_millis() as u32) == WAIT_OBJECT_0
            }
        }

        /// Report every request of another start. Returns only on failure.
        pub fn listen<'a>(&'a self, on_show: impl Fn(Reply<'a>)) -> io::Result<()> {
            // SAFETY: the handle is open.
            while unsafe { WaitForSingleObject(self.show.0, INFINITE) } == WAIT_OBJECT_0 {
                on_show(Reply(&self.shown));
            }
            Err(io::Error::last_os_error())
        }
    }
}

#[cfg(target_os = "macos")]
use file_gate::Gate;
#[cfg(not(any(windows, target_os = "macos")))]
use socket_gate::Gate;

/// Abstract Unix socket: the kernel removes it together with the process.
#[cfg(not(any(windows, target_os = "macos")))]
mod socket_gate {
    use std::io::{self, Read as _, Write as _};
    use std::os::linux::net::SocketAddrExt as _;
    use std::os::unix::net::{SocketAddr, UnixListener, UnixStream};
    use std::time::Duration;

    pub struct Gate {
        address: SocketAddr,
        /// `None` when another copy already listens.
        listener: Option<UnixListener>,
    }

    pub struct Reply(UnixStream);

    impl Reply {
        pub fn send(mut self) {
            let _ = self.0.write_all(&[1]);
        }
    }

    impl Gate {
        /// Announce this copy. The flag tells whether it is the only one.
        pub fn open(name: &str) -> io::Result<(Self, bool)> {
            let address = SocketAddr::from_abstract_name(name)?;
            let listener = match UnixListener::bind_addr(&address) {
                Ok(listener) => Some(listener),
                Err(err) if err.kind() == io::ErrorKind::AddrInUse => None,
                Err(err) => return Err(err),
            };
            let alone = listener.is_some();
            Ok((Self { address, listener }, alone))
        }

        /// Ask the open copy to come to the front; `true` once it did.
        pub fn ask(&self, wait: Duration) -> bool {
            let answer = || -> io::Result<()> {
                let mut stream = UnixStream::connect_addr(&self.address)?;
                stream.set_read_timeout(Some(wait))?;
                stream.read_exact(&mut [0])
            };
            answer().is_ok()
        }

        /// Report every request of another start. Returns only on failure.
        pub fn listen(&self, on_show: impl Fn(Reply)) -> io::Result<()> {
            let Some(listener) = &self.listener else {
                return Ok(());
            };
            loop {
                on_show(Reply(listener.accept()?.0));
            }
        }
    }
}

/// macOS has no abstract sockets: a locked file tells that a copy is open, the
/// system unlocks it when the process ends. A socket beside it takes requests.
#[cfg(target_os = "macos")]
mod file_gate {
    use std::fs::{File, TryLockError};
    use std::io::{self, Read as _, Write as _};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    pub struct Gate {
        socket: PathBuf,
        /// `None` when another copy already listens.
        own: Option<(File, UnixListener)>,
    }

    pub struct Reply(UnixStream);

    impl Reply {
        pub fn send(mut self) {
            let _ = self.0.write_all(&[1]);
        }
    }

    /// Only the user can write there. Not the temporary folder: files that are
    /// not used for some days disappear from it. The path of a socket may have
    /// about 100 characters, so not the data folder either.
    fn folder() -> PathBuf {
        std::env::var_os("HOME")
            .map(|home| Path::new(&home).join("Library/Caches"))
            .filter(|dir| dir.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    }

    impl Gate {
        /// Announce this copy. The flag tells whether it is the only one.
        pub fn open(name: &str) -> io::Result<(Self, bool)> {
            let socket = folder().join(name);
            let lock = File::options()
                .create(true)
                .truncate(false)
                .write(true)
                .open(folder().join(format!("{name}.lock")))?;
            let own = match lock.try_lock() {
                Ok(()) => {
                    // Left by a copy that has ended.
                    match std::fs::remove_file(&socket) {
                        Err(err) if err.kind() != io::ErrorKind::NotFound => return Err(err),
                        _ => {}
                    }
                    Some((lock, UnixListener::bind(&socket)?))
                }
                Err(TryLockError::WouldBlock) => None,
                Err(TryLockError::Error(err)) => return Err(err),
            };
            let alone = own.is_some();
            Ok((Self { socket, own }, alone))
        }

        /// Ask the open copy to come to the front; `true` once it did.
        pub fn ask(&self, wait: Duration) -> bool {
            let answer = || -> io::Result<()> {
                let mut stream = UnixStream::connect(&self.socket)?;
                stream.set_read_timeout(Some(wait))?;
                stream.read_exact(&mut [0])
            };
            if answer().is_ok() {
                return true;
            }
            // A refused connection fails at once: do not ask without a pause.
            std::thread::sleep(Duration::from_millis(20));
            false
        }

        /// Report every request of another start. Returns only on failure.
        pub fn listen(&self, on_show: impl Fn(Reply)) -> io::Result<()> {
            let Some((_, listener)) = &self.own else {
                return Ok(());
            };
            loop {
                on_show(Reply(listener.accept()?.0));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_name() -> String {
        format!("RustRemote-test-{}", uuid::Uuid::new_v4().simple())
    }

    const SHORT: Duration = Duration::from_millis(600);

    /// Leaves the gate open for the rest of the test run, like a running app.
    fn running_copy(name: &str, answers: bool) {
        let (gate, alone) = Gate::open(name).unwrap();
        assert!(alone);
        let gate: &'static Gate = Box::leak(Box::new(gate));
        std::thread::spawn(move || {
            gate.listen(|reply| {
                if answers {
                    reply.send();
                }
            })
        });
    }

    #[test]
    fn the_first_start_goes_on_without_reading_the_setting() {
        let gate = enter(&unique_name(), || panic!("not needed"), SHORT).unwrap();
        assert!(gate.is_some());
    }

    #[test]
    fn a_second_start_ends_once_the_open_copy_answers() {
        let name = unique_name();
        running_copy(&name, true);
        assert!(enter(&name, || true, PATIENCE).unwrap().is_none());
        // And again: the request is not used up.
        assert!(enter(&name, || true, PATIENCE).unwrap().is_none());
    }

    #[test]
    fn a_second_start_goes_on_when_the_setting_is_off() {
        let name = unique_name();
        running_copy(&name, true);
        assert!(enter(&name, || false, PATIENCE).unwrap().is_some());
    }

    #[test]
    fn a_copy_that_does_not_answer_does_not_keep_the_user_out() {
        let name = unique_name();
        running_copy(&name, false);
        let start = Instant::now();
        assert!(enter(&name, || true, SHORT).unwrap().is_some());
        assert!(start.elapsed() >= SHORT);
    }

    #[test]
    fn a_start_takes_over_from_a_copy_that_was_closing() {
        let name = unique_name();
        let (closing, _) = Gate::open(&name).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(SHORT);
            drop(closing);
        });
        let start = Instant::now();
        assert!(enter(&name, || true, PATIENCE).unwrap().is_some());
        assert!(start.elapsed() < PATIENCE);
    }

    #[test]
    fn an_updated_copy_waits_for_the_old_one_without_calling_it() {
        let name = unique_name();
        let (closing, _) = Gate::open(&name).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(SHORT);
            drop(closing);
        });
        let start = Instant::now();
        take_over(&name, || true, PATIENCE).unwrap();
        assert!(start.elapsed() >= SHORT && start.elapsed() < PATIENCE);
        // One that never ends does not keep the user out.
        let name = unique_name();
        running_copy(&name, true);
        take_over(&name, || true, SHORT).unwrap();
        // Several copies are allowed: no reason to wait.
        let start = Instant::now();
        take_over(&name, || false, PATIENCE).unwrap();
        assert!(start.elapsed() < SHORT);
    }

    #[test]
    fn copies_with_other_data_do_not_meet() {
        let dir = std::env::temp_dir();
        assert_eq!(gate_name(&dir), gate_name(&dir.join(".")));
        assert_ne!(gate_name(&dir), gate_name(&dir.join("other")));
    }
}
