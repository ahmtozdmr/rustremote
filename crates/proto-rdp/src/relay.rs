//! Files copied in one embedded session and pasted in another.
//!
//! The list of the first server is offered to the second one. Whenever the
//! second server asks for a part of a file, that part is read from the first
//! server and handed on. Everything stays in memory: nothing is written to
//! this computer's disk, and nothing is read before somebody pastes.

use std::collections::VecDeque;
use std::fmt;
use std::path::Path;
use std::sync::Arc;

use ironrdp::cliprdr::pdu::{
    ClipboardFileAttributes, FileContentsFlags, FileContentsRequest, FileContentsResponse,
    FileDescriptor,
};
use tokio::sync::mpsc;

use crate::clipboard::{
    safe_local_path, ClipboardSignal, FileTransfer, TransferDirection, TransferState,
};

/// Smallest part read at once: servers ask for small parts one after the other,
/// and each would take a round trip to both of them.
const BLOCK: u32 = 1024 * 1024;
/// Largest part handed on in one answer.
const MAX_PART: u32 = 8 * 1024 * 1024;
/// Parts kept in memory.
const MAX_BLOCKS: usize = 4;
/// Requests of our server that wait at the same time; it asks for a few at most.
const MAX_WAITING: usize = 32;
/// Longest name with its folders the clipboard can carry, in UTF-16 units.
const MAX_NAME: usize = 259;

/// Files copied on the server of an embedded session. They are still there:
/// this is the list and the way to read them while that session is open.
#[derive(Clone)]
pub struct RemoteFiles {
    offer: u32,
    files: Arc<Vec<FileDescriptor>>,
    source: mpsc::UnboundedSender<ClipboardSignal>,
}

impl fmt::Debug for RemoteFiles {
    /// Names stay out of logs.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RemoteFiles")
            .field("offer", &self.offer)
            .field("entries", &self.files.len())
            .finish_non_exhaustive()
    }
}

impl PartialEq for RemoteFiles {
    fn eq(&self, other: &Self) -> bool {
        self.offer == other.offer && self.source.same_channel(&other.source)
    }
}

impl Eq for RemoteFiles {}

impl RemoteFiles {
    pub(crate) fn new(
        offer: u32,
        files: Vec<FileDescriptor>,
        source: mpsc::UnboundedSender<ClipboardSignal>,
    ) -> Self {
        Self {
            offer,
            files: Arc::new(files),
            source,
        }
    }

    /// The list as a file copy that has not begun, for display.
    #[must_use]
    pub fn summary(&self) -> FileTransfer {
        let files: Vec<&FileDescriptor> = self.files.iter().filter(|f| !is_folder(f)).collect();
        let first = files.first().copied().or(self.files.first());
        FileTransfer {
            direction: TransferDirection::RemoteToLocal,
            file_name: first.map(|f| f.name.clone()).unwrap_or_default(),
            file_index: 1,
            file_count: files.len(),
            bytes_transferred: 0,
            total_bytes: files.iter().map(|f| f.file_size).sum(),
            state: TransferState::Offered,
        }
    }
}

pub(crate) fn is_folder(file: &FileDescriptor) -> bool {
    file.attributes
        .is_some_and(|a| a.contains(ClipboardFileAttributes::DIRECTORY))
}

/// One part of a file that another session wants.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RelayRequest {
    /// Offer the file belongs to; a later copy on that server ends it.
    pub(crate) offer: u32,
    /// Position in the server's own list.
    pub(crate) index: i32,
    /// Read the size of the file instead of its contents.
    pub(crate) size_only: bool,
    pub(crate) position: u64,
    pub(crate) len: u32,
    pub(crate) reply: Reply,
}

/// Leads back to the session that asked. Dropped without an answer, it reports a failure.
#[derive(Debug)]
pub(crate) struct Reply {
    to: Option<mpsc::UnboundedSender<ClipboardSignal>>,
    ticket: u32,
}

impl PartialEq for Reply {
    fn eq(&self, other: &Self) -> bool {
        self.ticket == other.ticket
    }
}

impl Eq for Reply {}

impl Reply {
    pub(crate) fn send(mut self, data: Option<Vec<u8>>) {
        self.finish(data);
    }

    fn finish(&mut self, data: Option<Vec<u8>>) {
        if let Some(to) = self.to.take() {
            let _ = to.send(ClipboardSignal::RelayAnswered {
                ticket: self.ticket,
                data,
            });
        }
    }
}

impl Drop for Reply {
    fn drop(&mut self) {
        self.finish(None);
    }
}

#[derive(Debug)]
struct Block {
    entry: usize,
    position: u64,
    data: Vec<u8>,
}

