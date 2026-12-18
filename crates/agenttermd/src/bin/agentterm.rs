fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(error) = agenttermd::cli::run(&args) {
        eprintln!("agentterm: {error}");
        std::process::exit(1);
    }
}
