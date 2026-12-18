mod daemon;
mod lock;

pub mod cli;
pub mod rpc;
pub mod storage;

pub fn run_daemon(args: Vec<String>) -> Result<(), String> {
    daemon::run(args)
}