impl Block {
    fn end(&self) -> u64 {
        self.position.saturating_add(self.data.len() as u64)
    }
}

/// A part that was asked for and has not arrived completely.
#[derive(Debug)]
struct Asked {
    ticket: u32,
    entry: usize,
    size_only: bool,
    position: u64,
    len: u32,
    /// What arrived of it so far.
    data: Vec<u8>,
}

impl Asked {
    fn covers(&self, entry: usize, from: u64, to: u64) -> bool {
        !self.size_only
            && self.entry == entry
            && self.position <= from
            && to <= self.position.saturating_add(u64::from(self.len))
    }
}

/// What [`RelaySource::arrived`] made possible.
#[derive(Debug, Default)]
pub(crate) struct Arrived {
    /// Answers for our server.
    pub(crate) ready: Vec<(FileContentsRequest, FileContentsResponse<'static>)>,
    /// Entry whose size is known now.
    pub(crate) size: Option<(usize, u64)>,
}

/// The files of another session as one session offers them to its server.
#[derive(Debug)]
pub(crate) struct RelaySource {
    offer: u32,
    source: mpsc::UnboundedSender<ClipboardSignal>,
    /// Position in the other server's list and size, by entry.
    files: Vec<(i32, Option<u64>)>,
    blocks: VecDeque<Block>,
    asked: Vec<Asked>,
    waiting: Vec<FileContentsRequest>,
}

impl RelaySource {
    /// The source and the entries to announce, in the same order. Names that
    /// could leave the target folder are left out, and so are those too long
    /// for the clipboard: dropping them later would shift the positions.
    pub(crate) fn new(offer: &RemoteFiles) -> (Self, Vec<FileDescriptor>) {
        let base = Path::new("base");
        let mut files = Vec::new();
        let mut descriptors = Vec::new();
        for (index, file) in offer.files.iter().enumerate() {
            let folder = file.relative_path.as_deref().unwrap_or_default();
            let length = folder.encode_utf16().count() + 1 + file.name.encode_utf16().count();
            let Ok(index) = i32::try_from(index) else {
                break;
            };
            if length > MAX_NAME || safe_local_path(base, file).is_none() {
                tracing::warn!("cliprdr: a file with an unusable name is not offered");
                continue;
            }
            files.push((index, file.file_size));
            descriptors.push(file.clone());
        }
        let source = Self {
            offer: offer.offer,
            source: offer.source.clone(),
            files,
            blocks: VecDeque::new(),
            asked: Vec::new(),
            waiting: Vec::new(),
        };
        (source, descriptors)
    }

    /// Whether our server waits for an answer.
    pub(crate) fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    /// Give up; returns the requests that will not be answered.
    pub(crate) fn stop(&mut self) -> Vec<FileContentsRequest> {
        self.blocks.clear();
        self.asked.clear();
        std::mem::take(&mut self.waiting)
    }

    /// Answer `request`, or ask the other session and return `None`.
    pub(crate) fn read(
        &mut self,
        request: &FileContentsRequest,
        queue: &mpsc::UnboundedSender<ClipboardSignal>,
        tickets: &mut u32,
    ) -> Option<FileContentsResponse<'static>> {
        if self.waiting.len() >= MAX_WAITING {
            return Some(FileContentsResponse::new_error(request.stream_id));
        }
        let response = self.answer(request, queue, tickets);
        if response.is_none() {
            self.waiting.push(request.clone());
        }
        response
    }

