//! Pure domain models, tree/folder inheritance engine, protocol configs,
//! saved commands, and health-check definitions for RustRemote.
//!
//! This crate intentionally has zero I/O, database, GUI, or protocol dependencies.

pub mod address;
pub mod app_settings;
pub mod bulk;
pub mod colors;
pub mod command;
pub mod command_file;
pub mod config_search;
pub mod config_template;
pub mod device_config;
pub mod device_inventory;
pub mod device_kind;
pub mod device_passwords;
pub mod device_state;
pub mod domain_credentials;
pub mod error;
pub mod external_tool;
pub mod health;
pub mod icons;
pub mod id;
pub mod inherit;
pub mod jump;
pub mod management;
pub mod net_tables;
pub mod packet_capture;
pub mod policy_lookup;
pub mod ports;
pub mod protocol;
pub mod serial;
pub mod settings;
pub mod smart_folder;
pub mod smb;
pub mod subnet;
pub mod tags;
pub mod tree;
pub mod tunnel;
pub mod update;
pub mod windows_events;
pub mod windows_services;
pub mod workspace;

pub use app_settings::{AppSettings, FolderBookmark};
pub use command::{CommandGroup, CommandLibrary, SavedCommand};
pub use command_file::CommandFile;
pub use config_template::ConfigTemplate;
pub use device_passwords::DeviceLogin;
pub use domain_credentials::DomainCredential;
pub use error::CoreError;
pub use external_tool::ExternalTool;
pub use id::NodeId;
pub use inherit::Inheritable;
pub use protocol::Protocol;
pub use serial::SerialLine;
pub use settings::{ResolvedSettings, Settings};
pub use smart_folder::SmartFolder;
pub use tree::{Connection, ConnectionTree, Folder, Node, NodeKind};
pub use tunnel::Tunnel;
pub use workspace::{Layout, Workspace};
