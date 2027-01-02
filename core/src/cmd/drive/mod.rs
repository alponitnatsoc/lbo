//! lbo-loop (scripts/loop.sh): runs sessions until the backlog is done or needs the person, and waits for usage windows.
//! Run from inside the target repository. The lbo commands it needs are run as the script beside loop.sh.

mod desk;
pub mod guard;
mod judge;
mod turn;
mod usage;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::cmd::review;
use crate::folders::Folders;
use crate::landing::Repo;
use crate::model::Decision;
use crate::context::{Ctx, Project, cksum};
use crate::out::Out;
use crate::{Failure, cmd, config, git, install, lock, looks, model, one_worktree, owner, process, rules, runtime, secrets, sys};

/// The run ends with this exit code; what had to be said has been said.
struct Quit(u8);

type Step<T = ()> = Result<T, Quit>;

const HELP: &str = include_str!("../../../text/loop-help.txt");

pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let here = match std::env::var_os("LBO_SKILL_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("scripts"),
        None => ctx.source_dir.clone(),
    };
    match args.split_first() {
        Some((first, rest)) if first == turn::TURN => return turn::turn(ctx, rest, out),
        Some((first, rest)) if first == turn::SESSION => return turn::session(rest),
        Some((first, _)) if matches!(first.as_str(), "--version" | "-v") => {
            out.say(format!("lbo {}", ctx.version()));
            return Ok(ExitCode::SUCCESS);
        }
        Some((first, _)) if matches!(first.as_str(), "--help" | "-h" | "help") => {
            out.raw(HELP);
            return Ok(ExitCode::SUCCESS);
        }
        _ => {}
    }
    let code = match Driver::prepare(ctx, here, args, out) {
        Ok(mut driver) => driver.run(),
        Err(Quit(code)) => code,
    };
    Ok(ExitCode::from(code))
}

/// What stays the same for the whole run.
struct Setup {
    state: PathBuf,
    settings: Value,
    /// The runtimes of a relay, the preferred one first; otherwise the only one.
    order: Vec<String>,
    max: u64,
    autonomy: &'static str,
    auth_policy: &'static str,
    prompt: String,
    git_dir: String,
    claude_closed: Vec<String>,
    timeout: i64,
    poll: String,
}

/// What this run knows of a runtime.
#[derive(Default)]
struct Known {
    auth: Option<runtime::Auth>,
    /// Why it cannot be started.
    unusable: String,
    /// "<until> <why>"
    week: String,
    failed: String,
    said: String,
}

struct Driver<'a> {
    ctx: &'a Ctx,
    here: PathBuf,
    out: &'a mut Out,
    setup: Setup,
    /// Where the next session starts, when not in the project: a second look starts in an empty folder.
    session_dir: Option<PathBuf>,
    /// The session of this turn works in the integration worktree alone (`one_worktree`).
    one_worktree: bool,
    /// LBO_NOW for what this run starts, once the clock of the tests has been asked.
    now_given: Option<String>,
    known: BTreeMap<String, Known>,
    runtime: String,
    /// In a relay, the runtime that was named last in the log.
    works: String,
    fails: u32,
    stale: u32,
    /// The session that runs, and on top of it one that lbo-loop started to answer it.
    turns: Vec<Child>,
    /// The driver's own records, in an unattended loop, and the folder they go in.
    desk: Option<desk::Desk>,
    desk_folder: Option<PathBuf>,
    /// How often a second look at this decision ended at a usage limit.
    waited: BTreeMap<String, u32>,
    /// The lock of the role files and the lock of the project's driver.
    locks: Vec<fs::File>,
    marked: Option<Marked>,
    quiet: bool,
}

/// What `left_behind` needs once the traps are set.
struct Marked {
    identity: String,
    began: bool,
}

/// `echo ... >&2`; a reader that has gone ends the run.
fn warn(text: impl AsRef<str>) -> Step {
    match writeln!(std::io::stderr(), "{}", text.as_ref()) {
        Err(e) if e.kind() == ErrorKind::BrokenPipe => Err(Quit(141)),
        _ => Ok(()),
    }
}

fn fail<T>(code: u8, message: impl AsRef<str>) -> Step<T> {
    warn(message)?;
    Err(Quit(code))
}

/// A signal that arrived (`trap 'exit 130' INT` and the like).
fn check() -> Step {
    match sys::caught() {
        Some(signal) => Err(Quit(128 + u8::try_from(signal).unwrap_or(15))),
        None => Ok(()),
    }
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

fn with_home(ctx: &Ctx, program: impl AsRef<OsStr>) -> Command {
    let mut command = process::command(program);
    command.env("LBO_HOME", &ctx.home);
    command
}

/// `$(command)`: standard output without its last line ends, and the exit code; the rest stays as it is.
fn capture(command: &mut Command) -> (String, i32) {
    match command.stdin(Stdio::inherit()).stderr(Stdio::inherit()).output() {
        Ok(answer) => (String::from_utf8_lossy(&answer.stdout).trim_end_matches('\n').to_string(), process::exit_code(answer.status)),
        Err(_) => (String::new(), 127),
    }
}

fn status_of(command: &mut Command) -> i32 {
    command.status().map_or(127, process::exit_code)
}

/// A value of a JSON file, as `jq -r` prints it; empty when the file cannot be read.
fn read_value(file: &Path) -> Value {
    fs::read(file).ok().and_then(|content| serde_json::from_slice(&content).ok()).unwrap_or(Value::Null)
}

fn raw(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        value => value.to_string(),
    }
}

fn given<'v>(value: &'v Value, path: &str) -> Option<&'v Value> {
    value.pointer(path).filter(|found| !matches!(found, Value::Null | Value::Bool(false)))
}

fn length(value: Option<&Value>) -> usize {
    match value {
        Some(Value::Array(list)) => list.len(),
        Some(Value::Object(map)) => map.len(),
        Some(Value::String(text)) => text.chars().count(),
        _ => 0,
    }
}

fn prompt_for(runtime: &str) -> Step<String> {
    let usual = match runtime {
        "claude" => "/lbo resume mode=auto",
        "codex" => "$lbo resume mode=auto",
        _ => return fail(2, format!("loop: no way to start sessions of runtime '{runtime}'")),
    };
    Ok(env("LBO_PROMPT").unwrap_or_else(|| usual.to_string()))
}

/// The permissions of a Codex session, for its `-c`: it writes in its checkout and these folders, and cannot read credentials.
/// `--sandbox` would make Codex ignore them. One table, since Codex splits a key at its dots.
/// `desk` is the driver's own folder, and the first of `writable` is lbo's home, whose settings decide what the driver does.
fn codex_profile(writable: &[&str], desk: Option<&Path>) -> String {
    let roots: Vec<String> = writable.iter().map(|folder| format!("{}=true", Value::from(*folder))).collect(); // a JSON string is one in TOML too
    let kept: String = desk.into_iter().flat_map(|desk| [desk.display().to_string(), format!("{}/config.json", writable.first().unwrap_or(&""))]).map(|path| format!(",{}=\"read\"", Value::from(path))).collect();
    format!("permissions.lbo={{extends=\":workspace\",workspace_roots={{{}}},filesystem={{{}{kept}}}}}", roots.join(","), denied())
}

/// Is a usage window used up? The CLIs round, so 99% can be all of it.
fn is_full(used: &str) -> bool {
    used.parse::<f64>().is_ok_and(|used| used >= 99.0)
}

/// The same for a session that only reads, and that does not read these folders either.
fn read_only_profile(also: &[&str]) -> String {
    let also: Vec<String> = also.iter().filter(|folder| !folder.is_empty()).map(|folder| format!(",{}=\"deny\"", Value::from(*folder))).collect();
    format!("permissions.lbo={{extends=\":read-only\",filesystem={{{}{}}}}}", denied(), also.concat())
}

