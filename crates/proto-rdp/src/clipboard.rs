//! CLIPRDR (clipboard redirection) for embedded Mode A sessions.
//!
//! Text (`CF_UNICODETEXT`) and files (`FileGroupDescriptorW` + file contents
//! streams). The backend never touches the OS clipboard itself: it turns
//! IronRDP callbacks into [`ClipboardSignal`]s that the session loop answers
//! through [`signal_messages`], and the host application bridges text and
//! file lists to and from the local clipboard. Clipboard contents are never
//! logged; only PDU names, counts and sizes.
//!
//! Files copied on the server stay there: only their list is fetched and handed
//! to the host application as [`RemoteFiles`]. Another session can offer that
//! list to its own server, and a paste there is answered with parts read from
//! the first server at that moment, through memory (see [`crate::relay`]).
//! For a paste on this computer the user asks for the files; they are then
//! downloaded into a per-session temporary folder and offered to the local
//! clipboard as a file list.

use std::collections::{HashMap, VecDeque};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ironrdp::cliprdr::backend::CliprdrBackend;
use ironrdp::cliprdr::is_windows_device_name;
use ironrdp::cliprdr::pdu::{
    ClipboardFileAttributes, ClipboardFormat, ClipboardFormatId, ClipboardFormatName,
    ClipboardGeneralCapabilityFlags, FileContentsFlags, FileContentsRequest, FileContentsResponse,
    FileDescriptor, FormatDataRequest, FormatDataResponse, LockDataId,
};
use ironrdp::cliprdr::CliprdrClient;
use ironrdp::svc::SvcMessage;
use serde::Serialize;
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::relay::{is_folder, RelayRequest, RelaySource, RemoteFiles, Reply};

/// Bytes requested per file contents range request. The picture of the server
/// waits behind each part, so a slow connection gets smaller ones.
const CHUNK_SIZE: u32 = 1024 * 1024;
const MIN_CHUNK_SIZE: u32 = 64 * 1024;
/// How long one part should take.
const CHUNK_TIME: Duration = Duration::from_millis(200);
/// Largest range we serve to the server in one response.
const MAX_SERVE_CHUNK: u32 = 8 * 1024 * 1024;
/// Largest reassembled clipboard message accepted from the server.
const MAX_MESSAGE_SIZE: usize = 16 * 1024 * 1024;
/// Upper bound for one remote copy downloaded to the local disk.
const MAX_DOWNLOAD_BYTES: u64 = 4 * 1024 * 1024 * 1024;
/// Upper bound for entries announced for one local file copy.
const MAX_LOCAL_ENTRIES: usize = 10_000;
/// Seconds between 1601-01-01 (Windows FILETIME epoch) and 1970-01-01.
const FILETIME_UNIX_OFFSET_SECS: u64 = 11_644_473_600;

/// The server never says when it stops reading our files (e.g. the user pressed
/// Cancel in Explorer there), so a copy without requests for this long is over.
const UPLOAD_IDLE: Duration = Duration::from_secs(30);
/// After a cancelled upload, requests are refused until none came for this long.
const REFUSE_IDLE: Duration = Duration::from_secs(5);

/// Which way files are copied.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferDirection {
    /// Copied on the server, downloaded to this computer.
    RemoteToLocal,
    /// Copied on this computer, read by the server.
    LocalToRemote,
}

/// Step of a file copy a [`FileTransfer`] reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TransferState {
    /// The copy began (or went on after a long pause).
    Started,
    /// Another part arrived.
    Progress,
    /// Files were copied on the server and wait there; nothing is copied yet.
    Offered,
    /// Every file was copied.
    Done,
    /// At least one file could not be copied.
    Failed,
    /// Stopped by the user, replaced by a new copy or abandoned by the server.
    Cancelled,
}

/// Progress of a clipboard file copy. Bytes count all files of the copy.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileTransfer {
    /// Which way the files go.
    pub direction: TransferDirection,
    /// Name of the current file, without its folder.
    pub file_name: String,
    /// Position of the current file, from 1 to `file_count`.
    pub file_index: usize,
    /// Number of files, folders not counted.
    pub file_count: usize,
    /// Bytes copied so far.
    pub bytes_transferred: u64,
    /// Bytes to copy; `None` while the server has not told every size.
    pub total_bytes: Option<u64>,
    /// What happened.
    pub state: TransferState,
}

/// Work the session loop must do on behalf of the clipboard channel.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClipboardSignal {
    /// Server sent MonitorReady: send the initial Capabilities + FormatList batch.
    Initialize,
    /// Channel is ready or local content changed: announce local content.
    AnnounceLocal,
    /// Server copied something: fetch files if offered, else text if offered.
    RemoteCopy {
        /// `CF_UNICODETEXT` is available.
        text: bool,
        /// Format id of `FileGroupDescriptorW`, if offered.
        files: Option<ClipboardFormatId>,
    },
    /// Server wants our data in this format.
    DataRequested(ClipboardFormatId),
    /// Text received from the server's clipboard.
    RemoteText(String),
    /// File list received from the server's clipboard.
    RemoteFileList(Vec<FileDescriptor>),
    /// Server wants (part of) one of our local files.
    FileContentsRequested(FileContentsRequest),
    /// Another session wants part of a file copied on this server.
    RelayRequested(RelayRequest),
    /// The server of another session answered a [`RelayRequest`] of ours.
    RelayAnswered {
        /// Number of the request.
        ticket: u32,
        /// `None` when it could not be read.
        data: Option<Vec<u8>>,
    },
    /// Download the files on the server's clipboard to this computer.
    Fetch,
    /// Tell our server that a file contents request cannot be answered any more.
    Refuse {
        /// Stream of that request.
        stream_id: u32,
    },
    /// Server answered one of our file contents requests.
    FileContentsReceived {
        /// Stream the response belongs to.
        stream_id: u32,
        /// The server could not provide the data.
        is_error: bool,
        /// Response payload (size or file bytes).
        data: Vec<u8>,
    },
}

/// Something the host application must put on the local clipboard.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ClipOutput {
    /// Text copied on the server.
    Text(String),
    /// Files copied on the server, downloaded to these local paths.
    Files(Vec<PathBuf>),
    /// Progress of a file copy, for display.
    Transfer(FileTransfer),
    /// Files were copied on the server; nothing is downloaded yet.
    Offered(RemoteFiles),
    /// The files offered last are no longer on the server's clipboard.
    Withdrawn,
}

/// `CliprdrBackend` forwarding to the session loop.
#[derive(Debug)]
pub(crate) struct ChannelBackend {
    tx: mpsc::UnboundedSender<ClipboardSignal>,
}

impl ChannelBackend {
    pub(crate) fn new(tx: mpsc::UnboundedSender<ClipboardSignal>) -> Self {
        Self { tx }
    }

    fn send(&self, signal: ClipboardSignal) {
        let _ = self.tx.send(signal);
    }
}

ironrdp::core::impl_as_any!(ChannelBackend);

/// The text format we exchange.
pub(crate) fn text_formats() -> [ClipboardFormat; 1] {
    [ClipboardFormat::new(ClipboardFormatId::CF_UNICODETEXT)]
}

/// Decode a `CF_UNICODETEXT` payload (UTF-16LE, NUL-terminated) and normalise
/// Windows line endings for the local side.
pub(crate) fn decode_remote_text(response: &FormatDataResponse<'_>) -> Option<String> {
    if response.is_error() {
        return None;
    }
    let text = response.to_unicode_string().ok()?;
    Some(text.trim_end_matches('\0').replace("\r\n", "\n"))
}

/// Encode local text for the server (CRLF line endings, UTF-16LE + NUL).
pub(crate) fn encode_local_text(text: &str) -> FormatDataResponse<'static> {
    let normalized = text.replace("\r\n", "\n").replace('\n', "\r\n");
    FormatDataResponse::new_unicode_string(&normalized)
}

/// What the local clipboard currently offers to the server.
#[derive(Debug)]
enum LocalClip {
    Text(String),
    Files(LocalFiles),
}

/// Local files announced to the server; `entries[i]` answers `lindex == i`.
#[derive(Debug)]
struct LocalFiles {
    roots: Vec<PathBuf>,
    entries: Vec<LocalEntry>,
    /// The files are on the server of another session, not on this computer.
    relay: Option<RelaySource>,
}

#[derive(Debug)]
struct LocalEntry {
    /// Empty for files of another session.
    path: PathBuf,
    descriptor: FileDescriptor,
}

impl LocalFiles {
    /// Walk the copied paths (directories recursively, symlinks skipped).
    fn collect(roots: Vec<PathBuf>) -> Self {
        let mut entries = Vec::new();
        for root in &roots {
            walk_local(root, None, &mut entries);
        }
        Self {
            roots,
            entries,
            relay: None,
        }
    }

    /// Files copied on the server of another session.
    fn relayed(files: &RemoteFiles) -> Self {
        let (source, descriptors) = RelaySource::new(files);
        Self {
            roots: Vec::new(),
            entries: descriptors
                .into_iter()
                .map(|descriptor| LocalEntry {
                    path: PathBuf::new(),
                    descriptor,
                })
                .collect(),
            relay: Some(source),
        }
    }

    fn descriptors(&self) -> Vec<FileDescriptor> {
        self.entries.iter().map(|e| e.descriptor.clone()).collect()
    }

    /// Answer a file contents request from the server.
    fn serve(&self, request: &FileContentsRequest) -> FileContentsResponse<'static> {
        let stream_id = request.stream_id;
        let entry = usize::try_from(request.index)
            .ok()
            .and_then(|i| self.entries.get(i));
        let Some(entry) = entry else {
            return FileContentsResponse::new_error(stream_id);
        };
        if request.flags.contains(FileContentsFlags::SIZE) {
            return match fs::metadata(&entry.path) {
                Ok(meta) => FileContentsResponse::new_size_response(stream_id, meta.len()),
                Err(_) => FileContentsResponse::new_error(stream_id),
            };
        }
        match read_range(
            &entry.path,
            request.position,
            request.requested_size.min(MAX_SERVE_CHUNK),
        ) {
            Ok(data) => FileContentsResponse::new_data_response(stream_id, data),
            Err(err) => {
                warn!(error = %err, "cliprdr: could not read local file for the server");
                FileContentsResponse::new_error(stream_id)
            }
        }
    }
}

