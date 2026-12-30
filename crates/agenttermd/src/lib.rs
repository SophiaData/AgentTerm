mod approval_gate;
pub mod background_pty;
mod daemon;
mod lock;

pub mod cli;
pub mod process;
pub mod rpc;
pub mod storage;
mod workflow_runtime;

pub fn run_daemon(args: Vec<String>) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--approval-gate") {
        return approval_gate::run(&args[1..]);
    }
    daemon::run(args)
}
