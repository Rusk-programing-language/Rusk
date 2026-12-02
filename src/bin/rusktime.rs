//! The toast runtime. `rt` is the short form installed alongside it.

use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match rusk::runtime::run_cli(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}", rusk::runtime::report(&error));
            ExitCode::FAILURE
        }
    }
}