    fn answer(
        &mut self,
        request: &FileContentsRequest,
        queue: &mpsc::UnboundedSender<ClipboardSignal>,
        tickets: &mut u32,
    ) -> Option<FileContentsResponse<'static>> {
        let stream = request.stream_id;
        let entry = usize::try_from(request.index).unwrap_or(usize::MAX);
        let Some((_, size)) = self.files.get(entry).copied() else {
            return Some(FileContentsResponse::new_error(stream));
        };
        if request.flags.contains(FileContentsFlags::SIZE) {
            if let Some(size) = size {
                return Some(FileContentsResponse::new_size_response(stream, size));
            }
            if !self.asked.iter().any(|a| a.size_only && a.entry == entry) {
                self.ask(entry, true, 0, 8, queue, tickets);
            }
            return None;
        }
        let from = request.position;
        let size = size.unwrap_or(u64::MAX);
        let wanted = request.requested_size.min(MAX_PART);
        let to = from.saturating_add(u64::from(wanted)).min(size);
        if from >= to {
            return Some(FileContentsResponse::new_data_response(stream, Vec::new()));
        }
        let found = self
            .blocks
            .iter()
            .find(|b| b.entry == entry && b.position <= from && to <= b.end());
        let Some(block) = found else {
            if !self.asked.iter().any(|a| a.covers(entry, from, to)) {
                self.ask_part(entry, from, wanted.max(BLOCK), size, queue, tickets);
            }
            return None;
        };
        let at = |position: u64| usize::try_from(position - block.position).unwrap_or(0);
        let data = block.data[at(from)..at(to)].to_vec();
        // The next part is on its way before it is asked for.
        let next = block.end();
        let known = self
            .blocks
            .iter()
            .any(|b| b.entry == entry && b.position <= next && next < b.end())
            || self.asked.iter().any(|a| a.covers(entry, next, next + 1));
        if next < size && !known {
            self.ask_part(entry, next, BLOCK, size, queue, tickets);
        }
        Some(FileContentsResponse::new_data_response(stream, data))
    }

    /// Ask for up to `len` bytes, but never past the end: that request would be refused.
    fn ask_part(
        &mut self,
        entry: usize,
        position: u64,
        len: u32,
        size: u64,
        queue: &mpsc::UnboundedSender<ClipboardSignal>,
        tickets: &mut u32,
    ) {
        let left = u32::try_from(size.saturating_sub(position)).unwrap_or(u32::MAX);
        self.ask(entry, false, position, len.min(left), queue, tickets);
    }

    fn ask(
        &mut self,
        entry: usize,
        size_only: bool,
        position: u64,
        len: u32,
        queue: &mpsc::UnboundedSender<ClipboardSignal>,
        tickets: &mut u32,
    ) {
        let ticket = self.request(entry, size_only, position, len, queue, tickets);
        self.asked.push(Asked {
            ticket,
            entry,
            size_only,
            position,
            len,
            data: Vec::new(),
        });
    }

    fn request(
        &self,
        entry: usize,
        size_only: bool,
        position: u64,
        len: u32,
        queue: &mpsc::UnboundedSender<ClipboardSignal>,
        tickets: &mut u32,
    ) -> u32 {
        let ticket = *tickets;
        *tickets = tickets.wrapping_add(1);
        // A session that is gone gives the request back, and dropping it answers it.
        let _ = self
            .source
            .send(ClipboardSignal::RelayRequested(RelayRequest {
                offer: self.offer,
                index: self.files[entry].0,
                size_only,
                position,
                len,
                reply: Reply {
                    to: Some(queue.clone()),
                    ticket,
                },
            }));
        ticket
    }

    /// The other session answered request `ticket`; `None` is a failure.
    pub(crate) fn arrived(
        &mut self,
        ticket: u32,
        data: Option<Vec<u8>>,
        queue: &mpsc::UnboundedSender<ClipboardSignal>,
        tickets: &mut u32,
    ) -> Arrived {
        let mut result = Arrived::default();
        let Some(at) = self.asked.iter().position(|a| a.ticket == ticket) else {
            return result;
        };
        let mut asked = self.asked.swap_remove(at);
        let entry = asked.entry;
        let size = |data: &[u8]| <[u8; 8]>::try_from(data.get(..8)?).ok();
        let failed = match data.filter(|d| !d.is_empty()) {
            Some(data) if asked.size_only => match size(&data).map(u64::from_le_bytes) {
                Some(size) => {
                    self.files[entry].1 = Some(size);
                    result.size = Some((entry, size));
                    false
                }
                None => true,
            },
            Some(data) => {
                asked.data.extend_from_slice(&data);
                let got = u32::try_from(asked.data.len()).unwrap_or(u32::MAX);
                if got < asked.len {
                    // A server may send less than asked for; ours would take a
                    // short answer for the end of the file.
                    let from = asked.position + u64::from(got);
                    asked.ticket =
                        self.request(entry, false, from, asked.len - got, queue, tickets);
                    self.asked.push(asked);
                    return result;
                }
                if self.blocks.len() >= MAX_BLOCKS {
                    self.blocks.pop_front();
                }
                self.blocks.push_back(Block {
                    entry,
                    position: asked.position,
                    data: std::mem::take(&mut asked.data),
                });
                false
            }
            None => true,
        };
        for request in std::mem::take(&mut self.waiting) {
            let is_size = request.flags.contains(FileContentsFlags::SIZE);
            let meant = usize::try_from(request.index).ok() == Some(entry)
                && if is_size {
                    asked.size_only
                } else {
                    let end = asked.position.saturating_add(u64::from(asked.len));
                    !asked.size_only && (asked.position..end).contains(&request.position)
                };
            let response = if failed && meant {
                Some(FileContentsResponse::new_error(request.stream_id))
            } else {
                self.answer(&request, queue, tickets)
            };
            match response {
                Some(response) => result.ready.push((request, response)),
                None => self.waiting.push(request),
            }
        }
        result
    }
}
