# Architect, parallel work, Merger, conformance review

Read this only when `references/starting.md` or `references/closing.md` sends you here. Each part adds agents and quota,
so use only the part you need.

## Architect calls

Used for an open goal with no spec, the preparation call for an `L` item
(`references/starting.md`), a conflict ruling during `add` (`references/requirements.md`), the
review before a last fix round (`references/closing.md`), or a conformance review. The Architect is
the high tier, so each call is bounded. An agent cannot see its own quota mid-call, so the cap of
about `t3_cap_pct` (5%) per call is enforced by bounding the input and output:

- Input of about 300 lines at most: the request, a repo map of 40 lines or fewer taken from the
  graph (`lbo.sh g god-nodes`, `lbo.sh g cycles`, and the community list at the top of
  `graphify-out/GRAPH_REPORT.md`), and the relevant spec section.
- Output of 120 lines at most into `spec.md`: module boundaries, interface contracts, numbered
  decisions `D1..Dn`. One bounded question per call; a large design is several calls, one module
  boundary each, never one monolithic plan.
- No shell, no source edits, 8 turns (Claude enforces this, other runtimes use a planning budget).
- For an existing project the first call is an *adoption spec*: it records the existing
  boundaries as locked decisions and adds new ones only where the goal changes something.
- Measure the window before and after (`lbo.sh usage codex` on Codex; where there is no automatic
  reading, ask the person for the `/usage` figure). At `t3_halt_pct` (10%) or more, make no further Architect
  calls this window, note it (`lbo.sh loop note "<text>"`), and halve the chunk next time. If two halvings still
  exceed the cap, set `models.t3` to the standard model at high effort and run `lbo.sh setup`.
- `t3_calls_per_window` is enforced by `lbo.sh start <id> architect`, which counts the call in
  the account ledger and refuses one past the limit.

Dispatch with `lbo.sh brief plan architect`, `lbo.sh start plan architect`, adding the bounded
question to the prompt; `lbo.sh finish plan architect <status>` when it replies.

## Parallel tasks and file locks

- Two tasks that can run at the same time never share a path in `writes`. Check pairwise before
  every dispatch, not only when planning.
- Before fixing `writes`, run `lbo.sh g importers <file>` or `lbo.sh g affected <name>` on
  anything a task changes the signature of. A file imported by another task's files becomes a
  `deps` edge or a seam file.
- Shared files (lockfiles, manifests, project files, route or DI registries, barrel exports,
  shared types, string tables) belong to one *seam task*, run before its dependants or applied
  last by the Merger. Workers request changes to them in their reply instead of making them.
- Each parallel task gets its own worktree and branch: `lbo.sh wt <id>` (no `"wt": "_int"` in the
  row). Do not use the runtime's built-in worktree isolation, which puts worktrees in the repo.
- `lbo.sh diffcheck <id>` fails if the task branch changed anything outside its `writes`, or does
  not exist. A failing task is not merged.
- A later task can work in the worktree of an earlier one, with that folder's name as its `"wt"`: it commits to that branch,
  and `diffcheck` then allows the `writes` of both. Merge the branch again afterwards.
- Dispatch up to `max_parallel` tasks whose estimates together fit the quota headroom, each
  after its own `lbo.sh start <id>`. `start` refuses a task that overlaps a running one, does not fit, or
  passes `max_parallel`: run it later.

## Merger

When all parallel tasks are `DONE`, run `lbo.sh flow`. It checks write scope and merges clean branches into
the integration worktree. It stops before a predicted conflict. For seam-file requests or manual integration use `lbo.sh wt _int`, `lbo.sh brief gate merger`,
`lbo.sh start gate merger`, and list the task branches in dependency order in the prompt. The Merger runs `diffcheck` per
branch and applies seam-file requests. A non-trivial conflict means the lock matrix was wrong:
give the conflict to a new task (`lbo.sh tasks`) rather than letting the Merger guess. Refresh the optional graph only if it helps.

## Conformance review

Runs after VERIFY is green, when an Architect wrote the spec or the backlog item has
`"review": true`.

1. If enabled, use `lbo.sh graph-int`. An import cycle that `lbo.sh g cycles` did not show on the base graph is a
   violation you can raise without the Architect.
2. Have a Worker or the Merger write `git diff <base>...integration` for boundary and interface
   files into `briefs/review-<n>.diff`, in chunks of about 800 lines.
3. One Architect call per chunk, with `spec.md` (or the requirement text) and the chunk. The
   answer goes to `findings/conformance-<id>.md` and begins with `Verdict: CONFORMS` or `Verdict: VIOLATIONS <count>`, with up to 10 violations, each citing a decision and a file. Tests, style,
   and naming are out of scope.
4. Violations become tasks (`lbo.sh tasks`) without `"fix"`: they are not fix rounds. Re-review only the affected chunk. Two rounds at most, then
   `HALT` and hand to the human.
