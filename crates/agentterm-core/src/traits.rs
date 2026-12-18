use std::io;

use crate::model::{SessionSnapshot, TransportKind};

pub trait Clock: Send + Sync {
    fn now_millis(&self) -> u64;
}

pub trait SessionStore: Send + Sync {
    fn list_sessions(&self) -> Result<Vec<SessionSnapshot>, String>;
}

pub trait Transport: Send + Sync {
    fn kind(&self) -> TransportKind;
    fn connect(&self) -> io::Result<()>;
}
