//! `lbo setup`, `lbo check` and `_refresh-agents`. Building or downloading this program stays in the launcher, which
//! does it before it starts `setup`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::context::{Ctx, make_folder};
use crate::install::{self, Refresh};
use crate::json::Json;
use crate::out::Out;
use crate::{Failure, process, roles};

const USAGE: &str = "usage: lbo setup [--settings] [--bin] [--config-baseline <file>]";

pub fn setup(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let (mut settings, mut bin, mut baseline) = (false, false, None);
    let mut given = args.iter();
    while let Some(word) = given.next() {
        match word.as_str() {
            "--settings" => settings = true,
            "--bin" => bin = true,
            "--config-baseline" => {
                let file = given.next().filter(|file| Path::new(file).is_file());
                let file = file.ok_or_else(|| Failure::new(1, "usage: lbo setup --config-baseline <original template file>"))?;
                baseline = Some(PathBuf::from(file));
            }
            _ => return Err(Failure::new(1, USAGE)),
        }
    }
    if process::which("git").is_none() {
        out.say("  MISSING dependency: git   (brew install git)");
    }
    ctx.ensure_home()?;
    install::refresh_agents(ctx, Refresh::Setup, baseline.as_deref(), out)?;
    if process::which("claude").is_none() && process::which("codex").is_none() {
        out.say("  MISSING: neither claude nor codex is on PATH");
    }
    if let Some(home) = install::home_of("claude") {
        install::link_skill(ctx, &home.join("skills"), out)?;
        if settings {
            claude_settings(ctx, &home, out)?;
        }
    }
    let user = install::user_home();
    if install::home_of("codex").is_some() {
        install::link_skill(ctx, &user.join(".agents/skills"), out)?;
    }
    if bin {
        commands_on_path(ctx, &user, out)?;
    }
    out.say(format!("state home: {}   config: {}", ctx.home.display(), ctx.config_path().display()));
    out.say("start with:  /lbo <goal>   (Claude Code)    $lbo <goal>   (Codex)");
    Ok(ExitCode::SUCCESS)
}

/// A clone: put `lbo` and `lbo-loop` on the PATH (Homebrew installs its own).
fn commands_on_path(ctx: &Ctx, user: &Path, out: &mut Out) -> Result<(), Failure> {
    let folder = user.join(".local/bin");
    make_folder(&folder)?;
    for (script, name) in [("lbo.sh", "lbo"), ("loop.sh", "lbo-loop")] {
        let mut at = folder.join(name);
        if at.is_dir() && !at.is_symlink() {
            at = at.join(script); // as `ln -sfn` does with a folder in the way
        }
        if at.is_symlink() || at.exists() {
            fs::remove_file(&at).map_err(|e| Failure::new(1, format!("cannot replace {}: {e}", at.display())))?;
        }
        install::link(&ctx.skill_dir.join("scripts").join(script), &at)?;
    }
    out.say(format!("  commands: lbo, lbo-loop -> {}", folder.display()));
    let path = std::env::var_os("PATH").unwrap_or_default();
    if !std::env::split_paths(&path).any(|entry| entry.as_os_str() == folder.as_os_str()) {
        out.say("  add to your shell profile: export PATH=\"$HOME/.local/bin:$PATH\"");
    }
    Ok(())
}

/// The state folder among Claude Code's folders, and the status line when there is none.
fn with_lbo(settings: Json, home: &str, statusline: String) -> Option<Json> {
    let object = |value: Option<&Json>| match value {
        None | Some(Json::Null) => Some(Vec::new()),
        Some(Json::Object(pairs)) => Some(pairs.clone()),
        Some(_) => None,
    };
    let mut top = object(Some(&settings))?;
    let mut permissions = object(settings.get("permissions"))?;
    let mut folders = match settings.get("permissions").and_then(|p| p.get("additionalDirectories")) {
        None | Some(Json::Null | Json::Bool(false)) => Vec::new(),
        Some(Json::List(folders)) => folders.clone(),
        Some(_) => return None,
    };
    folders.push(Json::Text(home.to_string()));
    folders.sort_by(Json::order);
    folders.dedup();
    Json::set(&mut permissions, "additionalDirectories", Json::List(folders));
    Json::set(&mut top, "permissions", Json::Object(permissions));
    if matches!(settings.get("statusLine"), None | Some(Json::Null | Json::Bool(false))) {
        let line = vec![("type".to_string(), Json::Text("command".to_string())), ("command".to_string(), Json::Text(statusline))];
        Json::set(&mut top, "statusLine", Json::Object(line));
    }
    Some(Json::Object(top))
}

