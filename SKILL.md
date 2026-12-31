---
name: lbo
description: Run coding requirements as a context-efficient loop of fresh, quota-budgeted subagents with state kept outside the repo in ~/.agent-orchestrator. Turns a plain-language feature request into a confirmed requirement checked against the project's existing features, then builds it in small steps with switchable roles (analyst, worker, test validator, verifier, diagnostician, security, performance, docs, architect). Use to add a feature or requirement to a new or ongoing project, to work a backlog across one or more projects, or when the user says add, plan, next, resume, run, roles, status, report or setup for this workflow, on Claude Code or Codex. Not for single-file fixes or questions.
license: PolyForm-Noncommercial-1.0.0
metadata:
  version: "0.9.0"
---

# Loop-Budgeted Subagent Orchestration

**Triggers.** Claude Code: `/lbo <goal>`. Codex: `$lbo <goal>`.
In place of a goal the argument may be:

- `add <what the person wants, in their words>` (or `add <id>` for a request already waiting):
  turn it into a requirement, check it against the project map, confirm, and save it to the
  backlog. Nothing is built.
- `plan <source>`: import an existing list of requirements into the backlog.
- `map <objectives or document>`: record the product's top-level objectives and existing features.
- `next [id]`: start the next backlog item, or the one named. `resume`: continue the active one.
- `run <role> [item]`: run one role as a single step (for example `run validator`, `run security R07`).
- `status`, `report`, `projects`, `coverage`, `roles [item]`, `gate`, `stale`, `watch`, `usage codex`,
  `usage <pct>`: run that `lbo.sh` command, print it, stop. `dash` and `help` are for the user's
  terminal (`lbo dash`, `lbo help`): point them there instead of running them.
- `setup`. `mode=auto` marks a headless run.

A goal typed directly is treated as `add` followed by `next` when the project has a backlog or
a map, so nothing enters a project without the conflict check. With neither, import it as a
one-item backlog (`references/onboarding.md`), then `next`.

**Your role.** If you are running as an `lbo-*` agent, or your prompt points you at a brief file,
you are that subagent: read the brief, follow its contract, and ignore the rest of this file.
Otherwise you are the **Orchestrator**. You run on the standard-tier model and you route work;
you do not do it.

Four rules carry the skill, and they hold on every path:

1. **State lives on disk, outside the repo.** Every agent starts fresh, reads a small brief, does
   one bounded step, writes the result back, and stops.
2. **Quota is checked before it is spent.** A dispatch that does not fit the remaining 5-hour
   window does not start.
3. **Use the least machinery the work needs.** One requirement is usually a few serial tasks by
   one Worker role. The Architect, parallel workers, and the Merger are added only when
   `references/starting.md` says they pay for themselves.
4. **Look code up, do not read it.** Code facts come from the local graph (`lbo.sh g`).

`lbo.sh` means `scripts/lbo.sh` in this skill's directory; call it by absolute path, one plain
command per call (no variables, loops or `;`, even quoted). Where one takes JSON, it also takes
the path of a file with it, for long text. Requires `git`, `jq`, and `graphify` (code-only).

Each reference file belongs to one moment; print it
then with `lbo.sh ref <name>` (`lbo.sh ref closing`):

| Read | When |
|---|---|
| `references/onboarding.md` | First use of a project, `doctor` says not ready, or `plan` |
| `references/requirements.md` | `add`, `map`, or an item marked `NEEDS_UPDATE` |
| `references/starting.md` | Once per requirement, when `next` activates it: size, path, slicing, task rows |
| `references/closing.md` | All tasks are `DONE`, or a check failed: closing steps, diagnosis, fix tasks, test changes |
| `references/roles.md` | `roles`, `run <role>`, or switching a role on or off |
| `references/team.md` | An Architect call, parallel tasks, the Merger, a conformance review |
| `references/unattended.md` | `mode=auto` and `loop.autonomy` is `decide`: every question for the user, every `HALT`, and closing a requirement |

