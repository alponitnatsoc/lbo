//! What `setup` and an upgrade put in the user's home: the role agents, the skill links and the migrated settings.

use std::fs::{self, File, FileTimes, OpenOptions};
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::{Path, PathBuf};

use crate::context::{Ctx, cksum, make_folder, place};
use crate::json::Json;
use crate::out::Out;
use crate::{Failure, config, owner, roles};

pub fn user_home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// The home of "claude" or "codex", when it exists (`homes`).
pub fn home_of(runtime: &str) -> Option<PathBuf> {
    let (variable, usual) = if runtime == "claude" { ("CLAUDE_CONFIG_DIR", ".claude") } else { ("CODEX_HOME", ".codex") };
    let set = std::env::var_os(variable).filter(|value| !value.is_empty()).map(PathBuf::from);
    let home = set.unwrap_or_else(|| user_home().join(usual));
    home.is_dir().then_some(home)
}

pub fn extension(runtime: &str) -> &'static str {
    if runtime == "claude" { "md" } else { "toml" }
}

fn failed(what: &str, path: &Path, error: impl std::fmt::Display) -> Failure {
    Failure::new(1, format!("cannot {what} {}: {error}", path.display()))
}

/// `ln -s`
pub fn link(target: &Path, at: &Path) -> Result<(), Failure> {
    symlink(target, at).map_err(|e| failed("link", at, e))
}

/// Another copy of the skill than the one that runs, in this place: where its link ends.
pub fn other_copy(ctx: &Ctx, place: &Path) -> Option<PathBuf> {
    let there = fs::canonicalize(place).ok()?;
    (there != fs::canonicalize(&ctx.skill_dir).unwrap_or_else(|_| ctx.skill_dir.clone())).then_some(there)
}

/// The places where this tool looks for a skill called lbo. A Claude loop session loads none of the project's.
pub fn skill_places(runtime: &str, root: &Path) -> Vec<PathBuf> {
    let own = home_of(runtime).map(|home| home.join("skills/lbo"));
    if runtime == "claude" {
        return own.into_iter().collect();
    }
    [root.join(".agents/skills/lbo"), user_home().join(".agents/skills/lbo")].into_iter().chain(own).collect()
}

/// How to let a tool load the copy that runs.
pub fn use_this_copy(ctx: &Ctx, place: &Path) -> String {
    let quoted = |path: &Path| crate::context::in_shell(&path.display().to_string());
    if place.is_symlink() {
        format!("ln -sfn {} {}", quoted(&ctx.skill_dir), quoted(place))
    } else {
        format!("mv {0} {0}.old && ln -s {1} {0}", quoted(place), quoted(&ctx.skill_dir))
    }
}

/// Puts the skill into a skills folder (`link_skill`).
pub fn link_skill(ctx: &Ctx, skills: &Path, out: &mut Out) -> Result<(), Failure> {
    // The skill was called loop-budgeted-orchestration before 0.7.0: remove that old link so it is not loaded twice
    let old = skills.join("loop-budgeted-orchestration");
    if old.is_symlink() && fs::remove_file(&old).is_ok() {
        out.say(format!("  removed the old skill link {}", old.display()));
    }
    let here = skills.join("lbo");
    let same = |a: &Path, b: &Path| matches!((fs::metadata(a), fs::metadata(b)), (Ok(a), Ok(b)) if a.dev() == b.dev() && a.ino() == b.ino());
    if same(&here, &ctx.skill_dir) {
        return Ok(());
    }
    if here.exists() {
        out.say(format!("  kept existing {}", here.display()));
        if let Some(other) = other_copy(ctx, &here) {
            out.say(format!(
                "  ATTENTION: that is another copy of lbo: {}\n    this one is: {}\n    The agent would work with the instructions of the other one, so lbo-loop does not start with it. To use this copy: {}",
                other.display(), ctx.skill_dir.display(), use_this_copy(ctx, &here)
            ));
        }
        return Ok(());
    }
    make_folder(skills)?;
    link(&ctx.skill_dir, &here)?;
    out.say(format!("  linked skill into {}", skills.display()));
    Ok(())
}

