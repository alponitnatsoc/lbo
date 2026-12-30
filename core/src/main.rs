//! The Rust half of lbo. `scripts/lbo.sh` finds the project, then calls this program for the commands it has.
//!
//!   lbo-core status <state folder>      (the ORPHAN lines of `lbo.sh recover --check` on standard input)
//!   lbo-core report <state folder> <lbo home>
//!   lbo-core stale <state folder> <config.json> [minutes]

mod checks;
mod model;
mod report;
mod stale;
mod status;
mod time;

use std::fmt::Display;
use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

/// Why a command stopped: the message for the person and the exit code.
pub struct Failure {
    pub message: String,
    pub code: u8,
}

impl Failure {
    pub fn new(code: u8, message: impl Display) -> Self {
        Failure { message: message.to_string(), code }
    }
}

/// Commands add their text to `out`, so what was found before a failure is still shown.
fn run(args: &[&str], out: &mut String) -> Result<ExitCode, Failure> {
    match args {
        ["status", state] => status::run(Path::new(state), out),
        ["report", state, home] => report::run(Path::new(state), Path::new(home), out),
        ["stale", state, config] => stale::run(Path::new(state), Path::new(config), None, out),
        ["stale", state, config, minutes] => stale::run(Path::new(state), Path::new(config), Some(minutes), out),
        _ => Err(Failure::new(2, "lbo-core is called by lbo.sh; run: lbo help")),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let mut out = String::new();
    let result = run(&args, &mut out);
    // The reader may have closed the pipe already (`lbo status | head -1`); that is not an error.
    let _ = std::io::stdout().write_all(out.as_bytes());
    match result {
        Ok(code) => code,
        Err(failure) => {
            eprintln!("lbo: {}", failure.message);
            ExitCode::from(failure.code)
        }
    }
}
