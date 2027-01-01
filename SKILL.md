---
name: lbo
description: Run coding requirements as a context-efficient loop of fresh, quota-budgeted subagents with state kept outside the repo in ~/.agent-orchestrator. Turns a plain-language feature request into a confirmed requirement checked against the project's existing features, then builds it in small steps with switchable roles (analyst, worker, test validator, verifier, diagnostician, security, performance, docs, architect). Use to add a feature or requirement to a new or ongoing project, to work a backlog across one or more projects, or when the user says add, plan, next, resume, run, roles, status, report or setup for this workflow, on Claude Code or Codex. Not for single-file fixes or questions.
license: PolyForm-Noncommercial-1.0.0
metadata:
  version: "0.12.0"
---

# Loop-Budgeted Subagent Orchestration

**Triggers.** Claude Code: `/lbo <goal>`. Codex: `$lbo <goal>`.
In place of a goal the argument may be:

- `add <what the person wants, in their words>` (or `add <id>` for a request already waiting):
  turn it into a requirement, check it against the project map, confirm, and save it to the
  backlog. Nothing is built.
- `plan <source>`: import an existing list of requirements into the backlog.
- `audit`: read the existing code and propose a baseline project map for the person to confirm.
- `map <objectives or document>`: record the product's top-level objectives and existing features.
- `next [id]`: start the next backlog item, or the one named. `resume`: continue the active one.
- `run <role> [item]`: run one role as a single step (for example `run validator`, `run security R07`).
- `review`: what was decided in the user's name. Print `lbo.sh review`, ask about one decision at a time, and record their answer with
  `lbo.sh review keep <id>` or `change <id> "<their words>"`. Never answer for them.
- `status`, `report`, `projects`, `coverage`, `roles [item]`, `gate`, `deferred`, `stale`, `watch`, `usage codex`,
  `usage <pct>`, `version`: run that `lbo.sh` command, print it, stop. `dash` and `help` are for the user's
  terminal (`lbo dash`, `lbo help`): point them there instead of running them.
- `setup`. `mode=auto` marks a headless run.

A goal typed directly is treated as `add` followed by `next` when the project has a backlog or
a map, so nothing enters a project without the conflict check. With neither, import it as a
one-item backlog (`references/onboarding.md`), then `next`.

**Execution.** A dispatched specialist follows its brief and stops. Otherwise coordinate the
work using `lbo.sh flow`. Keep one session through related changes and checks. Preserve the
user's checkout, use isolated worktrees and budget each model dispatch with `start`.
Use targeted search directly. Graphify is an optional local aid. An empty graph lookup proves nothing.

Call `scripts/lbo.sh` from the project using its absolute path, one plain command per call: never through a variable or inside another command, which permission checks refuse. Give long structured inputs
as JSON files. Never edit the state files directly. Run checks only for trusted projects
and approved commands. A command string can execute arbitrary code.

Each reference file belongs to one moment. In a session that `loop.sh` started, lbo gives you each one when its moment
comes. Otherwise print it then with `lbo.sh ref <name>` (`lbo.sh ref closing`):

| Read | When |
|---|---|
| `references/onboarding.md` | First use of a project, `doctor` says not ready, or `plan` |
| `references/requirements.md` | `add`, `map`, or an item marked `NEEDS_UPDATE` |
| `references/starting.md` | Once per requirement, when `next` activates it: size, path, slicing, task rows |
| `references/closing.md` | All tasks are `DONE`, or a check failed: closing steps, diagnosis, fix tasks, test changes |
| `references/roles.md` | `roles`, `run <role>`, or switching a role on or off |
| `references/team.md` | An Architect call, parallel tasks, the Merger, a conformance review |
| `references/unattended.md` | `mode=auto` and `loop.autonomy` is `decide`: every question for the user, every `HALT`, and closing a requirement |

## 1. Start-up

For inspection only, run the requested command and stop. Set up a project with `lbo init` in
the terminal. For `audit` or the first `add` in a project with code but no map, follow the
onboarding reference before planning any changes. Use any confirmed map and backlog already
in the project state. Ask about changed scope or a concrete conflict in project instructions.
Run `lbo.sh check` to verify installation. Use `lbo.sh setup` for the first install or to repair role files.
`lbo.sh doctor` diagnoses readiness. For interactive work set `lbo.sh loop mode interactive`
and `lbo.sh loop runtime codex` or `claude` once. The headless driver sets both itself.
`lbo.sh path` locates the external state directory. A read-only sandbox that prevents
state or Git writes is a real blocker. Report it rather than relocating state.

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
  branches. The one
  exception is `lbo.sh land`, and only when the user has chosen it.
- **Active-only board.** Task statuses are `READY`, `IN_PROGRESS`, `PAUSED`, `BLOCKED`, `FAILED`,
  `DONE`. One backlog item is active at a time; the rest stay in `backlog.json`, which you read
  only for the active item's `effort`.
