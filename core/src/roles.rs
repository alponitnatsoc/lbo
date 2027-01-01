//! The role definitions: the one source of the generated agent files and of the briefs.
#![allow(dead_code)] // until the port is complete

use serde_json::Value;

use crate::Failure;

/// In the order lbo.sh lists them (`ROLES`).
pub const ROLES: [&str; 11] = [
    "architect", "worker", "verifier", "merger", "analyst", "validator", "diagnostician", "security", "performance", "docs", "decider",
];

/// What a role is unless `config.roles` says otherwise. `run` says when an optional role is used:
/// always | medium (M and L items) | large (L only) | tagged (item tag names the role) | on_fail | off
pub struct RoleDefault {
    pub tier: &'static str,
    pub effort: &'static str,
    pub turns: u32,
    pub run: &'static str,
}

fn unknown(role: &str) -> Failure {
    Failure::new(1, format!("unknown role: {role}"))
}

pub fn role_default(role: &str) -> Result<RoleDefault, Failure> {
    let of = |tier, effort, turns, run| Ok(RoleDefault { tier, effort, turns, run });
    match role {
        "architect" => of("t3", "high", 8, "large"),
        "worker" => of("t2", "medium", 60, "always"),
        "verifier" => of("t1", "low", 15, "always"),
        "merger" => of("t2", "medium", 30, "always"),
        "analyst" => of("t2", "high", 20, "always"),
        "validator" => of("t2", "medium", 25, "large"),
        "diagnostician" => of("t2", "high", 30, "on_fail"),
        "security" => of("t2", "high", 15, "tagged"),
        "performance" => of("t2", "high", 15, "tagged"),
        "docs" => of("t1", "low", 15, "off"),
        "decider" => of("t2", "high", 12, "unattended"),
        _ => Err(unknown(role)),
    }
}

#[derive(Clone, Copy)]
pub enum Field {
    Tier,
    Effort,
    Turns,
    Run,
}

/// jq's `-r`: a string as it is, anything else as JSON.
pub fn raw(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// jq's `//`: null and false count as not there.
pub fn given(value: Option<&Value>) -> Option<&Value> {
    value.filter(|value| !matches!(value, Value::Null | Value::Bool(false)))
}

/// `.<key>` as jq reads it: nothing in null, an error in anything but an object.
fn member<'a>(value: Option<&'a Value>, key: &str) -> Result<Option<&'a Value>, Failure> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(map)) => Ok(map.get(key)),
        Some(other) => Err(Failure::new(5, format!("the settings are not in the expected form: no '{key}' in {other}"))),
    }
}

/// One field of a role (`role_field`): what `config.roles` says, or the default.
pub fn role_field(config: &Value, role: &str, field: Field) -> Result<String, Failure> {
    let default = role_default(role)?;
    let own = member(member(Some(config), "roles")?, role)?;
    let (key, fallback) = match field {
        Field::Tier => ("tier", default.tier.to_string()),
        Field::Effort => ("effort", default.effort.to_string()),
        Field::Turns => ("turns", default.turns.to_string()),
        Field::Run => ("run", default.run.to_string()),
    };
    let mut found = given(member(own, key)?);
    if found.is_none() && matches!(field, Field::Turns) {
        found = given(member(member(Some(config), "turns")?, role)?);
    }
    Ok(found.map_or(fallback, raw))
}

/// The model of a tier for "claude" or "codex"; "null" when the settings name none.
pub fn model(config: &Value, tier: &str, runtime: &str) -> Result<String, Failure> {
    let found = member(member(member(Some(config), "models")?, tier)?, runtime)?;
    Ok(found.map_or("null".to_string(), raw))
}

/// Every role and its tier, as "worker=t2 verifier=t1 ...", for the state commands (`tiers`).
pub fn tiers(config: &Value) -> Result<String, Failure> {
    let mut all = Vec::new();
    for role in ROLES {
        all.push(format!("{role}={}", role_field(config, role, Field::Tier)?));
    }
    Ok(all.join(" "))
}