fn walk_local(path: &Path, parent: Option<&str>, out: &mut Vec<LocalEntry>) {
    if out.len() >= MAX_LOCAL_ENTRIES {
        return;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return;
    };
    if meta.file_type().is_symlink() {
        return;
    }
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let mut descriptor = FileDescriptor::new(name);
    if let Some(parent) = parent {
        descriptor = descriptor.with_relative_path(parent);
    }
    if let Some(time) = meta.modified().ok().and_then(filetime) {
        descriptor = descriptor.with_last_write_time(time);
    }
    if meta.is_dir() {
        out.push(LocalEntry {
            path: path.to_path_buf(),
            descriptor: descriptor.with_attributes(ClipboardFileAttributes::DIRECTORY),
        });
        let child_parent = match parent {
            Some(p) => format!("{p}\\{name}"),
            None => name.to_owned(),
        };
        let Ok(children) = fs::read_dir(path) else {
            return;
        };
        let mut children: Vec<PathBuf> = children.flatten().map(|e| e.path()).collect();
        children.sort();
        for child in children {
            walk_local(&child, Some(&child_parent), out);
        }
    } else if meta.is_file() {
        out.push(LocalEntry {
            path: path.to_path_buf(),
            descriptor: descriptor
                .with_attributes(ClipboardFileAttributes::ARCHIVE)
                .with_file_size(meta.len()),
        });
    }
}

/// Convert a timestamp to a Windows FILETIME (100 ns ticks since 1601).
fn filetime(time: SystemTime) -> Option<u64> {
    let since_unix = time.duration_since(UNIX_EPOCH).ok()?;
    let secs = since_unix
        .as_secs()
        .checked_add(FILETIME_UNIX_OFFSET_SECS)?;
    secs.checked_mul(10_000_000)?
        .checked_add(u64::from(since_unix.subsec_nanos() / 100))
}

fn read_range(path: &Path, position: u64, len: u32) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(position))?;
    let mut buf = Vec::new();
    file.take(u64::from(len)).read_to_end(&mut buf)?;
    Ok(buf)
}

/// Map a remote (already sanitised) file entry to a path below `base`,
/// rejecting anything that could escape it or name a device.
pub(crate) fn safe_local_path(base: &Path, descriptor: &FileDescriptor) -> Option<PathBuf> {
    let mut path = base.to_path_buf();
    let parts = descriptor
        .relative_path
        .iter()
        .flat_map(|p| p.split(['\\', '/']))
        .chain(std::iter::once(descriptor.name.as_str()));
    let mut any = false;
    for part in parts {
        if part.is_empty() {
            continue;
        }
        let candidate = Path::new(part);
        let normal = candidate.components().count() == 1
            && matches!(candidate.components().next(), Some(Component::Normal(_)));
        if !normal || part.contains(':') || is_windows_device_name(part) {
            return None;
        }
        path.push(part);
        any = true;
    }
    any.then_some(path)
}

/// Our files being read by the server.
#[derive(Debug)]
struct Upload {
    /// Bytes served per entry, up to its size.
    served: Vec<u64>,
    /// Entry of the latest request.
    current: usize,
    last_request: Instant,
    /// `false` after [`UPLOAD_IDLE`]; a later request goes on where it stopped.
    active: bool,
}

impl Upload {
    fn progress(&self, files: &LocalFiles, state: TransferState) -> FileTransfer {
        let is_file = |e: &&LocalEntry| !is_folder(&e.descriptor);
        let sizes = files.entries.iter().filter(is_file);
        FileTransfer {
            direction: TransferDirection::LocalToRemote,
            file_name: files
                .entries
                .get(self.current)
                .map(|e| e.descriptor.name.clone())
                .unwrap_or_default(),
            file_index: files
                .entries
                .iter()
                .take(self.current + 1)
                .filter(is_file)
                .count(),
            file_count: files.entries.iter().filter(is_file).count(),
            bytes_transferred: self.served.iter().sum(),
            total_bytes: sizes.map(|e| e.descriptor.file_size).sum(),
            state,
        }
    }
}

/// Size of the next part after one of `len` bytes took `took`.
fn next_chunk(len: u64, took: Duration) -> u32 {
    let next = u128::from(len) * CHUNK_TIME.as_millis() / took.as_millis().max(1);
    u32::try_from(next)
        .unwrap_or(CHUNK_SIZE)
        .clamp(MIN_CHUNK_SIZE, CHUNK_SIZE)
}

/// One file being downloaded from the server.
#[derive(Debug)]
struct Job {
    index: i32,
    name: String,
    /// Position among the files, from 1.
    number: usize,
    path: PathBuf,
    size: Option<u64>,
}

#[derive(Debug)]
struct Active {
    job: Job,
    file: File,
    position: u64,
    stream_id: u32,
}

/// Download of a remote file copy into a local temporary folder.
#[derive(Debug)]
struct Download {
    /// Folder of this copy.
    dir: PathBuf,
    roots: Vec<PathBuf>,
    jobs: VecDeque<Job>,
    active: Option<Active>,
    failed: usize,
    file_count: usize,
    /// Sum of the known sizes, and how many files have none yet.
    known_bytes: u64,
    unknown_sizes: usize,
    received: u64,
    /// Name and position of the latest file, for progress reports.
    current: (String, usize),
    /// Size of the next part, and when the last one was asked for.
    chunk: u32,
    asked: Instant,
}

impl Download {
    fn progress(&self, state: TransferState) -> FileTransfer {
        FileTransfer {
            direction: TransferDirection::RemoteToLocal,
            file_name: self.current.0.clone(),
            file_index: self.current.1,
            file_count: self.file_count,
            bytes_transferred: self.received,
            total_bytes: (self.unknown_sizes == 0).then_some(self.known_bytes),
            state,
        }
    }

    /// A file failed: its bytes no longer count, or the copy would never reach 100%.
    fn give_up(&mut self, size: Option<u64>, received: u64) {
        self.failed += 1;
        self.received = self.received.saturating_sub(received);
        match size {
            Some(size) => self.known_bytes = self.known_bytes.saturating_sub(size),
            None => self.unknown_sizes = self.unknown_sizes.saturating_sub(1),
        }
    }

    /// Prepare folders and the job list for a remote file list.
    fn start(base: &Path, files: &[FileDescriptor]) -> Option<Self> {
        let total: u64 = files.iter().filter_map(|f| f.file_size).sum();
        if total > MAX_DOWNLOAD_BYTES {
            warn!(
                bytes = total,
                "cliprdr: remote file copy too large, not downloaded"
            );
            return None;
        }
        if let Err(err) = create_private(base) {
            warn!(error = %err, "cliprdr: cannot create download folder");
            return None;
        }
        let mut roots = Vec::new();
        let mut jobs = VecDeque::new();
        for (index, descriptor) in files.iter().enumerate() {
            let Some(path) = safe_local_path(base, descriptor) else {
                warn!("cliprdr: skipping remote file with an unsafe name");
                continue;
            };
            let Ok(index) = i32::try_from(index) else {
                break;
            };
            if let Ok(rel) = path.strip_prefix(base) {
                if let Some(Component::Normal(first)) = rel.components().next() {
                    let root = base.join(first);
                    if !roots.contains(&root) {
                        roots.push(root);
                    }
                }
            }
            let is_dir = descriptor
                .attributes
                .is_some_and(|a| a.contains(ClipboardFileAttributes::DIRECTORY));
            if is_dir {
                let _ = fs::create_dir_all(&path);
            } else {
                jobs.push_back(Job {
                    index,
                    name: descriptor.name.clone(),
                    number: jobs.len() + 1,
                    path,
                    size: descriptor.file_size,
                });
            }
        }
        debug!(
            files = jobs.len(),
            bytes = total,
            "cliprdr: downloading remote files"
        );
        Some(Self {
            dir: base.to_path_buf(),
            roots,
            active: None,
            failed: 0,
            file_count: jobs.len(),
            known_bytes: jobs.iter().filter_map(|j| j.size).sum(),
            unknown_sizes: jobs.iter().filter(|j| j.size.is_none()).count(),
            received: 0,
            chunk: CHUNK_SIZE,
            asked: Instant::now(),
            current: jobs
                .front()
                .map(|j| (j.name.clone(), j.number))
                .unwrap_or_default(),
            jobs,
        })
    }
}

/// What this computer's own clipboard held when it was last looked at.
#[derive(Debug, PartialEq, Eq)]
enum Seen {
    Text(String),
    Files(Vec<PathBuf>),
}

impl Seen {
    fn of(clip: &LocalClip) -> Option<Self> {
        match clip {
            LocalClip::Text(text) => Some(Self::Text(text.clone())),
            LocalClip::Files(files) if files.relay.is_none() => {
                Some(Self::Files(files.roots.clone()))
            }
            LocalClip::Files(_) => None,
        }
    }
}

/// Clipboard state owned by the session loop.
#[derive(Debug)]
pub(crate) struct ClipState {
    local: Option<LocalClip>,
    /// Looking at an unchanged clipboard again must not replace files offered
    /// by another session, nor what was copied on the server meanwhile.
    seen: Option<Seen>,
    /// Queue of this very session, for steps that have to follow later.
    queue: mpsc::UnboundedSender<ClipboardSignal>,
    /// Files on the server's clipboard, as announced by it.
    offered: Option<Vec<FileDescriptor>>,
    /// Number of the latest [`Self::offered`]; requests for older ones fail.
    offer: u32,
    /// Requests of other sessions the server has not answered yet, by stream.
    relays: HashMap<u32, Reply>,
    next_ticket: u32,
    /// Clipboard content that arrived while the server still reads our files,
    /// and whether the server must be told about it (not if it came from there).
    pending: Option<(LocalClip, bool)>,
    upload: Option<Upload>,
    /// Set after a cancelled upload: time of the last refused request.
    refusing: Option<Instant>,
    download: Option<Download>,
    download_dir: PathBuf,
    /// Number of the latest download; each has its own folder.
    copies: u32,
    next_stream_id: u32,
    outputs: Vec<ClipOutput>,
}

