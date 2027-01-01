//! What a loop session may not read: the files that programs sign in with, and the project's `.env` files. Claude gets
//! it as settings of the command line with its sandbox on, so a command or a script can't read them either; Codex as
//! part of its permission profile. Only file names are looked at, never what a file holds.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::git;

/// Where programs keep what they sign in with. Not `~/.npmrc`, which npm reads for every command.
pub const CREDENTIALS: [&str; 17] = [
    "~/.ssh", "~/.gnupg", "~/.aws", "~/.azure", "~/.kube", "~/.config/gcloud", "~/.config/gh", "~/.docker/config.json", "~/.netrc",
    "~/.git-credentials", "~/.pypirc", "~/.cargo/credentials.toml", "~/.terraform.d/credentials.tfrc.json", "~/.claude/.credentials.json",
    "~/.codex/auth.json", "~/.gemini/oauth_creds.json", "~/Library/Keychains",
];

/// Those that are folders.
const CREDENTIAL_FOLDERS: [&str; 8] = ["~/.ssh", "~/.gnupg", "~/.aws", "~/.azure", "~/.kube", "~/.config/gcloud", "~/.config/gh", "~/Library/Keychains"];

/// `.env` files under these names may appear later too: Claude's read rules name them wherever they are.
const ENV_NAMES: [&str; 8] = [".env", ".env.local", ".env.*.local", ".env.development", ".env.production", ".env.staging", ".env.test", ".env.prod"];

/// The ends of a `.env.<x>` name that show an example without values, which a session may read.
const EXAMPLES: [&str; 6] = ["example", "sample", "template", "dist", "defaults", "schema"];

/// Files of a project that programs of the person read and act on. Claude Code keeps a session from these in the folder
/// it starts in; the project is another one.
const START_LATER: [&str; 9] = [
    ".claude/settings.json", ".claude/settings.local.json", ".claude/commands", ".claude/agents", ".claude/skills", ".claude/hooks", ".mcp.json", ".vscode", ".idea",
];

fn home() -> String {
    std::env::var("HOME").unwrap_or_default()
}

/// `~/x` as an absolute path.
pub fn expand(path: &str) -> String {
    path.strip_prefix("~/").map_or_else(|| path.to_string(), |rest| format!("{}/{rest}", home()))
}

/// Is this file name an env file with values: `.env` or `.env.<x>`, but not an example?
pub fn is_env_file(name: &str) -> bool {
    name == ".env" || name.strip_prefix(".env.").is_some_and(|rest| !rest.is_empty() && !EXAMPLES.iter().any(|end| rest == *end || rest.ends_with(&format!(".{end}"))))
}

/// Is it an example of an env file, which a session may read?
pub fn is_env_example(name: &str) -> bool {
    name.starts_with(".env.") && !is_env_file(name)
}

/// The env files in the project that git sees, tracked, untracked or ignored, as absolute paths. By name only.
pub fn env_files(root: &Path) -> Vec<PathBuf> {
    files_named(root, is_env_file)
}

fn files_named(root: &Path, wanted: fn(&str) -> bool) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for listing in [&["ls-files", "-z", "--cached", "--others", "--exclude-standard"][..], &["ls-files", "-z", "--others", "--ignored", "--exclude-standard"][..]] {
        let answer = git::command(root, listing).stdin(std::process::Stdio::null()).stderr(std::process::Stdio::null()).output();
        let names = answer.map(|answer| answer.stdout).unwrap_or_default();
        for file in names.split(|byte| *byte == 0).filter(|file| !file.is_empty()) {
            let file = String::from_utf8_lossy(file);
            let name = file.rsplit('/').next().unwrap_or_default();
            if wanted(name) && !found.contains(&root.join(file.as_ref())) {
                found.push(root.join(file.as_ref()));
            }
        }
    }
    found
}

/// Claude's tools whose rules name files. In other rules a `/` begins a command, and stays as it is.
const FILE_TOOLS: [&str; 7] = ["Read", "Edit", "Write", "MultiEdit", "NotebookEdit", "Glob", "Grep"];

/// A rule of the repository for each of these folders: the project, and the worktree that the session starts in.
fn in_folders(rule: &str, folders: &[&Path]) -> Vec<String> {
    let parts = rule.split_once('(').and_then(|(tool, rest)| Some((tool, rest.strip_suffix(')')?)));
    let Some((tool, path)) = parts.filter(|(tool, path)| FILE_TOOLS.contains(tool) && !path.is_empty()) else { return vec![rule.to_string()] };
    if path.starts_with("//") || path.starts_with("~/") {
        return vec![rule.to_string()];
    }
    // `/x` is from the folder of the settings, `x` and `./x` from where the session is; a bare name is one at any depth.
    let from_top = path.strip_prefix('/').or_else(|| path.strip_prefix("./"));
    let below = from_top.map_or_else(|| if path.contains('/') { path.to_string() } else { format!("**/{path}") }, str::to_string);
    let mut rules: Vec<String> = folders.iter().map(|folder| format!("{tool}(/{}/{below})", folder.display())).collect();
    if !path.starts_with('/') {
        rules.push(rule.to_string());
    }
    rules
}

/// The deny rules of the repository's own Claude settings: they apply in a loop session too, where the rest of those
/// files (hooks, allow rules, other settings) does not load. A path in them becomes an absolute one in each folder.
pub fn repo_denies(root: &Path, folders: &[&Path]) -> Vec<String> {
    let mut rules = Vec::new();
    for name in ["settings.json", "settings.local.json"] {
        let text = std::fs::read_to_string(root.join(".claude").join(name)).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        for rule in value.pointer("/permissions/deny").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            for rule in in_folders(rule, folders) {
                if !rules.contains(&rule) {
                    rules.push(rule);
                }
            }
        }
    }
    rules
}

