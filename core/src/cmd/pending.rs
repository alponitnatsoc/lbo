//! TO WIRE: what these commands ask of the proof and landing code of lbo.sh, which is being ported separately. Each
//! function names its shell original. The ones that only report say nothing until then; `failed_now` refuses, since an
//! empty answer would let a failed check wait.

use crate::Failure;
use crate::context::{Ctx, Project};

/// TO WIRE: `landed_note <id>`: its line with the line end, or nothing.
pub fn landed_note(_ctx: &Ctx, _project: &Project, _id: &str) -> Result<String, Failure> {
    Ok(String::new())
}

/// TO WIRE: `show_waiting`: the lines about deferred checks, each with its end, or nothing.
pub fn show_waiting(_ctx: &Ctx, _project: &Project) -> Result<String, Failure> {
    Ok(String::new())
}

/// TO WIRE: `left_checks`: the options `not-passed` and `not-run` for `loop done` and `loop begin`.
pub fn left_checks(_ctx: &Ctx, _project: &Project) -> Result<Vec<(&'static str, String)>, Failure> {
    Ok(Vec::new())
}

/// TO WIRE: `failed_now`: the failed checks of the active requirement as a JSON list.
pub fn failed_now(_ctx: &Ctx, _project: &Project) -> Result<String, Failure> {
    Err(Failure::new(1, "failed_now is not wired to the proof code yet"))
}

/// TO WIRE: `reconcile_checks`, after a full verifier ends DONE (the state lock is held).
pub fn reconcile_checks(_ctx: &Ctx, _project: &Project) -> Result<(), Failure> {
    Ok(())
}