impl ClipState {
    /// `download_dir` receives files copied on the server, one folder per copy.
    /// `queue` leads back to the loop that owns this state.
    pub(crate) fn new(
        download_dir: PathBuf,
        queue: mpsc::UnboundedSender<ClipboardSignal>,
    ) -> Self {
        Self {
            local: None,
            seen: None,
            queue,
            offered: None,
            offer: 0,
            relays: HashMap::new(),
            next_ticket: 1,
            pending: None,
            upload: None,
            refusing: None,
            download: None,
            download_dir,
            copies: 0,
            next_stream_id: 1,
            outputs: Vec::new(),
        }
    }

    /// Record local text; returns `false` when it is what we already offer.
    pub(crate) fn set_local_text(&mut self, text: String) -> bool {
        if matches!(&self.local, Some(LocalClip::Text(t)) if *t == text) {
            self.seen = Some(Seen::Text(text));
            self.pending = None;
            return false;
        }
        if matches!(&self.seen, Some(Seen::Text(t)) if *t == text) {
            return false;
        }
        self.seen = Some(Seen::Text(text.clone()));
        self.offer_local(LocalClip::Text(text))
    }

    /// Offer files copied on the server of another session, or take that offer
    /// back with `None`. Returns whether the server must be told.
    pub(crate) fn set_relayed(&mut self, files: Option<&RemoteFiles>) -> bool {
        if let Some(files) = files {
            return self.offer_local(LocalClip::Files(LocalFiles::relayed(files)));
        }
        let relayed = |clip: &LocalClip| matches!(clip, LocalClip::Files(f) if f.relay.is_some());
        if self.pending.as_ref().is_some_and(|(c, _)| relayed(c)) {
            self.pending = None;
        }
        if !self.local.as_ref().is_some_and(relayed) {
            return false;
        }
        // Its last parts cannot be read any more: nothing to wait for.
        self.cancel_transfer(TransferDirection::LocalToRemote, Instant::now());
        self.refusing = None;
        let own = self.own_clip();
        self.offer_local(own)
    }

    /// What this computer's own clipboard holds.
    fn own_clip(&self) -> LocalClip {
        match &self.seen {
            Some(Seen::Text(text)) => LocalClip::Text(text.clone()),
            Some(Seen::Files(paths)) => LocalClip::Files(LocalFiles::collect(paths.clone())),
            None => LocalClip::Text(String::new()),
        }
    }

    /// Something was copied on the server: files of another session are no
    /// longer on its clipboard, and taking them back must not touch the new content.
    fn forget_relayed(&mut self) {
        let clip = self
            .pending
            .as_ref()
            .map(|(c, _)| c)
            .or(self.local.as_ref());
        if !matches!(clip, Some(LocalClip::Files(f)) if f.relay.is_some()) {
            return;
        }
        let own = self.own_clip();
        if self.uploading() {
            self.pending = Some((own, false));
        } else {
            self.upload = None;
            self.replace_local(own);
        }
    }

    /// The files on the server's clipboard are gone or cannot be read any more.
    fn withdraw(&mut self) {
        self.offer = self.offer.wrapping_add(1);
        // Dropping a reply answers it with a failure.
        self.relays.clear();
        if self.offered.take().is_some() {
            self.outputs.push(ClipOutput::Withdrawn);
        }
    }

    /// Download the files on the server's clipboard, for a paste on this computer.
    pub(crate) fn fetch(&mut self) -> bool {
        self.offered.is_some() && self.queue.send(ClipboardSignal::Fetch).is_ok()
    }

    /// Replace what we offer. Requests still waiting for another session get an answer.
    fn replace_local(&mut self, clip: LocalClip) {
        self.refuse_waiting();
        self.local = Some(clip);
    }

    fn refuse_waiting(&mut self) {
        let Some(LocalClip::Files(LocalFiles {
            relay: Some(relay), ..
        })) = &mut self.local
        else {
            return;
        };
        for request in relay.stop() {
            let _ = self.queue.send(ClipboardSignal::Refuse {
                stream_id: request.stream_id,
            });
        }
    }

    fn waiting(&self) -> bool {
        matches!(&self.local, Some(LocalClip::Files(LocalFiles { relay: Some(r), .. })) if r.is_waiting())
    }

    /// Offer new local content, or keep it for later while the server is still
    /// reading the old files: it asks for them by position only, so it would
    /// get the wrong data under the old names.
    fn offer_local(&mut self, clip: LocalClip) -> bool {
        if self.uploading() {
            self.pending = Some((clip, true));
            return false;
        }
        self.upload = None;
        self.refusing = None;
        self.replace_local(clip);
        true
    }

    /// Remember content that came from the server, so it is not echoed back.
    fn remember_remote(&mut self, clip: LocalClip) {
        self.seen = Seen::of(&clip);
        if self.uploading() {
            self.pending = Some((clip, false));
        } else {
            self.upload = None;
            self.replace_local(clip);
        }
    }

    fn uploading(&self) -> bool {
        self.upload.as_ref().is_some_and(|u| u.active)
    }

    /// Take over content copied during an upload that is over now. Returns
    /// whether the caller must announce it.
    pub(crate) fn apply_pending(&mut self) -> bool {
        if self.uploading() {
            return false;
        }
        let Some((clip, announce)) = self.pending.take() else {
            return false;
        };
        // `refusing` stays: late requests still mean the cancelled files.
        self.upload = None;
        self.replace_local(clip);
        announce
    }

    /// Hand a finished download to the local clipboard.
    fn offer_download(&mut self, done: &Download) {
        // A file that failed is not there: it would make the paste fail.
        let roots: Vec<PathBuf> = done.roots.iter().filter(|r| r.exists()).cloned().collect();
        if roots.is_empty() {
            let _ = fs::remove_dir_all(&done.dir);
            return;
        }
        // Until now the clipboard could still hold the previous copy.
        for entry in fs::read_dir(&self.download_dir).into_iter().flatten() {
            if let Some(old) = entry.ok().map(|e| e.path()).filter(|p| *p != done.dir) {
                let _ = fs::remove_dir_all(old);
            }
        }
        self.remember_remote(LocalClip::Files(LocalFiles {
            roots: roots.clone(),
            entries: Vec::new(),
            relay: None,
        }));
        self.outputs.push(ClipOutput::Files(roots));
    }

    /// Whether a tick is needed to notice that the server stopped reading.
    pub(crate) fn needs_tick(&self) -> bool {
        self.uploading()
    }

    /// Everything queued was sent: the server's thinking time starts now.
    pub(crate) fn sent(&mut self, now: Instant) {
        if let Some(upload) = &mut self.upload {
            upload.last_request = now;
        }
    }

    /// End an upload the server has silently given up.
    pub(crate) fn tick(&mut self, now: Instant) {
        // The other server is the slow one.
        if self.waiting() {
            return;
        }
        if let (Some(upload), Some(LocalClip::Files(files))) = (&mut self.upload, &self.local) {
            if upload.active && now.duration_since(upload.last_request) >= UPLOAD_IDLE {
                upload.active = false;
                let event = upload.progress(files, TransferState::Cancelled);
                self.outputs.push(ClipOutput::Transfer(event));
            }
        }
    }

    /// Stop a running file copy and delete what was downloaded of it.
    pub(crate) fn cancel_transfer(&mut self, direction: TransferDirection, now: Instant) {
        match direction {
            TransferDirection::RemoteToLocal => {
                if let Some(download) = self.download.take() {
                    let event = download.progress(TransferState::Cancelled);
                    // Closes the open file: Windows cannot delete it otherwise.
                    let dir = download.dir.clone();
                    drop(download);
                    let _ = fs::remove_dir_all(dir);
                    self.outputs.push(ClipOutput::Transfer(event));
                }
            }
            TransferDirection::LocalToRemote => {
                self.refuse_waiting();
                let upload = self.upload.take().filter(|u| u.active);
                if let (Some(upload), Some(LocalClip::Files(files))) = (upload, &self.local) {
                    let event = upload.progress(files, TransferState::Cancelled);
                    self.outputs.push(ClipOutput::Transfer(event));
                    self.refusing = Some(now);
                }
            }
        }
    }

