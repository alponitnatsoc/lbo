# Starting a requirement: size, path, slicing, task rows

Read this once per requirement, at step 4 of the loop.
It ends with the tasks written on the board; after that you only need `SKILL.md`.

## Activate the item

`lbo.sh next` takes the first `PENDING` item whose `deps` are all `DONE`; `lbo.sh next <id>` takes
the one the user named. It marks the item `ACTIVE` and puts it on the board with its base commit,
files, landing mode and checks, including the checks of the items it must verify again. If the previous requirement landed `manual`,
first ask whether it is merged, and run `lbo.sh clean`.

When it refuses, tell the user the reason it prints: `deps` that are not `DONE`, another
requirement still on the board, an item with neither checks nor an acceptance list (the message says how to add them), or an item that is `NEEDS_UPDATE` (offer `add` to revise it,
`references/requirements.md`). `PARKED` and `ROLLED_BACK` items wait for the person; when they
want one again, `lbo.sh backlog requeue <id>`, then `lbo.sh next <id>`. When `requeue` says that the item has landed, `lbo.sh rollback <id>` comes first.
A parked item comes back without task rows. `next` brings its integration branch up to date, or starts again when that conflicts, and prints
where the old work is (`lbo-old/`, `parked/<id>.board.json`). Look at it, then slice what is left.

## Size sets the effort

Every backlog item has a `size` (none means `M`), and `lbo.sh roles <id>` prints which optional
roles run for it and on which tier. Do not decide that yourself.

| Size | Typical work | What runs |
|---|---|---|
| `S` | Day-to-day change: 3 files or fewer, clear outcome | One Worker, automated checks. No optional roles unless switched on for the item |
| `M` | A normal requirement | Serial tasks, automated checks, reviewers the item is tagged for |
| `L` | Cross-cutting or risky; needs preparation | One bounded Architect preparation call first, higher Worker effort, Test Validator, tagged reviewers, conformance review |

A person can override any of it per project or per item (`references/roles.md`).

**Architect preparation, `L` items only, before the first task.** One bounded call
(`references/team.md`): given the requirement text and a graph repo map, it returns the order
of work, the interfaces that must not change, and the risks, in 60 lines or fewer, written to
`spec.md`. Workers get that section in their briefs. It does not redesign a requirement that
already states its scope.

Then decide two things.

## Is a spec already given?

If the requirement states its scope, the files it may change, and how to validate it, that text
is the spec. Skip additional design calls after any required preparation. Only when the goal is open ("build X") is one bounded
Architect call justified: see `references/team.md`.

## Serial or parallel?

Slice the feature into tasks of about 5 written files or fewer, each with one targeted check.
A task that adds or changes a test has that test as its check, so no test is committed without
having run. Inspect imports with search or optional `lbo.sh g importers <file>`.

- **`serial` (the default).** Tasks share files, or there are 3 or fewer of them. They run one
  after another, each by a fresh Worker, all in the single `_int` worktree on the integration
  branch (`"wt": "_int"` in the task row). No per-task branches, no Merger.
- **`parallel`.** More than three tasks and at least two have fully disjoint `writes` and the runtime's
  `max_parallel` is above 1. Run `lbo.sh feature path parallel` (`next` sets `serial`) and follow
  `references/team.md` for worktrees, locks, and the Merger.

For `kind: behavior`, tests first: one task that writes only the acceptance examples as tests, then `lbo.sh examples` (`lbo.sh help examples`), which
runs them on the code from before. When all pass, it already works: build nothing, show the person that, and park it. Unattended this order is enforced.

When `next` says that acceptance lines name no proof, name one for each now, before the first task: afterwards it can only close
`PARTIAL`. A line that only a person can see has the proof `person`.

Shared build resources (one simulator, one database, a slow full build) are a reason to stay
serial even when the files are disjoint.

## Task rows

Write the rows as a JSON list to a file in the state directory, such as `findings/tasks-<id>.json`,
and save them with `lbo.sh tasks <file>`. `deps` and `writes` are the dependency and file-lock matrix:

```json
[{"id": "T2", "title": "Store the date", "role": "worker", "status": "READY", "deps": ["T1"], "wt": "_int",
  "writes": ["App/Storage.swift", "Tests/**"], "test": "bash Tests/run.sh", "done_when": ""}]
```

- `lbo.sh tasks` fills in `est_pct` and prints it. A task it calls over `task_cap_pct` is split
  now, not at dispatch.
- `test` is one command. Agents run it through `lbo.sh exec`, which records the real exit code.
  Run once: never put `-n 2` or "run it twice" in a task's `test` or `done_when` (only a fix
  task for an intermittent failure repeats). Make it the narrowest command that proves the
  task (the test target or the tests it touches, e.g. `-only-testing:`), not the whole suite,
  which `VERIFY` runs. It must print a line per test, so the `exec` watchdog sees it moving.
  Reuse one build folder per worktree, never a new `$(mktemp -d)` per run, which makes every
  run a full build.
- `done_when` says what finished means and names any file the Worker must read (a conventions
  file, a finding). It is not a place for your own design.
- A task created later from a failing check also carries `"fix": <round>`
  (`references/closing.md`).

From then on their status changes only through `lbo.sh start` and `lbo.sh finish`. To re-slice or
re-brief an unfinished task, give `lbo.sh tasks` its whole row again, `READY` and with the same id:
its attempts and handoff are kept. `lbo.sh tasks drop <id>` takes an unfinished one off the board.