- **Context.** Read the sections, diffs and error summaries needed for a decision.
  Avoid repeated reads and preserve useful context. Call specialists for independent judgment.
  Use `lbo.sh g` or `lbo.sh graph-int` only when useful and installed.

Five things are never yours to decide, on any path:

1. The board, backlog, map, archive and ledger change only through the `lbo.sh` command for it.
   Never edit those files, with `jq` or any other tool.
2. An assertion or test that already existed is removed or changed only with the user's yes.
3. A cause found in the product is fixed in the product or put to the user. It is never left
   out, and never covered by a change to the test.
4. Work you leave out of a requirement is saved with `lbo.sh request "<what and why>"`, so it
   reaches the backlog through `add`. Mentioning it in a reply is not enough.
5. A refused command is reported, never worked around: no retry in another form, no wrapper script.

## 3. Run the requirement

1. Review `lbo.sh status`. Respect HALT, WAIT and DONE. On an explicit resolution use
   `lbo.sh loop run`. For an explicit new item use `lbo.sh next [id]`. Use the starting
   reference once to plan the active item and save task rows.
2. `lbo.sh flow` recovers, selects ready work, prepares its worktree and brief, reserves
   quota, and prints the dispatch. `lbo.sh flow <task>` selects a specific ready task.
   Dispatch only when it says Dispatch. Give the named role its printed brief path.
   A refusal is not a dispatch. While other work is active use `lbo.sh watch` or wait.
   Use the team reference for parallel work.
3. Record `lbo.sh finish <task> <status> [actual_pct]` and save any `lbo.sh handoff`.
   The controller and landing checks enforce allowed paths and review changes to existing tests.
   Stop a finished agent before assigning its worktree again. An unexpected changed test,
   an out-of-scope path or an intermittent failure needs the closing reference.
4. Repeat `flow`. It runs `lbo.sh verify` directly, stops for a specialist, conflict or manual
   landing, and handles configured local landing and closing. Resolve the requested step,
   then use `lbo.sh gate next` and `flow`. Never skip a required review. For a failure, inspect
   the first error before escalating. A small, clear fix can stay with the Worker.
5. When the batch ends or a dependency waits on deferred checks, run `lbo.sh batch`.
   Report unfinished acceptance items. Never call a deferred or skipped check a pass.

For a separate role use `lbo.sh brief <id> <role>`, `lbo.sh start <id> <role>`, dispatch,
then `lbo.sh finish <id> <role> <status>`. Use `brief --copy` only for a standalone prompt.
The legacy Verifier is available on explicit request. Routine verification needs no model.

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
written. Agents check their work once; repeat only when new evidence invalidates the result.

| Breaker | Trips when | Action |
|---|---|---|
| Re-brief | A task is `BLOCKED` | One fresh Worker with a rewritten brief or a smaller slice; then `FAILED`, and the human decides |
| Turn cap | The role's limit in `config.turns` (Worker 60) | The agent hands off and stops |
| Stale | `lbo.sh stale` lists a task or step as `STALE` | Stop that agent, `lbo.sh finish <id> READY` (a step: `finish <id> <role> READY`), re-dispatch once saying the worktree may hold uncommitted work. `CHECKING` and `SLOW` are not stale: never stop an agent whose check is running; its watchdog stops a hung one (exit 124) |
| Overrun | Actual quota over 2× the estimate | Stop at the next step boundary, hand off, re-slice |
| Fix rounds | 4 fix tasks in one feature (tasks made from a failing check, `"fix": n`), or the same check failing twice after a fix | `HALT`. Rounds 3 and 4 escalate first: `references/closing.md` |
| No progress | Two successful sessions leave the board unchanged | `HALT` |
| Sandbox | `lbo.sh` is refused a git or state write | `HALT` with `BLOCKED: sandbox`. No other `LBO_HOME`, state copy, or ignore rule in the repo |
| Refused command | Any other, and the task needs it | Finish it `BLOCKED`, no Re-brief; ask the user (auto mode: `HALT`, unattended: park) |

A new, different failure is not a reason to stop and ask the user. It becomes a fix task with
the failing names and the log path, until a breaker trips.

## 6. Handoff and pacing

Save a handoff only at a real boundary, when nearing a runtime limit, or if the remaining
context threatens correctness. Record what is done, the next action, files, last check
and any unresolved risk. A role that stops hands back the brief and result paths.

Continue through delivery unless the user requested individual steps. Report progress,
failures and decisions without requiring routine replies. In `mode=auto` continue to the
end of the requirement or a real boundary. `scripts/loop.sh` launches the next session
and manages quota waits. If unattended, apply `references/unattended.md`. Keep sensitive,
ambiguous and irreversible decisions with the person.
