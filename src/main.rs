#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(aegisrange::cli::run_from(std::env::args_os()))
}