/// A new file `<dest>.new.<...>` beside `dest`, as mktemp makes one.
fn beside(dest: &Path, suffix: &str) -> Result<(PathBuf, File), Failure> {
    let mut count = 0;
    loop {
        let mut name = dest.as_os_str().to_owned();
        name.push(format!("{suffix}{}-{count}", std::process::id()));
        let path = PathBuf::from(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == ErrorKind::AlreadyExists && count < 1000 => count += 1,
            Err(e) => return Err(failed("create", &path, e)),
        }
    }
}

fn replaceable(dest: &Path) -> Result<(), Failure> {
    if dest.is_symlink() || (dest.exists() && !dest.is_file()) {
        return Err(Failure::new(1, format!("cannot replace {}: not a regular file", dest.display())));
    }
    Ok(())
}

fn into_place(dest: &Path, write: impl FnOnce(&mut File) -> std::io::Result<()>) -> Result<(), Failure> {
    let (temp, mut file) = beside(dest, ".new.")?;
    let done = write(&mut file).and_then(|()| fs::rename(&temp, dest));
    done.map_err(|e| {
        let _ = fs::remove_file(&temp);
        failed("write", dest, e)
    })
}

/// `cp -p` into a temporary file beside the destination, then moved over it (`replace_install_file`).
pub fn replace_install_file(source: &Path, dest: &Path) -> Result<(), Failure> {
    replaceable(dest)?;
    into_place(dest, |file| {
        let mut from = File::open(source)?;
        let about = from.metadata()?;
        std::io::copy(&mut from, file)?;
        file.set_permissions(about.permissions())?;
        file.set_times(FileTimes::new().set_modified(about.modified()?))
    })
}

/// The same for a text of lbo's own; the file gets the usual permissions.
fn replace_with_text(text: &str, dest: &Path) -> Result<(), Failure> {
    replaceable(dest)?;
    into_place(dest, |file| file.write_all(text.as_bytes()))
}

fn holds(file: &Path, text: &str) -> bool {
    fs::read(file).is_ok_and(|content| content == text.as_bytes())
}

/// Is there a file that the person changed, or keeps in a way of their own, where `wanted` belongs? `last` is what lbo
/// wrote there the time before (`agent_file_changed`).
pub fn agent_file_changed(wanted: &str, file: &Path, last: &Path) -> bool {
    if file.is_symlink() {
        return true;
    }
    if !file.exists() {
        return false;
    }
    if !file.is_file() {
        return true;
    }
    if holds(file, wanted) {
        return false;
    }
    last.is_symlink() || !last.is_file() || !matches!((fs::read(last), fs::read(file)), (Ok(a), Ok(b)) if a == b)
}

fn install_agent_file(wanted: &str, file: &Path, last: &Path, out: &mut Out) -> Result<(), Failure> {
    if agent_file_changed(wanted, file, last) {
        out.say(format!("  kept existing {} (differs from the last generated version); to replace it, move it aside and run: lbo setup", file.display()));
        return Ok(());
    }
    if !holds(file, wanted) {
        replace_with_text(wanted, file)?;
    }
    if !last.is_file() || !holds(last, wanted) {
        replace_with_text(wanted, last)?;
    }
    Ok(())
}

/// Does an lbo-loop run on a project of this home, or of the usual one? (`driver_active`)
pub fn driver_active(ctx: &Ctx) -> bool {
    [ctx.home.clone(), user_home().join(".agent-orchestrator")].iter().any(|home| {
        fs::read_dir(home.join("projects")).into_iter().flatten().flatten().any(|project| {
            let marker = project.path().join("logs/loop-driver");
            if project.file_name().as_encoded_bytes().starts_with(b".") || !marker.is_file() {
                return false;
            }
            let Ok(owner) = fs::read(&marker) else { return true };
            let owner = String::from_utf8_lossy(&owner);
            let owner = owner.trim_end_matches('\n');
            let pid = owner.split_once('|').map_or("", |(pid, _)| pid);
            let numbered = !pid.is_empty() && !pid.starts_with('0') && pid.bytes().all(|byte| byte.is_ascii_digit());
            numbered && !owner::owner_gone(owner)
        })
    })
}

