//! Shared control-plane types.  This crate intentionally has no UI, process,
//! filesystem or network dependency so every client speaks the same contract.

pub mod automation;
mod automation_store;
pub mod limits;
pub mod model;
pub mod protocol;
pub mod repository;
pub mod traits;
pub mod workflow;
