//! The sandbox in which lbo-loop runs checks before an unattended landing. They run code that an agent wrote, and lbo-loop
//! itself is in no sandbox. Everything is denied, and then a little allowed: a check writes only in its own checkout (not
//! in its git data) and its own temporary folder, has no network, and reads no credentials, env files, project, lbo home or
//! records of the driver. `sandbox-exec` on macOS, `bwrap` on Linux. Without one that works, `--unattended` does not start.
//!
//! LBO_CHECK_SANDBOX names the driver's folder of the project (`desk`) for the lbo commands that the driver starts. That
//! folder's sandbox.json says what else to close.

use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::ErrorKind;
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

use crate::cmd::{CREDENTIALS, expand, is_env_file};
use crate::{Failure, git, model, process};

/// In the environment of the lbo commands whose checks run in the sandbox.
pub const MARK: &str = "LBO_CHECK_SANDBOX";

/// What of the home folder a check may read: where tools keep themselves and what they downloaded.
const TOOLS: [&str; 30] = [
    ".cargo", ".rustup", ".nvm", ".npm", ".node-gyp", ".pnpm-store", ".yarn", ".bun", ".deno", ".volta", ".fnm", ".pyenv", ".rbenv", ".asdf", ".sdkman", ".jenv",
    ".gradle", ".m2", ".nuget", ".dotnet", ".pub-cache", ".swiftpm", ".local/bin", ".local/lib", ".local/share/mise", ".local/share/uv", "go", "Library/Developer",
    ".gitconfig", ".config/git",
];

/// Files in those folders that can hold a password or a token. The list of what programs sign in with comes on top.
const IN_TOOLS: [&str; 11] = [
    ".npmrc", ".cargo/credentials", ".cargo/config", ".cargo/config.toml", ".gradle/gradle.properties", ".m2/settings.xml", ".m2/settings-security.xml", ".nuget/NuGet",
    ".config/git/credentials", ".local/share/uv/credentials", ".pub-cache/credentials.json",
];

/// The variables that a check gets, besides LC_*. A short list: what is not on it could be a secret under any name.
const VARIABLES: [&str; 30] = [
    "PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "TERM", "TZ", "CI", "DEVELOPER_DIR", "SDKROOT", "JAVA_HOME", "CARGO_HOME", "RUSTUP_HOME", "RUSTUP_TOOLCHAIN",
    "GOPATH", "GOROOT", "NVM_DIR", "PYENV_ROOT", "RBENV_ROOT", "VOLTA_HOME", "BUN_INSTALL", "ANDROID_HOME", "ANDROID_SDK_ROOT", "DOTNET_ROOT", "GEM_HOME", "LBO_MIN_S",
    "NO_COLOR", "COLUMNS", "HOMEBREW_PREFIX",
];

/// Services of macOS that programs need to start, and that start, open or keep nothing for a check.
const SERVICES: [&str; 8] = [
    "com.apple.system.opendirectoryd.libinfo", "com.apple.system.opendirectoryd.membership", "com.apple.system.notification_center", "com.apple.system.logger",
    "com.apple.logd", "com.apple.bsd.dirhelper", "com.apple.SystemConfiguration.configd", "com.apple.diagnosticd",
];

const MKTEMP: &str = include_str!("../text/mktemp.sh");

/// The folder of the driver, when this command's checks run in the sandbox.
pub fn on() -> Option<PathBuf> {
    std::env::var_os(MARK).filter(|desk| !desk.is_empty()).map(PathBuf::from)
}

/// Saves what the checks of this project may not read, besides what is always closed.
pub fn prepare(desk: &Path, closed: &[&Path]) -> Result<(), Failure> {
    let closed: Vec<String> = closed.iter().map(|path| real(path).display().to_string()).collect();
    let text = json!({"closed": closed}).to_string();
    fs::write(desk.join("sandbox.json"), text).map_err(|e| Failure::new(1, format!("cannot write {}: {e}", desk.join("sandbox.json").display())))
}

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

fn home() -> PathBuf {
    real(Path::new(&std::env::var_os("HOME").unwrap_or_else(|| OsString::from("/nonexistent"))))
}

/// The places of one check.
struct Places {
    desk: PathBuf,
    /// The checkout that it tests.
    top: PathBuf,
    /// The git data of that checkout, when that is somewhere else (a worktree).
    git: Option<PathBuf>,
    temp: PathBuf,
    closed: Vec<PathBuf>,
}

