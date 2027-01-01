# Porting notes (temporary: removed when the port is complete)

## How a command reaches the program
- Front end: `lbo-core cli <path of scripts/lbo.sh> [command words...]`; lbo-loop: `lbo-core drive <path of loop.sh> ...`.
  The launchers add the first two words (the path with links resolved; LBO_SKILL_DIR still overrides the skill folder).
- Without `cli`/`drive`, `lbo-core <command> --home ... -- words` is the internal interface, unchanged; the shell and
  tests use it until the end.
- Try a ported command beside the shell, in a throwaway repo with temporary LBO_HOME and HOME:
  `core/target/release/lbo-core cli $PWD/scripts/lbo.sh <command>`.

## Adding a command
1. `core/src/cmd/<name>.rs` (a command or a group):
   `pub fn run(ctx: &Ctx, args: &[String], out: &mut Out) -> Result<ExitCode, Failure>`; `args` follow the command.
2. `mod <name>;` and one arm in `cmd/mod.rs::run`. lbo-loop replaces `cmd::drive`.
Call another command (the shell's `"$0" recover`) with `cmd::run(ctx, "recover", &args, out)`; to capture it, pass
`Out::collect()` and `take()` (a pipe's text: no terminal rewriting).

## What `front.rs` already does (do not repeat it in commands)
- `--version`; status/report/dash on an uninitialised repo or with an unfinished write; takes the state lock for land,
  park, rollback, next, wt, clean, deferred drop, gate with arguments, recover without --check; releases locks at the end.
- The update note, the role refresh before init/next/flow, and the terminal view: status, report, roles, impact,
  projects, doctor and decisions run again as a pipe would get them and are laid out (`front::show` when one command
  calls another). `front::fitted` fits help and dash to the width. `load_config` is `ctx.config()?` inside the command.

## Output, errors, exit codes
- Never print!. `out.say(line)` = shell `echo`; `out.text(s)` = the same for text with its newlines (a terminal reader
  sees `lbo` for `lbo.sh`); `out.raw(s)` = `printf`/`cat`/jq output. `out.broken()`: the reader left (SIGPIPE is ignored).
- `die "x"` = `Err(Failure::new(1, "x"))`, printed as `lbo: x`. `Failure::silent(code)`: exit without a message.
  Any other code with its own text: `eprintln!` then `Ok(ExitCode::from(n))`. 75 = `store::BUSY`.

## Base API
- `context::Ctx`: `home`, `skill_dir`, `source_dir`, `script` (`$self`); `version()`, `config_path()`,
  `config() -> Value` (overlay included), `ensure_home()`, `root()` (`$(root)`), `project()` (`$(state)` plus
  `$(root)`; `Project{root, state}`, `board()`), `project_path(root)`, `template(name)`, `backlog_file(state)`.
  Also `context::{place, make_folder, cksum}`.
- `front::internal(ctx, &project, command, &[("tiers", t), ("owner", o)], &words, &mut text)` = shell `core`: runs a
  state command in this process (adds `--unattended` where the shell does). For `status` pass `("orphans", lines)`.
  Then `out.text(&text)` when the shell would have shown it.
- Typed state: `model::{Board, Backlog, read, read_if_there, parse}`, `store::{Store, Change}` (atomic writes under the
  lock; they work inside a command that already holds it). Read stdin (`args::json_input`, `read_stdin`) before locking.
- `lock::state(&ctx.home)` = `lock`; `lock::other(&dir)` for `$s/controller`; `lock::busy(home)` = `busy`.
- `process`: `command(prog)` (use it for EVERY subprocess: it passes LBO_LOCK on), `read(&mut cmd)` (like `$(...)`,
  stderr dropped), `exit_code(status)` (128+signal), `which(name)`, `is_gone(pid)` = `gone`,
  `output_within(&mut cmd, limit, with_errors) -> Within{code, output}` (own group, killed at the deadline: 124/130/125/127).
- `git`: `command(dir, args)`, `read`, `ok` (quiet), `output` (all), `run` (a line under `set -e`). `dir` may be `.`.
- `owner`: `owner_proc`, `started`, `owner_gone`, `unattended(state)` (`is_unattended` + `$way_out`), `session_over`,
  `not_halted`.
- `config`: `agents_shared()`, `agents_exclusive()`, `try_exclusive(path)`, `lock_file(path)` (flock, as perl did).
- `sys` (the only unsafe): `kill`, `kill_group`, `no_such_process`, `catch(&[SIG..])` guard + `caught()`, `ignore`,
  `default_signals(cmd, ..)`, `keep_open(cmd, &file)` (child inherits a locked file), `close_on_exec(fd)`,
  `terminal_size()` (`stty size`), `read_key(limit)` (`read -rsn1 -t`), `calendar(secs, zone)` (localtime, `TZ=`). New group: std `process_group(0)`.
  Add anything else unsafe here, as a safe function.
- `time::Seconds::now()` honours LBO_NOW (`now_s`); `as_clock()` = `mins`. `mtime`: `Seconds::modified(path)`, else now.

## Rules that are easy to miss
- The process keeps lbo.sh's pid role: `$$` is `std::process::id()`, `$PPID` is `parent_id()`. The loop driver is found
  in `ps` as `lbo-core drive ...` (`owner.rs` knows both forms); keep that command line.
- Edition 2024 has no safe `set_var`: give variables to children with `.env()` (`export X` in the shell).
- A killed command leaves its lock link (bash's EXIT trap removed it); the next command clears it, as for `kill -9`.
- Where shell code hashes or reads `$self` (role-file key, `help` header), embed what is needed with `include_str!`.
- The launcher step should change the `interface` answer, so that an old build is not taken as a front end.
- Each new module may carry `#![allow(dead_code)]` while callers are missing; the last step removes them.
- Check with `cargo clippy -- -D warnings` (`--all-targets` already fails on unwraps in `store.rs` tests).
