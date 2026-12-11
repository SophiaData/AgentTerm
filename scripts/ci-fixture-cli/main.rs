fn main() {
    let version = std::env::args().nth(1).as_deref() == Some("--version");
    if version {
        println!("fixture-cli 0.0.0");
        return;
    }
    println!("fixture-cli: no model. This process stays open so a session can be linked.");
    println!("fixture-cli: it does not run a task and does not report success.");
    std::thread::sleep(std::time::Duration::from_secs(20));
    std::process::exit(1);
}
