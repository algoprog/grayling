//! The key of the bag: 32 bytes that only the person has. `KeyStore` is where they are kept: the system's keychain (the `keyring` crate:
//! service "Grayling", account "sentences"), else a file that only the person can read, and [`KeyStore::kind`] says which is in use, so
//! that the settings can say it plainly. Nothing here ever shows the key: its `Debug` is blank, and errors are fixed words.

use crate::settings::write_private;
use chacha20poly1305::aead::{OsRng, rand_core::RngCore};
use std::path::PathBuf;

/// The bag's key.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretKey(pub [u8; 32]);

impl SecretKey {
    pub fn random() -> SecretKey {
        let mut k = [0u8; 32];
        OsRng.fill_bytes(&mut k);
        SecretKey(k)
    }
}

impl std::fmt::Debug for SecretKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SecretKey(..)")
    }
}

/// Where the key is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// The system's keychain.
    Keychain,
    /// A file that only the person can read, because there is no keychain to use.
    File,
    /// Nowhere: for tests.
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyError {
    /// The keychain or the file cannot be used.
    Unavailable(&'static str),
    /// What is kept is not a key.
    Damaged,
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::Unavailable(why) => write!(f, "the bag's key cannot be kept or read: {why}"),
            KeyError::Damaged => write!(f, "the bag's key is damaged"),
        }
    }
}

impl std::error::Error for KeyError {}

/// Where the bag's key is kept. Never touched until a bag is first written or read.
pub trait KeyStore: Send {
    /// The key, when there is one.
    fn get(&mut self) -> Result<Option<SecretKey>, KeyError>;
    /// Makes a new key and keeps it (the old one, if any, is replaced).
    fn create(&mut self) -> Result<SecretKey, KeyError>;
    /// Forgets the key.
    fn delete(&mut self) -> Result<(), KeyError>;
    /// Where the key is (was last) kept.
    fn kind(&self) -> KeyKind;
}

/// A key kept in memory only (tests).
#[derive(Debug, Default)]
pub struct MemoryKeyStore {
    key: Option<SecretKey>,
}

impl MemoryKeyStore {
    pub fn new() -> MemoryKeyStore {
        MemoryKeyStore::default()
    }

    pub fn with(key: SecretKey) -> MemoryKeyStore {
        MemoryKeyStore { key: Some(key) }
    }
}

impl KeyStore for MemoryKeyStore {
    fn get(&mut self) -> Result<Option<SecretKey>, KeyError> {
        Ok(self.key.clone())
    }

    fn create(&mut self) -> Result<SecretKey, KeyError> {
        let k = SecretKey::random();
        self.key = Some(k.clone());
        Ok(k)
    }

    fn delete(&mut self) -> Result<(), KeyError> {
        self.key = None;
        Ok(())
    }

    fn kind(&self) -> KeyKind {
        KeyKind::Memory
    }
}

/// A key kept in a file that only the person can read (0600 in a 0700 folder; on Windows the folder is the person's own).
#[derive(Debug)]
pub struct FileKeyStore {
    path: PathBuf,
}

impl FileKeyStore {
    pub fn new(path: impl Into<PathBuf>) -> FileKeyStore {
        FileKeyStore { path: path.into() }
    }

    pub fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl KeyStore for FileKeyStore {
    fn get(&mut self) -> Result<Option<SecretKey>, KeyError> {
        match std::fs::read(&self.path) {
            Ok(b) => <[u8; 32]>::try_from(b.as_slice()).map(|k| Some(SecretKey(k))).map_err(|_| KeyError::Damaged),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(_) => Err(KeyError::Unavailable("the key file cannot be read")),
        }
    }

    fn create(&mut self) -> Result<SecretKey, KeyError> {
        let k = SecretKey::random();
        write_private(&self.path, &k.0).map_err(|_| KeyError::Unavailable("the key file cannot be written"))?;
        Ok(k)
    }

    fn delete(&mut self) -> Result<(), KeyError> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(KeyError::Unavailable("the key file cannot be removed")),
        }
    }

    fn kind(&self) -> KeyKind {
        KeyKind::File
    }
}

/// The system's keychain (macOS Keychain, Windows Credential Manager, the Secret Service on Linux), and the file `fallback` when there is
/// none to use (no D-Bus session, a locked-out keychain…). A key that is already in the file is used, so that bags written then still
/// open; a new key goes to the keychain when it takes it.
#[cfg(feature = "keyring")]
pub struct SystemKeyStore {
    service: String,
    account: String,
    fallback: FileKeyStore,
    kind: KeyKind,
}

#[cfg(feature = "keyring")]
impl SystemKeyStore {
    /// The store the app uses: service "Grayling", account "sentences", with the key file `fallback`.
    pub fn new(fallback: impl Into<PathBuf>) -> SystemKeyStore {
        SystemKeyStore::named("Grayling", "sentences", fallback)
    }

    pub fn named(service: &str, account: &str, fallback: impl Into<PathBuf>) -> SystemKeyStore {
        SystemKeyStore { service: service.into(), account: account.into(), fallback: FileKeyStore::new(fallback), kind: KeyKind::Keychain }
    }

    fn entry(&self) -> Result<keyring::Entry, keyring::Error> {
        keyring::Entry::new(&self.service, &self.account)
    }
}

#[cfg(feature = "keyring")]
impl KeyStore for SystemKeyStore {
    fn get(&mut self) -> Result<Option<SecretKey>, KeyError> {
        if let Some(k) = self.fallback.get()? {
            self.kind = KeyKind::File;
            return Ok(Some(k));
        }
        match self.entry().and_then(|e| e.get_secret()) {
            Ok(b) => {
                self.kind = KeyKind::Keychain;
                <[u8; 32]>::try_from(b.as_slice()).map(|k| Some(SecretKey(k))).map_err(|_| KeyError::Damaged)
            }
            Err(_) => Ok(None),
        }
    }

    fn create(&mut self) -> Result<SecretKey, KeyError> {
        let k = SecretKey::random();
        if self.entry().and_then(|e| e.set_secret(&k.0)).is_ok() {
            self.kind = KeyKind::Keychain;
            return Ok(k);
        }
        self.kind = KeyKind::File;
        self.fallback.create()
    }

    fn delete(&mut self) -> Result<(), KeyError> {
        let file = self.fallback.delete();
        // A keychain that cannot be reached holds no key of ours that could be used anyway.
        if let Ok(e) = self.entry() {
            let _ = e.delete_credential();
        }
        file
    }

    fn kind(&self) -> KeyKind {
        self.kind
    }
}

#[cfg(feature = "keyring")]
impl std::fmt::Debug for SystemKeyStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemKeyStore").field("kind", &self.kind).finish_non_exhaustive()
    }
}