/// Before overlays, an existing runtime object with no max_parallel had no cap.
fn legacy_parallel(mut settings: Json) -> Json {
    if let Json::Object(pairs) = &mut settings
        && let Some((_, Json::Object(runtimes))) = pairs.iter_mut().find(|(key, _)| key == "runtimes")
    {
        for (_, plan) in runtimes {
            if let Json::Object(plan) = plan
                && !plan.iter().any(|(key, _)| key == "max_parallel")
            {
                plan.push(("max_parallel".to_string(), Json::Null));
            }
        }
    }
    settings
}

/// What `pairs` say that `base` does not.
fn delta(pairs: &[(String, Json)], base: &Json) -> Vec<(String, Json)> {
    let mut kept = Vec::new();
    for (key, value) in pairs {
        match (base.get(key), value) {
            (Some(old), value) if value == old => {}
            (Some(old @ Json::Object(_)), Json::Object(inner)) => {
                let inner = delta(inner, old);
                if !inner.is_empty() {
                    kept.push((key.clone(), Json::Object(inner)));
                }
            }
            _ => kept.push((key.clone(), value.clone())),
        }
    }
    kept
}

fn read_json(file: &Path) -> Result<Json, String> {
    let content = fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    serde_json::from_slice(&content).map_err(|e| format!("{}: {e}", file.display()))
}

fn pretty(value: &Json) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    text
}

/// Turns a config.json of an older version into the user's overrides only (`migrate_config`). `baseline` is the config
/// template they started from.
pub fn migrate_config(ctx: &Ctx, baseline: Option<&Path>, out: &mut Out) -> Result<(), Failure> {
    let cfg = ctx.config_path();
    let marker = ctx.home.join(".config-overrides");
    let legacy = !marker.is_file();
    if baseline.is_none() && !legacy {
        return Ok(());
    }
    let compact: Option<Json> = match baseline {
        Some(old) => {
            if !old.is_file() {
                return Err(Failure::new(1, format!("the original config template does not exist: {}", old.display())));
            }
            if cfg.is_symlink() {
                return Err(Failure::new(1, format!("explicit config migration requires a regular file at {}", cfg.display())));
            }
            let compared = read_json(old).and_then(|base| match (base, read_json(&cfg)?) {
                (base @ Json::Object(_), given @ Json::Object(_)) => {
                    let given = if legacy { legacy_parallel(given) } else { given };
                    let Json::Object(pairs) = given else { return Err("both config files must be JSON objects".to_string()) };
                    Ok(Json::Object(delta(&pairs, &base)))
                }
                _ => Err("both config files must be JSON objects".to_string()),
            });
            Some(compared.map_err(|why| {
                eprintln!("{why}");
                Failure::new(1, format!("could not compare settings to {}", old.display()))
            })?)
        }
        None => {
            let before = read_json(&cfg).map_err(|why| {
                eprintln!("{why}");
                Failure::silent(1)
            })?;
            let after = legacy_parallel(before.clone());
            (after != before).then_some(after)
        }
    };
    // A linked file belongs to whoever keeps it. Without the marker its settings are still read with their old meaning.
    if baseline.is_none() && compact.is_some() && cfg.is_symlink() {
        out.say(format!("  left the linked {} as it is; to finish the upgrade, add \"max_parallel\": null to each runtime in it that sets no limit", cfg.display()));
        return Ok(());
    }
    // Preserve existing values and the legacy meaning of omitted parallel caps.
    if !holds(&cfg, "{}\n") {
        let mut name = cfg.clone().into_os_string();
        name.push(".lbo-bak");
        let mut backup = PathBuf::from(name);
        let same = |backup: &Path| matches!((fs::read(&cfg), fs::read(backup)), (Ok(a), Ok(b)) if a == b);
        if backup.is_symlink() || (backup.exists() && !same(&backup)) {
            backup = beside(&backup, ".")?.0;
        }
        if !same(&backup) {
            replace_install_file(&cfg, &backup)?;
            out.say(format!("  backed up existing settings to {}", backup.display()));
        }
    }
    if let Some(compact) = compact {
        if cfg.is_symlink() {
            return Err(Failure::new(1, format!("config migration requires a regular file at {}", cfg.display())));
        }
        let permissions = fs::metadata(&cfg).map_err(|e| failed("read", &cfg, e))?.permissions();
        into_place(&cfg, |file| {
            file.set_permissions(permissions)?;
            file.write_all(pretty(&compact).as_bytes())
        })?;
        if baseline.is_some() {
            out.say("  settings equal to the supplied baseline now inherit installed defaults");
        }
    }
    place(&marker, "")
}