/// Credentials, and the project's env files.
fn denied() -> String {
    let moved = env("CODEX_HOME").map(|home| format!("{home}/auth.json"));
    let root = fs::canonicalize(git::read(Path::new("."), &["rev-parse", "--show-toplevel"]).unwrap_or_default()).unwrap_or_default();
    let env_files = if root.as_os_str().is_empty() { Vec::new() } else { guard::env_files(&root) };
    let env_files = env_files.into_iter().map(|file| file.display().to_string());
    let denied: Vec<String> = guard::CREDENTIALS.iter().map(ToString::to_string).chain(moved).chain(env_files).map(|path| format!("{}=\"deny\"", Value::from(path))).collect();
    denied.join(",")
}

/// Is there a Bash rule in these settings that matches the script?
fn allowed(settings: &[PathBuf], script: &str) -> bool {
    settings.iter().filter(|file| file.is_file()).any(|file| {
        let value = read_value(file);
        let rules = value.pointer("/permissions/allow").and_then(Value::as_array);
        for rule in rules.into_iter().flatten() {
            let Some(rule) = rule.as_str() else { break };
            let pattern = if rule == "Bash" {
                "*"
            } else {
                let Some(inside) = rule.strip_prefix("Bash(").and_then(|rule| rule.strip_suffix(')')) else { continue };
                inside.strip_suffix(":*").or_else(|| inside.strip_suffix(" *")).unwrap_or(inside)
            };
            let matched = pattern.lines().any(|line| sys::pattern_matches(line.trim_matches([' ', '\t']).as_bytes(), script.as_bytes()));
            if matched {
                return true;
            }
        }
        false
    })
}

/// Lists from the person's settings are added to lbo's, and a command they exclude runs outside the sandbox, where it
/// could read what the loop must not. What to tell them, when there is one; asked before every Claude session.
fn excluded_commands() -> Option<String> {
    let config = env("CLAUDE_CONFIG_DIR").map_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude"), PathBuf::from);
    [config.join("settings.json"), config.join("settings.local.json")].iter().find_map(|file| {
        let list = read_value(file).pointer("/sandbox/excludedCommands").and_then(Value::as_array).filter(|list| !list.is_empty()).cloned()?;
        let shown: Vec<String> = list.iter().map(|one| one.as_str().unwrap_or_default().to_string()).collect();
        Some(format!(
            "loop: {} has sandbox.excludedCommands ({}). Those commands would run outside the sandbox in a loop session, where they could read\n  credentials and env files. Remove the list (or move it to a project's own .claude/settings.local.json), then run again",
            file.display(), shown.join(", ")
        ))
    })
}

