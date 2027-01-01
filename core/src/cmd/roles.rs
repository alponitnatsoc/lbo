//! `lbo roles [item]`: which roles run for a requirement, and with which model.

use std::process::ExitCode;

use serde_json::Value;

use crate::context::Ctx;
use crate::out::Out;
use crate::roles::{given, raw, role_default};
use crate::{Failure, model};

/// The order the table has.
const SHOWN: [&str; 11] = [
    "worker", "verifier", "merger", "analyst", "architect", "validator", "diagnostician", "security", "performance", "docs", "decider",
];
/// Left out of a pipe: they are not optional.
const REQUIRED: [&str; 4] = ["worker", "verifier", "merger", "decider"];

fn rule(value: Option<&Value>) -> Option<Value> {
    match value? {
        Value::Bool(true) => Some(Value::from("always")),
        Value::Bool(false) => Some(Value::from("off")),
        Value::Null => None,
        other => Some(other.clone()),
    }
}

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let view = std::env::var_os("LBO_RENDER_ROLES").is_some_and(|value| !value.is_empty());
    table(ctx, args.first().map_or("", String::as_str), view, out)
}

/// `view`: every role with its models, which the terminal view lays out.
pub fn table(ctx: &Ctx, id: &str, view: bool, out: &mut Out) -> Result<ExitCode, Failure> {
    let config = ctx.config()?;
    let root = ctx.root()?;
    let state = ctx.project_path(&root);
    let project: Value = model::read(&ctx.backlog_file(&state))?;
    let items = project.get("items").and_then(Value::as_array);
    let item = items.into_iter().flatten().find(|item| item.get("id").and_then(Value::as_str) == Some(id));
    let field = |name: &str| given(item.and_then(|item| item.get(name)));
    let size = field("size").map_or("M".to_string(), raw);
    let tags: Vec<String> = field("tags").and_then(Value::as_array).into_iter().flatten().map(|tag| if tag.is_null() { String::new() } else { raw(tag) }).collect();
    let shown_id = if id.is_empty() { "none" } else { id };
    let mut table = format!("item: {shown_id}  size: {size}  tags: {}\n", tags.join(","));
    for role in SHOWN {
        if !view && REQUIRED.contains(&role) {
            continue;
        }
        let default = role_default(role)?;
        let own = config.get("roles").and_then(|roles| roles.get(role));
        let own_field = |name: &str| given(own.and_then(|own| own.get(name)));
        let of = |holder: Option<&Value>| rule(holder.and_then(|h| h.get("roles")).and_then(|roles| roles.get(role)));
        let run = of(item).or_else(|| of(Some(&project))).or_else(|| own_field("run").cloned());
        let run = run.as_ref().map_or(default.run.to_string(), raw);
        let tier = own_field("tier").map_or(default.tier.to_string(), raw);
        let effort = own_field("effort").map_or(default.effort.to_string(), raw);
        let tagged = tags.iter().any(|tag| tag == role);
        let on = match run.as_str() {
            "on_fail" => "on failure",
            "unattended" if view => "unattended",
            "always" => "yes",
            "medium" if size != "S" => "yes",
            "large" if size == "L" => "yes",
            "tagged" if tagged => "yes",
            _ => "no",
        };
        let models = if view {
            let models = ["claude", "codex"].map(|runtime| {
                let found = config.get("models").and_then(|m| m.get(&tier)).and_then(|t| t.get(runtime));
                format!("{runtime}={}", given(found).map_or("?".to_string(), raw))
            });
            format!("  {}", models.join(" "))
        } else {
            String::new()
        };
        table.push_str(&format!("{role:<14} {on:<10} {tier}/{effort}  (rule: {run}){models}\n"));
    }
    out.raw(table);
    Ok(ExitCode::SUCCESS)
}
