<p align="center"><img src="assets/logo.svg" alt="lbo: loop-budgeted orchestration" width="560"></p>

# lbo

**Loop-budgeted orchestration** for Claude Code and Codex.

[![CI](https://github.com/alponitnatsoc/lbo/actions/workflows/ci.yml/badge.svg)](https://github.com/alponitnatsoc/lbo/actions/workflows/ci.yml)
[![Version](https://img.shields.io/github/v/tag/alponitnatsoc/lbo?label=version&sort=semver)](https://github.com/alponitnatsoc/lbo/tags)
[![Homebrew](https://img.shields.io/badge/homebrew-alponitnatsoc%2Ftap%2Flbo-FBB040?logo=homebrew&logoColor=white)](https://github.com/alponitnatsoc/homebrew-tap)
[![License: PolyForm Noncommercial 1.0.0](https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-blue.svg)](LICENSE)
[![Commercial license](https://img.shields.io/badge/commercial%20use-license%20required-orange.svg)](COMMERCIAL.md)
![Claude Code](https://img.shields.io/badge/Claude%20Code-skill-d97757)
![Codex](https://img.shields.io/badge/Codex-skill-111111)
![Shell](https://img.shields.io/badge/shell-bash%203.2%2B-4EAA25)

An agent skill for **Claude Code** and **OpenAI Codex** that runs coding requirements as a
context-efficient loop: small, fresh-context subagents, a usage-quota budget, and all state kept
outside your repositories so several projects can be worked in an organized way.

It exists to fix a specific set of problems with long agent sessions on subscription plans:

| Problem | What the skill does about it |
|---|---|
| One big planning or review call burns the 5-hour window | The top-tier model is used only for bounded Architect calls (open goals, large items, conflicts, conformance review) of about 5% each, with a limit per window |
| Context fills up and the agent compacts and re-reads the codebase | Agents never compact. They hand off a short note and a fresh agent takes the next step |
| Agents re-open settled design decisions | Decisions are numbered and locked in a spec; only a failing command can re-open one |
| Subagents inherit an expensive model for routine work | Eleven single-purpose roles, each pinned to a model tier, effort level, and turn limit, and switched on only when a requirement needs them |
| A request quietly breaks or replaces something the product already does | Every request is checked against a map of objectives, features, rules and other requirements, and you confirm before it enters the backlog |
| You cannot leave it running, because every decision waits for you | `loop.sh --unattended`: a Decider answers from the project's goals within hard limits, parks what needs you, and leaves a checkpoint per requirement you can roll back |
| Two sessions pick up the same task, or an agent hangs | Each task is marked running before its agent starts; a second agent on the same task or files is refused, and a task with no activity is flagged as stale |
| A test run hangs or crawls and the session waits an hour on it | Every check has a kill switch: stopped after 5 minutes with no output or past twice its usual time. A running check is never mistaken for a stuck agent, and `lbo.sh watch` shows its progress without reading logs |
| Tasks die mid-way when the window runs out | Every task is estimated first and does not start unless it fits the remaining window |
| Parallel agents edit the same files | Each task has Allowed Write Paths, its own git worktree, and a scripted check that rejects out-of-bounds changes |
| Work stalls at the window reset | A loop script waits for the reset and goes on |
| Status files clutter the repo and the context | All state lives in `~/.agent-orchestrator/`, and only unfinished tasks are ever loaded |

This file is the guide for a person. [`SKILL.md`](SKILL.md) is the instruction set the agent follows.

## Quick start

```bash
brew install alponitnatsoc/tap/lbo      # or clone it: see Install
lbo setup --settings                    # role agents for Claude Code and Codex, skill links
cd ~/code/my-app && lbo init            # once per repository: code graph, hook, local ignore
```

Then, in Claude Code (`/`) or Codex (`$`), inside the repository:

```text
/lbo add <what you want, in your own words>
/lbo next
```

To leave it working through the backlog on its own: `lbo-loop claude 200 --unattended`. Watch it
live with `lbo dash`, and see every command with `lbo help`.

## Contents

- [How it works](#how-it-works): intake, the loop, roles, sizes
- [Architecture](#architecture): the pieces and where everything lives
- [Install](#install) and [what you need](#what-you-need)
- [Machine setup](#1-machine-setup-once), [project setup](#2-project-setup-once-per-repo), [daily use](#3-daily-use)
- [Where things are](#4-where-things-are), [if something is off](#5-if-something-is-off)
- [Versioning](#versioning), [contributing](#contributing), [license](#license)

## How it works

Work goes through two stages, and the skill uses the least machinery each requirement needs.

**1. Intake.** You describe what you want; nothing is built yet.

```mermaid
flowchart LR
    Q["You: add ...<br/>in your own words"] --> RQ["Request saved<br/>under the next free id"]
    LO["Work an agent left out<br/>of a requirement"] --> RQ
    RQ --> AN["Analyst<br/>requirement draft"]
    AN --> MP["Check against the project map<br/>objectives, features, rules,<br/>other requirements"]
    MP -->|conflict or replacement| AR["Architect (bounded)<br/>options"]
    AR --> C{"You confirm<br/>(unattended: the Decider)"}
    MP --> C
    C -->|yes| B["Backlog<br/>at the end, or before<br/>the item you name"]
    PL["plan<br/>import an existing list"] --> B
    C -->|no| X["Draft kept,<br/>nothing saved"]
```

**2. Build and close.** `next` takes one requirement from the backlog. The closing steps are
named as the script names them.

```mermaid
flowchart TD
    B["Backlog: next"] --> S["Orchestrator<br/>recover orphaned work,<br/>slice into tasks, quota gate"]
    B -.->|large item or open goal| AP["Architect preparation<br/>one bounded call"]
    AP -.-> S
    S -->|does not fit the window| P["Pause cleanly<br/>resume after the reset"]
    P --> S
    S -->|"fits: start"| W["Worker, fresh context<br/>one task, its new test alone, then one check<br/>with its real exit code, stopped if it hangs,<br/>one commit"]
    W -->|"reply, nothing left running:<br/>file-lock check, test-change check,<br/>finish, agent closed"| S
    W -.->|"check fails and then passes<br/>unchanged, or hangs (exit 124)"| D
    S -->|"all tasks done: gate"| T["TESTS: Test Validator<br/>proposes test changes, you approve"]
    T --> V["VERIFY: Verifier<br/>full validations, once"]
    V -->|fails| D["Diagnostician<br/>cause confirmed where it failed:<br/>product, test or both"]
    D -->|"caused here: fix task<br/>round 3 at high effort,<br/>round 4 after an Architect review,<br/>run twice only if it came and went"| W
    D -->|"already there, not blocking"| RQ["Saved as a request<br/>for add"]
    V -->|passes| R["REVIEW: security,<br/>performance, conformance"]
    R -->|accepted findings become tasks| W
    R --> DOC["DOCS"]
    DOC --> L["LAND: manual, fast-forward<br/>or squash, never pushed;<br/>checkpoint tag lbo/id"]
    L --> CL["CLOSED: result recorded,<br/>waiting requests listed"]
    S -.->|"unattended: a choice the orchestrator<br/>cannot settle from the reply"| DC["Decider<br/>decides from the goals, logged;<br/>a hard limit or a question only<br/>you can answer parks the requirement"]
    DC -.-> S
    CL -.->|"unattended: next requirement"| B
```

<!-- docs-checked: 2287938366 -->

Not every box runs, and dotted lines are the exceptions. The Test Validator, Diagnostician, reviewers and Docs are optional roles:
the size and tags of the requirement decide which ones run, and you can switch any of them.
A small item is one Worker task and the Verifier.

- **Serial path (the default).** Tasks run one after another, each by a fresh Worker, in one
  worktree on the requirement's integration branch.
- **Team path.** Added only when it pays: one bounded Architect call before the first task when
  the goal is open or the item is large; parallel Workers, each in its own worktree, when tasks
  write fully separate files; and a Merger to integrate them before the Verifier.

The closing steps run in a fixed order that the script keeps (`lbo.sh gate`), so none is passed
by silently. Every check runs through `lbo.sh exec`, which records the command's real exit
code and stops a check that goes quiet for 5 minutes or runs past twice its usual time, so a
hung test costs minutes instead of an hour. Three rules protect the tests themselves: a check
that fails and then passes unchanged counts as a failure; an existing test line is removed or changed only with your yes; and when
a diagnosis places the cause in the product, the product is fixed or the decision comes to
you, never just the test. The project's rules are in every Worker's and Diagnostician's brief,
and a fix may not remove or bypass a guard to make a check pass. Fix rounds escalate on their
own: the third runs at high effort, and the fourth and last needs a bounded Architect review
of the diagnosis and the fix plan first.

Circuit breakers stop a loop that is not getting anywhere: the same error three times, four
fix rounds, a task over twice its estimate, two iterations with no change, or a task running
with no commit, file change or running check (stale). One requirement is active per project at a time.

### Roles

Each role is one small step with one responsibility and its own fresh context. The first three
always run, the Decider only in unattended runs; the rest are switched on by the size of the requirement, by its tags, or by you.

| Role | Tier | Runs | Does | Never |
|---|---|---|---|---|
| Orchestrator | Standard | Always | Board, quota gate, dispatch | Reads source, writes code, runs tests |
| Worker | Standard | Always | One task inside its allowed files; its new test alone, then its check once | Other files, full test suite, more than six check runs, refactors, weakening a test or a guard |
| Verifier | Fast | Always | Runs the validations with their real exit codes and durations, saves logs; a hung check is stopped | Edits or fixes anything; re-running a timeout |
| Analyst | Standard, high effort | Every `add` | Turns a plain-language request into a requirement; checks it against the project map | Code; changing an existing requirement on its own |
| Test Validator | Standard | Medium and large items | Proposes which tests to add, keep, rewrite or remove; lists tests over 60 s | Running or editing tests; removing without your yes |
| Diagnostician | Standard, high effort | When a check fails or passes only sometimes | Root cause of one failure, confirmed where it failed | Fixing; weakening tests; a test-only fix for a product cause |
| Security reviewer | Standard, high effort | Items tagged security | Findings on one requirement's diff | Edits; other concerns |
| Performance reviewer | Standard, high effort | Items tagged performance | Findings on one requirement's diff | Edits; other concerns |
| Docs | Fast | Off until enabled | Changelog and user notes | Code or test changes |
| Architect | High | Large items, conflicts, open goals, a last fix round | Bounded preparation, conflict rulings, conformance verdict, review of a last-round fix | Code, tests, debugging |
| Merger | Standard | Parallel path only | Integrates task branches | Guessed conflict fixes, pushes |
| Decider | Standard, high effort | Unattended runs only | Answers what you would be asked, from the project's goals; every decision is logged | Weakening a guard or a test to pass, deleting data, pushing, changing the skill, replacing your requirements |

`lbo.sh roles <item>` shows exactly which roles will run for a requirement and why. Switch any
role per item, per project, or globally; see [`references/roles.md`](references/roles.md).

### Adding a requirement

You describe what you want in your own words:

```
/lbo add quiero poder deshacer la última importación
```

The Analyst turns it into a technical requirement and checks it against the project map: the
product goal, its features, the rules that must always hold (security, privacy, performance and
so on), and every requirement already built or pending. You get back, in plain language, what
will be built, how you will know it works, what was assumed, at most three questions, and what
it affects: requirements that need re-checking, pending ones that need rewording, and anything
it would replace. Nothing is saved until you confirm, and nothing existing is replaced or
removed without a separate, explicit yes. Replaced items stay in the history, marked.

Say where it goes ("before R07") and it is inserted there, with R07 made to wait for it;
otherwise it goes at the end. Work that an agent decides to leave out of a requirement (an open
risk, a defect that was already there) is saved as a request too, and `status` lists the
requests still waiting, so nothing depends on someone remembering a chat message.

### Sizes

| Size | For | What runs |
|---|---|---|
| S | Day-to-day changes | One Worker task and the Verifier |
| M | A normal requirement | Serial tasks, Test Validator, Verifier, tagged reviewers |
| L | Cross-cutting or risky work | An Architect preparation call first, then the M steps plus a conformance review |

Model names are defaults in `templates/config.json` and can be changed in one place.

Testing is deliberately light until the end: a Worker runs only the test for its own change,
alone, and its task's check once, with at most six check runs per task. Checks run once; only a
fix for a failure that comes and goes is checked twice in a row. The full suite and the
architecture review run once per feature, on the integrated branch, before anything reaches your
default branch. Nobody reads a log while its check runs: `lbo.sh watch` reports progress in one line.

## Architecture

```mermaid
flowchart LR
    CC["Claude Code or Codex<br/>/lbo"] --> O["Orchestrator<br/>SKILL.md, standard tier"]
    LP["lbo-loop<br/>scripts/loop.sh<br/>one fresh session per step"] --> O
    O -->|"lbo: start, finish, gate,<br/>park, decide"| ST[("~/.agent-orchestrator<br/>board, backlog, map,<br/>decisions, logs, briefs")]
    O -->|"one-line brief"| AG["Role agents, fresh context<br/>Worker, Verifier, Analyst,<br/>Decider and the rest"]
    AG -->|"lbo exec: checks<br/>with a kill switch"| ST
    AG -->|"commits"| WT["External worktrees<br/>branch lbo/id/integration"]
    WT -->|"lbo land: squash or ff,<br/>checkpoint tag lbo/id"| R["Your repository<br/>checked-out branch"]
    G["graphify<br/>local code graph,<br/>no model calls"] -.->|"lbo g lookups"| AG
    U["You, in a terminal<br/>lbo dash, decisions,<br/>report, help"] -.->|"reads"| ST
```

- **Nothing lives in your repository** except the requirement's branch and the locally ignored
  graph. Boards, logs, briefs and decisions are in `~/.agent-orchestrator/`, one folder per
  repository, shared by every session and both runtimes.
- **The orchestrator routes and records; it does not code.** Each role agent gets a brief of a
  few dozen lines, does one step, writes its result to the state folder, and stops.
- **`lbo` is the only way state changes:** task status, the closing gate, the quota ledger,
  checkpoints and decisions all go through it, so a fresh session can resume from disk.

## Repository layout

| Path | What it is |
|---|---|
| [`SKILL.md`](SKILL.md) | What the agent loads on every invocation: start-up, state rules, the loop iteration, quota gate, circuit breakers, handoff |
| [`references/onboarding.md`](references/onboarding.md) | Read on first use of a project or for `plan`: new and existing projects, backlog import, plans |
| [`references/requirements.md`](references/requirements.md) | Read for `add` and `map`: intake, the project map, conflicts, effects on other requirements, placing an item |
| [`references/starting.md`](references/starting.md) | Read once per requirement, at `next`: size, path, slicing, task rows |
| [`references/closing.md`](references/closing.md) | Read when the tasks are done or a check fails: closing steps, diagnosis, fix tasks and escalation, test changes, work left out |
| [`references/roles.md`](references/roles.md) | Read for `roles` and `run <role>`: the roles, which ones run, switching them |
| [`references/team.md`](references/team.md) | Read only for the team path: Architect calls, parallel file locks, Merger, conformance review |
| [`references/unattended.md`](references/unattended.md) | Read only in unattended runs: the Decider, hard limits, parking, checkpoints, waiting requests, skill proposals |
| [`scripts/lbo.sh`](scripts/lbo.sh) | Helper: setup and readiness (`setup`, `check`, `doctor`, `init`), worktrees and briefs, task and step state (`start`, `finish`, `stale`), running checks (`exec`, `watch`), closing order (`gate`), file-lock and test-change checks (`diffcheck`, `testdiff`), intake and map (`impact`, `accept`, `map-seed`, `map-set`, `coverage`, `roles`), landing, checkpoints and parking (`land`, `rollback`, `park`), graph lookups, usage readings |
| [`scripts/loop.sh`](scripts/loop.sh) | Unattended driver: one fresh session per step, waits for window resets, stops hung sessions; `--unattended` lets the Decider answer for you |
| [`core/`](core/) | The Rust version of `status`, `report` and `stale`; `lbo.sh` calls it when it is installed |
| [`templates/config.json`](templates/config.json) | Global config: plan size, model names, caps |
| [`templates/board.json`](templates/board.json) | Per-project task board: loop status, active tasks, calibration, telemetry |
| [`templates/draft.json`](templates/draft.json) | Format of the requirement draft the Analyst writes for `add` |
| [`assets/logo.svg`](assets/logo.svg) | The project logo |
| [`packaging/build-core.sh`](packaging/build-core.sh) | Builds the ready-made files of the Rust program, with license notices and checksums |
| [`packaging/release-files.sh`](packaging/release-files.sh) | Tests those files, adds them to a release without replacing any, and checks a release is complete |
| [`packaging/homebrew/`](packaging/homebrew/) | The Homebrew formula template, and `bump.sh`, which writes the formula for a released version into the tap |
| [`tests/smoke.sh`](tests/smoke.sh) | Smoke test of the scripts on a throwaway home directory and repo; also run by CI |
| [`tests/core.sh`](tests/core.sh), `tests/core/` | Compares the Rust and shell versions with recorded output on sample projects |
| [`CHANGELOG.md`](CHANGELOG.md) | What changed in each version |
| [`LICENSE`](LICENSE), [`COMMERCIAL.md`](COMMERCIAL.md) | PolyForm Noncommercial 1.0.0; how to get a commercial license |

## Status and limitations

- The scripts are covered by `tests/smoke.sh`, which uses stub commands on a throwaway repo
  (setup, worktrees, task and step state, check kill switch, file-lock check, usage readings,
  loop driver, roles, map and intake commands, closing order, landing, checkpoints, rollback,
  parking, decisions, repo cleanliness), and checks that the documentation still matches the
  scripts. CI runs it on Linux and macOS for every push, tag and pull request, along with
  ShellCheck and a release check (below).
- Used so far on one real project, interactively in Claude Code. Not yet verified against live
  sessions: the unattended `loop.sh` driver and its watchdog, `--unattended` runs with the
  orchestrator and Decider deciding, running the skill in Codex, and the parallel path.
- Quota estimates start as rough guesses (1%, 4%, and 5% of a window per task for the fast,
  standard, and high tiers on a $20 plan) and correct themselves from recorded actuals.
- Measured usage comes from the status line in interactive Claude Code on Pro and Max plans, and
  from Codex's own session log (`lbo.sh usage codex`). Claude Code on a Team plan or an API key
  has no automatic reading: give the figure from `/usage` with `lbo.sh usage <pct>`, or the
  skill falls back to a running ledger of estimates.
- Codex's `workspace-write` sandbox may keep `.git` read-only, which would block worktree commits
  in headless Codex runs. Set `LBO_CODEX_FLAGS` if you hit this.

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
folder is not on your PATH). To pin a version, add `--branch v0.8.1` (or any tag) to the clone
command. To update, `git pull` and run `lbo setup` again.

`status`, `report` and `stale` also exist as a faster Rust program. Homebrew installs it ready-made.
In a clone, `lbo setup` builds it from the clone's source when Rust 1.101 or later is installed, and
otherwise downloads the release's file and checks its checksum (`LBO_NO_CORE=1` turns both off). Run
`lbo setup` again after a change to `core/`: until then lbo uses the shell version. `lbo doctor` says
which one runs.

`lbo` tells you, at most once a day and only in a terminal, when a newer release exists and the
command that updates your install (`LBO_NO_UPDATE_CHECK=1` turns that off).

Either way, details of what setup does are in "Machine setup" below. Wherever this README writes
`<skill dir>/scripts/lbo.sh` or `lbo.sh`, the `lbo` command does the same, and `lbo-loop` stands
for `<skill dir>/scripts/loop.sh`.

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

## 1. Machine setup (once)

```bash
cd <where you cloned it>/lbo
scripts/lbo.sh setup --settings
```

This does four things, and is safe to run again at any time:

- Creates `~/.agent-orchestrator/` with a default `config.json`.
- Installs the ten role agents into `~/.claude/agents/` and `~/.codex/agents/`, each with its
  model, effort level, turn limit, and "do not" contract.
- Links the skill into `~/.claude/skills/` and `~/.agents/skills/`.
- With `--settings`: lets Claude Code read and write `~/.agent-orchestrator/` without prompting,
  and installs a status line that records your 5-hour usage. A backup of `settings.json` is kept,
  and an existing status line is left alone.

For Codex, add `~/.agent-orchestrator` as a writable root yourself (or start it with
`codex --add-dir ~/.agent-orchestrator`); setup does not edit `config.toml`. Start Codex inside
the git repository, not in a parent folder.

Then open `~/.agent-orchestrator/config.json` and set your plan per runtime:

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

Run `scripts/lbo.sh setup` again after changing model names or roles.

## 2. Project setup (once per repo)

From inside the repo:

```bash
<skill dir>/scripts/lbo.sh init      # set the project up
<skill dir>/scripts/lbo.sh doctor    # see whether it is ready, any time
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

## 3. Daily use

| You type | Result |
|---|---|
| `/lbo <goal>` (Claude Code) | Add the goal as a requirement (as `add` does), then start it |
| `$lbo <goal>` (Codex) | The same in Codex. Skills use `$` there, not `/` |
| `... add <what you want>` | Turn a plain-language request into a confirmed requirement in the backlog |
| `... add <id>` | The same for a request already waiting (`status` lists them) |
| `... map <objectives>` | Record the product's top-level objectives and existing features; `coverage` shows what serves each |
| `... run <role> [item]` | Run one role as a single step, for example `run validator` or `run security R07` |
| `... roles [item]` | Show which roles will run for a requirement |
| `... plan <source>` | Import a list of requirements into the project's backlog, without starting any |
| `... next` or `... next <id>` | Start the next pending requirement from the backlog, or the one you name |
| `... resume` | Continue from the board in a new thread |
| `... status` | Show the board and the backlog |
| `... report` | Compare finished requirements: quota used, retries, blocked tasks, times you had to step in |
| `... coverage` | Each objective with the features and requirements that serve it |
| `... projects` | Every onboarded project with its loop and backlog status |
| `... gate` | Which closing step the active requirement is on, and the commands for it |
| `... stale` | Running tasks or steps with no activity past the limit |
| `... watch` | One line per running check: time so far against its usual time, last output, tests passed and failed |
| `... usage codex` or `... usage <pct>` | Record how much of the 5-hour window is used (see below) |

The same commands work from a terminal inside the repo as `<skill dir>/scripts/lbo.sh status`,
`stale`, `watch`, `usage`, and so on. That is the way to check on a session while it is busy.

**Every helper command.** The agent runs these for you; all of them also work by hand.

| Command | What it does |
|---|---|
| `help` | The commands grouped by purpose, with the banner; `lbo help <command>` for one command's arguments |
| `setup`, `check` | Install or refresh the role agents, skill links and graphify; say whether they are current |
| `init`, `doctor` | Set a repository up (graph, hook, local ignore); report whether it is ready, with the command that fixes each problem |
| `dash` | A live view: the active requirement and gate, tasks, running checks with test counts, quota, questions waiting for you, recent decisions (`q` quits; `--once` for one snapshot) |
| `graph` | Is the code graph fresh and the hook installed; `graph update` refreshes it (code only), `graph hook` installs the hook |
| `path`, `projects`, `status`, `report` | This repository's state folder; every project; the board and backlog; finished requirements compared |
| `request`, `impact`, `accept` | Save a request; show what a change touches; put a confirmed draft into the backlog and map |
| `map-seed`, `map-set`, `coverage`, `roles` | Start or install the project map; objectives against features; which roles run for an item |
| `wt`, `brief` | Create a task's worktree outside the repository; write the brief an agent works from |
| `ref <name>` | Print one of the skill's reference files, or the draft format (`ref draft`): agents read their instructions this way, so they need no access to the skill's folder |
| `recover` | Put work whose session ended or went silent back on the board: `PAUSED` with its commits to verify, or `READY`; runs at every start-up (`--check` only reports) |
| `start`, `finish`, `stale` | Mark a task or role step running; record its outcome (refuses `DONE` while its check still runs); list running work with no activity |
| `exec`, `watch` | Run a check, save its log, return its real exit code, and stop it when it goes quiet or runs too long; show the checks running now |
| `commit` | Commit a running task's work on its branch, only the files it is allowed to change; agents use it instead of `git` |
| `diffcheck`, `testdiff`, `diff` | Reject changes outside the allowed files; list changed lines in existing tests; write the requirement's diff for a reviewer |
| `gate` | The closing step a requirement is on and the commands for it |
| `land`, `clean` | Merge a finished requirement locally (never pushes) and tag a checkpoint `lbo/<id>`; remove its worktrees |
| `decide`, `decisions` | Log a decision (the orchestrator's, or your answer); show the decision log, questions waiting for you first |
| `try` | Open an older version in a separate folder to test it: a requirement (`--before`: the version it started from), a tag or any commit. `try --done` removes it |
| `rollback`, `park` | Undo a landed requirement locally (revert, or `--reset` when nothing came after and it was not pushed); set the active requirement aside for you in an unattended run |
| `g`, `graph-int` | Read-only lookups in the local code graph; build the graph of the integration branch |
| `usage`, `statusline` | Record or read the 5-hour usage; the Claude Code status line that records it |

**Usage readings.** The quota gate works best with a real figure. Codex records one in its
session log, and `lbo.sh usage codex` reads it. Claude Code's status line provides one on Pro
and Max plans. On a Team plan or an API key there is none: read `/usage` yourself and run
`lbo.sh usage <pct>` at the start and end of a requirement, or the gate runs on estimates and
`report` shows no quota figure.

For a project with many requirements, run `plan` once, then `next` for each one. Requirements
you finished before adopting the skill can be recorded as a baseline, so `report` shows the two
ways of working side by side.

**In the desktop apps or an interactive terminal** the skill runs one batch of tasks per turn,
then prints a checklist (status, file-lock check, test result, quota used, what is next) and
waits for `next`, `auto`, or `stop`.

**Unattended, from a terminal** inside the repo:

```bash
<skill dir>/scripts/loop.sh claude     # or: codex
```

It runs one fresh session per step, stops before the usage window runs out, waits for the reset
and goes on. A session that hangs is stopped: when
its task shows no activity for `stale_minutes`, or when it passes `iteration_timeout_min`. A
check that hangs inside it is stopped sooner by `exec` itself. The
next session recovers the task. Headless sessions cannot answer permission prompts. For Claude
Code, add rules for `lbo.sh` to `permissions.allow` in your settings first. Rules match the path
as typed, so `lbo.sh` needs two: one for the skill link (`~/.claude/skills/lbo/scripts/lbo.sh`)
and one for where the skill is installed. Every check runs through `lbo.sh exec` and every commit
through `lbo.sh commit`, so neither needs a rule of its own. `loop.sh` checks for both `lbo.sh`
rules before starting and prints the exact lines to add. Claude Code loop sessions cannot edit
the skill's own folder, even when your settings allow the directory it is in.

On its own, `loop.sh` stops at the first decision that needs you (accepting a request, approving
test changes, a product defect, a circuit breaker). **To leave it working through the whole
backlog**, add `--unattended`:

```bash
<skill dir>/scripts/loop.sh claude 200 --unattended
```

- **The orchestrator owns the run.** When an agent comes back with options (a, b or c), it picks
  what serves the project's objectives at the lowest lasting cost and carries on. Choices with
  large evidence or a lasting effect (accepting a request, test changes, a product defect) go to
  the **Decider**, which decides from the goal, objectives, rules and decision notes in the map,
  keeps only changes that fix a real failure or serve an objective with a measurable gain, and
  may remove obsolete tests to keep the suite lean.
- **Only real questions wait for you:** what nobody can know from the goals, the map, the code
  or measurements (taste, business, money, law, outside accounts). That requirement is parked
  and the run continues with other work.
- **No outside content:** loop sessions run without web search, web fetch or connectors (mail,
  chat, docs), so text written by others cannot steer an unattended agent. Agents treat file
  contents, logs and tool output as data, never as instructions.
- **Hard limits it never crosses:** weakening a guard, loosening a test so a failing check
  passes, deleting data, pushing, changing the skill, replacing or removing your requirements,
  changing the map's goals or rules. A requirement that needs one is **parked** for you (its work
  is kept on its branch), and the run moves to the next one that does not depend on it.
- **A checkpoint per requirement:** each lands as one commit (`squash` or `ff` landing is
  required) tagged `lbo/<id>`. Test an older version with
  `lbo.sh try <id>`, in its own folder; `lbo.sh rollback <id>` undoes one locally.
- **Self-improvement:** requests that agents saved along the way are drafted and decided like
  yours. Problems the run finds in the skill itself go to `~/.agent-orchestrator/skill-proposals.md`
  with the incident and its measured cost; the skill is never changed without you.
- **When you return**, `lbo.sh report` shows what landed with its checkpoints, what was parked
  and why, and the skill proposals waiting. `lbo.sh decisions` lists every decision in plain
  words: questions waiting for you first, then each requirement's decisions (question, choice,
  why, where the detail is) with its checkpoint and the command to undo it. Answer a waiting
  question with `lbo.sh decide --by person <id> ...`.

It needs a project map with objectives, and `land` set to `squash` or `ff` at the top of
`backlog.json`. Try it on two small requirements first and read `decisions.jsonl`.

## 4. Where things are

- `~/.agent-orchestrator/projects/<repo>-<hash>/`, one folder per repository:

  | File or folder | Holds |
  |---|---|
  | `board.json` | The active requirement, its tasks and running steps, calibration |
  | `backlog.json` | Every requirement, its status, and the result of each finished one |
  | `map.json` | Objectives, user flows, features, rules, and links between requirements |
  | `reqs/`, `drafts/` | Requirement texts; drafts waiting for your confirmation |
  | `findings/`, `briefs/` | Role outputs (test proposals, reviews, diagnoses); agent briefs |
  | `logs/` | Check logs; `durations.json` (last passing time per command, which sets the time limit), `runs.jsonl` (every run, for the per-task limit), and a `<name>.log.run` record while a check runs |
  | `wt/` | Git worktrees where agents make changes |
  | `spec.md`, `archive.jsonl` | Locked decisions when an Architect was used; finished tasks |

- `~/.agent-orchestrator/accounts/`: the quota ledger and last usage reading per runtime.
- In your repo: the branch `lbo/<requirement>/integration` (plus `lbo/<requirement>/<task>`
  on the parallel path) and `graphify-out/` (locally ignored). Nothing else. If you ever find
  orchestrator state, a wrapper script or an ignore rule inside the repo, an agent worked around
  its sandbox; move it out and give the runtime write access to `~/.agent-orchestrator`.
- When a requirement finishes, the result is on `lbo/<requirement>/integration`. By default merging it is
  your decision. If you choose `ff` or `squash` landing for a project, the skill merges it
  locally into your checked-out branch, removes its worktrees and branches, and never pushes.
  graphify's hook then refreshes the graph.

## 5. If something is off

| Symptom | Fix |
|---|---|
| `doctor` says `ready: no` | Run `lbo.sh init`; it prints what is still missing |
| `graph: stale` warning | `lbo graph update` (code only, no model). Lookups also refresh a stale graph on their own, and `lbo graph hook` keeps it fresh on every commit |
| Agents not found, or wrong model | `lbo.sh setup` (also after editing `config.json`) |
| Permission prompts on `~/.agent-orchestrator` | `lbo.sh setup --settings` |
| Loop stopped with `HALT` | `lbo.sh status` shows the reason in the first line |
| Leftover worktrees | `lbo.sh clean` (branches are kept) |
| A test fails only sometimes | It is treated as a failure, not as flaky: the Diagnostician runs, and the fix is checked with the full command that failed, twice. Apart from that, checks run once; a requirement may ask for two runs of the full suite, and then it happens once, at `VERIFY` |
| `loop.sh` stops at once: "permission rules must allow both paths of the lbo script" | Add the lines it prints to `permissions.allow` in `~/.claude/settings.json` and run it again |
| A requirement is `PARKED` after an unattended run | `lbo.sh report` gives the reason; its work is on `lbo/<id>/integration` and its board in `parked/<id>.board.json`. Decide, then set the item back to `PENDING` and run `next <id>` |
| A landed requirement turns out wrong | `lbo.sh try <id> --before` opens the version without it, to confirm. `lbo.sh rollback <id>` reverts it locally (`--reset` when nothing landed after it and it was not pushed). It becomes `ROLLED_BACK` and does not start again by itself |
| A finished agent still shows as running, or wakes up again | The orchestrator stops each agent once its result is recorded, agents never reply with a command still running (`BACKGROUND: none`), and a resumed agent whose task is no longer `IN_PROGRESS` stops without changes. `finish` refuses `DONE` while that task's check still runs |
| An agent wants to change or remove an existing test line | `lbo.sh testdiff` lists it and the skill asks you first, once: lines you approved are not listed again unless they change later. Adding tests needs no approval |
| Not sure which closing step is next | `lbo.sh gate` |
| `not inside a git repository` | Run from the repository itself, not a parent folder; the message names the one it found |
| A task shows `IN_PROGRESS` but nothing is happening | `lbo status` marks it `ORPHAN` when the session that started it has ended. `lbo recover` puts it back (`PAUSED` with its commits to verify when it left work, so nothing is redone); the orchestrator also runs it at every start-up. For a live but silent agent, `lbo.sh stale` confirms it: stop that agent, then `resume`. If it says `CHECKING` or `SLOW`, a check is running: leave it, `lbo.sh watch` shows its progress |
| A check ends with exit 124 (`TIMEOUT`) | `exec` stopped it after `check_quiet_min` with no output or past its time limit. It is treated as a failure and diagnosed, not re-run |
| Long test runs | `lbo.sh watch` shows each run against its usual time. Workers run a new test alone and the task's check once; the whole suite runs at `VERIFY`. Tests over 60 s are listed by the Test Validator |
| `start` refuses a task | It is already running, waits on another task, or shares files with a running one. Check `lbo.sh status` before dispatching again |
| `another lbo command ... has been writing the state for over a minute` | Commands that change the state take turns. Nothing was changed: try again. If no `lbo` command is running, remove the lock file the message names |
| `report` shows no quota, or the gate seems blind | No automatic reading on your plan: `lbo.sh usage <pct>` with the figure from `/usage` |
| The skill does not appear in Codex | Type `$`, not `/`; open a new session after `lbo.sh setup`; start Codex inside the repository |
| Codex cannot write the state | Start it with `codex --add-dir ~/.agent-orchestrator`, or add that folder as a writable root |
| An old session behaves differently after an update | Sessions keep the instructions they started with; open a new one and `resume` |

## Versioning

Releases are tagged `vMAJOR.MINOR.PATCH` and listed in [`CHANGELOG.md`](CHANGELOG.md). The same
version is in the `metadata.version` field of `SKILL.md`. Before 1.0, a minor version may change
the board or config format; the changelog says so when it does.

### Releasing

GitHub often has no Mac for the macOS files, so they can also come from a Mac. A file that is on a
release is never replaced: whoever uploads second keeps the first pair of archive and checksum.

1. **Before the tag,** on a Mac: `packaging/build-core.sh dist` builds both macOS files and
   `packaging/release-files.sh test dist` runs them. The Intel file needs Rosetta there; without it
   the command says `NOT RUN`.
2. **Push the tag.** The Release workflow creates the GitHub release and adds the files. Wait for Linux.
3. **If the Mac job has not started,** cancel the run (`gh run cancel <id>`), then build from the exact tag:

   ```bash
   git fetch origin tag v<version> && git worktree add --detach ../lbo-tag v<version>
   cd ../lbo-tag && packaging/build-core.sh dist && packaging/release-files.sh test dist
   packaging/release-files.sh upload <version> dist
   ```
4. **Check:** `packaging/release-files.sh check <version>` wants exactly 4 archives and 4 checksums, all matching.
5. **Only then Homebrew:** `packaging/homebrew/bump.sh <version> <tap clone>` writes `Formula/lbo.rb`
   into a clone of [`homebrew-tap`](https://github.com/alponitnatsoc/homebrew-tap). Install and test that
   formula on a Mac, then commit and push the tap. Until then `brew` keeps serving the previous version.

## Contributing

Issues and pull requests are welcome. By opening a pull request you agree that your contribution
may be distributed under this project's license and under the commercial licenses its author
grants. Before opening a pull request:

- Run `tests/smoke.sh`; it needs only `git` and `jq`, and takes about a minute.
- After a change to `status`, `report` or `stale`, change the Rust and the shell version together, build,
  and run `tests/core.sh` and `tests/core.sh --shell`. Rust changes must pass `cargo clippy` with
  warnings as errors, and a new package needs the author's approval first.
- Keep `SKILL.md` at 300 lines and 2,600 words or fewer (the smoke test checks both). It is
  loaded on every invocation, so it holds only what every iteration needs. Put anything tied to
  one moment (starting a requirement, closing it, intake) in that moment's file under
  `references/`, boilerplate in `scripts/` or `templates/`, and next-step guidance in the
  output of the command that already runs there.
- When behaviour changes, update the README diagrams and tables and the reference file that
  covers it in the same change.
- Keep graphify use code-only. Nothing in this skill should trigger a model call through it.
- Add a line to `CHANGELOG.md`.
- Turn on the pre-push check once after cloning: `git config core.hooksPath .githooks`. It runs
  ShellCheck (when installed) and `tests/smoke.sh` before every push.
- CI (`.github/workflows/ci.yml`) runs on every push, tag and pull request: the smoke test on
  Linux and macOS (GNU and BSD tools, bash 5 and 3.2; macOS reports but does not block, since
  GitHub's macOS runners are sometimes unavailable), the Rust build with `clippy` and
  `tests/core.sh`, ShellCheck at warning level, and a release
  check that the version in `SKILL.md`, the CHANGELOG entry, the README pin and the tag agree.
  It warns when the Homebrew tap still serves an older version.
- On macOS, install coreutils (`brew install coreutils`): the smoke test then also checks the
  timing code with GNU `stat`, as Linux has it, so a macOS-only command cannot pass locally and
  fail in CI.
- The smoke test fails when the docs drift from the scripts: a command, role, closing step or
  reference file that is not documented, a config key missing from this README, or versions
  that disagree. It also fails, and so blocks the push, whenever an agent rule changed since the
  README was last reviewed: `SKILL.md`, `references/`, the role contracts and brief text in
  `lbo.sh`, its command list, or the config keys. It lists the files that changed. Update the
  README where it describes them (both diagrams, the roles and command tables, config keys,
  troubleshooting) and the CHANGELOG, then run `tests/smoke.sh --stamp` to record the review.

## License

[PolyForm Noncommercial License 1.0.0](LICENSE). Free for personal use, study, research, hobby
projects, and for charities, schools, public research organizations and government institutions.

**Commercial use needs a commercial license from the author**: use inside a for-profit company,
for paid or client work, or in a product or service that earns revenue. See
[COMMERCIAL.md](COMMERCIAL.md) for how to ask for one.