#[derive(Clone, Copy, PartialEq)]
pub enum Refresh {
    /// By itself, before work starts: only role files that are there already, written by this LBO_HOME.
    Auto,
    Setup,
}

fn has_role_files(home: &Path) -> bool {
    home.join(".lbo-generated").exists()
        || fs::read_dir(home.join("agents")).into_iter().flatten().flatten().any(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name.starts_with("lbo-") && (name.ends_with(".md") || name.ends_with(".toml")) && entry.path().exists()
        })
}

/// Writes the role agents again where the settings or lbo changed them, under the exclusive role-file lock
/// (`refresh_agents`; `_refresh-agents` is `Refresh::Auto` with its output on standard error).
pub fn refresh_agents(ctx: &Ctx, mode: Refresh, baseline: Option<&Path>, out: &mut Out) -> Result<(), Failure> {
    let auto = mode == Refresh::Auto;
    if auto && !["claude", "codex"].iter().any(|runtime| home_of(runtime).is_some_and(|home| has_role_files(&home))) {
        return Ok(());
    }
    ctx.ensure_home()?;
    // Held until this returns.
    let lock = config::agents_exclusive().map_err(|e| failed("lock", &config::agent_lock_path(), e))?;
    let in_loop = std::env::var_os("LBO_LOOP_SESSION").is_some_and(|value| !value.is_empty());
    if lock.is_none() || in_loop || driver_active(ctx) {
        if baseline.is_some() {
            return Err(Failure::new(1, "stop lbo-loop before migrating settings"));
        }
        if mode == Refresh::Setup {
            out.say("  role refresh deferred while lbo-loop is running");
        }
        return Ok(());
    }
    migrate_config(ctx, baseline, out)?;
    let settings = ctx.config()?;
    let key = format!("{} {}", roles::definitions_sum(), cksum(settings.to_string().as_bytes()));
    let home_text = ctx.home.to_string_lossy();
    for runtime in ["claude", "codex"] {
        let Some(home) = home_of(runtime) else { continue };
        let saved = home.join(".lbo-generated");
        let says = |name: &str| fs::read_to_string(saved.join(name)).unwrap_or_default().trim_end_matches('\n').to_string();
        if auto && says("inputs") == key {
            continue;
        }
        // Role files are shared by every LBO_HOME: by itself, only the one that wrote them refreshes them.
        if auto && saved.join("home").is_file() && says("home") != home_text {
            continue;
        }
        let agents = home.join("agents");
        make_folder(&agents)?;
        make_folder(&saved)?;
        // Made first, so that a setting that no role file can be made from changes none.
        let mut files = Vec::new();
        for role in roles::ROLES {
            files.push((format!("lbo-{role}.{}", extension(runtime)), roles::agent_file(&settings, role, runtime)?));
        }
        files.sort();
        for (name, wanted) in files {
            install_agent_file(&wanted, &agents.join(&name), &saved.join(&name), out)?;
        }
        replace_with_text(&format!("{key}\n"), &saved.join("inputs"))?;
        replace_with_text(&format!("{home_text}\n"), &saved.join("home"))?;
        out.say(format!("  {runtime} agents -> {}", agents.display()));
    }
    Ok(())
}
