# Onboarding a project, importing a backlog, plans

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
- Work half-done on a branch: have the user check that branch out, so `next` starts from
  its tip. Import only the remaining work.
- Follow the project's own conventions file if it has one (`AGENTS.md`, `CLAUDE.md`, or one the
  user names). Give Workers its path in the task's `done_when` or the goal; do not read it yourself.
- Known failing tests: if the user reports any, or the first VERIFY finds failures in code the
  feature did not touch, record their names with
  `lbo.sh feature baseline "<test>" ...` once the requirement is active. Do not spend a full suite
  run up front just to find them.

**Two graphs.** The *base graph* in the repo follows the user's checkout. graphify's hook does
not fire for commits made in worktrees, so `lbo.sh graph-int` builds an *integration graph* in
the state directory from the `_int` worktree. Run it after a task that adds or moves symbols
later tasks depend on. `lbo.sh g` reads the integration graph when it exists.

## Importing a backlog (`plan <source>`)

`lbo.sh backlog import <file>` adds a list of items to the backlog, one per requirement. The file
(put it in `drafts/import.json` in the state directory) looks like this:

```json
{"land": "manual", "items": [
  {"id": "R05", "title": "Sort by date", "deps": ["R04"], "status": "PENDING", "size": "M",
   "tags": [], "writes": [], "checks": [], "effort": "high", "review": false}]}
```

It saves nothing when an item is wrong or already there, and warns about a missing `deps` item or
requirement text. To correct an item later: `lbo.sh backlog set <id> '{"size": "S"}'`.

- Make the file with a command (`jq`, or a short script), not by reading the source. Extract per
  item: id, title, allowed files (`writes`), validation commands (`checks`), and any stated
  effort level. Write each item's full text to `reqs/<id>.md` with the same command, without
  printing it. You never need to read those files; Workers do.
- Give every item a `size` (`S`, `M` or `L`, `references/starting.md`): take it from the source
  when it says, otherwise `S` for 3 written files or fewer and `M` for the rest; use `L` only
  when the source calls the item cross-cutting or risky. An item with no size is treated as
  `M`. Add `tags` (`security`, `performance`) only when the source states that concern. Show
  the person the sizes in one line each and let them correct them before you import.
- Keep the project's requirement structure as it is: one item per requirement, in its order. Do
  not re-plan, merge, or split requirements at import time. Do not copy the old process either:
  session rules, tracking files, and reporting formats in the source are not imported.
- Requirements finished before the skill was adopted go in as `DONE` with `"method": "manual"`
  and whatever figures the user reports in `result`, as the baseline for `lbo.sh report`.
- A final audit or review requirement stays a normal item with `"review": true`.
- Every open item needs `checks` or an acceptance list, or `next` refuses it; `lbo.sh doctor` lists those without. Take them from the source. An
  acceptance line has the form in `lbo.sh ref draft`, with its proof.
- Ask once whether the project has users: `lbo.sh backlog project '{"has_users": false}'` when it has none. It counts when tests are weighed by risk.
- Ask the user once how finished work should land: `manual`, `ff`, or `squash` (one commit per
  requirement). It is `land` in the file, or later `lbo.sh backlog project '{"land": "squash"}'`.
- If the person wants no files of coding agents in the repository: `lbo.sh backlog project '{"clean_repo": true}'`. `land`
  then refuses them. Its warning about files that git does not track asks nothing of you: leave them.

Then `next`: continue with `references/starting.md`.

**A goal typed with no backlog and no map** is imported the same way, as one item. Write the
person's words, unedited, to `reqs/R01.md` in the state directory, then
`lbo.sh backlog import '[{"id": "R01", "title": "<short title>", "size": "M", "checks": ["<command>"]}]'` (with `writes` if they named
them; without a check, an acceptance list) and `lbo.sh next`.

## Plans

Usage readings differ by runtime and plan: Codex records measured usage in its session log
(`lbo.sh usage codex`); Claude Code's status line (`lbo.sh statusline`, installed by
`lbo.sh setup --settings`) carries it on Pro and Max plans only. On a
Team plan or an API key ask the person for the `/usage` figure at the start of a requirement and
save it with `lbo.sh usage <pct> [reset]`. It counts until the window resets: lbo adds what the ledger gains after it.
Ask for the reset time too, above all when the figure is high, and give it in seconds since 1970; without it the figure ends
with the window lbo knows, at most 5 hours later (`usage` prints when). Without a figure the gate runs on the ledger of estimates. Codex
must be started inside the git repository with `~/.agent-orchestrator` writable
(`codex --add-dir ~/.agent-orchestrator`).

`config.json` is global, per runtime. `plan_scale` is roughly how many times the $20 allowance
the plan gives; calibration corrects it.

| Plan | `plan_scale` | `max_parallel` | `t3_calls_per_window` | `task_cap_pct` |
|---|---|---|---|---|
| One $20 plan | 1 | 2 | 2 | 15 |
| One $100 plan | 5 | 4 | 6 | 10 |

Run `lbo.sh setup` after editing model names or roles.
