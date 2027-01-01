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
| `jq` | All state is JSON, and the scripts read it with `jq` | `jq --version` |
| `perl` | Unattended loop and test runner | `perl -v` |
| `graphify` (optional) | Local code graph, so agents look code up instead of reading files | `graphify --help` |
| Rust 1.101+ (optional) | Only to build [lbo's Rust program](#the-rust-program) from a clone; ready-made files need no Rust | `cargo --version` |
| Claude Code and/or Codex | The runtimes | `claude --version`, `codex --version` |

graphify is used **in code-only mode**. The skill only ever runs `graphify update`, graphify's git
hook, `graphify extract --code-only`, and read-only lookups. All of these parse code locally and
make no model call, so they cost no quota. The `/graphify` skill, `graphify label`, and semantic
extraction are for documents and images; this workflow never runs them. To opt in, install it separately with `uv tool install graphifyy` or `pipx install graphifyy`. Code graphs built by LBO live in the external project state. Empty results do not exclude dependencies.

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

`lbo` tells you, at most once a day and only in a terminal, when a newer release exists and the
command that updates your install (`LBO_NO_UPDATE_CHECK=1` turns that off).

### The Rust program

lbo is a shell script and a small Rust program, `lbo-core`. **The Rust program is required:** it makes every change to
the board, the backlog, the map, the decision log and the quota ledger. You never call it yourself; `lbo` does.

- **Homebrew** installs it ready-made.
- **In a clone**, `lbo setup` builds it from the clone's source when Rust 1.101 or later is installed, and otherwise
  downloads the release's file and checks its checksum. There are files for macOS and Linux, ARM and Intel.
  `LBO_NO_CORE=1` turns both off.
- **After a change to `core/`**, by you or by `git pull`, run `lbo setup` again: a build older than its source is not used.

`lbo doctor` shows it in the line `Rust program:`, with its path. When it is missing or older than its source,
`doctor` says `ready: no -> rust-program-missing` and `lbo check` fails. Then:

| Without the Rust program | Commands |
|---|---|
| Refuse to run, change nothing, and say how to install it | `next`, `tasks`, `feature`, `start`, `finish`, `handoff`, `recover`, `gate next`, `gate skip`, `close`, `land`, `park`, `rollback`, `request`, `impact`, `accept`, `backlog`, `map-seed`, `map-set`, `decide`, `loop`, `usage`, and `lbo-loop` |
| Use a slower shell version | `status`, `report`, `stale` |
| Work as usual, because they only read the state or do other work | The rest, such as `gate`, `roles`, `watch`, `decisions`, `projects`, `brief`, `exec` and `commit`. `dash` leaves out the quota |

Claude Code's status line then shows `lbo needs its Rust program: run lbo setup` and records no usage.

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
the git repository, not in a parent folder. `lbo-loop codex` adds this folder and the repository's git
folder itself; see [unattended runs](unattended.md#codex).

### Settings

`config.json` is the one file here that you edit by hand. Open `~/.agent-orchestrator/config.json` and set your plan per
runtime:

| You have | `plan_scale` | `max_parallel` |
|---|---|---|
| One $20 plan | 1 | 2 |
| One $100 plan | 5 | 4 |

Other keys in the same file:

| Key | Default | Meaning |
|---|---|---|
| `max_parallel` | 2 | Agents that may run at once, per runtime (inside `runtimes`). `start` refuses more. It counts per project: two projects on one account can each run that many. Left out: no limit |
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

Run `lbo setup` again after changing model names or roles. How finished work lands
(`manual`, `ff` or `squash`) is set per project, and roles can be too, each with a command:
`lbo backlog project '{"land": "squash"}'` and `lbo backlog project '{"roles": {"docs": "always"}}'`.

**Which files are documents.** `lbo backlog project '{"docs": ["CHANGELOG.md", "docs/**"]}'` names them. Every requirement may
change them, and a change there does not make the checks run again before landing. List only files that no check depends on.

**Does the project have users?** `lbo backlog project '{"has_users": false}'` says that it has none yet, so the agent can leave slow tests for
later more easily. When nothing is set, it works as if there were users. Checks that protect data are never left for later.

**A repository without agent files.** `lbo backlog project '{"clean_repo": true}'` (off by default; `null` turns it off) keeps
these out of the repository, in any folder: `AGENTS.md`, `CLAUDE.md`, `.codex`, `.claude`, `.agents` and `graphify-out`.

- `land` refuses a requirement that adds or changes one, names the files and says what to do. Removing one is always allowed. An
  unattended run takes them out with one task, or parks the requirement.
- Only these exact names count, so an app's own `agents/`, `Claude.swift` or `docs/agents.md` is no problem.
- What is in your checkout, tracked or not, and graphify's git hooks are only a warning in `next`, `land` and `doctor`. An
  untracked agent file does not stop `land`, as another untracked file does.
- With `manual` landing you merge yourself, so nothing checks it. With `ff` a file that a later commit took out stays in the
  history; `squash` leaves no trace of it.

## Project setup, once per repository

From inside the repo:

```bash
lbo init      # set the project up
lbo doctor    # see whether it is ready, any time
```

`init` creates external project state. `doctor`, `report` and `status` do not
onboard a new repository. To opt into a graph use `lbo graph update`. Only `lbo graph hook`
requests automatic rebuilds. Existing hooks survive upgrades.

### A new project

1. `git init`, then make one commit. An empty one is enough:
   `git commit --allow-empty -m "init"`. Worktrees need a commit to start from.
2. `lbo init`. It makes the project's state folder and changes nothing in the repository.
3. Start: `/lbo <what to build>`.

What happens: your goal goes through `add` first if the project has a backlog or a map; otherwise it
becomes the first item of a new backlog. If the
goal is open, with no stated scope, one bounded Architect call writes the spec. The first task
is a single scaffold task that creates the skeleton, manifests, and test setup.

### A project already in progress

1. Commit or stash your uncommitted work. Agents work in worktrees cut from the last commit and
   cannot see anything uncommitted. `doctor` warns you when there is any.
2. If the unfinished work is on a branch, check that branch out. The feature starts from whatever
   is checked out.
3. `lbo init`. It makes the project's state folder. A code graph is optional: `lbo graph update` builds one from the
   existing code (seconds to a minute, no model use).
4. Start: `/lbo <what is left to do>`. Describe the remaining work, not
   the whole project.

What happens: the existing structure is adopted, not redesigned. A requirement that states its
scope, files and validations needs no Architect call at all. Tests that already fail are noted
the first time the validations run, so they are not treated as regressions later. To give the
skill the bigger picture, run `map` once with the product's objectives and `plan` with your
list of requirements.

## Updating, and what an update never touches

| You installed with | Type |
|---|---|
| Homebrew | `brew upgrade lbo`, then `lbo setup` |
| A clone | `git pull` in its folder, then `lbo setup` |

Then `lbo version` shows the new number, and `lbo check` says `ok`. Do it while no `lbo-loop` runs, and open a new agent session
afterwards: a session keeps the instructions it began with.

What lbo brings and what is yours are in different places:

| What | Where | An update |
|---|---|---|
| lbo's own rules, role instructions and default values | The folder of lbo itself | Replaces them. Keep nothing of yours there |
| The role agents | `~/.claude/agents/lbo-*.md`, `~/.codex/agents/lbo-*.toml` | `lbo setup` makes them new from lbo's rules and your `config.json`. A change made by hand in these files is lost |
| Your settings for all projects: plan, models, limits, roles | `~/.agent-orchestrator/config.json` | Never touches it |
| The rules and settings of one project: what must always hold, how work lands, which roles run, its checks | `map.json` and `backlog.json` in `~/.agent-orchestrator/projects/<project>/` | Never touches them |
| The project's own conventions | `CLAUDE.md` or `AGENTS.md` in its repository | Never touches them |

Because `config.json` is never changed, it also does not get new default values: a setting it does not have works with lbo's default, but the models
it names stay until you change them. To see where yours differs: `diff <(jq -S . ~/.agent-orchestrator/config.json) <(jq -S . <lbo's folder>/templates/config.json)`;
`lbo version` names the folder.
