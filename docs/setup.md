# Install and set up

[Back to the README](../README.md)

In these guides `lbo` and `lbo.sh` are the same command, and so are `lbo-loop` and `loop.sh`. The short names are on your
PATH; the scripts are in the skill's `scripts/` folder.

- [What you need](#what-you-need)
- [Install](#install)
- [Machine setup, once](#machine-setup-once) and [the settings](#settings)
- [Project setup, once per repository](#project-setup-once-per-repository)

## What you need

| Dependency | Why | Check |
|---|---|---|
| `git` 2.31+ | Worktrees and branches for every task | `git --version` |
| `jq` | All state is JSON edited by scripts | `jq --version` |
| `graphify` | Local code graph, so agents look code up instead of reading files | `graphify --help` |
| Rust 1.101+ (optional) | Only to build the Rust program from a clone; ready-made files need no Rust | `cargo --version` |
| Claude Code and/or Codex | The runtimes | `claude --version`, `codex --version` |

graphify is used **in code-only mode**. The skill only ever runs `graphify update`, graphify's git
hook, `graphify extract --code-only`, and read-only lookups. All of these parse code locally and
make no model call, so they cost no quota. The `/graphify` skill, `graphify label`, and semantic
extraction are for documents and images; this workflow never runs them. Install graphify with
`lbo setup` if it is missing: it installs it with `uv` (Homebrew brings `uv`) or `pipx`.

## Install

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

`status`, `report` and `stale` also exist as a faster Rust program. Homebrew installs it ready-made.
In a clone, `lbo setup` builds it from the clone's source when Rust 1.101 or later is installed, and
otherwise downloads the release's file and checks its checksum (`LBO_NO_CORE=1` turns both off). Run
`lbo setup` again after a change to `core/`: until then lbo uses the shell version. `lbo doctor` says
which one runs.

`lbo` tells you, at most once a day and only in a terminal, when a newer release exists and the
command that updates your install (`LBO_NO_UPDATE_CHECK=1` turns that off).

## Machine setup, once

```bash
lbo setup --settings      # from a clone, before `lbo` is on your PATH: scripts/lbo.sh setup --settings --bin
```

This does four things, and is safe to run again at any time:

- Creates `~/.agent-orchestrator/` with a default `config.json`.
- Installs the eleven role agents into `~/.claude/agents/` and `~/.codex/agents/`, each with its
  model, effort level, turn limit, and "do not" contract.
- Links the skill into `~/.claude/skills/` and `~/.agents/skills/`.
- With `--settings`: lets Claude Code read and write `~/.agent-orchestrator/` without prompting,
  and installs a status line that records your 5-hour usage. A backup of `settings.json` is kept,
  and an existing status line is left alone.

For Codex, add `~/.agent-orchestrator` as a writable root yourself (or start it with
`codex --add-dir ~/.agent-orchestrator`); setup does not edit `config.toml`. Start Codex inside
the git repository, not in a parent folder.

### Settings

Open `~/.agent-orchestrator/config.json` and set your plan per runtime:

| You have | `plan_scale` | `max_parallel` |
|---|---|---|
| One $20 plan | 1 | 2 |
| One $100 plan | 5 | 4 |

Other keys in the same file:

| Key | Default | Meaning |
|---|---|---|
| `reserve_pct` | 10 | Share of the window never spent on tasks, kept for handoffs and closing |
| `task_cap_pct` | 15 | A task estimated above this is split instead of dispatched |
| `t3_calls_per_window` | 2 | Architect calls allowed per 5-hour window, per runtime (inside `runtimes`) |
| `t3_cap_pct`, `t3_halt_pct` | 5, 10 | Target cost of one Architect call; at the second figure no more are made in that window |
| `stale_minutes` | 20 | A running task with no commit, file change or running check for this long is reported by `lbo.sh stale` |
| `check_quiet_min` | 5 | `lbo.sh exec` stops a check that prints nothing for this long (exit 124, `TIMEOUT`) |
| `check_max_min` | 30 | `lbo.sh exec` stops a check that runs longer than this; once a command has passed, the limit is twice its last passing time (at least 5) |
| `check_runs_max` | 6 | Check runs allowed per task; `exec` refuses more and the Worker hands off |
| `iteration_timeout_min` | 90 | `loop.sh` stops a headless session that runs longer than this |
| `models`, `turns`, `roles` | see the template | Model per tier, turn limits, and when each optional role runs |

Run `lbo setup` again after changing model names or roles.

## Project setup, once per repository

From inside the repo:

```bash
lbo init      # set the project up
lbo doctor    # see whether it is ready, any time
```

`init` installs graphify's git hook, builds the code graph if there is code, and ignores
`graphify-out/` through `.git/info/exclude`. It does not touch `.gitignore`, `.gitattributes`, or
any tracked file. The skill also runs `doctor` and `init` itself on first use, so this step is
optional; running it yourself just shows you the result first.

### A new project

1. `git init`, then make one commit. An empty one is enough:
   `git commit --allow-empty -m "init"`. Worktrees need a commit to start from.
2. `lbo.sh init`. There is no code yet, so no graph is built; the hook is installed and the graph
   will grow with the code.
3. Start: `/lbo <what to build>`.

What happens: your goal goes through `add` first if the project has a backlog or a map. If the
goal is open, with no stated scope, one bounded Architect call writes the spec. The first task
is a single scaffold task that creates the skeleton, manifests, and test setup.

### A project already in progress

1. Commit or stash your uncommitted work. Agents work in worktrees cut from the last commit and
   cannot see anything uncommitted. `doctor` warns you when there is any.
2. If the unfinished work is on a branch, check that branch out. The feature starts from whatever
   is checked out.
3. `lbo.sh init`. This builds the code graph from the existing code (seconds to a minute, no
   model use).
4. Start: `/lbo <what is left to do>`. Describe the remaining work, not
   the whole project.

What happens: the existing structure is adopted, not redesigned. A requirement that states its
scope, files and validations needs no Architect call at all. Tests that already fail are noted
the first time the validations run, so they are not treated as regressions later. To give the
skill the bigger picture, run `map` once with the product's objectives and `plan` with your
list of requirements.