/// A headless session cannot approve a command, and rules match the path as typed. The orchestrator calls lbo.sh
/// through the skill link, agents through the path their briefs name: without a rule for both, each session stops
/// at its first call. The text says what to add.
fn claude_permissions(here: &Path) -> Result<(), String> {
    let config = env("CLAUDE_CONFIG_DIR").map_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude"), PathBuf::from);
    let settings = [config.join("settings.json")];
    if let Some(excluded) = excluded_commands() {
        return Err(excluded);
    }
    // The sandbox opens the git data of the folder that the session starts in, and the project's own: not that of a third.
    let top = git::read(Path::new("."), &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    if git::git_folder(Path::new(&top)).is_some_and(|(own, common)| own != common) {
        return Err(format!("loop: {top} is a linked worktree. A Claude session in its sandbox could not land work there: start lbo-loop in the main checkout"));
    }
    let missing: Vec<String> = [here.join("lbo.sh"), config.join("skills/lbo/scripts/lbo.sh")]
        .iter()
        .filter(|script| script.exists())
        .map(|script| script.display().to_string())
        .filter(|script| !allowed(&settings, script))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    let mut text = "loop: headless sessions cannot approve commands, and permission rules must allow both paths of the lbo script.\n".to_string();
    text.push_str(&format!("  Add these to permissions.allow in {}/settings.json, then run again. A loop session does not load the settings of the repository (.claude/):\n", config.display()));
    for script in &missing {
        text.push_str(&format!("    \"Bash({script}:*)\"\n"));
    }
    text.push_str("  Every check runs through lbo.sh exec and every commit through lbo.sh commit, so neither needs a rule of its own.");
    Err(text)
}

fn report_auth(runtime: &str, auth: runtime::Auth) -> Step {
    if auth == runtime::Auth::Subscription {
        return Ok(());
    }
    warn(format!("loop: {runtime} {}", runtime::description(auth, runtime)))?;
    runtime::guidance(runtime, auth).map_or(Ok(()), warn)
}

impl<'a> Driver<'a> {
    /// What comes before the driver takes the project: settings, arguments, sign-in and permissions.
    fn prepare(ctx: &'a Ctx, here: PathBuf, args: &[String], out: &'a mut Out) -> Step<Driver<'a>> {
        let (mut autonomy, mut auth_policy, mut words) = ("halt", "subscription", Vec::new());
        for word in args {
            match word.as_str() {
                "--unattended" => autonomy = "decide",
                "--allow-alternative-auth" => auth_policy = "allow-alternative",
                _ => words.push(word.clone()),
            }
        }
        let lbo = here.join("lbo.sh");
        let (state, code) = capture(with_home(ctx, &lbo).arg("path"));
        if code != 0 {
            return Err(Quit(2));
        }
        let state = PathBuf::from(state);
        if let Err(failure) = cmd::setup::refresh(ctx) {
            if !failure.message.is_empty() {
                warn(format!("lbo: {}", failure.message))?;
            }
            return Err(Quit(2));
        }
        let agents = config::agents_shared().map_err(|_| Quit(2))?;
        let settings = ctx.config().map_err(|_| Quit(2))?;

        let first = match words.first().filter(|word| !word.is_empty()) {
            Some(word) => word.clone(),
            None => {
                let (first, code) = capture(with_home(ctx, &lbo).args(["loop", "runtime"]));
                if code != 0 {
                    return Err(Quit(2));
                }
                first
            }
        };
        let mut order = vec![first.clone()];
        let mut max = words.get(1);
        // More than one: a relay, the preferred one first.
        if let Some(second) = max.filter(|word| !word.is_empty() && !word.contains(|c: char| c.is_ascii_digit())) {
            order.push(second.clone());
            max = words.get(2);
        }
        let max = max.map(String::as_str).filter(|word| !word.is_empty()).unwrap_or("40");
        let digits_only = max.bytes().all(|byte| byte.is_ascii_digit());
        let Some(max) = max.parse::<u64>().ok().filter(|max| digits_only && *max > 0) else { return fail(2, "loop: max_iterations must be a positive integer") };
        if let [_, second] = order.as_slice() {
            prompt_for(second)?;
            if *second == first {
                return fail(2, "loop: name two different runtimes, the preferred one first");
            }
        }
        let prompt = prompt_for(&first)?;

        // Codex's sandbox keeps .git read-only, so a session could make no worktree and no commit.
        let (git_dir, code) = capture(git::command(Path::new("."), &["rev-parse", "--path-format=absolute", "--git-common-dir"]).env("LBO_HOME", &ctx.home));
        if code != 0 {
            return Err(Quit(2));
        }
        // Nobody watches a loop session, so nothing from outside may reach it. The repository's own settings could start
        // programs (hooks, a key helper, a status line) and allow commands; only the person's count.
        let mut claude_closed: Vec<String> = ["--setting-sources", "user", "--strict-mcp-config", "--disallowedTools", "WebSearch", "WebFetch", "EnterWorktree"].map(str::to_string).to_vec();
        // From here on git runs nothing that a session could have left in the repository.
        git::guard_driver(Path::new(&git_dir));
        // Nor may a loop session change the skill it runs on: its folder can sit inside a directory the settings allow.
        let skill = fs::canonicalize(here.join("..")).unwrap_or_default().display().to_string();
        if git::read(Path::new("."), &["rev-parse", "--show-toplevel"]).unwrap_or_default() != skill {
            claude_closed.push(format!("Edit(/{skill}/**)"));
        }
        let timeout = match env("LBO_TIMEOUT_S") {
            Some(text) => text.parse().unwrap_or(i64::MAX),
            None => (given(&settings, "/iteration_timeout_min").and_then(Value::as_f64).unwrap_or(90.0) * 60.0) as i64,
        };
        let poll = env("LBO_POLL_S").unwrap_or_else(|| "60".to_string());

        let setup = Setup { state, settings, order, max, autonomy, auth_policy, prompt, git_dir, claude_closed, timeout, poll };
        let mut driver = Driver {
            ctx,
            here,
            out,
            setup,
            session_dir: None,
            one_worktree: false,
            now_given: None,
            known: BTreeMap::new(),
            runtime: first,
            works: String::new(),
            fails: 0,
            stale: 0,
            turns: Vec::new(),
            desk: None,
            desk_folder: None,
            waited: BTreeMap::new(),
            locks: vec![agents],
            marked: None,
            quiet: false,
        };
        driver.checks()?;
        Ok(driver)
    }

    fn is_relay(&self) -> bool {
        self.setup.order.len() > 1
    }

    /// The variables that a session does not get, so that it works on the subscription.
    fn left_out(&self) -> Vec<&'static str> {
        if self.setup.auth_policy == "allow-alternative" || env("LBO_CMD").is_some() { Vec::new() } else { runtime::other_accounts() }
    }

    /// What must hold before the driver takes the project.
    /// Each tool loads the skill by its name. Another copy there would give the session other instructions than this program goes by.
    fn one_copy(&self) -> Step {
        if env("LBO_CMD").is_some() {
            return Ok(());
        }
        let root = self.ctx.root().map_err(|_| Quit(2))?;
        for runtime in &self.setup.order {
            let prompt = prompt_for(runtime)?;
            let is_end = |rest: &str| !rest.starts_with(|next: char| next.is_ascii_alphanumeric() || "-_/".contains(next));
            let loads = match runtime.as_str() {
                "claude" => prompt.trim_start().strip_prefix("/lbo").is_some_and(is_end),
                _ => prompt.match_indices("$lbo").any(|(at, name)| is_end(prompt.get(at + name.len()..).unwrap_or_default())),
            };
            if !loads {
                continue;
            }
            for place in install::skill_places(runtime, &root) {
                if let Some(other) = install::other_copy(self.ctx, &place) {
                    return fail(2, format!(
                        "loop: {runtime} would load another copy of lbo than the one that runs, so it would follow other instructions:\n  the skill:   {} ({})\n  the program: {}\n  Use one of them. This one: {}   The other one: start its own loop, {}",
                        place.display(), other.display(), self.ctx.skill_dir.display(), install::use_this_copy(self.ctx, &place), other.join("scripts/loop.sh").display()
                    ));
                }
            }
        }
        Ok(())
    }

    fn checks(&mut self) -> Step {
        self.one_copy()?;
        let accounts = format!("/runtimes/{}/accounts", self.runtime);
        if length(given(&self.setup.settings, &accounts)) > 0 {
            // removed in 0.8.1
            warn(format!("loop: 'accounts' in {} is no longer used; this run uses the login and environment it was started with", self.ctx.config_path().display()))?;
        }
        if self.setup.autonomy == "decide" {
            // Nothing may need the person: landing leaves a checkpoint, and the goals are written down.
            let backlog = read_value(&self.setup.state.join("backlog.json"));
            if !matches!(given(&backlog, "/land").and_then(Value::as_str), Some("ff" | "squash")) {
                return fail(2, "loop: --unattended needs ff or squash landing, so each requirement leaves a checkpoint. Set it: lbo backlog project '{\"land\": \"squash\"}'");
            }
            let map = read_value(&self.setup.state.join("map.json"));
            if length(given(&map, "/objectives")) == 0 {
                return fail(2, "loop: --unattended needs a project map with objectives, which the Decider decides against (lbo.sh map-seed, then add them)");
            }
            let root = self.ctx.root().map_err(|_| Quit(2))?;
            match desk::probe(self.ctx, &self.setup.state, &root, Path::new(&self.setup.git_dir)) {
                Ok(folder) => self.desk_folder = Some(folder),
                Err(why) => return fail(2, format!("loop: --unattended can't start: {why}")),
            }
            self.say(format!("loop: unattended; decisions go to the Decider and are logged in {}/decisions.jsonl; review with lbo.sh report", self.setup.state.display()))?;
        }
        let left_out = self.left_out();
        if !left_out.is_empty() {
            warn(format!("loop: {} is set and would be billed apart from your subscription, so the sessions do not get it (--allow-alternative-auth passes it on)", left_out.join(", ")))?;
        }
        if !self.is_relay() && env("LBO_CMD").is_none() {
            let auth = runtime::status(&self.runtime, &self.left_out());
            check()?;
            report_auth(&self.runtime, auth)?;
            if !runtime::ready(auth, self.setup.auth_policy) {
                return Err(Quit(2));
            }
            if self.runtime == "claude" && let Err(rules) = claude_permissions(&self.here) {
                return fail(2, rules);
            }
        }
        Ok(())
    }

    /// Takes the project, runs the sessions, and leaves things in order however it ends.
    fn run(&mut self) -> u8 {
        sys::ignore(sys::SIGQUIT); // as bash does
        let mut catch = None;
        let result = self.take().and_then(|identity| {
            catch = Some(sys::catch(&[sys::SIGINT, sys::SIGTERM, sys::SIGHUP]));
            self.marked = Some(Marked { identity: identity.clone(), began: false });
            self.work(&identity)
        });
        let code = match result {
            Err(Quit(code)) => code,
            Ok(()) => 0,
        };
        self.quiet = code == 141;
        self.leave();
        drop(catch);
        code
    }

    fn logs(&self, name: &str) -> PathBuf {
        self.setup.state.join("logs").join(name)
    }

    /// The lock and marker of the one driver of this project; returns this driver's identity.
    fn take(&mut self) -> Step<String> {
        // The lock file stays in place. The kernel releases the lock when the driver and its active turn both end.
        let lock = match config::try_exclusive(&self.logs("loop-driver.lock")) {
            Ok(Some(lock)) => lock,
            Ok(None) => return fail(2, "loop: another lbo-loop already works on this project"),
            Err(e) => return fail(2, format!("loop: cannot lock {}: {e}", self.logs("loop-driver.lock").display())),
        };
        self.locks.push(lock);
        let previous = fs::read_to_string(self.logs("loop-driver")).unwrap_or_default();
        if let Some((pid, start)) = previous.trim_end_matches('\n').split_once('|') {
            let numbered = !pid.is_empty() && !pid.starts_with('0') && pid.bytes().all(|byte| byte.is_ascii_digit());
            if numbered && !start.is_empty() && owner::started(pid) == start {
                return fail(2, format!("loop: another lbo-loop already works on this project (process {pid})"));
            }
        }
        self.no_other_session()?;
        let pid = std::process::id();
        Ok(format!("{pid}|{}", owner::started(&pid.to_string())))
    }

    /// A turn watches its session until that ends, and holds the lock, unless the turn itself was killed.
    fn no_other_session(&self) -> Step {
        let session = fs::read_to_string(turn::session_file(&self.setup.state)).unwrap_or_default();
        if let Some((pid, start)) = session.trim_end_matches('\n').split_once('|')
            && !start.is_empty()
            && pid.parse::<u32>().is_ok_and(|pid| pid > 1)
            && owner::started(pid) == start
        {
            return fail(2, format!("loop: a session that an lbo-loop started still works on this project, and nothing watches its time limit. End it first: kill {pid}"));
        }
        Ok(())
    }

    fn work(&mut self, identity: &str) -> Step {
        check()?;
        self.recovered()?;
        if self.is_relay() && self.running() != Some(0) {
            return fail(2, "loop: another session still works on this project (lbo.sh status). End it first; if it is gone: lbo.sh finish <id> READY");
        }
        // lbo.sh asks whether this process still runs
        let marker = self.logs("loop-driver");
        if let Err(e) = fs::write(&marker, format!("{identity}\n")) {
            return fail(2, format!("loop: cannot write {}: {e}", marker.display()));
        }
        check()?;
        // Also clears a halt this wrapper set in an earlier run.
        let runtime = self.runtime.clone();
        let code = self.setl_status(&["begin", &runtime, self.setup.autonomy], false);
        check()?;
        if code != 0 {
            return Err(Quit(2));
        }
        if let Some(marked) = &mut self.marked {
            marked.began = true;
        }
        let open = self.lbo_says(&["decisions", "open"]);
        let shown: Vec<&str> = open.lines().filter(|line| !line.starts_with("no decisions")).collect();
        if !shown.is_empty() {
            self.say(format!("loop: {}", shown.join("\n")))?;
        }
        turn::looked_at(&self.setup.state);
        let folders = Folders { home: self.ctx.home.clone(), ..looks::folders_of(&self.setup.state, &self.ctx.root().unwrap_or_default()) };
        let project = self.project()?;
        if let Err(failure) = crate::desk::passing_on(self.ctx, &project, || review::before_the_loop(&folders, self.out)) {
            warn(format!("loop: cannot ask about what was decided in your name: {}", failure.message))?;
        }
        check()?;
        self.open_desk()?;
        self.sessions()
    }

    fn sessions(&mut self) -> Step {
        let mut i = 0;
        while i < self.setup.max {
            check()?;
            if !self.is_relay() {
                self.recovered()?;
            }
            match self.loop_status().as_str() {
                "DONE" | "HALT" => return self.ended(),
                "WAIT" if !self.is_relay() => {
                    self.on_wait()?;
                    continue;
                }
                _ => {}
            }
            if self.is_relay() && !self.relay_turn()? {
                continue;
            }
            self.no_other_session()?;
            if !self.second_looks()? {
                continue;
            }
            if self.runtime == "claude" && let Some(excluded) = excluded_commands() {
                return fail(2, excluded);
            }
            if self.runtime == "claude" && env("LBO_CMD").is_none() {
                self.session_dir = Some(self.integration_worktree()?);
                self.one_worktree = true;
            }
            i += 1;
            self.before_session()?;
            let before = self.progress()?;
            let rc = self.run_turn(self.session_command(), &self.runtime.clone(), None);
            (self.session_dir, self.one_worktree) = (None, false);
            let rc = rc?;
            turn::ask(&self.setup.state, &self.here, self.out);
            self.still_read()?;
            self.main_is_ours()?;
            self.after_session()?;
            match self.loop_status().as_str() {
                "DONE" | "HALT" => return self.ended(),
                "WAIT" => {
                    (self.fails, self.stale) = (0, 0);
                    continue;
                }
                _ => {}
            }
            self.ask_again()?;
            if rc == 0 && !looks::waiting(&looks::folders_of(&self.setup.state, Path::new("."))).is_empty() {
                (self.fails, self.stale) = (0, 0); // it ended for the second look
                continue;
            }
            if rc != 0 && !self.is_relay() && self.hit_a_limit()? {
                (self.fails, self.stale) = (0, 0); // the next turn of this loop waits
                continue;
            }
            if rc != 0 {
                self.fails += 1;
            } else {
                self.fails = 0;
                for name in ["claude", "codex"] {
                    self.known(name).failed.clear();
                }
            }
            let after = self.progress()?;
            self.stale = if before == after { self.stale + 1 } else { 0 };
            if self.fails >= 3 && self.hand_over() {
                continue;
            }
            if self.fails >= 3 || (self.fails == 0 && self.stale >= 2) {
                let note = format!("wrapper halt: {} failed runs, {} runs with no progress", self.fails, self.stale);
                self.setl_status(&["halt", &note], true);
                check()?;
                return fail(1, format!("loop: halted ({} failed, {} unchanged)", self.fails, self.stale));
            }
            if rc != 0 && i < self.setup.max {
                self.sleep(60);
                check()?;
            }
        }
        fail(1, format!("loop: reached {} iterations", self.setup.max))
    }

    fn project(&self) -> Step<Project> {
        let root = self.ctx.root().map_err(|_| Quit(2))?;
        Ok(Project { root, state: self.setup.state.clone() })
    }

    /// Claude's sandbox lets a session commit only in the worktree it starts in, so that one is made and repaired here.
    fn integration_worktree(&mut self) -> Step<PathBuf> {
        let project = self.project()?;
        let held = lock::count();
        lock::state(&self.ctx.home).or_else(|failure| fail(1, failure.message))?;
        if one_worktree::is_in_use(&self.board(), &project.state) {
            lock::release_since(held);
            return fail(2, "loop: another session still works on this project (lbo.sh status). End it first; if it is gone: lbo.sh finish <id> READY");
        }
        let mut said = Out::collect();
        let made = one_worktree::prepare(self.ctx, &project, &mut said);
        lock::release_since(held);
        for line in said.take().lines() {
            self.say(format!("loop: {line}"))?;
        }
        made.or_else(|failure| fail(1, format!("loop: cannot prepare the worktree of the session: {}", failure.message)))
    }

    fn say(&mut self, line: impl AsRef<str>) -> Step {
        self.out.raw(format!("{}\n", line.as_ref()));
        self.still_read()
    }

    fn still_read(&self) -> Step {
        if self.out.broken() { Err(Quit(141)) } else { Ok(()) }
    }

    fn known(&mut self, runtime: &str) -> &mut Known {
        self.known.entry(runtime.to_string()).or_default()
    }

    fn command(&self, program: impl AsRef<OsStr>) -> Command {
        let mut command = with_home(self.ctx, program);
        if let Some(now) = &self.now_given {
            command.env("LBO_NOW", now);
        }
        command
    }

    fn lbo(&self, args: &[&str]) -> Command {
        let mut command = self.command(self.here.join("lbo.sh"));
        command.args(args);
        command
    }

    /// `$(lbo.sh ... 2>/dev/null)`
    fn lbo_says(&self, args: &[&str]) -> String {
        let answer = self.lbo(args).stdin(Stdio::inherit()).stderr(Stdio::null()).output();
        answer.map(|a| String::from_utf8_lossy(&a.stdout).trim_end_matches('\n').to_string()).unwrap_or_default()
    }

    fn now(&self) -> i64 {
        match turn::words_of("LBO_CLOCK_CMD") {
            Some(clock) => turn::clock_says(&clock, |command| {
                command.env("LBO_HOME", &self.ctx.home);
            })
            .trim()
            .parse()
            .unwrap_or(0),
            None => SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0)),
        }
    }

    /// The tests' own clock, for lbo.sh too.
    fn clock(&mut self) {
        if env("LBO_CLOCK_CMD").is_some() {
            self.now_given = Some(self.now().to_string());
        }
    }

    /// Every change to the board or the ledger goes through lbo.sh, under its lock.
    fn setl(&mut self, args: &[&str]) -> (String, i32) {
        self.clock();
        capture(self.lbo(&["loop"]).args(args))
    }

    /// `setl` whose output goes where the driver's does, or nowhere.
    fn setl_status(&mut self, args: &[&str], hidden: bool) -> i32 {
        self.clock();
        let mut command = self.lbo(&["loop"]);
        command.args(args);
        if hidden {
            command.stdout(Stdio::null());
        }
        status_of(&mut command)
    }

    /// `$SLEEP <seconds>`
    fn sleep(&self, seconds: i64) -> bool {
        let words = turn::words_of("LBO_SLEEP_CMD").unwrap_or_else(|| vec!["sleep".to_string()]);
        let Some((program, args)) = words.split_first() else { return true };
        status_of(self.command(program).args(args).arg(seconds.to_string())) == 0
    }

    fn board(&self) -> Value {
        read_value(&self.setup.state.join("board.json"))
    }

    fn loop_status(&self) -> String {
        let board = self.board();
        if board.is_null() { String::new() } else { raw(board.pointer("/loop/status").unwrap_or(&Value::Null)) }
    }

    fn ended(&mut self) -> Step {
        let board = self.board();
        let text = |path: &str| raw(board.pointer(path).unwrap_or(&Value::Null));
        self.say(format!("loop: {} {}", text("/loop/status"), text("/loop/note")))?;
        Err(Quit(0))
    }

    /// How many tasks and steps are running; None when the board cannot be read.
    fn running(&self) -> Option<usize> {
        let board = self.board();
        if board.is_null() {
            return None;
        }
        let tasks = board.get("tasks").and_then(Value::as_array).into_iter().flatten();
        let busy = tasks.filter(|task| task.get("status").and_then(Value::as_str) == Some("IN_PROGRESS")).count();
        Some(busy + length(board.get("steps").filter(|steps| steps.is_array())))
    }

    /// What an ended session left running goes back on the board.
    fn recovered(&mut self) -> Step {
        if self.running() == Some(0) {
            return Ok(());
        }
        self.clock();
        let (said, _) = capture(&mut self.lbo(&["recover"]));
        check()?;
        for line in said.lines() {
            if let Some(rest) = line.strip_prefix("recovered") {
                self.say(format!("loop: recovered{rest}"))?;
            }
        }
        Ok(())
    }

    /// Compare durable work. A restarted reservation, another quota reading or an edited note does not make progress.
    fn progress(&self) -> Step<u32> {
        let read = |name: &str| -> Step<Value> {
            model::read(&self.setup.state.join(name)).or_else(|failure: Failure| fail(1, failure.message))
        };
        let board = read("board.json")?;
        let field = |value: &Value, path: &str| value.pointer(path).cloned().unwrap_or(Value::Null);
        let list = |value: &Value, name: &str| value.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
        let mut tasks: Vec<String> = list(&board, "tasks")
            .iter()
            .map(|t| json!([field(t, "/id"), t.get("status").and_then(Value::as_str) == Some("DONE"), t.get("arch_review") == Some(&Value::Bool(true))]).to_string())
            .collect();
        tasks.sort();
        let mut text = format!("{} {} {tasks:?}\n", field(&board, "/feature/id"), field(&board, "/feature/gate"));
        if self.setup.state.join("backlog.json").is_file() {
            let mut items: Vec<String> = list(&read("backlog.json")?, "items")
                .iter()
                .map(|item| {
                    let mut missing: Vec<String> = list(item, "missing").iter().map(|m| field(m, "/id").to_string()).collect();
                    missing.sort();
                    json!([field(item, "/id"), field(item, "/status"), field(item, "/checkpoint/after"), missing]).to_string()
                })
                .collect();
            items.sort();
            text.push_str(&format!("{items:?}\n"));
        }
        let here = Path::new(".");
        // a new repository can still have an unborn branch
        let (head, _) = capture(&mut git::command(here, &["rev-parse", "--verify", "-q", "HEAD"]));
        let (branches, code) = capture(&mut git::command(here, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/heads/lbo/"]));
        check()?;
        if code != 0 {
            return Err(Quit(1));
        }
        text.push_str(&format!("{head}\n{branches}\n"));
        Ok(cksum(text.as_bytes()))
    }

    /// Sleeps for this long by the clock: `sleep` stands still while the Mac sleeps, and would end that much too late.
    fn wait_for(&mut self, seconds: &str) -> Step {
        let seconds: i64 = seconds.parse().unwrap_or(0);
        if env("LBO_SLEEP_CMD").is_some() && env("LBO_CLOCK_CMD").is_none() {
            let slept = self.sleep(seconds);
            check()?;
            return if slept { Ok(()) } else { Err(Quit(1)) };
        }
        let end = self.now().saturating_add(seconds);
        loop {
            check()?;
            let left = end.saturating_sub(self.now());
            if left <= 0 || self.loop_status() != "WAIT" {
                return Ok(());
            }
            let slept = self.sleep(left.min(60));
            check()?;
            if !slept {
                return Err(Quit(1));
            }
        }
    }

    /// Sleeps until the usage window resets, then goes on; another loop on this account may have woken first.
    fn on_wait(&mut self) -> Step {
        let (answer, rc) = self.setl(&["wake"]);
        check()?;
        match rc {
            0 => {}
            75 => return self.say("loop: another lbo command is still writing the state; trying again"),
            _ => return Err(Quit(1)),
        }
        if let Some(seconds) = answer.strip_prefix("wait ") {
            self.say(format!("loop: usage window used up, waiting {seconds}s"))?;
            self.wait_for(seconds)
        } else if let Some(why) = answer.strip_prefix("stop ") {
            self.say(format!("loop: {why}"))?;
            Err(Quit(0))
        } else {
            self.say(format!("loop: {}", answer.strip_prefix("run ").unwrap_or(&answer)))
        }
    }

    /// Says it once, until it changes.
    fn note(&mut self, runtime: &str, text: &str) -> Step {
        if self.known(runtime).said == text {
            return Ok(());
        }
        self.known(runtime).said = text.to_string();
        if text.is_empty() { Ok(()) } else { self.say(format!("loop: {runtime} {text}")) }
    }

    fn usage_of(&mut self, runtime: &str) -> Step<Option<usage::Figures>> {
        check()?;
        let figures = if runtime == "claude" {
            let args = ["-p", "/usage", "--output-format", "json", "--setting-sources", "user"];
            let answer = runtime::probe("claude", &args, &self.left_out(), Duration::from_secs(60), false);
            check()?;
            usage::claude(&answer.output, &mut || self.now())
        } else {
            usage::codex(self.command("codex"))
        };
        check()?;
        Ok(figures)
    }

    /// A CLI that meets its usage limit ends like one that failed. So after a failure it is asked for its figures; when a
    /// window is used up, the loop waits for the reset. True when it has to.
    fn hit_a_limit(&mut self) -> Step<bool> {
        if env("LBO_CMD").is_some() {
            return Ok(false);
        }
        let runtime = self.runtime.clone();
        let Some(figures) = self.usage_of(&runtime)? else { return Ok(false) };
        let (what, used, reset) = if is_full(&figures.week) {
            ("week", &figures.week, &figures.week_reset)
        } else if is_full(&figures.five) {
            ("usage window", &figures.five, &figures.five_reset)
        } else {
            return Ok(false);
        };
        self.say(format!("loop: the session ended at the usage limit of {runtime}: {used}% of its {what} is used"))?;
        let now = self.now();
        let known = reset.parse::<i64>().is_ok_and(|reset| reset > now);
        let words = if known { vec!["wait", reset, "--rate-limit"] } else { vec!["wait", "--rate-limit"] };
        Ok(self.setl_status(&words, true) == 0)
    }

    /// Saves a runtime's figures; returns its word for `loop relay`: its name, and what stops it besides the 5-hour window.
    fn look(&mut self, rt: &str) -> Step<String> {
        let at = self.now();
        check()?;
        let auth = runtime::status(rt, &self.left_out());
        check()?;
        if self.known(rt).auth != Some(auth) {
            report_auth(rt, auth)?;
            self.known(rt).auth = Some(auth);
        }
        let mut why = String::new();
        let mut figures = None;
        let mut rules = Ok(());
        if runtime::ready(auth, self.setup.auth_policy) && rt == "claude" && env("LBO_CMD").is_none() {
            rules = claude_permissions(&self.here);
        }
        if !runtime::ready(auth, self.setup.auth_policy) {
            why = runtime::description(auth, rt).to_string();
        } else if let Err(rules) = rules {
            why = "needs permission rules for headless work".to_string();
            if why != self.known(rt).unusable {
                warn(rules)?;
            }
        } else if matches!(auth, runtime::Auth::Subscription | runtime::Auth::ManagedSubscription) {
            figures = self.usage_of(rt)?;
        }
        self.known(rt).unusable = why.clone();
        if !why.is_empty() {
            return Ok(format!("{rt}@:{why}"));
        }
        match figures {
            Some(figures) => {
                self.note(rt, "")?;
                if figures.five != "-" {
                    self.clock();
                    let reset = Some(figures.five_reset.as_str()).filter(|reset| !reset.is_empty() && *reset != "-");
                    let mut command = self.lbo(&["usage", &figures.five]);
                    command.args(reset).arg(rt).stdout(Stdio::null()).stderr(Stdio::null());
                    status_of(&mut command); // a figure whose reset has passed is refused: the ledger knows better
                    check()?;
                }
                self.known(rt).week.clear();
                // The CLIs round, so 99% can be all of it. Without a reset time, look again in 15 minutes.
                let keep = self.setup.settings.get("runtimes").and_then(|all| all.get(rt)).and_then(|plan| given(plan, "/keep_pct")).and_then(Value::as_f64).unwrap_or(0.0);
                if figures.week.parse::<f64>().is_ok_and(|used| used >= 99.0 - keep) {
                    let reset = if figures.week_reset == "-" { (at + 900).to_string() } else { figures.week_reset.clone() };
                    self.known(rt).week = format!("{reset} {}% of its week is used", figures.week);
                }
            }
            None => self.note(rt, "does not say its usage; lbo's own estimates count")?,
        }
        // What an earlier look or session showed counts until its time has passed.
        let mut word = rt.to_string();
        for failed in [false, true] {
            let known = self.known(rt);
            let kept = if failed { &mut known.failed } else { &mut known.week };
            let (until, why) = kept.split_once(' ').unwrap_or((kept.as_str(), ""));
            if until.is_empty() {
                continue;
            }
            if until.parse::<i64>().is_ok_and(|until| until > at) {
                word = format!("{rt}@{until}:{why}");
            } else {
                kept.clear();
            }
        }
        Ok(word)
    }

    /// Chooses who works next; false when it waited instead.
    fn relay_turn(&mut self) -> Step<bool> {
        self.recovered()?;
        let mut words = vec!["relay".to_string()];
        for runtime in self.setup.order.clone() {
            words.push(self.look(&runtime)?);
        }
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let (answer, rc) = self.setl(&words);
        check()?;
        match rc {
            0 => {}
            75 => {
                self.say("loop: another lbo command is still writing the state; trying again")?;
                return Ok(false);
            }
            _ => return Err(Quit(1)),
        }
        if let Some(why) = answer.strip_prefix("stop ") {
            self.say(format!("loop: {why}"))?;
            return Err(Quit(0));
        }
        if let Some(rest) = answer.strip_prefix("run ") {
            let (rt, why) = rest.trim().split_once(' ').unwrap_or((rest.trim(), ""));
            if rt != self.works {
                (self.fails, self.stale) = (0, 0);
                let why = if why.is_empty() { String::new() } else { format!(" ({why})") };
                self.say(format!("loop: {rt} works now{why}"))?;
            } else if !why.is_empty() {
                self.say(format!("loop: {rt} goes on, {why}"))?;
            }
            self.works = rt.to_string();
            self.runtime = rt.to_string();
            self.setup.prompt = prompt_for(rt)?;
            return Ok(true);
        }
        if let Some(rest) = answer.strip_prefix("wait ") {
            let mut parts = rest.splitn(3, ' ');
            let (seconds, until, why) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
            let moment = until.parse::<i64>().ok().map_or(String::new(), weekday_and_time);
            self.say(format!("loop: waiting until {moment} ({why})"))?;
            self.wait_for(seconds)?;
            return Ok(false);
        }
        let why = answer.strip_prefix("none ").unwrap_or(&answer);
        self.setl_status(&["halt", &format!("wrapper halt: no runtime can work: {why}")], true);
        check()?;
        fail(1, format!("loop: halted, no runtime can work: {why}"))
    }

    /// After 3 failed sessions the other one takes over; false when that is no help either.
    fn hand_over(&mut self) -> bool {
        if !self.is_relay() {
            return false;
        }
        let runtime = self.runtime.clone();
        let other = self.setup.order.iter().rfind(|name| **name != runtime).cloned().unwrap_or_default();
        let known = self.known(&other);
        if !(known.unusable.is_empty() && known.failed.is_empty()) {
            return false;
        }
        let until = self.now() + 900;
        self.known(&runtime).failed = format!("{until} its last 3 sessions failed");
        (self.fails, self.stale) = (0, 0);
        true
    }

    /// Critical approvals that the Decider gave: the top model of the other provider looks at each, in a session of its
    /// own that changes nothing. It is the driver that asks and records, so no working session can answer for it.
    /// False when the usage limit ended one: it is asked again after the reset.
    fn second_looks(&mut self) -> Step<bool> {
        if self.desk.is_some() {
            return self.look_again(); // at once too, but one that met a usage limit comes here (`judge.rs`)
        }
        self.ask_again()?;
        let (ctx, state) = (self.ctx, self.setup.state.clone());
        self.looks_in(ctx, &state, &ctx.root().unwrap_or_default())
    }

    /// In a loop whose sessions land themselves: once the work is done, a yes that became critical after it was given, or
    /// whose second look saw other code, waits for a look. With records of its own the driver does this at the landing.
    fn ask_again(&mut self) -> Step {
        let board = self.board();
        let is_done = |task: &Value| given(task, "/status").and_then(Value::as_str) == Some("DONE");
        if self.desk.is_some() || !crate::landing::array(&board, "tasks").iter().all(is_done) {
            return Ok(());
        }
        let project = self.project()?;
        let runtime = given(&board, "/loop/runtime").and_then(Value::as_str).unwrap_or(&self.runtime).to_string();
        if let Err(failure) = Repo::new(self.ctx, &project).and_then(|repo| repo.ask_again(&runtime)) {
            warn(format!("loop: cannot tell whether an approval needs a second look: {}", failure.message))?;
        }
        Ok(())
    }

    /// The same for the records in `state`, of the repository at `root`.
    fn looks_in(&mut self, ctx: &Ctx, state: &Path, root: &Path) -> Step<bool> {
        for asked in looks::waiting(&looks::folders_of(state, Path::new("."))) {
            let id = asked.id.clone().unwrap_or_default();
            let mine = asked.other.get("provider").and_then(Value::as_str).unwrap_or(&self.runtime).to_string();
            let other = if mine == "claude" { "codex" } else { "claude" };
            let mut order = vec![mine.clone()];
            if env("LBO_CMD").is_none() && self.can_look(other)? {
                order.insert(0, other.to_string());
            }
            show_approved(state, root, &asked);
            let mut found = None;
            'runtimes: for runtime in order {
                let model = self.look_model(&runtime);
                let same = if runtime == mine { ", of the same provider, as no other can work now" } else { "" };
                self.say(format!("loop: {id} is critical, so {runtime} {model} takes a second look{same}"))?;
                // One packet, and one more with what the reviewer named. It never explores the project itself.
                let mut wanted = String::new();
                for round in 1..=2 {
                    let packet = looks::packet(root, state, &asked, &wanted);
                    looks::write_own(&looks::packet_file(state, &id, round), &packet.text);
                    // Not in the project: nothing of it (its memory, its instructions) loads before the reads are denied.
                    let Some(empty) = looks::empty_folder() else {
                        self.say(format!("loop: no empty folder could be made for the second look at {id}"))?;
                        break 'runtimes;
                    };
                    let command = self.look_command((ctx, state), (&runtime, &model), &asked, &packet, round, &empty);
                    let mut heard = Vec::new();
                    let before = self.session_dir.replace(empty.clone());
                    let one = std::mem::take(&mut self.one_worktree);
                    let rc = self.run_turn(command, &runtime, Some(&mut heard));
                    (self.session_dir, self.one_worktree) = (before, one);
                    let _ = fs::remove_dir_all(&empty);
                    let rc = rc?;
                    let heard = String::from_utf8_lossy(&heard).into_owned();
                    if let Some(missing) = looks::not_enough(&heard) {
                        if round == 1 {
                            self.say(format!("loop: {runtime} {model} needs more about {id}: {missing}"))?;
                            wanted = missing;
                            continue;
                        }
                        let why = format!("the second look had two packets and still needs: {missing}");
                        if let Err(failure) = looks::give_up_because(ctx, state, &asked, &why) {
                            return fail(1, format!("loop: cannot save the question {id}: {}", failure.message));
                        }
                        found = Some(format!("{id}: {why}. It waits for you (lbo decisions open); other work goes on"));
                        break 'runtimes;
                    }
                    match looks::record(ctx, state, &asked, &runtime, &model, &heard) {
                        Ok(Some(said)) => {
                            found = Some(said);
                            break 'runtimes;
                        }
                        Ok(None) if rc != 0 && runtime == self.runtime && self.may_wait(&id) && self.ended_at_limit()? => return Ok(false),
                        Ok(None) => self.say(format!("loop: {runtime} gave no answer about {id}"))?,
                        Err(failure) => return fail(1, format!("loop: cannot save the second look at {id}: {}", failure.message)),
                    }
                    break;
                }
            }
            match found {
                Some(said) => self.say(format!("loop: {said}"))?,
                None => {
                    if let Err(failure) = looks::give_up(ctx, state, &asked) {
                        return fail(1, format!("loop: cannot save the question {id}: {}", failure.message));
                    }
                    self.say(format!("loop: no model could look at {id}, so it waits for you: lbo decisions open"))?;
                }
            }
            (self.fails, self.stale) = (0, 0);
        }
        Ok(true)
    }

    /// A look that ended at a usage limit is asked again, but not for ever.
    fn may_wait(&mut self, id: &str) -> bool {
        let waited = self.waited.entry(id.to_string()).or_default();
        *waited += 1;
        *waited <= 3
    }

    /// Did this runtime just meet its usage limit? Then the next turn of the loop waits.
    fn ended_at_limit(&mut self) -> Step<bool> {
        if !self.is_relay() {
            return self.hit_a_limit();
        }
        let figures = self.usage_of(&self.runtime.clone())?;
        Ok(figures.is_some_and(|figures| is_full(&figures.five) || is_full(&figures.week)))
    }

    /// Is this provider there, signed in, and with room for one more question?
    fn can_look(&mut self, runtime: &str) -> Step<bool> {
        if runtime == "claude" && excluded_commands().is_some() {
            return Ok(false);
        }
        let auth = runtime::status(runtime, &self.left_out());
        check()?;
        if !runtime::ready(auth, self.setup.auth_policy) {
            return Ok(false);
        }
        let Some(figures) = self.usage_of(runtime)? else { return Ok(true) };
        let has_room = |used: &str| used.parse::<f64>().map_or(true, |used| used < 90.0);
        Ok(has_room(&figures.five) && has_room(&figures.week))
    }

    /// The second look's model: `models.look`, of its own. Without it, Opus or Sol: never the t3 model, which is the
    /// largest one, kept for one narrow question at a time.
    fn look_model(&self, runtime: &str) -> String {
        let named = given(&self.setup.settings, &format!("/models/look/{runtime}")).map(raw).filter(|model| !model.is_empty());
        named.unwrap_or_else(|| looks::look_default(runtime).to_string())
    }

    fn look_command(&self, (ctx, state): (&Ctx, &Path), (runtime, model): (&str, &str), asked: &Decision, packet: &looks::Packet, round: usize, empty: &Path) -> Vec<String> {
        let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        let prompt = looks::question(ctx, state, asked, packet, round);
        if let Some(mut command) = turn::words_of("LBO_CMD") {
            command.push(prompt);
            return command;
        }
        let setting = |path: &str| given(&self.setup.settings, path).map(raw).filter(|effort| !effort.is_empty());
        let effort = setting("/models/look/effort").unwrap_or_else(|| "high".to_string());
        if runtime == "claude" {
            // It writes and runs nothing, whatever the person's settings allow, and every read is denied: the packet is all it gets.
            let mut command = words(&["claude", "-p", &prompt, "--model", model, "--effort", &effort, "--permission-mode", "default", "--tools", "Read,Grep,Glob"]);
            command.extend(words(&["--setting-sources", "user", "--strict-mcp-config", "--disallowedTools", "WebSearch", "WebFetch", "Read(//**)", "Grep(//**)"])); // Read covers Glob
            return command;
        }
        // Codex prints only its last message on standard output. Its commands can write nothing, and cannot read the project
        // or lbo's state; it starts in an empty folder.
        let root = self.ctx.root().unwrap_or_default().display().to_string();
        let home = self.ctx.home.display().to_string();
        words(&[
            "codex", "exec", "-C", &empty.display().to_string(), "--skip-git-repo-check", "-m", model, "--effort", &effort, "-c", "default_permissions=\"lbo\"",
            "-c", &read_only_profile(&[&root, &home, &self.setup.git_dir]), "-c", "shell_environment_policy.ignore_default_excludes=false", "--web-search", "disabled", "-c", "mcp_servers={}",
            "-c", "features.apps=false", &prompt,
        ])
    }

    /// The command of one session.
    fn session_command(&self) -> Vec<String> {
        let setup = &self.setup;
        let start = self.session_dir.as_deref().filter(|_| self.one_worktree);
        let rules = rules::for_new_session(self.ctx, &setup.state, setup.autonomy == "decide", start);
        // Claude Code reads its prompt as the skill's command, and may not hand on the lines after the first.
        let prompt = if self.runtime == "claude" && env("LBO_CMD").is_none() { setup.prompt.clone() } else { format!("{}\n\n{rules}", setup.prompt) };
        if let Some(mut words) = turn::words_of("LBO_CMD") {
            words.push(prompt);
            return words;
        }
        let home = self.ctx.home.display().to_string();
        let flags = |name: &str, usual: &str| turn::words_of(name).unwrap_or_else(|| usual.split(' ').map(str::to_string).collect());
        let words = |words: &[&str]| words.iter().map(|word| word.to_string()).collect::<Vec<_>>();
        if self.runtime == "claude" {
            let mut command = words(&["claude", "-p", &prompt, "--append-system-prompt", &rules, "--add-dir", &home]);
            command.extend(flags("LBO_CLAUDE_FLAGS", "--model sonnet --effort medium --permission-mode acceptEdits"));
            command.extend(setup.claude_closed.iter().cloned());
            // Nor may it read what programs sign in with, or the project's env files, with a tool or through a command;
            // the repository's deny rules still count.
            let root = fs::canonicalize(self.ctx.root().unwrap_or_default()).unwrap_or_default();
            let settings = guard::claude_settings(&root, start.unwrap_or(&root), &setup.git_dir, &[&home], self.desk.as_ref().map(|desk| desk.folder.as_path()));
            if let Some(desk) = &self.desk {
                command.extend([format!("Edit(/{}/**)", desk.folder.display()), format!("Edit(/{home}/config.json)")]);
            }
            // It reads the project from a folder outside it, which Claude would ask about. What is denied stays denied.
            command.extend(["--allowedTools".to_string(), format!("Read(/{}/**)", root.display()), "--settings".to_string(), settings]);
            command
        } else {
            let mut command = words(&["codex", "exec", "--add-dir", &home, "--add-dir", &setup.git_dir]);
            let flags = turn::words_of("LBO_CODEX_FLAGS").unwrap_or_default();
            // Only flags that say themselves what a session may do take the place of the profile; a model does not.
            let is_own = |flag: &String| {
                ["-s", "--sandbox", "--full-auto", "-p", "--profile"].contains(&flag.as_str())
                    || ["--sandbox=", "--profile=", "--dangerously", "sandbox_mode", "default_permissions"].iter().any(|start| flag.starts_with(start))
            };
            if !flags.iter().any(is_own) {
                command.extend(words(&["-c", "default_permissions=\"lbo\"", "-c", &codex_profile(&[&home, &setup.git_dir], self.desk.as_ref().map(|desk| desk.folder.as_path()))]));
            }
            command.extend(flags);
            // Codex hands variables named like a key, a secret or a token to every command unless told not to.
            command.extend(words(&["-c", "shell_environment_policy.ignore_default_excludes=false"]));
            command.extend(words(&["--web-search", "disabled", "-c", "mcp_servers={}", "-c", "features.apps=false"]));
            command.push(prompt);
            command
        }
    }

    /// Runs one session of this runtime to its end; its exit code. What it prints goes to `heard` too, when that is given.
    fn run_turn(&mut self, words: Vec<String>, runtime: &str, heard: Option<&mut Vec<u8>>) -> Step<i32> {
        let setup = &self.setup;
        let mut command = turn::this_program(self.ctx, turn::TURN);
        command.env("LBO_HOME", &self.ctx.home).stdin(Stdio::null());
        match &self.session_dir {
            Some(folder) => command.env("LBO_SESSION_DIR", folder),
            None => command.env_remove("LBO_SESSION_DIR"),
        };
        if self.one_worktree {
            command.env(one_worktree::MARK, "1");
        } else {
            command.env_remove(one_worktree::MARK);
        }
        for name in self.left_out() {
            command.env_remove(name);
        }
        if let Some(now) = &self.now_given {
            command.env("LBO_NOW", now);
        }
        // `claude -p` stops what still runs in the background 10 minutes after its last turn, so a longer check never
        // finished. A session that hangs is stopped by the turn, at the same limit or when `stale` reports it.
        const CEILING: &str = "CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS";
        if env("LBO_CMD").is_none() && runtime == "claude" && env(CEILING).is_none() {
            command.env(CEILING, setup.timeout.saturating_mul(1000).to_string());
        }
        for name in [crate::desk::MARK, crate::desk::DRIVER] {
            command.env_remove(name);
        }
        let asks = heard.is_none() && self.desk.is_some();
        if let Some(desk) = self.desk.as_ref().filter(|_| asks) {
            command.env(crate::desk::MARK, desk.folder.join("answers")).env(crate::desk::DRIVER, std::process::id().to_string());
        }
        for lock in &self.locks {
            command.arg(lock.as_raw_fd().to_string());
            sys::keep_open(&mut command, lock);
        }
        // One that answers the session has its own place for the notes of a turn.
        let helper = self.desk.as_ref().filter(|_| !self.turns.is_empty()).map(|desk| desk.folder.join("helper"));
        if let Some(helper) = &helper {
            command.env("LBO_HOME", helper.join("home"));
        }
        command.arg(helper.as_ref().unwrap_or(&setup.state)).arg(&self.here).arg(setup.timeout.to_string()).arg(&setup.poll);
        command.args(words);
        if heard.is_some() {
            command.stdout(Stdio::piped());
        }
        check()?;
        let mut turn = match command.spawn() {
            Ok(turn) => turn,
            Err(e) => {
                warn(format!("loop: cannot start a session: {e}"))?;
                return Ok(127);
            }
        };
        let (sender, said) = mpsc::channel::<Vec<u8>>();
        let pipe = turn.stdout.take();
        self.turns.push(turn);
        if let Some(mut pipe) = pipe {
            thread::spawn(move || {
                let mut part = [0; 8192];
                while let Ok(length @ 1..) = pipe.read(&mut part) {
                    if sender.send(part.get(..length).unwrap_or_default().to_vec()).is_err() {
                        break;
                    }
                }
            });
        }
        let mut looked = Instant::now();
        loop {
            check()?;
            if asks && looked.elapsed() >= Duration::from_millis(250) {
                self.main_is_ours()?;
                self.serve()?;
                looked = Instant::now();
            }
            let Some(turn) = self.turns.last_mut() else { return Ok(127) };
            match turn.try_wait() {
                Ok(Some(status)) => {
                    self.turns.pop();
                    if let Some(heard) = heard {
                        // what it left running may hold the pipe open
                        while let Ok(part) = said.recv_timeout(Duration::from_millis(500)) {
                            heard.extend(part);
                        }
                        self.out.raw(String::from_utf8_lossy(heard));
                    }
                    return Ok(process::exit_code(status));
                }
                Ok(None) => thread::sleep(Duration::from_millis(20)),
                Err(_) => {
                    self.turns.pop();
                    return Ok(127);
                }
            }
        }
    }

    /// However the run ends, unless it is killed: the turn ends first, and the board no longer says that nobody is
    /// there. Then checks that it deferred and that have not passed, and questions still open.
    fn leave(&mut self) {
        self.stop_turns();
        let Some(marked) = self.marked.take() else { return };
        let marker = self.logs("loop-driver");
        let current = fs::read_to_string(&marker).unwrap_or_default();
        if current.trim_end_matches('\n') != marked.identity {
            return;
        }
        if marked.began {
            self.setl_status(&["mode", "interactive"], true);
        }
        let _ = fs::remove_file(&marker);
        if !marked.began {
            return;
        }
        if let Ok(project) = self.project() {
            let held = lock::count();
            if lock::state(&self.ctx.home).is_ok() {
                one_worktree::put_away_if_unused(self.ctx, &project);
            }
            lock::release_since(held);
        }
        if let Some(said) = self.landed_outside().filter(|_| !self.quiet) {
            self.out.raw(format!("loop: {said}\n"));
        }
        for (args, nothing) in [(&["deferred"][..], "nothing is deferred"), (&["decisions", "open"][..], "no decisions")] {
            let said = self.lbo_says(args);
            if !said.is_empty() && !said.starts_with(nothing) && !self.quiet {
                self.out.raw(format!("loop: {said}\n"));
            }
        }
    }
}

/// The change as it was when the Decider approved it (work may have gone on since), or as it lands when it is asked then.
fn show_approved(state: &Path, root: &Path, asked: &Decision) {
    let board: Value = model::read(&state.join("board.json")).unwrap_or_default();
    let base = board.pointer("/feature/base").and_then(Value::as_str).unwrap_or_default();
    let range = format!("{base}...{}", looks::seen_commit(asked));
    let change = git::command(root, &["diff", "--no-ext-diff", "--no-textconv", &range]).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|answer| answer.stdout).unwrap_or_default();
    let _ = fs::write(looks::change_file(state, asked.id.as_deref().unwrap_or_default()), secrets::hide(&String::from_utf8_lossy(&change)).as_ref());
}

/// `%a %H:%M` in the local time.
fn weekday_and_time(moment: i64) -> String {
    let Some(at) = sys::calendar(moment, None) else { return String::new() };
    let days = (moment + at.offset).div_euclid(86_400);
    let names = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"]; // day 0 was a Thursday
    let name = names.get(usize::try_from(days.rem_euclid(7)).unwrap_or(0)).copied().unwrap_or_default();
    format!("{name} {:02}:{:02}", at.hour, at.minute)
}
