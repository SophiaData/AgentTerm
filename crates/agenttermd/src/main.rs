mod daemon;
mod lock;
mod rpc;
mod storage;

fn main() {
    if let Err(error) = daemon::run(std::env::args().skip(1).collect()) {
        eprintln!("agenttermd: {error}");
        std::process::exit(1);
    }
}
