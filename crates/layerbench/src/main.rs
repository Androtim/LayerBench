//! Entrypoint for the standalone `LayerBench` 64-bit conformance executable.

use layerbench::runner::{execute_cli, parse_args};
use std::process::ExitCode;

fn main() -> ExitCode {
    match parse_args(std::env::args()) {
        Ok(mode) => ExitCode::from(execute_cli(mode) as u8),
        Err(err) => {
            eprintln!("Argument error: {err}");
            eprintln!("Run with --help for usage.");
            ExitCode::from(2)
        }
    }
}
