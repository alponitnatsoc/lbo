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

/// The deny rules of the repository's own Claude settings: they apply in a loop session too, where the rest of those
/// files (hooks, allow rules, other settings) does not load. A path from the settings' folder becomes an absolute one.
pub fn repo_denies(root: &Path) -> Vec<String> {
    let mut rules = Vec::new();
    for name in ["settings.json", "settings.local.json"] {
        let text = std::fs::read_to_string(root.join(".claude").join(name)).unwrap_or_default();
        let value: Value = serde_json::from_str(&text).unwrap_or_default();
        for rule in value.pointer("/permissions/deny").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
            let rule = match rule.split_once("(/") {
                Some((tool, rest)) if !rest.starts_with('/') => format!("{tool}(/{}/{rest}", root.display()),
                _ => rule.to_string(),
            };
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
    }
    rules
}

/// The settings that a Claude loop session is started with (`--settings`). Reads of credentials and env files are denied
/// to its tools and, through the sandbox, to every command it runs; a command can't leave the sandbox, and the session
/// does not start without one. It writes in its folder, in `writable` and in a temporary folder.
pub fn claude_settings(root: &Path, writable: &[&str]) -> String {
    let files = env_files(root);
    let mut denied: Vec<String> = CREDENTIALS.iter().map(|path| expand(path)).collect();
    denied.extend(files.iter().map(|file| file.display().to_string()));
    // A folder gets `/**` too; a file doesn't, since Claude reads `<file>/**` as a start that `.env.example` has too.
    let folders = CREDENTIAL_FOLDERS.iter().map(|path| expand(path));
    let mut rules: Vec<String> = folders.map(|path| format!("Read(/{path}/**)")).collect();
    rules.extend(denied.iter().map(|path| format!("Read(/{path})")));
    rules.extend(ENV_NAMES.iter().map(|name| format!("Read(**/{name})")));
    rules.extend(repo_denies(root));
    let mut sandboxed = denied.clone();
    sandboxed.extend(ENV_NAMES.iter().map(|name| format!("{}/**/{name}", root.display())));
    let writable: Vec<&str> = writable.iter().copied().filter(|folder| !folder.is_empty()).collect();
    // The sandbox takes a denied path as the start of others too (`.env` covers `.env.example`), so examples are opened again.
    let examples: Vec<String> = files_named(root, is_env_example).iter().map(|file| file.display().to_string()).collect();
    json!({
        "permissions": {"deny": rules},
        "sandbox": {
            "enabled": true,
            "failIfUnavailable": true,
            "allowUnsandboxedCommands": false,
            "filesystem": {"denyRead": sandboxed, "allowRead": examples, "allowWrite": writable},
        },
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::{expand, is_env_file};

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
