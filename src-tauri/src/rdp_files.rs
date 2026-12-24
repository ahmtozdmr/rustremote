//! Files copied in one embedded RDP tab, on offer for the others.
//!
//! The latest copy counts, as on any clipboard: files copied in another tab
//! take the place of older ones, and so does whatever is copied on this computer.

use std::sync::Arc;

use rustremote_proto_rdp::RemoteFiles;
use tokio::sync::watch;
use uuid::Uuid;

/// Files on the server of tab `owner`.
#[derive(Debug, Clone)]
pub struct Offer {
    /// Session the files were copied in.
    pub owner: Uuid,
    /// The list and the way to read them.
    pub files: RemoteFiles,
}

/// The offer all embedded RDP sessions share.
#[derive(Debug, Clone)]
pub struct SharedFiles(Arc<watch::Sender<Option<Offer>>>);

impl Default for SharedFiles {
    fn default() -> Self {
        Self(Arc::new(watch::Sender::new(None)))
    }
}

impl SharedFiles {
    /// Take part as session `owner`; its offer ends when the result is dropped.
    pub fn join(&self, owner: Uuid) -> Member {
        let mut offers = self.0.subscribe();
        // A tab opened later can paste them as well.
        offers.mark_changed();
        Member {
            shared: self.clone(),
            owner,
            offers,
        }
    }
}

/// One session's part in [`SharedFiles`].
#[derive(Debug)]
pub struct Member {
    shared: SharedFiles,
    owner: Uuid,
    offers: watch::Receiver<Option<Offer>>,
}

impl Member {
    /// Files were copied on this session's server.
    pub fn offer(&self, files: RemoteFiles) {
        let owner = self.owner;
        self.shared.0.send_replace(Some(Offer { owner, files }));
    }

    /// This session's files are gone from its server's clipboard.
    pub fn take_back(&self) {
        self.shared
            .0
            .send_if_modified(|now| now.take_if(|o| o.owner == self.owner).is_some());
    }

    /// Something else was copied on this computer.
    pub fn replaced(&self) {
        self.shared.0.send_if_modified(|now| now.take().is_some());
    }

    /// Wait for a change by another session: its files, or `None` when there
    /// are none any more.
    pub async fn changed(&mut self) -> Option<RemoteFiles> {
        loop {
            if self.offers.changed().await.is_err() {
                // Cannot happen: `shared` keeps the sender.
                std::future::pending::<()>().await;
            }
            let now = self.offers.borrow_and_update().clone();
            match now {
                Some(offer) if offer.owner == self.owner => {}
                other => return other.map(|o| o.files),
            }
        }
    }
}

impl Drop for Member {
    fn drop(&mut self) {
        self.take_back();
    }
}