/// Files with credentials inside what is open.
fn secrets() -> Vec<PathBuf> {
    let home = home();
    let in_home = |path: &str| path.strip_prefix("~/").map_or_else(|| PathBuf::from(expand(path)), |rest| home.join(rest));
    CREDENTIALS.iter().map(|path| in_home(path)).chain(IN_TOOLS.iter().map(|path| home.join(path))).collect()
}

/// A path in a profile of sandbox-exec.
fn quoted(path: &Path) -> String {
    format!("\"{}\"", path.display().to_string().replace('\\', "\\\\").replace('"', "\\\""))
}

fn profile(places: &Places) -> String {
    let each = |kind: &str, paths: &[PathBuf]| paths.iter().map(|path| format!(" ({kind} {})", quoted(path))).collect::<String>();
    let (home, top, temp) = (home(), quoted(&places.top), quoted(&places.temp));
    let shared = ["/Users", "/Volumes", "/private/tmp", "/private/var/tmp", "/private/var/folders", "/opt/homebrew/var", "/usr/local/var"].map(PathBuf::from);
    let tools: Vec<PathBuf> = TOOLS.iter().map(|tool| home.join(tool)).collect();
    let services: String = SERVICES.iter().map(|name| format!(" (global-name \"{name}\")")).collect();
    let git: Vec<PathBuf> = places.git.iter().cloned().collect();
    let mut text = String::from("(version 1)(deny default)\n");
    text.push_str("(allow process-exec process-fork sysctl-read file-map-executable ipc-posix-sem)(allow signal process-info* (target same-sandbox))\n");
    text.push_str("(allow ipc-posix-shm* (ipc-posix-name-regex #\"^/?psm_\"))(allow ipc-posix-shm-read* (ipc-posix-name \"apple.shm.notification_center\"))\n");
    text.push_str(&format!("(allow mach-lookup{services})\n"));
    // The last rule that matches counts.
    text.push_str("(allow file-read*)");
    text.push_str(&format!("(deny file-read*{} (subpath {}) (regex #\"^/dev/tty\"))\n", each("subpath", &shared), quoted(&home)));
    text.push_str(&format!("(allow file-read*{})\n", each("subpath", &tools)));
    text.push_str(&format!("(deny file-read*{} (subpath {}))\n", each("subpath", &places.closed), quoted(&places.desk)));
    text.push_str(&format!("(allow file-read* (subpath {top}){})\n", each("subpath", &git)));
    text.push_str(&format!("(deny file-read*{})\n", each("subpath", &secrets())));
    text.push_str("(deny file-read* (regex #\"/\\.env$\") (regex #\"/\\.env\\.[^/]*$\"))(allow file-read* (require-all (regex #\"\\.(example|sample|template|dist|defaults|schema)$\") (regex #\"/\\.env\\.[^/]*$\")");
    text.push_str(&format!(" (subpath {top})))\n"));
    text.push_str(&format!("(allow file-read* (subpath {temp}))(allow file-read-metadata)\n"));
    text.push_str("(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\"))(allow file-ioctl (literal \"/dev/null\"))\n");
    text.push_str(&format!("(allow file-write* (subpath {top}) (subpath {temp}))"));
    // Nor may a link stand in the place of one of these folders afterwards.
    text.push_str(&format!("(deny file-write* (literal {top}) (literal {temp}) (subpath {}))\n", quoted(&places.top.join(".git"))));
    text
}

/// The env files in the checkout: on Linux each is covered by name.
fn env_files(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && name != ".git" {
            env_files(&entry.path(), found);
        } else if !kind.is_dir() && is_env_file(&name.to_string_lossy()) {
            found.push(entry.path());
        }
    }
}

fn bwrap(places: &Places) -> Command {
    let mut command = process::command("bwrap");
    command.args(["--die-with-parent", "--new-session", "--unshare-user", "--unshare-net", "--unshare-pid", "--unshare-ipc", "--unshare-uts", "--ro-bind", "/", "/", "--dev", "/dev", "--proc", "/proc"]);
    let home = home();
    for folder in ["/tmp", "/var/tmp", "/run", "/home", "/root", "/mnt", "/media", "/srv"].map(PathBuf::from).iter().chain([&home]).filter(|folder| folder.is_dir()) {
        command.arg("--tmpfs").arg(real(folder));
    }
    for tool in TOOLS.iter().map(|tool| home.join(tool)) {
        command.arg("--ro-bind-try").arg(&tool).arg(&tool);
    }
    for folder in places.closed.iter().chain([&places.desk]) {
        command.arg("--tmpfs").arg(folder);
    }
    if let Some(git) = &places.git {
        command.arg("--ro-bind").arg(git).arg(git);
    }
    command.arg("--bind").arg(&places.top).arg(&places.top).arg("--bind").arg(&places.temp).arg(&places.temp);
    let own = places.top.join(".git");
    command.arg("--ro-bind-try").arg(&own).arg(&own);
    let mut hidden: Vec<PathBuf> = secrets().into_iter().filter(|file| TOOLS.iter().any(|tool| file.starts_with(home.join(tool)))).collect();
    env_files(&places.top, &mut hidden);
    for file in hidden {
        if file.is_dir() {
            command.arg("--tmpfs").arg(file);
        } else if file.is_file() {
            command.arg("--ro-bind").arg("/dev/null").arg(file);
        }
    }
    command
}

