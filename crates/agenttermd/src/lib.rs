mod daemon;
mod lock;

pub mod cli;
pub mod process;
pub mod rpc;
pub mod storage;
mod workflow_runtime;

pub fn run_daemon(args: Vec<String>) -> Result<(), String> {
    daemon::run(args)
}