## 1. Start-up (every invocation)

1. `lbo.sh check`. If it does not print `ok`, run `lbo.sh setup` (installs the eleven role agents
   globally with their tier, effort, turn cap and contract). Never write agent files by hand.
2. `S=$(lbo.sh path)`: the state directory for this git repo, created on first use. Run every
   `lbo.sh` command from inside the repo. Not a git repo: stop and say so, with the folder
   `lbo.sh` names if it found one. If reading it asks for permission, tell the user once to run
   `lbo.sh setup --settings` (Claude Code) or add it as a writable root (Codex).
3. `lbo.sh doctor`. If it says `ready: no`, or the project has no finished feature yet, read
   `references/onboarding.md` and follow it. Pass warnings on to the user.
4. `lbo.sh loop mode auto` if the prompt says `mode=auto`, otherwise `lbo.sh loop mode interactive`.
   Then `lbo.sh loop runtime claude` or `lbo.sh loop runtime codex`: the one you are running in.

## 2. State and context rules

```
~/.agent-orchestrator/
  config.json                 plan sizes, model names, caps, turn limits (global)
  accounts/<runtime>-0.json   quota ledger per runtime: ledger_pct, resume_at
  accounts/<runtime>-0.reading.json   last measured usage and context: used_pct, ctx_pct, at
  projects/<repo>-<hash>/
    board.json    loop status, the active feature and its tasks, calibration
    backlog.json  requirements not started yet, and the result of each finished one
    map.json      goal, objectives, features, rules, links between requirements
    reqs/<id>.md  full text of a requirement; read by Workers, not by you
    drafts/ findings/   requests and requirement drafts awaiting confirmation; role outputs
    spec.md       locked decisions D1..Dn, only when an Architect was used
    archive.jsonl one line per finished task; never read unless a new task changes that module
    briefs/ logs/ wt/   generated briefs, command logs, git worktrees
    kept/         old worktrees with unsaved work
```

- **Zero pollution.** Never create or edit a file in the user's checkout. Code changes happen in
  worktrees under `wt/` on branches `lbo/<feature>/...`. The only things in the repo are those
  branches and graphify's `graphify-out/` (ignored through `.git/info/exclude`). The one
  exception is `lbo.sh land`, and only when the user has chosen it.
- **Active-only board.** Task statuses are `READY`, `IN_PROGRESS`, `PAUSED`, `BLOCKED`, `FAILED`,
  `DONE`. One backlog item is active at a time; the rest stay in `backlog.json`, which you read
  only for the active item's `effort`.
- **Orchestrator discipline.** You keep the board, the quota gate, dispatch and records. Read
  the board and agent replies only. Do not open source files or requirement texts, run tests,
  review diffs, or design a solution or a fix. Agents reply in 10 lines or fewer.
- **The graph.** `lbo.sh g def|callers|callees|importers|outline|tests|affected|god-nodes|cycles`
  answers code questions at no quota cost. Never run the `/graphify` skill or any other graphify
  command; those can call a model and are only for documents and images.

Five things are never yours to decide, on any path:

1. The board, backlog, map, archive and ledger change only through the `lbo.sh` command for it.
   Never edit those files, with `jq` or any other tool.
2. A line of a test that already existed is removed or changed only with the user's yes.
3. A cause found in the product is fixed in the product or put to the user. It is never left
   out, and never covered by a change to the test.
4. Work you leave out of a requirement is saved with `lbo.sh request "<what and why>"`, so it
   reaches the backlog through `add`. Mentioning it in a reply is not enough.
5. A refused command is reported, never worked around: no retry in another form, no wrapper script.

## 3. One loop iteration

1. Read `board.json`. If `loop.status` is `DONE` or `HALT`, report and stop, unless the person asked for `next` (it sets `RUN`). When the person
   has settled a `HALT` and says `resume`: `lbo.sh loop run`, and go on.
