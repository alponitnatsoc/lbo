//! `lbo path`: this repository's state folder, made on first use.

use std::process::ExitCode;

use crate::Failure;
use crate::context::Ctx;
use crate::out::Out;

pub fn run(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let project = ctx.project()?;
    out.say(project.state.to_string_lossy());
    Ok(ExitCode::SUCCESS)
}
