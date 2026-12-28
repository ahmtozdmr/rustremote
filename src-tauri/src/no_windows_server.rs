//! Stand-in for `windows_server.rs` on systems other than Windows, where the
//! window cannot be opened.

use rustremote_core::smb::SmbHost;
use rustremote_core::windows_events::{Event, EventQuery};
use rustremote_core::windows_services::{
    ServerError, Service, ServiceAction, ServiceDetail, ServiceStart,
};

use crate::commands::smb::SmbLogin;
use crate::commands::windows_server::Ports;

/// There is none.
pub enum Services {}

/// There is none.
pub enum EventReader {}

/// Some events, newest first.
pub struct Events {
    pub events: Vec<Event>,
    pub more: bool,
}

pub fn needs_new_connection(_: &ServerError) -> bool {
    true
}

impl Services {
    pub fn open(_: &SmbHost, _: &SmbLogin, _: Ports) -> Result<Self, ServerError> {
        Err(ServerError::Closed)
    }
    pub fn list(&mut self) -> Result<Vec<Service>, ServerError> {
        match *self {}
    }
    pub fn start_of(&mut self, _: String) -> Result<ServiceStart, ServerError> {
        match *self {}
    }
    pub fn detail(&mut self, _: &str) -> Result<ServiceDetail, ServerError> {
        match *self {}
    }
    pub fn act(
        &mut self,
        _: &str,
        _: ServiceAction,
        _: &[String],
    ) -> Result<Vec<String>, ServerError> {
        match *self {}
    }
}

impl EventReader {
    pub fn open(
        _: &SmbHost,
        _: &SmbLogin,
        _: Ports,
        _: EventQuery,
    ) -> Result<(Self, Events), ServerError> {
        Err(ServerError::Closed)
    }
    pub fn is_old_way(&self) -> bool {
        match *self {}
    }
    pub fn ask(&mut self, _: EventQuery) -> Result<Events, ServerError> {
        match *self {}
    }
    pub fn next(&mut self) -> Result<Events, ServerError> {
        match *self {}
    }
    pub fn text(&mut self, _: usize) -> Option<String> {
        match *self {}
    }
}
