//! Prints what `Host::detect` finds in this terminal: `cargo run --example host [FILE]`
//! (FILE gets the result instead of the terminal).

use rammi::host::{Host, HostConfig};

fn main() -> std::io::Result<()> {
    let _terminal = ratatui::init();
    let host = Host::detect(&HostConfig::default());
    ratatui::restore();
    match std::env::args().nth(1) {
        Some(path) => std::fs::write(path, format!("{host:?}\n")),
        None => {
            println!("{host:?}");
            Ok(())
        }
    }
}