    /// Answer the server's request for (part of) a file we offer. `None`: the
    /// part has to come from another session first.
    fn serve(
        &mut self,
        request: &FileContentsRequest,
        now: Instant,
    ) -> Option<FileContentsResponse<'static>> {
        let error = Some(FileContentsResponse::new_error(request.stream_id));
        if let Some(last) = &mut self.refusing {
            if now.duration_since(*last) < REFUSE_IDLE {
                *last = now;
                return error;
            }
            self.refusing = None;
        }
        let Some(LocalClip::Files(files)) = &mut self.local else {
            return error;
        };
        let response = if let Some(relay) = &mut files.relay {
            relay.read(request, &self.queue, &mut self.next_ticket)
        } else {
            Some(files.serve(request))
        };
        let Some(response) = response else {
            self.begin(request, now);
            return None;
        };
        self.count(request, &response, now);
        Some(response)
    }

    /// Entry and size of a request that moves the progress of a copy.
    fn counted(&self, request: &FileContentsRequest) -> Option<(usize, u64)> {
        let Some(LocalClip::Files(files)) = &self.local else {
            return None;
        };
        if request.flags.contains(FileContentsFlags::SIZE) {
            return None;
        }
        let index = usize::try_from(request.index).ok()?;
        let size = files.entries.get(index)?.descriptor.file_size?;
        (size > 0).then_some((index, size))
    }

    /// Note that the server reads our files.
    fn begin(&mut self, request: &FileContentsRequest, now: Instant) {
        let Some((index, _)) = self.counted(request) else {
            return;
        };
        let Some(LocalClip::Files(files)) = &self.local else {
            return;
        };
        // Reading a part again means the files are pasted once more.
        let pasted_again = |u: &Upload| u.served.get(index).is_some_and(|s| *s > request.position);
        if self.upload.as_ref().is_some_and(pasted_again) {
            self.upload = None;
        }
        let upload = self.upload.get_or_insert_with(|| Upload {
            served: vec![0; files.entries.len()],
            current: index,
            last_request: now,
            active: false,
        });
        upload.current = index;
        upload.last_request = now;
        if !upload.active {
            upload.active = true;
            let event = upload.progress(files, TransferState::Started);
            self.outputs.push(ClipOutput::Transfer(event));
        }
    }

    /// Add an answer to the progress of the copy.
    fn count(
        &mut self,
        request: &FileContentsRequest,
        response: &FileContentsResponse<'_>,
        now: Instant,
    ) {
        self.begin(request, now);
        let Some((index, size)) = self.counted(request) else {
            return;
        };
        let (Some(LocalClip::Files(files)), Some(upload)) = (&self.local, &mut self.upload) else {
            return;
        };
        let state = if response.is_error() {
            TransferState::Failed
        } else {
            let sent = response.data().len() as u64;
            // A short answer is the end of a file that shrank meanwhile.
            let at_end = sent < u64::from(request.requested_size.min(MAX_SERVE_CHUNK));
            let end = request.position.saturating_add(sent);
            if let Some(served) = upload.served.get_mut(index) {
                *served = if at_end { size } else { end.min(size) };
            }
            let complete = files.entries.iter().zip(&upload.served).all(|(e, served)| {
                match e.descriptor.file_size {
                    Some(size) => *served >= size,
                    None => is_folder(&e.descriptor),
                }
            });
            if complete {
                TransferState::Done
            } else {
                TransferState::Progress
            }
        };
        let event = upload.progress(files, state);
        self.outputs.push(ClipOutput::Transfer(event));
        if state != TransferState::Progress {
            self.upload = None;
        }
    }

    /// Another server sent a part: answer every request that waited for it.
    fn relayed(
        &mut self,
        ticket: u32,
        data: Option<Vec<u8>>,
        now: Instant,
    ) -> Vec<FileContentsResponse<'static>> {
        let Some(LocalClip::Files(files)) = &mut self.local else {
            return Vec::new();
        };
        let Some(relay) = &mut files.relay else {
            return Vec::new();
        };
        let answers = relay.arrived(ticket, data, &self.queue, &mut self.next_ticket);
        if let Some((entry, size)) = answers.size {
            if let Some(entry) = files.entries.get_mut(entry) {
                entry.descriptor.file_size = Some(size);
            }
        }
        for (request, response) in &answers.ready {
            self.count(request, response, now);
        }
        answers.ready.into_iter().map(|(_, r)| r).collect()
    }

    /// Record local files; returns `false` when they are what we already offer
    /// (including files we just downloaded from the server).
    pub(crate) fn set_local_files(&mut self, paths: Vec<PathBuf>) -> bool {
        if matches!(&self.local, Some(LocalClip::Files(f)) if f.relay.is_none() && f.roots == paths)
        {
            self.seen = Some(Seen::Files(paths));
            self.pending = None;
            return false;
        }
        if matches!(&self.seen, Some(Seen::Files(p)) if *p == paths) {
            return false;
        }
        self.seen = Some(Seen::Files(paths.clone()));
        let files = LocalFiles::collect(paths);
        debug!(
            entries = files.entries.len(),
            "cliprdr: local file list changed"
        );
        self.offer_local(LocalClip::Files(files))
    }

    /// Results for the local clipboard produced by the last steps.
    pub(crate) fn take_outputs(&mut self) -> Vec<ClipOutput> {
        std::mem::take(&mut self.outputs)
    }

    fn local_text(&self) -> Option<&str> {
        match &self.local {
            Some(LocalClip::Text(t)) => Some(t),
            _ => None,
        }
    }

    fn stream_id(&mut self) -> u32 {
        let id = self.next_stream_id;
        self.next_stream_id = self.next_stream_id.wrapping_add(1).max(1);
        id
    }

    /// Issue the next file contents request of the running download, or
    /// finish it. Requests rejected by the channel come back as error
    /// responses through the backend, so their errors are only logged here.
    fn pump_download(&mut self, cliprdr: &mut CliprdrClient) -> Vec<SvcMessage> {
        loop {
            let stream_id = self.stream_id();
            let Some(download) = self.download.as_mut() else {
                return Vec::new();
            };
            if download.active.is_none() {
                let Some(job) = download.jobs.pop_front() else {
                    let Some(done) = self.download.take() else {
                        return Vec::new();
                    };
                    debug!(failed = done.failed, "cliprdr: remote files downloaded");
                    // The files go first: the end of the copy is the promise that
                    // they can be pasted.
                    self.offer_download(&done);
                    self.outputs
                        .push(ClipOutput::Transfer(done.progress(if done.failed == 0 {
                            TransferState::Done
                        } else {
                            TransferState::Failed
                        })));
                    return Vec::new();
                };
                download.current = (job.name.clone(), job.number);
                let file = match File::create(&job.path) {
                    Ok(file) => file,
                    Err(err) => {
                        warn!(error = %err, "cliprdr: cannot create downloaded file");
                        download.give_up(job.size, 0);
                        continue;
                    }
                };
                if job.size == Some(0) {
                    continue;
                }
                download.active = Some(Active {
                    job,
                    file,
                    position: 0,
                    stream_id,
                });
            }
            let Some(active) = download.active.as_mut() else {
                continue;
            };
            active.stream_id = stream_id;
            download.asked = Instant::now();
            let request = match active.job.size {
                None => FileContentsRequest {
                    stream_id,
                    index: active.job.index,
                    flags: FileContentsFlags::SIZE,
                    position: 0,
                    requested_size: 8,
                    data_id: None,
                },
                Some(size) => {
                    let left = size.saturating_sub(active.position);
                    FileContentsRequest {
                        stream_id,
                        index: active.job.index,
                        flags: FileContentsFlags::RANGE,
                        position: active.position,
                        requested_size: u32::try_from(left)
                            .unwrap_or(CHUNK_SIZE)
                            .min(download.chunk),
                        data_id: None,
                    }
                }
            };
            return sent(
                cliprdr.request_file_contents(request),
                "FileContentsRequest",
            )
            .map(Into::into)
            .unwrap_or_default();
        }
    }

    /// Handle a file contents response for the running download.
    fn on_contents(
        &mut self,
        cliprdr: &mut CliprdrClient,
        stream_id: u32,
        is_error: bool,
        data: &[u8],
    ) -> Vec<SvcMessage> {
        if let Some(reply) = self.relays.remove(&stream_id) {
            reply.send((!is_error).then(|| data.to_vec()));
            return Vec::new();
        }
        let Some(download) = self.download.as_mut() else {
            return Vec::new();
        };
        let Some(active) = download.active.as_mut() else {
            return Vec::new();
        };
        if active.stream_id != stream_id {
            return Vec::new();
        }
        let mut finished = false;
        let mut failed = is_error;
        if !failed {
            match active.job.size {
                None => match data.get(..8).and_then(|b| <[u8; 8]>::try_from(b).ok()) {
                    // The list had no size, so it was not part of the limit yet.
                    Some(bytes)
                        if u64::from_le_bytes(bytes)
                            > MAX_DOWNLOAD_BYTES.saturating_sub(download.known_bytes) =>
                    {
                        warn!("cliprdr: remote file too large, not downloaded");
                        failed = true;
                    }
                    Some(bytes) => {
                        let size = u64::from_le_bytes(bytes);
                        active.job.size = Some(size);
                        download.unknown_sizes = download.unknown_sizes.saturating_sub(1);
                        download.known_bytes = download.known_bytes.saturating_add(size);
                        finished = size == 0;
                    }
                    None => failed = true,
                },
                Some(size) => {
                    // More than was asked for would get past the limit.
                    let room = size.saturating_sub(active.position);
                    if data.is_empty()
                        || data.len() as u64 > room
                        || active.file.write_all(data).is_err()
                    {
                        failed = true;
                    } else {
                        let len = data.len() as u64;
                        // The short end of a file says little about the connection.
                        if len >= u64::from(download.chunk) {
                            download.chunk = next_chunk(len, download.asked.elapsed());
                        }
                        active.position = active.position.saturating_add(len);
                        download.received = download.received.saturating_add(len);
                        finished = active.position >= size;
                    }
                }
            }
        }
        if failed {
            warn!("cliprdr: a remote file could not be downloaded");
            if let Some(active) = download.active.take() {
                drop(active.file);
                let _ = fs::remove_file(&active.job.path);
                download.give_up(active.job.size, active.position);
            }
        } else {
            if finished {
                download.active = None;
            }
            let event = download.progress(TransferState::Progress);
            self.outputs.push(ClipOutput::Transfer(event));
        }
        self.pump_download(cliprdr)
    }
}

impl Drop for ClipState {
    /// However the session ends, nothing it downloaded stays behind.
    fn drop(&mut self) {
        self.download = None;
        let _ = fs::remove_dir_all(&self.download_dir);
    }
}

