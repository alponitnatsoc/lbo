//! What `init` and `doctor` find out and say about a project and the providers (`onboarding.sh`). The repository survey
//! uses paths and Git metadata only.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::process::Stdio;
use std::thread;

use serde::Serialize;
use serde_json::Value;

use crate::context::Ctx;
use crate::out::Out;
use crate::{Failure, git, runtime, sys};

#[derive(Serialize)]
pub struct Inventory {
    /// There is more than documents and agent files.
    pub code: bool,
    /// Agent instruction files and folders, sorted.
    pub instruction_paths: Vec<String>,
}

const KNOWN: [&str; 13] = [
    "AGENTS.md",
    "AGENTS.override.md",
    "CLAUDE.md",
    "CLAUDE.local.md",
    "GEMINI.md",
    ".mcp.json",
    ".cursorrules",
    ".claude/",
    ".codex/",
    ".agents/",
    ".cursor/",
    ".github/copilot-instructions.md",
    ".github/instructions/",
];

/// The instruction file or folder that a path of the repository belongs to (`agent_path`).
fn agent_path(path: &str) -> Option<String> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let named = ["AGENTS.md", "AGENTS.override.md", "CLAUDE.md", "CLAUDE.local.md", "GEMINI.md", ".mcp.json", ".cursorrules"];
    if named.contains(&name) || path == ".github/copilot-instructions.md" || path.starts_with(".github/instructions/") {
        return Some(path.to_string());
    }
    let folders = [".claude", ".codex", ".agents", ".cursor"];
    if let Some((first, _)) = path.split_once('/')
        && folders.contains(&first)
    {
        return Some(format!("{first}/"));
    }
    folders.iter().find_map(|folder| {
        let (above, _) = path.split_once(&format!("/{folder}/"))?;
        Some(format!("{above}/{folder}/"))
    })
}

/// A path that does not make the project one with code.
fn is_document(path: &str) -> bool {
    matches!(path, ".gitignore" | ".gitattributes" | ".gitkeep" | ".DS_Store" | "README" | "LICENSE" | "COPYING")
        || ["README.", "LICENSE.", "CONTRIBUTING", "CHANGELOG", "docs/", "graphify-out/"].iter().any(|start| path.starts_with(start))
}

/// `project_inventory`; None when git cannot list the files (it has said why).
pub fn inventory(root: &Path) -> Option<Inventory> {
    let mut list = git::command(root, &["ls-files", "--cached", "--others", "--exclude-standard", "-z"]);
    let listed = list.stdin(Stdio::null()).stderr(Stdio::inherit()).output().ok()?;
    if !listed.status.success() {
        return None;
    }
    let mut code = false;
    let mut found = BTreeSet::new();
    for path in listed.stdout.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
        let path = String::from_utf8_lossy(path);
        match agent_path(&path) {
            Some(candidate) => {
                found.insert(candidate);
            }
            None => code |= !is_document(&path),
        }
    }
    // Per-machine settings are often ignored by Git. Check known paths directly.
    for path in KNOWN {
        let mut full = root.as_os_str().to_owned();
        full.push("/");
        full.push(path); // as text: a trailing slash means "a folder"
        let full = Path::new(&full);
        if full.exists() || full.is_symlink() {
            found.insert(path.to_string());
        }
    }
    Some(Inventory { code, instruction_paths: found.into_iter().collect() })
}

/// `inventory`, or the refusal `init` and `doctor` give.
pub fn inspect(root: &Path) -> Result<Inventory, Failure> {
    inventory(root).ok_or_else(|| Failure::new(1, format!("cannot inspect project paths at {}", root.display())))
}

/// A JSON file of the state, for a value read out of it.
pub fn read_json(file: &Path) -> Result<Value, Failure> {
    let value = fs::read(file).ok().and_then(|text| serde_json::from_slice(&text).ok());
    value.ok_or_else(|| Failure::new(5, format!("invalid project state: {}. Restore a known-good copy before continuing.", file.display())))
}

/// As `jq -r` shows a value.
pub fn raw(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
        None => "null".to_string(),
    }
}