/// The settings that a Claude loop session is started with (`--settings`). Reads of credentials and env files are denied
/// to its tools and, through the sandbox, to every command it runs; a command can't leave the sandbox, and the session
/// does not start without one. It starts in `start`, a worktree of the project at `root`, and writes there, in the
/// project (to land), in `writable` and in a temporary folder; not in files that start programs for the person later.
/// `desk` is the driver's own folder in an unattended loop: the session reads its answers there, and writes nothing. Nor
/// does it then change lbo's settings, which decide what the driver does (the first of `writable` is lbo's home).
pub fn claude_settings(root: &Path, start: &Path, git_dir: &str, writable: &[&str], desk: Option<&Path>) -> String {
    let places = [root, start];
    let mut files = env_files(root);
    files.extend(env_files(start));
    let mut denied: Vec<String> = CREDENTIALS.iter().map(|path| expand(path)).collect();
    denied.extend(files.iter().map(|file| file.display().to_string()));
    // A folder gets `/**` too; a file doesn't, since Claude reads `<file>/**` as a start that `.env.example` has too.
    let folders = CREDENTIAL_FOLDERS.iter().map(|path| expand(path));
    let mut rules: Vec<String> = folders.map(|path| format!("Read(/{path}/**)")).collect();
    rules.extend(denied.iter().map(|path| format!("Read(/{path})")));
    rules.extend(ENV_NAMES.iter().map(|name| format!("Read(**/{name})")));
    for folder in places {
        rules.extend(ENV_NAMES.iter().map(|name| format!("Read(/{}/**/{name})", folder.display())));
    }
    rules.extend(repo_denies(root, &places));
    let mut sandboxed = denied.clone();
    for folder in places {
        sandboxed.extend(ENV_NAMES.iter().map(|name| format!("{}/**/{name}", folder.display())));
    }
    let project = root.display().to_string();
    let writable: Vec<&str> = writable.iter().copied().chain([git_dir, &project]).filter(|folder| !folder.is_empty()).collect();
    let mut closed: Vec<String> = ["hooks", "config", "config.worktree"].iter().map(|name| format!("{git_dir}/{name}")).collect();
    closed.extend(START_LATER.iter().map(|name| format!("{project}/{name}")));
    // The sandbox takes a denied path as the start of others too (`.env` covers `.env.example`), so examples are opened again.
    let mut readable: Vec<String> = files_named(root, is_env_example).iter().map(|file| file.display().to_string()).collect();
    if let Some(state) = start.parent().and_then(Path::parent).filter(|_| start != root) {
        // The same examples in the worktree, and in lbo's clones of other code: without them git could not check those out.
        let inside: Vec<String> = files_named(start, is_env_example).iter().chain(&files_named(root, is_env_example)).filter_map(|file| {
            file.strip_prefix(start).or_else(|_| file.strip_prefix(root)).ok().map(|file| file.display().to_string())
        }).collect();
        for place in ["wt/_int", "full", "try", "build-*"] {
            for file in &inside {
                let file = format!("{}/{place}/{file}", state.display());
                if !readable.contains(&file) {
                    readable.push(file);
                }
            }
        }
        // A command may read the folder that the session starts in, where the person's home is closed: so the project is
        // opened by name. What is denied above lies inside it, and stays denied.
        readable.insert(0, project.clone());
    }
    if let Some(desk) = desk {
        closed.push(desk.display().to_string());
        closed.extend(writable.first().map(|home| format!("{home}/config.json")));
        readable.push(desk.join("answers").display().to_string());
    }
    json!({
        "permissions": {"deny": rules},
        "sandbox": {
            "enabled": true,
            "failIfUnavailable": true,
            "allowUnsandboxedCommands": false,
            "filesystem": {"denyRead": sandboxed, "allowRead": readable, "allowWrite": writable, "denyWrite": closed},
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::{expand, in_folders, is_env_file};
    use std::path::Path;

    #[test]
    fn rules_of_the_repository() {
        let folders = [Path::new("/p"), Path::new("/w")];
        let of = |rule: &str| in_folders(rule, &folders);
        assert_eq!(of("Read(/keys/**)"), ["Read(//p/keys/**)", "Read(//w/keys/**)"]);
        assert_eq!(of("Edit(./a/b)"), ["Edit(//p/a/b)", "Edit(//w/a/b)", "Edit(./a/b)"]);
        assert_eq!(of("Read(a/b)"), ["Read(//p/a/b)", "Read(//w/a/b)", "Read(a/b)"]);
        assert_eq!(of("Read(secret.txt)"), ["Read(//p/**/secret.txt)", "Read(//w/**/secret.txt)", "Read(secret.txt)"]);
        for rule in ["Read(//etc/x)", "Read(~/x)", "Bash(/usr/bin/make:*)", "Bash(rm:*)", "WebFetch", "Read"] {
            assert_eq!(of(rule), [rule]);
        }
    }

    #[test]
    fn env_names() {
        for name in [".env", ".env.local", ".env.production", ".env.staging.local", ".env.test"] {
            assert!(is_env_file(name), "{name}");
        }
        for name in [".env.example", ".env.sample", ".env.template", ".env.local.example", ".env.dist", ".envrc", "env", ".env.", "x.env"] {
            assert!(!is_env_file(name), "{name}");
        }
    }

    #[test]
    fn home_paths() {
        assert!(expand("~/.ssh").ends_with("/.ssh") && !expand("~/.ssh").starts_with('~'));
        assert_eq!(expand("/etc/x"), "/etc/x");
    }
}