/// Run one clipboard step on the CLIPRDR channel and return the channel
/// messages to send, if any. Errors are logged but never end the session.
/// Only PDU names, counts and sizes are logged, never contents.
pub(crate) fn signal_messages(
    cliprdr: &mut CliprdrClient,
    signal: ClipboardSignal,
    state: &mut ClipState,
) -> Option<Vec<SvcMessage>> {
    let messages = match signal {
        ClipboardSignal::Initialize => {
            // After MonitorReady the channel only becomes ready once our first
            // Capabilities + TempDir + FormatList batch is acknowledged, so it is
            // sent even when there is nothing local to offer yet. Files can only
            // be offered once ready (AnnounceLocal follows on Ready).
            let offered = text_formats();
            let formats: &[ClipboardFormat] = if state.local_text().is_some() {
                &offered
            } else {
                &[]
            };
            debug!(
                offered = formats.len(),
                "cliprdr: sending initial FormatList"
            );
            sent(cliprdr.initiate_copy(formats), "initial FormatList")?.into()
        }
        ClipboardSignal::AnnounceLocal => {
            state.local.as_ref()?;
            if !cliprdr.is_ready() {
                debug!("cliprdr: channel not ready yet, FormatList deferred");
                return None;
            }
            let messages = match &state.local {
                Some(LocalClip::Files(files)) if !files.entries.is_empty() => {
                    debug!(
                        entries = files.entries.len(),
                        "cliprdr: sending FormatList (local files)"
                    );
                    sent(
                        cliprdr.initiate_file_copy(files.descriptors()),
                        "FormatList (files)",
                    )?
                    .into()
                }
                Some(LocalClip::Text(_)) => {
                    debug!("cliprdr: sending FormatList (local text)");
                    sent(cliprdr.initiate_copy(&text_formats()), "FormatList")?.into()
                }
                _ => return None,
            };
            // Our content takes the place of what was copied there.
            state.withdraw();
            messages
        }
        ClipboardSignal::RemoteCopy { text, files } => {
            state.withdraw();
            state.forget_relayed();
            // A new remote copy supersedes any download still running.
            state.cancel_transfer(TransferDirection::RemoteToLocal, Instant::now());
            if let Some(format) = files {
                debug!("cliprdr: requesting remote file list");
                sent(cliprdr.initiate_paste(format), "FormatDataRequest (files)")?.into()
            } else if text {
                debug!("cliprdr: sending FormatDataRequest(CF_UNICODETEXT)");
                sent(
                    cliprdr.initiate_paste(ClipboardFormatId::CF_UNICODETEXT),
                    "FormatDataRequest",
                )?
                .into()
            } else {
                return None;
            }
        }
        ClipboardSignal::DataRequested(format) => {
            let response = match state.local_text() {
                Some(text) if format == ClipboardFormatId::CF_UNICODETEXT => {
                    encode_local_text(text)
                }
                _ => FormatDataResponse::new_error(),
            };
            debug!(
                ok = !response.is_error(),
                "cliprdr: sending FormatDataResponse"
            );
            sent(cliprdr.submit_format_data(response), "FormatDataResponse")?.into()
        }
        ClipboardSignal::RemoteText(text) => {
            // Remember it so a later local sync doesn't echo it back.
            state.remember_remote(LocalClip::Text(text.clone()));
            state.outputs.push(ClipOutput::Text(text));
            return None;
        }
        ClipboardSignal::RemoteFileList(files) => {
            state.withdraw();
            if !files.is_empty() {
                state.offered = Some(files.clone());
                state.outputs.push(ClipOutput::Offered(RemoteFiles::new(
                    state.offer,
                    files,
                    state.queue.clone(),
                )));
            }
            return None;
        }
        ClipboardSignal::Fetch => {
            let files = state.offered.clone()?;
            state.cancel_transfer(TransferDirection::RemoteToLocal, Instant::now());
            state.copies = state.copies.wrapping_add(1);
            let dir = state.download_dir.join(state.copies.to_string());
            state.download = Download::start(&dir, &files);
            match &state.download {
                Some(download) => {
                    let event = download.progress(TransferState::Started);
                    state.outputs.push(ClipOutput::Transfer(event));
                }
                None => state.outputs.push(ClipOutput::Transfer(FileTransfer {
                    direction: TransferDirection::RemoteToLocal,
                    file_name: files.first().map(|f| f.name.clone()).unwrap_or_default(),
                    file_index: 1,
                    file_count: files.len(),
                    bytes_transferred: 0,
                    total_bytes: files.iter().map(|f| f.file_size).sum(),
                    state: TransferState::Failed,
                })),
            }
            state.pump_download(cliprdr)
        }
        ClipboardSignal::FileContentsRequested(request) => {
            let response = state.serve(&request, Instant::now())?;
            sent(
                cliprdr.submit_file_contents(response),
                "FileContentsResponse",
            )?
            .into()
        }
        ClipboardSignal::FileContentsReceived {
            stream_id,
            is_error,
            data,
        } => state.on_contents(cliprdr, stream_id, is_error, &data),
        ClipboardSignal::RelayRequested(request) => {
            if state.offered.is_none() || request.offer != state.offer {
                // Something else was copied since; the reply reports the failure.
                return None;
            }
            let stream_id = state.stream_id();
            state.relays.insert(stream_id, request.reply);
            let flags = if request.size_only {
                FileContentsFlags::SIZE
            } else {
                FileContentsFlags::RANGE
            };
            // A refused request comes back as an error response through the backend.
            sent(
                cliprdr.request_file_contents(FileContentsRequest {
                    stream_id,
                    index: request.index,
                    flags,
                    position: request.position,
                    requested_size: request.len,
                    data_id: None,
                }),
                "FileContentsRequest (other session)",
            )?
            .into()
        }
        ClipboardSignal::RelayAnswered { ticket, data } => {
            let mut messages = Vec::new();
            for response in state.relayed(ticket, data, Instant::now()) {
                messages.extend(Vec::<SvcMessage>::from(sent(
                    cliprdr.submit_file_contents(response),
                    "FileContentsResponse (other session)",
                )?));
            }
            messages
        }
        ClipboardSignal::Refuse { stream_id } => sent(
            cliprdr.submit_file_contents(FileContentsResponse::new_error(stream_id)),
            "FileContentsResponse",
        )?
        .into(),
    };
    Some(messages)
}

/// Turn a CLIPRDR encode result into messages, logging (instead of silently
/// dropping) the reason a PDU could not be produced.
fn sent<T, E: std::fmt::Display>(result: Result<T, E>, what: &str) -> Option<T> {
    match result {
        Ok(messages) => Some(messages),
        Err(err) => {
            warn!(error = %err, "cliprdr: could not build {what}");
            None
        }
    }
}

impl CliprdrBackend for ChannelBackend {
    fn temporary_directory(&self) -> &str {
        ".cliprdr"
    }

    fn max_message_size(&self) -> Option<usize> {
        Some(MAX_MESSAGE_SIZE)
    }

    fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
            | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
            | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
            | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED
    }

    fn on_ready(&mut self) {
        debug!("cliprdr: channel Ready");
        self.send(ClipboardSignal::AnnounceLocal);
    }

    fn on_request_format_list(&mut self) {
        debug!("cliprdr: remote MonitorReady");
        self.send(ClipboardSignal::Initialize);
    }

    fn on_process_negotiated_capabilities(
        &mut self,
        capabilities: ClipboardGeneralCapabilityFlags,
    ) {
        debug!(flags = ?capabilities, "cliprdr: negotiated capabilities");
    }

    fn on_remote_empty_copy(&mut self) {
        debug!("cliprdr: remote FormatList (empty, nothing to paste)");
        self.send(ClipboardSignal::RemoteCopy {
            text: false,
            files: None,
        });
    }

    fn on_remote_copy(&mut self, available_formats: &[ClipboardFormat]) {
        debug!(
            formats = ?available_formats.iter().map(|f| f.id().value()).collect::<Vec<_>>(),
            "cliprdr: remote FormatList"
        );
        let text = available_formats
            .iter()
            .any(|f| f.id() == ClipboardFormatId::CF_UNICODETEXT);
        let files = available_formats
            .iter()
            .find(|f| {
                f.name()
                    .is_some_and(|n| n.value() == ClipboardFormatName::FILE_LIST.value())
            })
            .map(ClipboardFormat::id);
        if files.is_some() {
            // Kinds only, never contents: shows whether a server tells more than names.
            let kinds: Vec<&str> = available_formats
                .iter()
                .filter_map(|f| f.name().map(ClipboardFormatName::value))
                .collect();
            info!(?kinds, "cliprdr: files copied on the server");
        }
        // Also without anything we can take: files copied before are gone then.
        self.send(ClipboardSignal::RemoteCopy { text, files });
    }

    fn on_format_data_request(&mut self, request: FormatDataRequest) {
        debug!(
            format = request.format.value(),
            "cliprdr: remote FormatDataRequest"
        );
        self.send(ClipboardSignal::DataRequested(request.format));
    }

    fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
        debug!(
            ok = !response.is_error(),
            "cliprdr: remote FormatDataResponse"
        );
        if let Some(text) = decode_remote_text(&response) {
            self.send(ClipboardSignal::RemoteText(text));
        }
    }

    fn on_remote_file_list(&mut self, files: &[FileDescriptor], _clip_data_id: Option<u32>) {
        debug!(count = files.len(), "cliprdr: remote file list");
        self.send(ClipboardSignal::RemoteFileList(files.to_vec()));
    }

    fn on_file_contents_request(&mut self, request: FileContentsRequest) {
        debug!(
            index = request.index,
            size = request.requested_size,
            "cliprdr: remote FileContentsRequest"
        );
        self.send(ClipboardSignal::FileContentsRequested(request));
    }

    fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
        self.send(ClipboardSignal::FileContentsReceived {
            stream_id: response.stream_id(),
            is_error: response.is_error(),
            data: response.data().to_vec(),
        });
    }

    fn on_lock(&mut self, _data_id: LockDataId) {}

    fn on_unlock(&mut self, _data_id: LockDataId) {}
}