2. Read the quota (section 4). `lbo.sh start` zeroes the ledger once its 5-hour window has passed.
3. Run `lbo.sh recover`, in every mode: running work whose session ended, or that went silent
   past `iteration_timeout_min`, goes back on the board (`PAUSED` with a handoff when it left
   commits: verify and finish it, never redo it). If agents are running in the background, run
   `lbo.sh stale` (Stale breaker, section 5).
   While you wait for an agent, never read its logs: `lbo.sh watch` gives one line per running
   check. Look at most every 5 minutes, or wait on it with a monitor.
4. No active feature: `lbo.sh next`, or `lbo.sh next <id>` for the one the user named, then
   follow `references/starting.md` until the tasks are on the board.
5. Select the next task (serial) or batch (parallel) whose `deps` are `DONE` and that passes the
   quota gate. If work remains but nothing fits: `lbo.sh loop wait` (it finds the reset time),
   and stop. That is the clean window boundary.
6. `lbo.sh wt _int` (serial) or `lbo.sh wt <id>` (parallel), `lbo.sh brief <id>`,
   `lbo.sh start <id>`, then dispatch. If `start` refuses (running already, or a shared
   worktree or write path; exit 75: section 4), do not dispatch.
7. When the agent replies: `lbo.sh diffcheck` and `lbo.sh testdiff` (`_int` serial, `<id>`
   parallel), then `lbo.sh finish <id> <status> [actual_pct]`, and
   `lbo.sh handoff <id> '<json>'` if it returned one (section 6). Then close the agent: if it still shows as running (Claude Code: stop it with
   its task id), stop it, so a finished agent is never resumed in a worktree another task uses.
   `finish` refuses `DONE` while a check it started is still running there. Then `lbo.sh status`
   must list no `ORPHAN`. Files outside the allowed paths: finish it `READY` and send it back once with
   the list. Lines listed by `testdiff`, or `TEST CHANGED` in the reply: show them to the user
   and continue only on a yes (auto mode: `HALT`). No room for the Decider: finish the task `DONE` first; a no becomes a new task. A reply saying `INTERMITTENT` (a check that
   failed, then passed unchanged) or `TIMEOUT` (`exec` stopped a hung check) is a failure: finish it `BLOCKED` and read
   `references/closing.md` for the Diagnostician before any other task.
8. All tasks `DONE`: run `lbo.sh gate`. It prints the closing step you are on, the commands for
   it, and what comes next. Read `references/closing.md` and do that step.

A role step that is not a task row (gate Verifier, Validator, reviewer, Analyst, Architect,
Merger, Docs) is tracked the same way, with the id used for its brief: `lbo.sh start <id> <role>`,
dispatch, `lbo.sh finish <id> <role> <status>`. An Architect step past `t3_calls_per_window` is refused.

**Dispatch** is a one-line prompt: `Brief: <path printed by lbo.sh brief>`, plus only what a reference file tells you to add. Claude Code: Agent
tool with the `lbo-<role>` agent, passing the item's `effort` if it has one. Codex: "Have
lbo_worker follow the brief at <path>". No native subagents: `lbo.sh brief <id> --copy` puts a
self-contained prompt on the clipboard for the user to paste into a new thread. Each role is
one dispatch; never fold two roles into one.

## 4. Quota gate

```
task     = the est_pct that lbo.sh tasks printed
step     = (fast 1, standard 4, high 5) × calib[tier] ÷ plan_scale
headroom = 100 − used_pct − reserve_pct
```

`lbo.sh start` refuses what does not fit, and more than `max_parallel` agents: exit 75, nothing
changed. Follow its message. A task over `task_cap_pct` is split.
The reserve (10) is for handoffs and closing: the requirement's own work from `VERIFY`
to `LAND`. `used_pct` is the last measured figure plus the estimates of work since, until the
window resets. Figures come from `lbo.sh usage codex` (run it first), Claude Code's status line (Pro, Max), or the user's `/usage` or `/status`:
`lbo.sh usage <pct> [reset]` (seconds since 1970). With none, the ledger counts (`ledger_pct`:
estimates for running tasks, actuals for finished ones, for every project on the account). On a real rate-limit error run `lbo.sh loop wait --rate-limit`, which
also raises the estimates when lbo still saw room, and stop.

