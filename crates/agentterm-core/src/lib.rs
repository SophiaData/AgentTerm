//! Shared control-plane contracts, persistence and managed-task admission.

pub mod automation;
mod automation_store;
pub mod journal;
pub mod limits;
pub mod model;
pub mod protocol;
pub mod repository;
pub mod task_ledger;
pub mod traits;
pub mod workflow;