/// PATH without the folders that are closed: a shell would find a program there first, and could not start it.
fn search_path(all: &OsStr, temp: &Path) -> OsString {
    let home = home();
    let is_open = |folder: &PathBuf| {
        let real = real(folder);
        real.strip_prefix(&home).map_or(!real.starts_with("/Users"), |inside| TOOLS.iter().any(|tool| inside.starts_with(tool)))
    };
    let own = cfg!(target_os = "macos").then(|| temp.join("bin"));
    std::env::join_paths(own.into_iter().chain(std::env::split_paths(all).filter(is_open))).unwrap_or_else(|_| all.to_os_string())
}

/// Only the variables of the list, and folders of its own for what tools save.
pub fn environment(command: &mut Command, temp: &Path) {
    command.env_clear();
    for (name, value) in std::env::vars_os() {
        let known = name.to_str().is_some_and(|name| VARIABLES.contains(&name) || name.starts_with("LC_"));
        if name == "PATH" {
            command.env(name, search_path(&value, temp));
        } else if known {
            command.env(name, value);
        }
    }
    for (name, folder) in [("TMPDIR", ""), ("TMP", ""), ("TEMP", ""), ("XDG_CACHE_HOME", "cache"), ("NPM_CONFIG_CACHE", "npm"), ("GOCACHE", "go"), ("CLANG_MODULE_CACHE_PATH", "clang")] {
        command.env(name, if folder.is_empty() { temp.to_path_buf() } else { temp.join(folder) });
    }
    command.envs([("NPM_CONFIG_USERCONFIG", "/dev/null"), ("CARGO_NET_OFFLINE", "true"), ("GIT_TERMINAL_PROMPT", "0")]);
}

