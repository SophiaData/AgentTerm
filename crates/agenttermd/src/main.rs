fn main() {
    if let Err(error) = agenttermd::run_daemon(std::env::args().skip(1).collect()) {
        eprintln!("agenttermd: {error}");
        std::process::exit(1);
    }
}
