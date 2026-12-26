//! The vault when the system refuses to lock the page of its key. The only test
//! in this file: it uses up what this process may lock.

use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use memsafe::type_state::MemSafe;
use rustremote_core::settings::CredentialRef;
use rustremote_crypto::{KdfParams, SecretString};
use rustremote_storage::Vault;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn take(&self) -> String {
        String::from_utf8(std::mem::take(&mut *self.0.lock().unwrap())).unwrap()
    }
}

#[test]
fn the_vault_opens_when_the_page_of_its_key_cannot_be_locked() {
    let log = Log::default();
    let writer = log.clone();
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .init();

    let password = SecretString::new("master-pw");
    let saved = CredentialRef("host".into());
    let mut vault = Vault::open_in_memory().unwrap();
    vault
        .initialize_with_params(&password, KdfParams::with_costs(1024, 1, 1, [7; 16]))
        .unwrap();
    vault
        .put_credential(&saved, &SecretString::new("host-pw"))
        .unwrap();
    vault.lock();
    assert_eq!(log.take(), "");

    // Windows allows about 50 pages by default, Linux usually 8 MB.
    let mut pages = Vec::new();
    while let Ok(page) = MemSafe::new([0u8; 4096]) {
        pages.push(page);
        if pages.len() == 20_000 {
            eprintln!("skipped: this account may lock as much as it likes");
            return;
        }
    }

    for _ in 0..2 {
        vault.unlock(&password).unwrap();
        let line = log.take();
        assert_eq!(line.lines().count(), 1, "{line}");
        assert!(line.contains("the key is not locked in memory"), "{line}");
        let found = vault.get_credential(&saved).unwrap().unwrap();
        assert_eq!(found.expose(), "host-pw");
        vault.lock();
        assert!(!vault.is_unlocked());
    }

    drop(pages);
    vault.unlock(&password).unwrap();
    assert_eq!(log.take(), "");
}