/// The instruction policy recorded for exactly these paths; any other list is a new question.
pub fn recorded_instructions<'a>(recorded: &'a Value, paths: &[String]) -> Option<&'a Value> {
    let same = recorded.get("instruction_paths") == Some(&Value::from(paths.to_vec()));
    same.then(|| recorded.get("instructions")).flatten()
}

/// The lines of the instruction paths, as `jq -r '.[] | "  " + @json'` wrote them.
pub fn listed(paths: &[String]) -> String {
    paths.iter().map(|path| format!("  {}\n", Value::from(path.as_str()).to_string().replace('\u{7f}', "\\u007f"))).collect()
}

/// `show_project_setup`.
pub fn show_setup(ctx: &Ctx, root: &Path, state: &Path, info: &Inventory, out: &mut Out) -> Result<(), Failure> {
    // Up to 0.10.1 a submodule or separate Git directory was keyed by the folder above its metadata. Several checkouts
    // can share that folder, so its state is pointed out and never taken over.
    let common = git::read(root, &["rev-parse", "--path-format=absolute", "--git-common-dir"]);
    if let Some(above) = common.as_deref().and_then(|common| Path::new(common).parent()) {
        let earlier = ctx.project_path(above);
        let has = |folder: &Path| folder.join("backlog.json").is_file() || folder.join("map.json").is_file();
        if earlier.as_os_str() != state.as_os_str() && !has(state) && has(&earlier) {
            out.say(format!("Earlier state: {}", earlier.display()));
            out.say(format!("  An earlier version kept state there. If it belongs to this checkout, move its files to {}", state.display()));
        }
    }
    let (mut survey, mut instructions) = ("pending".to_string(), "pending".to_string());
    let recorded = state.join("onboarding.json");
    if recorded.is_file() {
        let recorded = read_json(&recorded)?;
        survey = raw(recorded.get("survey"));
        if let Some(chosen) = recorded_instructions(&recorded, &info.instruction_paths) {
            instructions = raw(Some(chosen));
        }
    }
    out.say(if state.join("map.json").is_file() {
        "Project context: map available. See lbo map. Use lbo map refresh to reconcile it with the backlog."
    } else if survey == "audit" {
        "Project context: audit selected. In Claude use /lbo audit, or in Codex use $lbo audit."
    } else if survey == "incremental" {
        "Project context: incremental discovery. The first /lbo add or $lbo add reads the affected code and asks about material gaps before drafting."
    } else if info.code {
        "Project context: code exists and a map is pending. Choose lbo init --audit or lbo init --incremental."
    } else {
        "Project context: new project. Start with /lbo add in Claude or $lbo add in Codex."
    });
    if !info.instruction_paths.is_empty() {
        out.say("Project agent instructions");
        out.raw(listed(&info.instruction_paths));
        out.say(match instructions.as_str() {
            "keep" => "  Keep the listed files. LBO stores its own setup outside the repository.",
            "review" => "  Review selected. Ask in the agent for a proposed diff before replacing any file.",
            _ => "  Choose lbo init --keep-agent-files or lbo init --review-agent-files.",
        });
    }
    Ok(())
}

/// `provider_report`: both providers, asked at the same time. True when one of them can do agent work.
pub fn provider_report(out: &mut Out) -> Result<bool, Failure> {
    const RUNTIMES: [&str; 2] = ["claude", "codex"];
    // Held around both probes: each catches these too, and the one that ends first must not put back the defaults.
    let _catch = sys::catch(&[sys::SIGINT, sys::SIGTERM, sys::SIGHUP]);
    let answers = thread::scope(|scope| {
        let probes = RUNTIMES.map(|name| scope.spawn(move || runtime::status(name)));
        probes.map(|probe| probe.join().unwrap_or(runtime::Auth::ProbeFailed))
    });
    if let Some(signal) = sys::caught() {
        return Err(Failure::silent(u8::try_from(128 + signal).unwrap_or(130)));
    }
    let mut ready = false;
    for (name, auth) in RUNTIMES.into_iter().zip(answers) {
        out.say(format!("  {name} {}", runtime::description(auth, name)));
        if let Some(guidance) = runtime::guidance(name, auth) {
            out.say(format!("    {guidance}"));
        }
        ready |= runtime::ready(auth, "");
    }
    Ok(ready)
}