fn claude_settings(ctx: &Ctx, home: &Path, out: &mut Out) -> Result<(), Failure> {
    let file = home.join("settings.json");
    let backup = home.join("settings.json.lbo-bak");
    let failed = |e: std::io::Error| Failure::new(1, format!("cannot update {}: {e}", file.display()));
    if !file.is_file() {
        fs::write(&file, "{}\n").map_err(failed)?;
    }
    fs::copy(&file, &backup).map_err(failed)?;
    let content = fs::read(&backup).map_err(failed)?;
    let statusline = format!("{}/scripts/lbo.sh statusline", ctx.skill_dir.display());
    // An empty file says nothing, as `{}` does.
    let read: Result<Json, String> = if content.iter().all(u8::is_ascii_whitespace) {
        Ok(Json::Object(Vec::new()))
    } else {
        serde_json::from_slice(&content).map_err(|e| e.to_string())
    };
    let new = read.and_then(|settings| {
        with_lbo(settings, &ctx.home.to_string_lossy(), statusline).ok_or_else(|| "permissions is not in the expected form".to_string())
    });
    // The shell's `jq ... > settings.json` emptied a file it could not read; the person's settings stay as they are.
    let new = match new {
        Ok(new) => new,
        Err(why) => {
            out.say(format!("  left {} as it is: {why}; add {} to permissions.additionalDirectories by hand", file.display(), ctx.home.display()));
            return Ok(());
        }
    };
    fs::write(&file, format!("{}\n", serde_json::to_string_pretty(&new).unwrap_or_default())).map_err(failed)?;
    out.say(format!("  updated {} (backup: settings.json.lbo-bak)", file.display()));
    Ok(())
}

/// "ok", or what is missing or stale.
pub fn check(ctx: &Ctx, _args: &[String], out: &mut Out) -> Result<ExitCode, Failure> {
    let settings = ctx.config()?;
    let mut bad = false;
    for runtime in ["claude", "codex"] {
        let mut files = Vec::new();
        for role in roles::ROLES {
            files.push((format!("lbo-{role}.{}", install::extension(runtime)), roles::agent_file(&settings, role, runtime)?));
        }
        let Some(home) = install::home_of(runtime) else { continue };
        for (name, wanted) in files {
            let file = home.join("agents").join(&name);
            if install::agent_file_changed(&wanted, &file, &home.join(".lbo-generated").join(&name)) {
                out.say(format!("kept existing: {} (differs from the generated version; to replace it, move it aside)", file.display()));
                bad = true;
            } else if !fs::read(&file).is_ok_and(|content| content == wanted.as_bytes()) {
                out.say(format!("stale or missing: {}", file.display()));
                bad = true;
            }
        }
    }
    if bad {
        out.say("run: lbo.sh setup");
        return Ok(ExitCode::from(1));
    }
    out.say("ok");
    Ok(ExitCode::SUCCESS)
}

/// `_refresh-agents`, and what runs before init, next and flow: what it says goes to standard error.
pub fn refresh(ctx: &Ctx) -> Result<ExitCode, Failure> {
    let mut said = Out::collect();
    let result = install::refresh_agents(ctx, Refresh::Auto, None, &mut said);
    let said = said.take();
    let said = if std::io::IsTerminal::is_terminal(&std::io::stderr()) { crate::as_typed(&said) } else { said };
    eprint!("{said}");
    result.map(|()| ExitCode::SUCCESS)
}