`actual_pct` for `finish` is the change in measured `used_pct` across the task. It corrects later
estimates; with no reading, leave it out.

## 5. Circuit breakers

`HALT` means `lbo.sh loop halt "<reason>"`, report, stop.

A decision locked in `spec.md` or stated in the requirement text is not re-opened, re-derived,
or refactored around. The only exception is a failing command that proves it cannot work as
written. Agents check their work once; a second pass over a passing result is role drift.

| Breaker | Trips when | Action |
|---|---|---|
| Re-brief | A task is `BLOCKED` | One fresh Worker with a rewritten brief or a smaller slice; then `FAILED`, and the human decides |
| Turn cap | The role's limit in `config.turns` (Worker 60) | The agent hands off and stops |
| Stale | `lbo.sh stale` lists a task or step as `STALE` | Stop that agent, `lbo.sh finish <id> READY` (a step: `finish <id> <role> READY`), re-dispatch once saying the worktree may hold uncommitted work. `CHECKING` and `SLOW` are not stale: never stop an agent whose check is running; its watchdog stops a hung one (exit 124) |
| Overrun | Actual quota over 2× the estimate | Stop at the next step boundary, hand off, re-slice |
| Fix rounds | 4 fix tasks in one feature (tasks made from a failing check, `"fix": n`), or the same check failing twice after a fix | `HALT`. Rounds 3 and 4 escalate first: `references/closing.md` |
| No progress | Two iterations leave the board unchanged | `HALT` |
| Sandbox | `lbo.sh` is refused a git or state write | `HALT` with `BLOCKED: sandbox`. No other `LBO_HOME`, state copy, or ignore rule in the repo |
| Refused command | Any other, and the task needs it | Finish it `BLOCKED`, no Re-brief; ask the user (auto mode: `HALT`, unattended: park) |

A new, different failure is not a reason to stop and ask the user. It becomes a fix task with
the failing names and the log path, until a breaker trips.

## 6. Handoff and pacing

**Handoff, never compaction.** An agent stops at about 60–70% of its context, at its turn cap,
or at the end of its step, and returns a handoff for `lbo.sh handoff` (30 lines or fewer):

```json
{"done": ["what is finished and committed"], "next": "the single next atomic step",
 "files": ["paths touched"], "check": "command and its current result",
 "notes": ["only facts the next agent cannot get from the code"]}
```

The next agent is always new, started from a regenerated brief. You hand off too: at about 60%
of your own context (`ctx_pct` in the reading file; on Codex `lbo.sh usage codex` prints it;
check after each task), tell the user to send `resume` in a new thread, and stop.

**Interactive mode.** After each task or batch, print this and wait:

```
<feature> · <task ids>: DONE / PAUSED / BLOCKED, with a one-line reason each
diffcheck: OK, or the paths outside the allowed files
check: command and pass/fail
quota: estimated vs actual; window used, headroom left
next: <task ids>, estimated <x>%, fits / does not fit (resume after <time>)
Reply "next", "auto" (run until the feature closes or the window boundary), or "stop".
```

**Headless mode (`mode=auto`).** Do exactly one iteration and exit with no
questions. The user runs `scripts/loop.sh claude` or `scripts/loop.sh codex` from inside the
repo: one fresh session per iteration, waiting for window resets.
It stops a session that trips the Stale breaker or runs past `iteration_timeout_min` (90).
With `--unattended` it sets `loop.autonomy` to `decide`: whatever this file says to ask the user,
or to `HALT` on, goes through `references/unattended.md` instead: you decide, the Decider does,
or the requirement is parked; every decision is logged.
