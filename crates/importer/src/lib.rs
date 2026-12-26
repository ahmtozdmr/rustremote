//! External importers: connections from mRemoteNG `confCons.xml` and CSV,
//! device passwords from Excel and CSV.
//!
//! Legacy mRemoteNG decryption stays isolated inside this crate so
//! `rustremote-crypto` remains free of weak/legacy algorithms (MD5, CBC, PBKDF2-SHA1).

pub mod by_port;
pub mod csv;
pub mod devices;
pub mod error;
pub mod legacy_crypto;
pub mod mremoteng;
pub mod warning;

pub use by_port::{PortChoices, PortGroup, PortTarget};
pub use csv::{decode_text, export_csv, import_csv, CSV_COLUMNS, CSV_TEMPLATE};
pub use devices::{read_device_table, ColumnMap, DeviceRow, DeviceRows, DeviceTable, SkipReason};
pub use error::ImportError;
pub use legacy_crypto::DEFAULT_PASSWORD;
pub use mremoteng::{import_confcons, ImportResult, ImportedCredential};
pub use warning::ImportWarning;