/// Create a folder and its parents; on Linux only their owner may look inside.
fn create_private(dir: &Path) -> std::io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt as _;
        builder.mode(0o700);
    }
    builder.create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ironrdp::cliprdr::CliprdrServer;
    use ironrdp::svc::SvcProcessor;
    use std::sync::{Arc, Mutex};

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustremote-clip-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn text_round_trips_through_utf16_with_crlf() {
        let encoded = encode_local_text("satır 1\nçğış ✓");
        let data = encoded.data();
        assert_eq!(&data[data.len() - 2..], &[0, 0], "NUL terminated");
        assert_eq!(data[0..2], [b's', 0], "UTF-16LE");
        assert_eq!(
            decode_remote_text(&encoded).as_deref(),
            Some("satır 1\nçğış ✓")
        );
        assert!(decode_remote_text(&FormatDataResponse::new_error()).is_none());
    }

    #[test]
    fn backend_turns_callbacks_into_signals() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let mut backend = ChannelBackend::new(tx);
        backend.on_ready();
        backend.on_remote_copy(&[ClipboardFormat::new(ClipboardFormatId::CF_TEXT)]);
        backend.on_remote_copy(&text_formats());
        backend.on_format_data_request(FormatDataRequest {
            format: ClipboardFormatId::CF_UNICODETEXT,
        });
        backend.on_format_data_response(encode_local_text("x"));
        assert_eq!(rx.try_recv().ok(), Some(ClipboardSignal::AnnounceLocal));
        // Nothing we can take, but whatever was offered before is gone.
        assert_eq!(
            rx.try_recv().ok(),
            Some(ClipboardSignal::RemoteCopy {
                text: false,
                files: None
            })
        );
        assert_eq!(
            rx.try_recv().ok(),
            Some(ClipboardSignal::RemoteCopy {
                text: true,
                files: None
            })
        );
        assert_eq!(
            rx.try_recv().ok(),
            Some(ClipboardSignal::DataRequested(
                ClipboardFormatId::CF_UNICODETEXT
            ))
        );
        assert_eq!(
            rx.try_recv().ok(),
            Some(ClipboardSignal::RemoteText("x".into()))
        );
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn unsafe_remote_names_are_rejected() {
        let base = Path::new("/base");
        let ok = FileDescriptor::new("a.txt").with_relative_path("dir\\sub");
        assert_eq!(
            safe_local_path(base, &ok),
            Some(base.join("dir").join("sub").join("a.txt"))
        );
        for (path, name) in [
            (Some(".."), "x"),
            (None, ".."),
            (Some("C:"), "x"),
            (None, "CON"),
            (None, "a:b"),
        ] {
            let mut d = FileDescriptor::new(name);
            if let Some(p) = path {
                d = d.with_relative_path(p);
            }
            assert_eq!(safe_local_path(base, &d), None, "{path:?} {name}");
        }
    }

    #[derive(Default)]
    struct ServerLog {
        remote_formats: Vec<ClipboardFormatId>,
        remote_file_format: Option<ClipboardFormatId>,
        data_requests: usize,
        data: Vec<Vec<u8>>,
        remote_files: Vec<FileDescriptor>,
        contents_requests: Vec<FileContentsRequest>,
        contents: Vec<(u32, bool, Vec<u8>)>,
    }

    #[derive(Debug)]
    struct ServerBackend(Arc<Mutex<ServerLog>>);

    impl std::fmt::Debug for ServerLog {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("ServerLog")
        }
    }

    ironrdp::core::impl_as_any!(ServerBackend);

    impl CliprdrBackend for ServerBackend {
        fn temporary_directory(&self) -> &str {
            ".srv"
        }
        fn client_capabilities(&self) -> ClipboardGeneralCapabilityFlags {
            ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
                | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
                | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
                | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED
        }
        fn on_ready(&mut self) {}
        fn on_request_format_list(&mut self) {}
        fn on_process_negotiated_capabilities(&mut self, _: ClipboardGeneralCapabilityFlags) {}
        fn on_remote_copy(&mut self, formats: &[ClipboardFormat]) {
            let mut log = self.0.lock().unwrap();
            log.remote_formats = formats.iter().map(|f| f.id()).collect();
            log.remote_file_format = formats
                .iter()
                .find(|f| {
                    f.name()
                        .is_some_and(|n| n.value() == ClipboardFormatName::FILE_LIST.value())
                })
                .map(ClipboardFormat::id);
        }
        fn on_format_data_request(&mut self, _: FormatDataRequest) {
            self.0.lock().unwrap().data_requests += 1;
        }
        fn on_format_data_response(&mut self, response: FormatDataResponse<'_>) {
            self.0.lock().unwrap().data.push(response.data().to_vec());
        }
        fn on_remote_file_list(&mut self, files: &[FileDescriptor], _: Option<u32>) {
            self.0.lock().unwrap().remote_files = files.to_vec();
        }
        fn on_file_contents_request(&mut self, request: FileContentsRequest) {
            self.0.lock().unwrap().contents_requests.push(request);
        }
        fn on_file_contents_response(&mut self, response: FileContentsResponse<'_>) {
            self.0.lock().unwrap().contents.push((
                response.stream_id(),
                response.is_error(),
                response.data().to_vec(),
            ));
        }
        fn on_lock(&mut self, _: LockDataId) {}
        fn on_unlock(&mut self, _: LockDataId) {}
    }

    /// In-memory client <-> server CLIPRDR exchange driven like the session loop.
    struct Sim {
        client: CliprdrClient,
        server: CliprdrServer,
        rx: mpsc::UnboundedReceiver<ClipboardSignal>,
        log: Arc<Mutex<ServerLog>>,
        state: ClipState,
        received: Vec<ClipOutput>,
        transfers: Vec<FileTransfer>,
        /// Stop the download once this many bytes arrived.
        cancel_at: Option<u64>,
        /// Contents the server serves for its own file copy, by index.
        server_files: Vec<Vec<u8>>,
        /// Size the server claims for every file it is asked about.
        claimed_size: Option<u64>,
        /// Bytes the server sends on top of what was asked for.
        surplus: usize,
    }

    impl Sim {
        fn new(name: &str) -> Self {
            let (tx, rx) = mpsc::unbounded_channel();
            let log = Arc::new(Mutex::new(ServerLog::default()));
            let mut sim = Self {
                client: CliprdrClient::new(Box::new(ChannelBackend::new(tx.clone()))),
                server: CliprdrServer::new(Box::new(ServerBackend(log.clone()))),
                rx,
                log,
                state: ClipState::new(temp_dir(name), tx),
                received: Vec::new(),
                transfers: Vec::new(),
                cancel_at: None,
                server_files: Vec::new(),
                claimed_size: None,
                surplus: 0,
            };
            let start = sim.server.start().unwrap();
            sim.settle(Vec::new(), start);
            sim
        }

        fn settle(&mut self, mut to_server: Vec<SvcMessage>, mut to_client: Vec<SvcMessage>) {
            loop {
                for m in to_client.drain(..) {
                    let bytes = m.encode_unframed_pdu().unwrap();
                    to_server.extend(self.client.process(&bytes).unwrap());
                }
                while let Ok(signal) = self.rx.try_recv() {
                    if let Some(m) = signal_messages(&mut self.client, signal, &mut self.state) {
                        to_server.extend(m);
                    }
                }
                for output in self.state.take_outputs() {
                    match output {
                        ClipOutput::Transfer(t) => self.transfers.push(t),
                        other => self.received.push(other),
                    }
                }
                let got = self.transfers.last().map_or(0, |t| t.bytes_transferred);
                if self.cancel_at.is_some_and(|at| got >= at) {
                    self.cancel_at = None;
                    self.state
                        .cancel_transfer(TransferDirection::RemoteToLocal, Instant::now());
                }
                if to_server.is_empty() {
                    break;
                }
                for m in to_server.drain(..) {
                    let bytes = m.encode_unframed_pdu().unwrap();
                    to_client.extend(self.server.process(&bytes).unwrap());
                }
                let requests = std::mem::take(&mut self.log.lock().unwrap().contents_requests);
                for r in requests {
                    let file = &self.server_files[usize::try_from(r.index).unwrap()];
                    let response = if r.flags.contains(FileContentsFlags::SIZE) {
                        FileContentsResponse::new_size_response(
                            r.stream_id,
                            self.claimed_size.unwrap_or(file.len() as u64),
                        )
                    } else {
                        let start = usize::try_from(r.position).unwrap();
                        let end = (start + r.requested_size as usize).min(file.len());
                        let mut data = file[start..end].to_vec();
                        data.resize(data.len() + self.surplus, 0);
                        FileContentsResponse::new_data_response(r.stream_id, data)
                    };
                    to_client.extend(Vec::<SvcMessage>::from(
                        self.server.submit_file_contents(response).unwrap(),
                    ));
                }
            }
        }
    }

    #[test]
    fn initialization_handshake_makes_channel_ready_without_local_text() {
        let sim = Sim::new("init");
        assert!(sim.client.is_ready());
        assert!(sim.log.lock().unwrap().remote_formats.is_empty());
    }

    #[test]
    fn local_text_reaches_server_as_utf16_with_nul() {
        let mut sim = Sim::new("text-out");
        assert!(sim.state.set_local_text("Merhaba ğüş\nikinci".into()));
        assert!(!sim.state.set_local_text("Merhaba ğüş\nikinci".into()));
        let msgs = signal_messages(
            &mut sim.client,
            ClipboardSignal::AnnounceLocal,
            &mut sim.state,
        )
        .unwrap();
        sim.settle(msgs, Vec::new());
        assert_eq!(
            sim.log.lock().unwrap().remote_formats,
            vec![ClipboardFormatId::CF_UNICODETEXT]
        );
        let paste: Vec<SvcMessage> = sim
            .server
            .initiate_paste(ClipboardFormatId::CF_UNICODETEXT)
            .unwrap()
            .into();
        sim.settle(Vec::new(), paste);
        let data = sim.log.lock().unwrap().data.clone();
        let expected: Vec<u8> = "Merhaba ğüş\r\nikinci\0"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        assert_eq!(data, vec![expected]);
    }

    #[test]
    fn remote_copy_is_fetched_and_decoded() {
        let mut sim = Sim::new("text-in");
        let copy: Vec<SvcMessage> = sim.server.initiate_copy(&text_formats()).unwrap().into();
        sim.settle(Vec::new(), copy);
        assert_eq!(sim.log.lock().unwrap().data_requests, 1);
        let reply: Vec<SvcMessage> = sim
            .server
            .submit_format_data(FormatDataResponse::new_unicode_string("uzak\r\nmetin ı"))
            .unwrap()
            .into();
        sim.settle(Vec::new(), reply);
        assert_eq!(
            sim.received,
            vec![ClipOutput::Text("uzak\nmetin ı".to_owned())]
        );
    }

    #[test]
    fn remote_files_are_downloaded_to_the_temp_folder() {
        let mut sim = Sim::new("files-in");
        let big: Vec<u8> = (0..2_500_000u32).map(|i| (i % 251) as u8).collect();
        sim.server_files = vec![Vec::new(), big.clone(), b"merhaba".to_vec(), b"x".to_vec()];
        let files = vec![
            FileDescriptor::new("klasor").with_attributes(ClipboardFileAttributes::DIRECTORY),
            FileDescriptor::new("buyuk.bin")
                .with_relative_path("klasor")
                .with_file_size(big.len() as u64),
            // No size advertised: fetched with a SIZE request first.
            FileDescriptor::new("not.txt"),
            FileDescriptor::new("CON").with_file_size(1),
        ];
        remote_copy(&mut sim, files);

        let base = sim.state.download_dir.join("1");
        assert_eq!(
            sim.received,
            vec![ClipOutput::Files(vec![
                base.join("klasor"),
                base.join("not.txt")
            ])]
        );
        assert_eq!(
            fs::read(base.join("klasor").join("buyuk.bin")).unwrap(),
            big
        );
        assert_eq!(fs::read(base.join("not.txt")).unwrap(), b"merhaba");
        assert!(!base.join("CON").exists());
        // Our own download is not announced back to the server.
        assert!(!sim
            .state
            .set_local_files(vec![base.join("klasor"), base.join("not.txt")]));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn a_server_cannot_send_more_than_the_limit() {
        let mut sim = Sim::new("files-too-much");
        sim.server_files = vec![b"abc".to_vec()];
        // No size in the list, and a huge one when asked.
        sim.claimed_size = Some(MAX_DOWNLOAD_BYTES + 1);
        remote_copy(&mut sim, vec![FileDescriptor::new("a.txt")]);
        assert_eq!(sim.transfers.last().unwrap().state, TransferState::Failed);
        // More data than the file has.
        sim.claimed_size = None;
        sim.surplus = 1;
        remote_copy(
            &mut sim,
            vec![FileDescriptor::new("b.txt").with_file_size(3)],
        );
        assert_eq!(sim.transfers.last().unwrap().state, TransferState::Failed);
        assert_eq!(sim.received, []);
    }

    #[test]
    fn local_files_are_served_to_the_server() {
        let mut sim = Sim::new("files-out");
        let src = temp_dir("files-out-src");
        fs::create_dir_all(src.join("dir")).unwrap();
        fs::write(src.join("dir").join("a.txt"), b"icerik 1").unwrap();
        fs::write(src.join("b.txt"), b"ikinci dosya").unwrap();

        assert!(sim
            .state
            .set_local_files(vec![src.join("dir"), src.join("b.txt")]));
        let msgs = signal_messages(
            &mut sim.client,
            ClipboardSignal::AnnounceLocal,
            &mut sim.state,
        )
        .unwrap();
        sim.settle(msgs, Vec::new());
        let format = sim.log.lock().unwrap().remote_file_format.unwrap();

        let paste: Vec<SvcMessage> = sim.server.initiate_paste(format).unwrap().into();
        sim.settle(Vec::new(), paste);
        let names: Vec<(Option<String>, String)> = sim
            .log
            .lock()
            .unwrap()
            .remote_files
            .iter()
            .map(|f| (f.relative_path.clone(), f.name.clone()))
            .collect();
        assert_eq!(
            names,
            vec![
                (None, "dir".to_owned()),
                (Some("dir".to_owned()), "a.txt".to_owned()),
                (None, "b.txt".to_owned()),
            ]
        );

        let range = FileContentsRequest {
            stream_id: 7,
            index: 2,
            flags: FileContentsFlags::RANGE,
            position: 0,
            requested_size: 12,
            data_id: None,
        };
        let req: Vec<SvcMessage> = sim.server.request_file_contents(range).unwrap().into();
        sim.settle(Vec::new(), req);
        assert_eq!(
            sim.log.lock().unwrap().contents,
            vec![(7, false, b"ikinci dosya".to_vec())]
        );
        let _ = fs::remove_dir_all(src);
    }

    /// Copy on the server only.
    fn copy_there(sim: &mut Sim, files: Vec<FileDescriptor>) {
        let copy: Vec<SvcMessage> = sim.server.initiate_file_copy(files).unwrap().into();
        sim.settle(Vec::new(), copy);
    }

    /// Copy on the server and ask for the files on this computer.
    fn remote_copy(sim: &mut Sim, files: Vec<FileDescriptor>) {
        copy_there(sim, files);
        assert!(sim.state.fetch());
        sim.settle(Vec::new(), Vec::new());
        sim.received
            .retain(|o| !matches!(o, ClipOutput::Offered(_) | ClipOutput::Withdrawn));
    }

    fn offered(sim: &Sim) -> RemoteFiles {
        match sim.received.last() {
            Some(ClipOutput::Offered(files)) => files.clone(),
            other => panic!("no offer but {other:?}"),
        }
    }

    /// Offer `files` (or take them back) to the server of `sim`.
    fn relay(sim: &mut Sim, files: Option<&RemoteFiles>) {
        if sim.state.set_relayed(files) {
            let signal = ClipboardSignal::AnnounceLocal;
            let messages = signal_messages(&mut sim.client, signal, &mut sim.state).unwrap();
            sim.settle(messages, Vec::new());
        }
    }

    /// The server of `to` reads a part of file `index`; both sessions run until it is quiet.
    fn read_through(from: &mut Sim, to: &mut Sim, request: FileContentsRequest) {
        let messages: Vec<SvcMessage> = to.server.request_file_contents(request).unwrap().into();
        to.settle(Vec::new(), messages);
        for _ in 0..12 {
            from.settle(Vec::new(), Vec::new());
            to.settle(Vec::new(), Vec::new());
        }
    }

    fn list_of(sim: &mut Sim) -> Vec<String> {
        let format = sim.log.lock().unwrap().remote_file_format.unwrap();
        let paste: Vec<SvcMessage> = sim.server.initiate_paste(format).unwrap().into();
        sim.settle(Vec::new(), paste);
        let log = sim.log.lock().unwrap();
        log.remote_files.iter().map(|f| f.name.clone()).collect()
    }

    #[test]
    fn a_copy_on_the_server_alone_reads_no_file() {
        let mut sim = Sim::new("stay");
        sim.server_files = vec![b"merhaba".to_vec()];
        copy_there(
            &mut sim,
            vec![FileDescriptor::new("a.txt").with_file_size(7)],
        );
        let summary = offered(&sim).summary();
        assert_eq!(summary.state, TransferState::Offered);
        assert_eq!((summary.file_count, summary.total_bytes), (1, Some(7)));
        assert!(sim.transfers.is_empty(), "nothing was copied");
        assert!(!sim.state.download_dir.exists(), "nothing on the disk");
        // The clipboard of this computer is unchanged: looking at it again
        // before a paste must not replace the files on the server.
        assert!(!sim.log.lock().unwrap().remote_formats.iter().any(|_| true));

        // Text or anything else takes their place.
        let image = [ClipboardFormat::new(ClipboardFormatId::CF_DIB)];
        let copy: Vec<SvcMessage> = sim.server.initiate_copy(&image).unwrap().into();
        sim.settle(Vec::new(), copy);
        assert_eq!(sim.received.last(), Some(&ClipOutput::Withdrawn));
        assert!(!sim.state.fetch());
    }

    #[test]
    fn files_go_from_one_server_to_another_without_the_disk() {
        let (mut one, mut two) = (Sim::new("relay-a"), Sim::new("relay-b"));
        let big: Vec<u8> = (0..2_500_000u32).map(|i| (i % 251) as u8).collect();
        one.server_files = vec![
            Vec::new(),
            b"kotu".to_vec(),
            big.clone(),
            b"boyutsuz".to_vec(),
        ];
        assert!(two.state.set_local_text("pano".into()));
        copy_there(
            &mut one,
            vec![
                FileDescriptor::new("klasor").with_attributes(ClipboardFileAttributes::DIRECTORY),
                // Left out for the second server; the others keep their contents.
                FileDescriptor::new("CON").with_file_size(4),
                FileDescriptor::new("buyuk.bin")
                    .with_relative_path("klasor")
                    .with_file_size(big.len() as u64),
                FileDescriptor::new("not.txt"),
            ],
        );
        relay(&mut two, Some(&offered(&one)));
        assert_eq!(list_of(&mut two), ["klasor", "buyuk.bin", "not.txt"]);
        // The clipboard of this computer did not change: the offer stays.
        assert!(!two.state.set_local_text("pano".into()));
        assert!(one.transfers.is_empty(), "nothing is read before the paste");

        let step = 64 * 1024;
        let mut got = Vec::new();
        while got.len() < big.len() {
            let left = u32::try_from(big.len() - got.len()).unwrap();
            read_through(
                &mut one,
                &mut two,
                range(1, got.len() as u64, left.min(step)),
            );
            let (_, failed, data) = two.log.lock().unwrap().contents.pop().unwrap();
            assert!(!failed && !data.is_empty());
            got.extend(data);
        }
        assert_eq!(got, big);
        let size = FileContentsRequest {
            flags: FileContentsFlags::SIZE,
            ..range(2, 0, 8)
        };
        read_through(&mut one, &mut two, size);
        read_through(&mut one, &mut two, range(2, 0, 8));
        let last = two.log.lock().unwrap().contents.pop().unwrap();
        assert_eq!(last.2, b"boyutsuz");
        assert_eq!(two.transfers.first().unwrap().state, TransferState::Started);
        let done = two.transfers.last().unwrap();
        assert_eq!(done.state, TransferState::Done);
        assert_eq!(done.bytes_transferred, big.len() as u64 + 8);
        assert!(!one.state.download_dir.exists() && !two.state.download_dir.exists());

        // The first session ends: the second goes back to this computer's clipboard.
        relay(&mut two, None);
        assert_eq!(two.state.local_text(), Some("pano"));
        assert_eq!(
            two.log.lock().unwrap().remote_formats,
            vec![ClipboardFormatId::CF_UNICODETEXT]
        );
    }

    #[test]
    fn a_new_copy_on_the_first_server_never_mixes_into_a_paste() {
        let (mut one, mut two) = (Sim::new("mix-a"), Sim::new("mix-b"));
        one.server_files = vec![vec![1u8; 3_000_000]];
        let file = |name: &str| vec![FileDescriptor::new(name).with_file_size(3_000_000)];
        copy_there(&mut one, file("a.bin"));
        relay(&mut two, Some(&offered(&one)));
        read_through(&mut one, &mut two, range(0, 0, 65_536));
        assert!(!two.log.lock().unwrap().contents.pop().unwrap().1);

        one.server_files = vec![vec![2u8; 3_000_000]];
        copy_there(&mut one, file("b.bin"));
        // Not read ahead yet: it would come from the new file.
        read_through(&mut one, &mut two, range(0, 2_500_000, 65_536));
        let (_, failed, data) = two.log.lock().unwrap().contents.pop().unwrap();
        assert!(failed && data.is_empty());
        assert_eq!(two.transfers.last().unwrap().state, TransferState::Failed);
    }

    #[test]
    fn a_lost_or_cancelled_source_leaves_no_request_open() {
        let (mut one, mut two) = (Sim::new("lost-a"), Sim::new("lost-b"));
        one.server_files = vec![vec![1u8; 3_000_000]];
        copy_there(
            &mut one,
            vec![FileDescriptor::new("a.bin").with_file_size(3_000_000)],
        );
        let files = offered(&one);
        relay(&mut two, Some(&files));
        let ask = |two: &mut Sim| {
            let part = two.server.request_file_contents(range(0, 0, 65_536));
            two.settle(Vec::new(), part.unwrap().into());
        };
        // Cancelled while the first server has not answered.
        ask(&mut two);
        assert!(two.log.lock().unwrap().contents.is_empty());
        let late = Instant::now() + UPLOAD_IDLE * 2;
        two.state.tick(late);
        assert_eq!(two.transfers.last().unwrap().state, TransferState::Started);
        two.state
            .cancel_transfer(TransferDirection::LocalToRemote, Instant::now());
        two.settle(Vec::new(), Vec::new());
        assert!(two.log.lock().unwrap().contents.pop().unwrap().1);
        assert_eq!(
            two.transfers.last().unwrap().state,
            TransferState::Cancelled
        );

        // The first session is gone.
        two.state.refusing = None;
        ask(&mut two);
        drop(one);
        two.settle(Vec::new(), Vec::new());
        assert!(two.log.lock().unwrap().contents.pop().unwrap().1);
        ask(&mut two);
        assert!(two.log.lock().unwrap().contents.pop().unwrap().1);
    }

    #[test]
    fn taking_an_offer_back_leaves_a_newer_copy_on_the_server_alone() {
        let (mut one, mut two) = (Sim::new("newer-a"), Sim::new("newer-b"));
        copy_there(
            &mut one,
            vec![FileDescriptor::new("a.txt").with_file_size(1)],
        );
        relay(&mut two, Some(&offered(&one)));
        let image = [ClipboardFormat::new(ClipboardFormatId::CF_DIB)];
        let copy: Vec<SvcMessage> = two.server.initiate_copy(&image).unwrap().into();
        two.settle(Vec::new(), copy);
        assert!(!two.state.set_relayed(None), "nothing is announced");
    }

    #[test]
    fn download_reports_every_part_across_all_files() {
        let mut sim = Sim::new("progress-in");
        let big = vec![1u8; 2_500_000];
        sim.server_files = vec![Vec::new(), big, b"merhaba".to_vec()];
        remote_copy(
            &mut sim,
            vec![
                FileDescriptor::new("klasor").with_attributes(ClipboardFileAttributes::DIRECTORY),
                FileDescriptor::new("buyuk.bin")
                    .with_relative_path("klasor")
                    .with_file_size(2_500_000),
                FileDescriptor::new("not.txt").with_file_size(7),
            ],
        );
        let step = |t: &FileTransfer| (t.state, t.file_index, t.bytes_transferred);
        assert_eq!(
            sim.transfers.iter().map(step).collect::<Vec<_>>(),
            vec![
                (TransferState::Started, 1, 0),
                (TransferState::Progress, 1, 1_048_576),
                (TransferState::Progress, 1, 2_097_152),
                (TransferState::Progress, 1, 2_500_000),
                (TransferState::Progress, 2, 2_500_007),
                (TransferState::Done, 2, 2_500_007),
            ]
        );
        assert!(sim.transfers.iter().all(|t| {
            t.direction == TransferDirection::RemoteToLocal
                && t.file_count == 2
                && t.total_bytes == Some(2_500_007)
        }));
        assert_eq!(sim.transfers[0].file_name, "buyuk.bin");
        assert_eq!(sim.transfers[5].file_name, "not.txt");
    }

    #[test]
    fn cancelled_download_deletes_its_files_and_the_next_copy_works() {
        let mut sim = Sim::new("cancel-in");
        let base = sim.state.download_dir.clone();
        sim.server_files = vec![b"tamam".to_vec(), vec![1u8; 3_000_000]];
        sim.cancel_at = Some(1_000_000);
        let files = vec![
            FileDescriptor::new("a.txt").with_file_size(5),
            FileDescriptor::new("b.bin").with_file_size(3_000_000),
        ];
        remote_copy(&mut sim, files.clone());
        let last = sim.transfers.last().unwrap();
        assert_eq!(last.state, TransferState::Cancelled);
        assert_eq!(last.file_name, "b.bin");
        assert!(sim.received.is_empty(), "nothing reaches the clipboard");
        assert!(!base.join("1").exists(), "no partial files left");

        remote_copy(&mut sim, files);
        assert_eq!(sim.transfers.last().unwrap().state, TransferState::Done);
        assert_eq!(sim.received.len(), 1);
        assert!(base.join("2").join("b.bin").exists());
        // The session ends (also when it just drops): the folder goes too.
        drop(sim);
        assert!(!base.exists());
    }

    #[test]
    fn a_slow_connection_gets_smaller_parts() {
        let mib = u64::from(CHUNK_SIZE);
        let next = |len, ms| next_chunk(len, Duration::from_millis(ms));
        assert_eq!(next(mib, 10), CHUNK_SIZE);
        assert_eq!(next(mib, 0), CHUNK_SIZE);
        assert_eq!(next(mib, 400), CHUNK_SIZE / 2);
        assert_eq!(next(mib, 60_000), MIN_CHUNK_SIZE);
        // And bigger ones again when it gets faster.
        assert_eq!(next(u64::from(MIN_CHUNK_SIZE), 50), 4 * MIN_CHUNK_SIZE);
    }

    #[test]
    fn the_previous_copy_stays_until_the_next_one_is_ready() {
        let mut sim = Sim::new("replace-in");
        let base = sim.state.download_dir.clone();
        let copy = |name: &str, size| vec![FileDescriptor::new(name).with_file_size(size)];
        sim.server_files = vec![b"bir".to_vec()];
        remote_copy(&mut sim, copy("a.txt", 3));
        let first = base.join("1").join("a.txt");
        assert!(first.exists());

        // Cancelled, then failed (the server has nothing to give): both leave
        // the files on the clipboard alone and offer nothing new.
        sim.server_files = vec![vec![1u8; 3_000_000]];
        sim.cancel_at = Some(1_000_000);
        remote_copy(&mut sim, copy("b.bin", 3_000_000));
        assert!(first.exists());
        sim.server_files = vec![Vec::new()];
        remote_copy(&mut sim, copy("c.txt", 3));
        assert_eq!(sim.transfers.last().unwrap().state, TransferState::Failed);
        assert_eq!(sim.received.len(), 1);
        assert!(first.exists());

        sim.server_files = vec![b"iki".to_vec()];
        remote_copy(&mut sim, copy("d.txt", 3));
        assert_eq!(sim.received.len(), 2);
        assert!(!first.exists());
        assert!(base.join("4").join("d.txt").exists());
    }

    fn range(index: i32, position: u64, requested_size: u32) -> FileContentsRequest {
        FileContentsRequest {
            stream_id: 1,
            index,
            flags: FileContentsFlags::RANGE,
            position,
            requested_size,
            data_id: None,
        }
    }

    fn states(state: &mut ClipState) -> Vec<(TransferState, u64)> {
        let outputs = state.take_outputs().into_iter();
        outputs
            .map(|o| match o {
                ClipOutput::Transfer(t) => {
                    assert_eq!(t.direction, TransferDirection::LocalToRemote);
                    assert_eq!((t.file_count, t.total_bytes), (2, Some(15)));
                    (t.state, t.bytes_transferred)
                }
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    /// `klasor/a.txt` (10 bytes, entry 1) and `b.txt` (5 bytes, entry 2).
    fn upload_state(name: &str) -> (ClipState, PathBuf) {
        let src = temp_dir(&format!("{name}-src"));
        fs::create_dir_all(src.join("klasor")).unwrap();
        fs::write(src.join("klasor").join("a.txt"), b"0123456789").unwrap();
        fs::write(src.join("b.txt"), b"abcde").unwrap();
        let mut state = ClipState::new(temp_dir(name), mpsc::unbounded_channel().0);
        assert!(state.set_local_files(vec![src.join("klasor"), src.join("b.txt")]));
        (state, src)
    }

    #[test]
    fn upload_reports_progress_and_can_be_repeated() {
        let (mut state, src) = upload_state("progress-out");
        let now = Instant::now();
        for _ in 0..2 {
            assert_eq!(state.serve(&range(1, 0, 6), now).unwrap().data(), b"012345");
            assert_eq!(state.serve(&range(1, 6, 6), now).unwrap().data(), b"6789");
            state.serve(&range(2, 0, 5), now);
            assert_eq!(
                states(&mut state),
                vec![
                    (TransferState::Started, 0),
                    (TransferState::Progress, 6),
                    (TransferState::Progress, 10),
                    (TransferState::Done, 15),
                ]
            );
            assert!(!state.needs_tick());
        }
        let _ = fs::remove_dir_all(src);
    }

    #[test]
    fn cancelled_upload_refuses_the_rest_but_not_the_next_paste() {
        let (mut state, src) = upload_state("cancel-out");
        let now = Instant::now();
        state.serve(&range(1, 0, 6), now);
        state.cancel_transfer(TransferDirection::LocalToRemote, now);
        assert_eq!(
            states(&mut state).last(),
            Some(&(TransferState::Cancelled, 6))
        );
        let soon = now + Duration::from_secs(1);
        assert!(state.serve(&range(1, 6, 6), soon).unwrap().is_error());
        assert!(states(&mut state).is_empty());
        let later = soon + REFUSE_IDLE;
        assert_eq!(
            state.serve(&range(1, 0, 6), later).unwrap().data(),
            b"012345"
        );
        assert_eq!(states(&mut state)[0], (TransferState::Started, 0));
        assert!(src.join("b.txt").exists(), "the user's own files stay");
        let _ = fs::remove_dir_all(src);
    }

    #[test]
    fn upload_the_server_gave_up_ends_and_can_go_on() {
        let (mut state, src) = upload_state("idle-out");
        let now = Instant::now();
        state.serve(&range(1, 0, 6), now);
        states(&mut state);
        state.tick(now + UPLOAD_IDLE / 2);
        assert!(states(&mut state).is_empty());
        state.tick(now + UPLOAD_IDLE);
        assert_eq!(states(&mut state), vec![(TransferState::Cancelled, 6)]);
        state.serve(&range(1, 6, 4), now + UPLOAD_IDLE * 2);
        assert_eq!(
            states(&mut state),
            vec![(TransferState::Started, 6), (TransferState::Progress, 10)]
        );
        let _ = fs::remove_dir_all(src);
    }

    #[test]
    fn copying_something_else_waits_for_a_running_upload() {
        let (mut state, src) = upload_state("pending-out");
        let now = Instant::now();
        state.serve(&range(1, 0, 10), now);
        assert!(!state.set_local_text("yeni".into()), "not announced yet");
        assert!(!state.apply_pending());
        assert_eq!(state.serve(&range(2, 0, 5), now).unwrap().data(), b"abcde");
        assert!(
            state.apply_pending(),
            "announced once the files are through"
        );
        assert_eq!(state.local_text(), Some("yeni"));
        let _ = fs::remove_dir_all(src);
    }
}