/// The line of an agent file that limits its tools (`tools_of`).
pub fn tools_of(role: &str) -> &'static str {
    match role {
        "architect" => "tools: Read, Grep, Glob, Write",
        "verifier" => "tools: Read, Grep, Glob, Bash",
        "analyst" | "validator" | "security" | "performance" | "decider" => "tools: Read, Grep, Glob, Bash, Write",
        _ => "disallowedTools: Agent, Skill",
    }
}

/// `desc_of`
pub fn description(role: &str) -> Result<String, Failure> {
    let (title, does) = match role {
        "architect" => ("Architect", "Writes bounded spec chunks and checks a diff against locked decisions."),
        "worker" => ("Worker", "Implements one task inside its Allowed Write Paths in an external worktree."),
        "verifier" => ("Verifier", "Runs the given test, build and lint commands and reports pass or fail."),
        "merger" => ("Merger", "Merges task branches into the integration branch and enforces file locks."),
        "analyst" => ("Analyst", "Turns a plain-language request into a technical requirement draft and checks it against the project map for conflicts."),
        "validator" => ("Test Validator", "Decides which tests a requirement needs and which existing tests are obsolete, and writes a proposal. Never runs or edits tests."),
        "diagnostician" => ("Diagnostician", "Isolates the root cause of one failing check and writes a short finding. Never fixes."),
        "security" => ("Security Reviewer", "Reviews one requirement's diff for security and privacy problems only."),
        "performance" => ("Performance Reviewer", "Reviews one requirement's diff against performance and scalability requirements only."),
        "decider" => ("Decider", "In an unattended run, answers one question the person would otherwise be asked, from the project's goals, within hard limits."),
        "docs" => ("Docs Writer", "Updates user-facing notes and the changelog for one finished requirement."),
        _ => return Err(unknown(role)),
    };
    Ok(format!("Loop-budgeted-orchestration {title}. {does} Use only when the orchestrator dispatches it with a brief path."))
}

macro_rules! text {
    ($name:literal) => {
        include_str!(concat!("../text/roles/", $name, ".txt"))
    };
}

/// What every contract ends with.
const COMMON: &str = text!("common");

fn own_contract(role: &str) -> Result<&'static str, Failure> {
    Ok(match role {
        "architect" => text!("architect"),
        "worker" => text!("worker"),
        "verifier" => text!("verifier"),
        "merger" => text!("merger"),
        "analyst" => text!("analyst"),
        "validator" => text!("validator"),
        "diagnostician" => text!("diagnostician"),
        "security" => text!("security"),
        "performance" => text!("performance"),
        "docs" => text!("docs"),
        "decider" => text!("decider"),
        _ => return Err(unknown(role)),
    })
}

/// The role's instructions (`contract`), each line with its end.
pub fn contract(role: &str) -> Result<String, Failure> {
    Ok(format!("{}{COMMON}", own_contract(role)?))
}

/// The role file for "claude" (`lbo-<role>.md`) or "codex" (`lbo-<role>.toml`).
pub fn agent_file(config: &Value, role: &str, runtime: &str) -> Result<String, Failure> {
    let tier = role_field(config, role, Field::Tier)?;
    let effort = role_field(config, role, Field::Effort)?;
    let model = model(config, &tier, runtime)?;
    let description = description(role)?;
    let contract = contract(role)?;
    Ok(if runtime == "claude" {
        let turns = role_field(config, role, Field::Turns)?;
        let tools = tools_of(role);
        format!("---\nname: lbo-{role}\ndescription: {description}\nmodel: {model}\neffort: {effort}\nmaxTurns: {turns}\n{tools}\n---\n{contract}")
    } else {
        format!("name = \"lbo_{role}\"\ndescription = \"{description}\"\nmodel = \"{model}\"\nmodel_reasoning_effort = \"{effort}\"\ndeveloper_instructions = \"\"\"\n{contract}\"\"\"\n")
    })
}

/// Changes with anything here that a role file is made from; part of the key that says when to write them again.
pub fn definitions_sum() -> u32 {
    let mut all = include_str!("roles.rs").to_string();
    for role in ROLES {
        all.push_str(own_contract(role).unwrap_or_default());
    }
    all.push_str(COMMON);
    crate::context::cksum(all.as_bytes())
}
