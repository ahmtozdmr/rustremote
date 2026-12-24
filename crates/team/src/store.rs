//! What the list needs from the place it is kept in. Existing files are never
//! changed: two people saving at the same time cannot destroy anything.

use std::future::Future;

use thiserror::Error;

/// A folder of the store.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    /// The revisions of the list; only administrators may write here.
    List,
    /// The folders of the people who ask for something.
    Requests,
    /// The folder of one of them; only they and the administrators may write.
    From(String),
}

/// Something in a folder of the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreEntry {
    /// Name without the path.
    pub name: String,
    /// A folder.
    pub is_dir: bool,
}

/// Why the store could not be used. The text is from the operating system or
/// the server and has no list content.
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum StoreError {
    /// The folder or file does not exist.
    #[error("not found: {0}")]
    NotFound(String),
    /// Reading or writing is not allowed.
    #[error("access denied: {0}")]
    Denied(String),
    /// The server did not accept the login.
    #[error("the server did not accept the login")]
    Login,
    /// The server has another key than the known one.
    #[error("the server has another key than expected")]
    OtherKey,
    /// Anything else: no network, server away, disk full.
    #[error("{0}")]
    Unreachable(String),
}

/// Where the files of a list are.
pub trait Store: Send + Sync {
    /// Names in a folder.
    fn list(
        &self,
        place: &Place,
    ) -> impl Future<Output = Result<Vec<StoreEntry>, StoreError>> + Send;
    /// Content of a file, at most [`crate::record::MAX_FILE`] bytes.
    fn read(
        &self,
        place: &Place,
        name: &str,
    ) -> impl Future<Output = Result<Vec<u8>, StoreError>> + Send;
    /// Add a file, complete or not at all. A file of that name is left alone.
    fn add(
        &self,
        place: &Place,
        name: &str,
        bytes: &[u8],
    ) -> impl Future<Output = Result<(), StoreError>> + Send;
}

/// A store in memory, for tests.
#[derive(Debug, Default)]
pub struct MemoryStore {
    files: std::sync::Mutex<Vec<(Place, String, Vec<u8>)>>,
}

impl MemoryStore {
    fn files(&self) -> std::sync::MutexGuard<'_, Vec<(Place, String, Vec<u8>)>> {
        self.files.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Delete a file, as somebody with access to the folder could.
    pub fn delete(&self, name: &str) {
        self.files().retain(|(_, file, _)| file != name);
    }

    /// Put a file there without any rule.
    pub fn put(&self, place: Place, name: &str, bytes: Vec<u8>) {
        self.delete(name);
        self.files().push((place, name.to_owned(), bytes));
    }

    /// Names of all files.
    pub fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.files().iter().map(|(_, n, _)| n.clone()).collect();
        names.sort();
        names
    }
}

impl Store for MemoryStore {
    async fn list(&self, place: &Place) -> Result<Vec<StoreEntry>, StoreError> {
        let files = self.files();
        let mut names: Vec<StoreEntry> = files
            .iter()
            .filter_map(|(at, name, _)| match (place, at) {
                (Place::Requests, Place::From(folder)) => Some((folder, true)),
                _ => (at == place).then_some((name, false)),
            })
            .map(|(name, is_dir)| StoreEntry {
                name: name.clone(),
                is_dir,
            })
            .collect();
        names.dedup();
        Ok(names)
    }

    async fn read(&self, place: &Place, name: &str) -> Result<Vec<u8>, StoreError> {
        self.files()
            .iter()
            .find(|(at, file, _)| at == place && file == name)
            .map(|(_, _, bytes)| bytes.clone())
            .ok_or_else(|| StoreError::NotFound(name.to_owned()))
    }

    async fn add(&self, place: &Place, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let mut files = self.files();
        if !files
            .iter()
            .any(|(at, file, _)| at == place && file == name)
        {
            files.push((place.clone(), name.to_owned(), bytes.to_vec()));
        }
        Ok(())
    }
}
