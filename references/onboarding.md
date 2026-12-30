# Onboarding a project, importing a backlog, plans and pools

Read this on first use of a project, when `lbo.sh doctor` says `ready: no`, or for `plan`.

## First use of a project

Run `lbo.sh init` once and re-read the `doctor` report. It installs graphify's git hook (AST-only
rebuild after each commit, merge and checkout; no model call), builds the graph if there is code,
and ignores `graphify-out/` through `.git/info/exclude`. If the project is still not ready, show
the user the blocking line and the `to fix:` commands under it, and stop.

`lbo.sh graph` reports whether the graph is fresh and the hook installed; `lbo.sh graph update`
refreshes it (code only, no model) and `lbo.sh graph hook` installs the hook alone. Lookups
through `lbo.sh g` refresh a stale graph on their own, so a stale warning never blocks work.

`doctor` reports `project: new` (5 tracked files or fewer) or `project: existing`.

**New project.** The repo needs one commit, even an empty one; ask the user to make it. There is
no graph yet. If the goal is open, one Architect call writes the spec (`references/team.md`).
The first task is always a single *scaffold task* that owns the skeleton, manifests, and test
harness. After it is done, run `lbo.sh graph-int` so later tasks can use the graph.

**Existing project.** Adopt what is there; do not redesign it.

- Uncommitted changes are invisible to agents, because worktrees start from the last commit. If
  `doctor` warns about them, ask the user to commit or stash, or to confirm they are unrelated.
- Work half-done on a branch: have the user check that branch out, so `feature.base` is its tip.
  Put only the remaining work on the board.
- Follow the project's own conventions file if it has one (`AGENTS.md`, `CLAUDE.md`, or one the
  user names). Give Workers its path in the task's `done_when` or the goal; do not read it yourself.
- Known failing tests: if the user reports any, or the first VERIFY finds failures in code the
  feature did not touch, record their names in `feature.baseline_fail`. Do not spend a full suite
  run up front just to find them.

**Two graphs.** The *base graph* in the repo follows the user's checkout. graphify's hook does
not fire for commits made in worktrees, so `lbo.sh graph-int` builds an *integration graph* in
the state directory from the `_int` worktree. Run it after a task that adds or moves symbols
later tasks depend on. `lbo.sh g` reads the integration graph when it exists.

## Importing a backlog (`plan <source>`)

A project with several requirements keeps one item per requirement in `backlog.json`:

```json
{"land": "manual", "items": [
  {"id": "R05", "title": "", "deps": ["R04"], "status": "PENDING", "method": "skill",
   "size": "M", "tags": [], "writes": [], "checks": [], "effort": "high", "review": false,
   "result": null}]}
```

- Do the import with a command (`jq`, or a short script), not by reading the source. Extract per
  item: id, title, allowed files (`writes`), validation commands (`checks`), and any stated
  effort level. Write each item's full text to `reqs/<id>.md` with the same command, without
  printing it. You never need to read those files; Workers do.
- Give every item a `size` (`S`, `M` or `L`, `references/starting.md`): take it from the source
  when it says, otherwise `S` for 3 written files or fewer and `M` for the rest; use `L` only
  when the source calls the item cross-cutting or risky. An item with no size is treated as
  `M`. Add `tags` (`security`, `performance`) only when the source states that concern. Show
  the person the sizes in one line each and let them correct them.
- Keep the project's requirement structure as it is: one item per requirement, in its order. Do
  not re-plan, merge, or split requirements at import time. Do not copy the old process either:
  session rules, tracking files, and reporting formats in the source are not imported.
- Requirements finished before the skill was adopted go in as `DONE` with `"method": "manual"`
  and whatever figures the user reports in `result`, as the baseline for `lbo.sh report`.
- A final audit or review requirement stays a normal item with `"review": true`.
- Ask the user once how finished work should land: `manual`, `ff`, or `squash` (one commit per
  requirement). Store it at the top of `backlog.json`; copy it to `feature.land` on each `next`.

`next` activates the first `PENDING` item whose `deps` are `DONE`, or the one the user names:
continue with `references/starting.md`.

## Plans and account pools

Usage readings differ by runtime and plan: Codex records measured usage in its session log
(`lbo.sh usage codex`); Claude Code's status line (`lbo.sh statusline`, installed by
`lbo.sh setup --settings`) carries it on Pro and Max plans only. On a
Team plan or an API key ask the person for the `/usage` figure at the start of a requirement and
save it with `lbo.sh usage <pct>`; without it the gate runs on the ledger of estimates. Codex
must be started inside the git repository with `~/.agent-orchestrator` writable
(`codex --add-dir ~/.agent-orchestrator`).

`config.json` is global, per runtime. `plan_scale` is roughly how many times the $20 allowance
the plan gives; calibration corrects it.

| Plan | `plan_scale` | `max_parallel` | `t3_calls_per_window` | `task_cap_pct` |
|---|---|---|---|---|
| One $20 plan | 1 | 2 | 2 | 15 |
| One $100 plan | 5 | 4 | 6 | 10 |
| Pool of $20 plans | 1 per account | 2 | 2 per account | 15 |

A pool is a list under `runtimes.<runtime>.accounts` of `{"name", "dir", "plan_scale"}`, where
`dir` is that login's `CLAUDE_CONFIG_DIR` or `CODEX_HOME`. An API-key account adds `"env_file"`
(a file exporting the key; never put keys in `config.json`) and `"max_budget_usd"` (per-run cap,
Claude Code only). It has no 5-hour window, so the gate checks only the dollar cap. Run
`lbo.sh setup` after editing accounts or model names, and check the provider's terms before
pooling subscriptions.
