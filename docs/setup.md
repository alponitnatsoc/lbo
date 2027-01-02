# Install and set up

[Back to the README](../README.md)

There are two commands: `lbo`, and `lbo-loop` for unattended runs. Agents call the same programs by their path in the skill,
`scripts/lbo.sh` and `scripts/loop.sh`, so that name shows in their messages: where one says `lbo.sh status`, type `lbo status`.
Which version you run, and from where: `lbo version`.

- [What you need](#what-you-need)
- [Install](#install), and [the Rust program](#the-rust-program)
- [Machine setup, once](#machine-setup-once) and [the settings](#settings)
- [Project setup, once per repository](#project-setup-once-per-repository): [a new project](#a-new-project), [a project already in progress](#a-project-already-in-progress)
- [Updating, and what an update never touches](#updating-and-what-an-update-never-touches)

## What you need

| Dependency | Why | Check |
|---|---|---|
| `git` 2.31+ | Worktrees and branches for every task | `git --version` |
| `bash` 3.2+ | Starts lbo, and runs your checks | `bash --version` |
| `graphify` (optional) | Local code graph, so agents look code up instead of reading files | `graphify --help` |
| Rust 1.101+ (optional) | Only to build [lbo's Rust program](#the-rust-program) from a clone; ready-made files need no Rust | `cargo --version` |
| Claude Code or Codex | Agent sessions and unattended runs | `lbo doctor --providers` |

graphify is used **in code-only mode**. The skill only ever runs `graphify update`, graphify's git
hook, `graphify extract --code-only`, and read-only lookups. All of these parse code locally and
make no model call, so they cost no quota. The `/graphify` skill, `graphify label`, and semantic
extraction are for documents and images; this workflow never runs them. To opt in, install it separately with `uv tool install graphifyy` or `pipx install graphifyy`. Code graphs built by LBO live in the external project state. Empty results do not exclude dependencies.

## Install

You can prepare and inspect a project before installing an agent. To run agent work,
install either [Claude Code](https://code.claude.com/docs/en/setup) or [Codex](https://developers.openai.com/codex/cli).
Use `claude auth login` for Claude or `codex login` to sign in with ChatGPT, then run
`lbo doctor --providers`. The check runs without a provider session and reports the
authentication method exposed by the provider. Workspace or subscription entitlement
can still be unknown. Headless runs with known API-key or gateway access require
`lbo-loop --allow-alternative-auth`; this keeps subscription runs from switching billing modes.


**With Homebrew** (macOS or Linux):

```bash
brew install alponitnatsoc/tap/lbo
lbo setup --settings
```

This puts two commands on your PATH: `lbo` (the helper, `scripts/lbo.sh`) and `lbo-loop` (the
unattended driver, `scripts/loop.sh`). Update with `brew upgrade lbo`, then run `lbo setup`
again so the installed agents match.

**From a clone:**

```bash
git clone https://github.com/alponitnatsoc/lbo.git
cd lbo
scripts/lbo.sh setup --settings --bin
```

`--bin` links the same `lbo` and `lbo-loop` commands into `~/.local/bin` (it tells you if that
folder is not on your PATH). To pin a version, add `--branch <tag>` to the clone command, with a tag from
the [releases](https://github.com/alponitnatsoc/lbo/releases). To update, `git pull` and run `lbo setup` again.

`lbo` tells you, at most once a day and only in a terminal, when a newer release exists and the
command that updates your install (`LBO_NO_UPDATE_CHECK=1` turns that off).

### The Rust program

lbo is a Rust program, `lbo-core`. `lbo` and `lbo-loop` are short shell scripts that find it and start it. **The Rust
program is required.** You never call it yourself; `lbo` does. It needs no `jq`, `perl` or `awk`.

- **Homebrew** installs it ready-made.
- **In a clone**, `lbo setup` builds it from the clone's source when Rust 1.101 or later is installed, and otherwise
  downloads the release's file and checks its checksum. There are files for macOS and Linux, ARM and Intel.
  `LBO_NO_CORE=1` turns both off.
- **After a change to `core/`**, by you or by `git pull`, run `lbo setup` again: a build older than its source is not used.

`lbo doctor` shows it in the line `Rust program:`, with its path. When it is missing or older than its source, every
command says so, says how to install it and changes nothing, and `lbo-loop` does not start. Only these still answer:

| Command | Without the Rust program |
|---|---|
| `lbo setup` | Builds or downloads it, then sets up |
| `lbo check` | Fails, and says that the program is what is missing |
| `lbo help` | Says what `setup` needs and lists the commands, without the terminal layout |
| `lbo version`, `lbo --version` | Say which version you run |

Claude Code's status line records no usage until then.

## Machine setup, once

```bash
lbo setup --settings      # from a clone, before `lbo` is on your PATH: scripts/lbo.sh setup --settings --bin
```

This prepares your installation. Run it again when the loop is stopped:

- Creates `~/.agent-orchestrator/` with an initially empty settings overlay in `config.json`.
- Installs or refreshes the generated role agents into `~/.claude/agents/` and `~/.codex/agents/`, each with its
  model, effort level, turn limit, and "do not" contract.
- Links the skill into `~/.claude/skills/` and `~/.agents/skills/`.
- With `--settings`: lets Claude Code read and write `~/.agent-orchestrator/` without prompting,
  and installs a status line that records your 5-hour usage. A backup of `settings.json` is kept,
  and an existing status line is left alone.

For Codex, add `~/.agent-orchestrator` as a writable root yourself (or start it with
`codex --add-dir ~/.agent-orchestrator`); setup does not edit `config.toml`. Start Codex inside
the git repository, not in a parent folder. `lbo-loop codex` adds this folder and the repository's git
folder itself; see [unattended runs](unattended.md#codex).

### Settings

`config.json` is the one file here that you edit by hand. Open `~/.agent-orchestrator/config.json` and set your plan per
runtime. The installed template supplies defaults for keys that are absent, including nested
keys under each runtime. An explicit entry keeps your choice across upgrades.

| You have | `plan_scale` | `max_parallel` |
|---|---|---|
| One $20 plan | 1 | 2 |
| One $100 plan | 5 | 4 |

Other keys in the same file:

| Key | Default | Meaning |
|---|---|---|
| `max_parallel` | 2 | Agents that may run at once, per runtime (inside `runtimes`). `start` refuses more. It counts per project: two projects on one account can each run that many. Omit it to inherit the default, or set it to `null` for no limit |
| `reserve_pct` | 10 | Share of the window kept for handoffs and closing. `start` lets a requirement use it only from `VERIFY` to `LAND`, fix tasks included |
| `keep_pct` | 0 | Share that is left for your own work, per runtime (inside `runtimes`), on top of `reserve_pct`: no work of lbo uses it, closing included. In a [relay](unattended.md#use-both-subscriptions-the-relay) it also counts for the week |
| `task_cap_pct` | 15 | A task estimated above this is split instead of dispatched |
| `t3_calls_per_window` | 2 | Architect calls allowed per 5-hour window, per runtime (inside `runtimes`) |
| `t3_cap_pct`, `t3_halt_pct` | 5, 10 | Target cost of one Architect call; at the second figure no more are made in that window |
| `stale_minutes` | 20 | A running task with no commit, file change or running check for this long is reported by `lbo stale` |
| `check_quiet_min` | 5 | `lbo exec` stops a check that prints nothing for this long (exit 124, `TIMEOUT`) |
| `check_max_min` | 30 | `lbo exec` stops a check that runs longer than this; once a command has passed, the limit is twice its last passing time (at least 5) |
| `check_runs_max` | 6 | Check runs allowed per task; `exec` refuses more and the Worker hands off |
| `iteration_timeout_min` | 90 | `lbo-loop` stops a headless session that runs longer than this; a Claude Code session also waits this long for a check in the background |
| `models`, `turns`, `roles` | see the template | Model per tier, turn limits, and when each optional role runs |
| `models.look` | opus, gpt-6.2-sol, high | Model and effort of the second look at a critical approval, per runtime: `{"claude": "opus", "codex": "gpt-6.2-sol", "effort": "high"}` |

Run `lbo setup` again after changing model names or roles. How finished work lands
(`manual`, `ff` or `squash`) is set per project, and roles can be too, each with a command:
`lbo backlog project '{"land": "squash"}'` and `lbo backlog project '{"roles": {"docs": "always"}}'`.

**Which files are documents.** `lbo backlog project '{"docs": ["CHANGELOG.md", "docs/**"]}'` names them. Every requirement may
change them, and a change there does not make the checks run again before landing. List only files that no check depends on.

**Does the project have users?** `lbo backlog project '{"has_users": false}'` says that it has none yet, so the agent can leave slow tests for
later more easily. When nothing is set, it works as if there were users. Checks that protect data are never left for later.

**How far is the project?** `lbo backlog project '{"stage": "development"}'` (or `users`, or `money` for real users with money or private
data) sets what makes an approval in your name critical, so that a second model has to agree before it counts. In development: security,
data loss and money. With users, and with money: also private data and code that many parts share (a folder named `shared` or `common`).
Nothing set counts as real users, and `has_users: false` as in development. An unattended session can set neither. At every stage a failed check, lost data, publishing and what a
requirement keeps for you stay yours, and a review finding about security, data loss or money gets the second look whatever the requirement's risk.

**A repository without agent files.** `lbo backlog project '{"clean_repo": true}'` (off by default; `null` turns it off) keeps
these out of the repository, in any folder: `AGENTS.md`, `CLAUDE.md`, `.codex`, `.claude`, `.agents` and `graphify-out`.

- `land` refuses a requirement that adds or changes one, names the files and says what to do. Removing one is always allowed. An
  unattended run takes them out with one task, or parks the requirement.
- Only these exact names count, so an app's own `agents/`, `Claude.swift` or `docs/agents.md` is no problem.
- What is in your checkout, tracked or not, and graphify's git hooks are only a warning in `next`, `land` and `doctor`. An
  untracked agent file does not stop `land`, as another untracked file does.
- With `manual` landing you merge yourself, so nothing checks it for agent files. With `ff` a file that a later commit took out stays in the
  history; `squash` leaves no trace of it.

## Project setup, once per repository

```bash
lbo init
lbo doctor
```

`init` prepares external state and offers choices for an existing codebase. It checks
project instruction and configuration paths without opening their contents. Use
`lbo init --keep-agent-files` to record that they should stay. Use
`lbo init --review-agent-files` to ask the agent to propose any replacements for your approval.

### A new project

Run `git init` if needed, then `lbo init`. You can set up the project before its first
commit. Make a commit before the first task, using `git commit --allow-empty -m init`
for an empty repo. Start with `/lbo add <goal>` in Claude or `$lbo add <goal>` in Codex.

### A project already in progress

- **Existing code without a map.** Run `lbo init --audit`, then `/lbo audit` or `$lbo audit`
  in a signed-in agent. It reads the code and tests and proposes a baseline map for your
  confirmation. Or run `lbo init --incremental`. The first `add` inspects the affected
  code and asks about material gaps before drafting.
- **An older LBO installation.** Keep your state and inspect it with `lbo map` and
  `lbo status`. Use `lbo map refresh` to update links and statuses from the backlog.
  Audit when the product context is missing or stale.
- **LBO alongside project instructions.** Keep local files by default when prompted.
  If an agent finds a conflict, it shows the files and proposed changes for your review.

Tasks start from committed content. If the checkout is dirty or detached, use
`lbo doctor` to identify the issue and choose the branch and commit that should be used.

Linked Git worktrees share the main checkout's state. Separate clones have separate
state, even when their remotes match. After a directory move, check the state location
before initializing another backlog. In CI, pass the `init` choices explicitly.
Graphify is optional. Only `lbo graph hook` requests automatic graph rebuilds.

## Updating, and what an update never touches

Stop `lbo-loop` runs before updating the installation. Open a fresh agent session
after the update so it loads the current instructions.

| You installed with | Type |
|---|---|
| Homebrew | `brew upgrade lbo` |
| A clone | Check out the desired release, then run `lbo setup` to rebuild the Rust program when needed |

`lbo version` shows which installation is on your PATH. First setup creates the skill links
and role files. Later `init`, `next`, `flow` in a terminal and startup of `lbo-loop` refresh
previously generated roles when the loop is idle. `lbo setup` can also refresh them
explicitly. `lbo check` reports files that differ. If you edited a generated role and want
the new template, move your copy aside before running setup.

| What | Where | Update behavior |
|---|---|---|
| Defaults and role templates | Installed LBO directory | The new installation supplies them |
| Personal settings | `~/.agent-orchestrator/config.json` | Saved keys override installed defaults |
| Project state and rules | `~/.agent-orchestrator/projects/` | Reused as they are |
| Project agent instructions | Files in the repository such as `AGENTS.md` | Kept as they are |

The first migration of a legacy config saves `config.json.lbo-bak` (or a numbered
backup if it already exists). A setting without reliable provenance remains an
override. A missing parallel cap in an existing legacy runtime stays unlimited. Remove a key you want to inherit from the installed template. If you still
have the original settings template, use `lbo setup --config-baseline <file>` to back up
the current file and have keys equal to that template inherit installed defaults.
This applies to models, runtime plans, quotas and role settings.