/// A new folder for one check, removed when this is dropped.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(desk: &Path) -> Result<Temp, Failure> {
        let all = desk.join("tmp");
        let cannot = |e: std::io::Error| Failure::new(1, format!("cannot make a temporary folder in {}: {e}", all.display()));
        fs::create_dir_all(&all).map_err(cannot)?;
        for n in 0.. {
            let folder = real(&all).join(format!("{}-{n}", std::process::id()));
            match fs::create_dir(&folder) {
                Ok(()) => return Ok(Temp(folder)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(cannot(e)),
            }
        }
        Err(Failure::silent(1))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `bash <args>` in `folder`, in the sandbox. `outside`: without it, for a check that the person approved for that (`outside`);
/// all else is the same.
pub fn bash(desk: &Path, folder: &Path, temp: &Path, outside: bool) -> Result<Command, Failure> {
    let top = git::read(folder, &["rev-parse", "--show-toplevel"]).map_or_else(|| real(folder), |top| real(Path::new(&top)));
    let desk = real(desk);
    if !top.starts_with(&desk) || top == desk {
        return Err(Failure::new(1, format!("no check was run: {} is no checkout of lbo-loop's own", top.display())));
    }
    let listed: Value = model::read(&desk.join("sandbox.json"))?;
    let closed = listed.get("closed").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(PathBuf::from).collect();
    let git = git::git_folder(&top).map(|(_, common)| common).filter(|common| !common.starts_with(&top));
    let places = Places { desk, top, git, temp: real(temp), closed };
    let mut command = if outside {
        process::command("bash")
    } else if cfg!(target_os = "macos") {
        let mut command = process::command("/usr/bin/sandbox-exec");
        command.arg("-p").arg(profile(&places));
        command
    } else {
        bwrap(&places)
    };
    environment(&mut command, &places.temp);
    if cfg!(target_os = "macos") {
        let own = places.temp.join("bin");
        let made = fs::create_dir_all(&own).and_then(|()| fs::write(own.join("mktemp"), MKTEMP)).and_then(|()| fs::set_permissions(own.join("mktemp"), fs::Permissions::from_mode(0o755)));
        made.map_err(|e| Failure::new(1, format!("cannot write in {}: {e}", own.display())))?;
    }
    if !outside {
        command.arg("bash");
    }
    command.current_dir(folder);
    Ok(command)
}

/// Tries the sandbox with what it has to refuse. Why it can't be used; None when it works.
pub fn refused(desk: &Path) -> Result<Option<String>, Failure> {
    let program = if cfg!(target_os = "macos") { "sandbox-exec" } else { "bwrap" };
    let cannot = |e: std::io::Error| Failure::new(1, format!("cannot try the sandbox for checks in {}: {e}", desk.display()));
    let folder = desk.join("probe");
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(folder.join("own")).map_err(cannot)?;
    fs::write(folder.join("record"), "kept\n").map_err(cannot)?;
    fs::write(folder.join("own/.env"), "MADE_UP=1\n").map_err(cannot)?;
    let listener = TcpListener::bind("127.0.0.1:0").map_err(cannot)?;
    let port = listener.local_addr().map_err(cannot)?.port();
    // git makes `own` a checkout, whose git data the check may not change
    if !git_init(&folder.join("own")) {
        return Ok(Some("git cannot make a repository for the test of the sandbox".to_string()));
    }
    let temp = Temp::new(desk)?;
    let record = crate::context::in_shell(&real(&folder).join("record").display().to_string());
    let script = format!(
        "{{ echo x > made && echo x > \"$TMPDIR/made\" && cat made > /dev/null; }} || echo nothing-runs\n\
         (echo x > {record}) 2>/dev/null && echo writes-outside\n(ln {record} linked && echo x > linked) 2>/dev/null && echo writes-through-a-link\n\
         (cat {record}) > /dev/null 2>&1 && echo reads-the-records\n(cat .env) > /dev/null 2>&1 && [ -s .env ] && echo reads-env-files\n\
         (echo x > .git/made) 2>/dev/null && echo writes-git-data\n(exec 3<> /dev/tcp/127.0.0.1/{port}) 2>/dev/null && echo has-a-network\necho done\n"
    );
    let mut command = bash(desk, &folder.join("own"), &temp.0, false)?;
    command.args(["-c", &script]).stdin(Stdio::null());
    let answer = command.output();
    let _ = fs::remove_dir_all(&folder);
    let answer = match answer {
        Ok(answer) => answer,
        Err(e) => return Ok(Some(format!("{program} cannot be started: {e}"))),
    };
    let said = String::from_utf8_lossy(&answer.stdout).split_whitespace().collect::<Vec<_>>().join(", ");
    if said == "done" {
        return Ok(None);
    }
    let why = String::from_utf8_lossy(&answer.stderr).lines().next().unwrap_or_default().to_string();
    Ok(Some(if said.is_empty() { format!("{program} runs nothing here: {why}") } else { format!("a check in {program} {}", said.trim_end_matches(", done")) }))
}

fn git_init(folder: &Path) -> bool {
    let mut command = process::command("git");
    for name in [git::DRIVER, "GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE"] {
        command.env_remove(name);
    }
    command.args(["init", "-q"]).arg(folder).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::{Places, environment, profile, quoted};
    use std::path::{Path, PathBuf};

    #[test]
    fn the_last_rules_keep_the_records_closed() {
        let places = Places { desk: PathBuf::from("/d"), top: PathBuf::from("/d/x/wt"), git: Some(PathBuf::from("/d/repo/.git")), temp: PathBuf::from("/d/tmp/1"), closed: vec![PathBuf::from("/p")] };
        let text = profile(&places);
        assert!(text.starts_with("(version 1)(deny default)"));
        let at = |what: &str| text.find(what).unwrap_or(usize::MAX);
        assert!(at("(deny file-read* (subpath \"/p\") (subpath \"/d\"))") < at("(allow file-read* (subpath \"/d/x/wt\") (subpath \"/d/repo/.git\"))"));
        assert!(at("(allow file-write* (subpath \"/d/x/wt\")") < at("(deny file-write* (literal \"/d/x/wt\")"));
        assert!(!text.contains("network"));
        assert_eq!(quoted(Path::new("/a\"b")), "\"/a\\\"b\"");
    }

    #[test]
    fn a_check_gets_no_other_variable() {
        let mut command = std::process::Command::new("x");
        environment(&mut command, Path::new("/t"));
        let names: Vec<String> = command.get_envs().filter(|(_, value)| value.is_some()).map(|(name, _)| name.to_string_lossy().into_owned()).collect();
        assert!(names.contains(&"TMPDIR".to_string()) && !names.iter().any(|name| name == "SSH_AUTH_SOCK" || name.to_lowercase().contains("token")));
    }
}
