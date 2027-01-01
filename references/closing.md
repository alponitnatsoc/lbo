# Closing a requirement: the steps, failing checks, fix tasks, test changes

Read this when all tasks are `DONE`, when a check fails, or when a Worker replies
`INTERMITTENT`. In an unattended run delegate routine repairs within scope. Keep approval for sensitive changes and person-only criteria with the user. A `HALT` becomes a park (`references/unattended.md`). `lbo.sh gate` tells you which step you are on and prints its commands; this
file is the detail behind them.

## The closing steps

Verification runs once per requirement on the integration branch, not after each task. The
steps are `TESTS`, `VERIFY`, `REVIEW`, `DOCS`, `LAND`, `CLOSED`, in that order.

- `lbo.sh gate` prints the current step, the commands for it, which steps are on for this item
  (from `lbo.sh roles`), and what comes next.
- `lbo.sh gate next` moves the gate to the next step that is on. It refuses while a task
  is unfinished or a step is running. A fresh session resumes from the gate.
- You never set the gate by hand and never leave a step out yourself. Only when the user says
  "skip": `lbo.sh gate skip <TESTS|REVIEW|DOCS>`. `VERIFY` and `LAND` cannot be skipped.
- Continue without pauses between routine steps. Honor explicit step-by-step requests.

1. **TESTS** (Test Validator, if on). See "Test Validator" below.
2. **VERIFY.** Run `lbo.sh verify` in the project. It reuses valid evidence and stops on
   the first failure. For a requirement of the kind `behavior` it then runs the checks on the old code with the new tests,
   until one fails there and passes on the new code (see "What landing needs"). Fix the cause, then resume. For a legacy wrapped command use the exact
   printed invocation. If no checks exist, define one before starting or report incomplete work.
   Use `lbo.sh feature baseline` only for failures independently demonstrated on the base.
3. **REVIEW** (each reviewer that is on, one step each). See "Security and Performance" below.
   The Architect's conformance review runs for `L` items or `"review": true`
   (`references/team.md`).
4. **DOCS** (if on). See "Docs" below.
5. **LAND.** `lbo.sh gate` lists what is missing before it can land (see "What landing needs"). `feature.land` is
   `manual` (default: report the integration branch as ready to land and let the user merge; it is `DONE` only after that), `ff`, or `squash`.
   For the last two, run `lbo.sh land ff` or `lbo.sh land squash "<id>: <title>"`. It merges
   locally into the user's checked-out branch, refuses if that checkout is dirty or has moved,
   removes the feature's worktrees and branches, and never pushes. What did not land stays and is
   named; a worktree with unsaved files moves to `kept/` in the state folder.
   - `cannot land yet` or `cannot leave LAND yet`: do what the message lists, then the same command again.
   - `nothing to land`: it was merged by hand. LAND is done: `lbo.sh gate next`.
   - `there is no change`: nothing was built. Build it, or `lbo.sh park "nothing to change: <how you know>"`.
   - `ready to land, and not DONE`: the person has to merge the branch it names. Tell them, and stop there.
   - `has commits that did not`: the rest landed. Ask the person to merge that branch; unattended, record it with
     `lbo.sh decide` as an `ASK:` that names the branch, then `lbo.sh gate next`.
   - `uncommitted changes`: they are the person's. Never commit, stash or discard them: ask the person;
     unattended, `lbo.sh park "<reason>"`.
   - `adds or changes agent files` (a project with `clean_repo`): one task as the message says, not a fix round, then land
     again. When the requirement needs the file or it is still named: ask the person; unattended, park.
6. **CLOSED.** `lbo.sh close '{"quota_pct": 12, "blocked": 0, "human_stops": 1, "sessions": 2}'`,
   with the real figures; leave out one you do not know. `human_stops` counts each time the user
   had to step in beyond `next`. It archives the tasks, counts tasks, retries and fix rounds,
   marks the item `DONE`, or `PARTIAL` when an acceptance line or deferred check is outstanding (`references/requirements.md`), and sets the loop's status. `gate` lists the
   lines that only the person can confirm: ask before you close (unattended: leave them open). An item that was rolled back or replaced meanwhile keeps that status. If it was cut off, run it again. With
   `manual` landing, the user merges `lbo/<id>/integration`; once they confirm it, run `lbo.sh clean`. Both come before the
   next `lbo.sh next`: it starts from the checked-out commit. Then show `lbo.sh status`: it lists
   the requests still waiting for `add`.

Every role dispatch here is wrapped like a task: `lbo.sh start <id> <role>` after the brief,
`lbo.sh finish <id> <role> <status> [actual_pct]` when it replies. Its real output goes to a
file under `findings/`; the reply is 10 lines or fewer.

## What landing needs

`lbo.sh land`, and `lbo.sh gate next` when you land by hand, refuse until all of this holds. Each refusal gives the
commands that solve it, one kind at a time. If the same thing is still missing after them: ask the person; unattended,
`lbo.sh park "<reason>"`. Never repeat a refused landing without a change.

- **Every task is `DONE`** and no step of this requirement is running.
- **The work of every task is in the integration branch,** merged, squashed or picked. A branch that was not merged goes to the Merger. When the
  person (unattended: the Decider) says that it is not needed: `lbo.sh set-aside <task>`, which keeps it.
- **Nothing in the allowed paths is uncommitted** in the worktrees of its tasks. A check would pass with a forgotten file and fail without it. One task
  commits it or deletes it. Only what a listed check itself made or changed is left out.
- **Only allowed files changed:** its `writes` and the project's `docs` paths. A file it needs elsewhere: ask, and record
  the yes as decision `<id>-files`. It covers the files outside that were there when it was given.
- **Changed assertions and tests have a yes** (see "Changes to existing tests"). Those in a test file that was renamed or moved count as removed.
- **There is a change,** and when its `kind` is `behavior` (also when it has none), **a listed check was seen to fail without it:** `lbo.sh verify` puts the new tests on the old
  code and runs the listed checks there. One that passes there shows nothing. `refactor` and `docs` use the checks that were there. When it cannot be shown
  this way (tests in the file they test, a check that needs more than what is in git): ask the person, whose own yes is the only one that counts (`<id>-red`; unattended: park).
- **Each review that is on has passed on this content** (see "Security and Performance reviewers").
- **Every listed check passed on exactly this content,** or waits for the full run (see "Tests by risk"). `exec` records the content with each run, uncommitted changes
  included, so a Worker's or fix task's own run of the same command counts. The last run on that content decides. Commits
  that change nothing, changes under the `docs` paths, `squash`, and a merge that brings nothing ask for no new run.
  Runs that a version before this rule recorded do not count: run the checks once.
- **A check that failed before this requirement too** can never pass. `lbo.sh verify` runs a failed check on the code from before too; only when it says
  "in the same way before <id>" ask the person. Their own yes counts, never the Decider's or yours (unattended: park):
  `lbo.sh decide --by person --check "<exact command>" <id>-checks "<question>" APPROVE "<baseline evidence>"`. It is for this check on this content; after
  a later failure run `verify` again. It proves no acceptance line. In every other case the change broke it, and nobody can approve that.

## Tests by risk

A small change lands on the tests of that change. A slow suite that is not about it can wait, and run once for a batch of landings. You decide that by
weighing the risk, never by counting lines:

- Can data that cannot be recovered be lost? Whatever deletes, overwrites or migrates data is tested on fake data **before** it lands.
- Does the test use fake data or copies? No test ever runs on the person's real files.
- Does the project have users? `has_users` in the project's settings says so; when it is missing, assume that it has.
- What could the change break that its own tests do not see?

When it may wait: `lbo.sh feature defer <number or text of the check> "<why>"`, before `VERIFY`; `feature defer none` takes it back. It is refused for a check in the
`data_checks` of any item, for the proof of an acceptance line, while the item's `data_risk` is not stated, when nothing would be left
that tests the change, and for a check that has failed on this content: that also ends an earlier deferral. `lbo.sh feature check "<command>"` adds
a narrower test, which can then be named as a proof. A data risk you find while building: `lbo.sh backlog set <id>` with `checks`, `data_risk` and
`data_checks`; those checks then have to pass before this landing. Not sure: ask; unattended: run it, or park the item and go on with others.

lbo also looks itself, at what the change adds and at the commands it is asked to run. A change that drops or migrates data lands with a passing
data check, or with the person's own yes (`<id>-risk`). One that deploys, publishes or pushes needs that yes; so does a check that does it, for exactly
that command. Unattended: park.

The graph alone never picks the tests: an empty `tests` or `affected` result proves nothing. Search the tests for the names too.

**Batch verification.** Run `lbo.sh batch` after closing, or when a dependency waits. It runs each listed command once in a detached worktree at HEAD and reconciles the proven checks with their landings. A failed check keeps its log and worktree. Unrelated acceptance lines stay open. `lbo.sh deferred` lists what landings left for later and prints the commands; `status`, `report` and `next` show it too, until each check has
run and passed on the project's branch with those landings in it. Run it once for all of them when enough has piled up, when something could really be broken, or when nothing
else is left to start. A git release alone is no reason. The same check passing in a later requirement counts when that one lands. One that fails is
a fault: save it with `lbo.sh request`, and `add` it as a bug that came up in testing, with that check among its checks. Only the person can drop one
(`lbo.sh deferred drop <n> "<why>"`), for a check that no longer exists. That is no pass: a `PARTIAL` item then waits for their own yes to that line. "Its landing is not on this branch": the run counts only on the branch that has it.

## Running checks

Every check, by any role, runs through `lbo.sh exec <log-name> '<command>'` from inside the
worktree. Called from another folder, it runs in the worktree in use (the running task's, else
`_int`) and prints which. When several are in use, or there is none yet, it refuses: no check was
run, which is neither a pass nor a failure. It saves the log as
`logs/<requirement>-<log-name>.log` and returns the command's own exit code, with pipeline failure propagation. Check the exact expected error and exit code for negative tests. The result you record is its `EXIT`
line. One run is the rule. `-n 2` (two passes in a row) is only for a command that failed
intermittently: in the fix task made from that failure, and at `VERIFY` for that command. `exec`
refuses `-n` in a task that is not a fix task. A requirement text that asks for two runs of the
whole suite is met once, at `VERIFY`, not in every task.

**A listed check runs as written,** variables included: briefs print it as a complete `exec`
command, in single quotes, and `exec` expands it. When nothing sets a plain `$NAME` in it, `exec`
names it and runs nothing. That is not a failed check, so no Diagnostician and no fix task: treat
it as a refused command (section 5 of `SKILL.md`), with the variable as the reason.

**Every check has a kill switch.** `exec` stops the command's whole process group, with exit
124 and `TIMEOUT` at the end of the log, when it prints nothing for `check_quiet_min` (5) or runs
past twice its last passing time (`check_max_min`, 30, before there is a history). `--quiet` and
`--max` override both for one run. A `TIMEOUT` is a failure that goes to the Diagnostician, not a
reason to run it again. While it runs, `lbo.sh watch` prints one line per check: elapsed against
the usual time, seconds since the last output, and tests passed and failed so far.

**Checks are cheap or they are rare.** Waiting costs no tokens; reading logs and repeating runs
do. A Worker shows a new test failing and then passing with that test alone, runs its task's
`test` once at the end, and has at most `check_runs_max` (6) runs per task: `exec` refuses more
and the Worker hands off. The whole suite belongs to `VERIFY`. Nobody reads a log while its check runs, and no agent
replies while a command it started is still running: its reply ends with `BACKGROUND: none`.

## Test Validator (step TESTS)

Purpose: tests match what the product is required to do. New behaviour is tested, old flows that
could break are guarded, and tests of replaced or removed behaviour do not pile up.

1. `lbo.sh brief <feature-id> validator`, start, dispatch. It writes `findings/tests-<id>.json`:
   entries of `{"test", "file", "action": "keep | add | rewrite | remove", "reason", "req"}`.
2. Show the user only the `add`, `rewrite` and `remove` entries, grouped, one line each, with
   the requirement each one protects. Ask which to apply. List entries whose reason begins
   `SLOW` too, and offer to save them as one request (`lbo.sh request`) to speed them up. A removal is never applied without a
   yes for that entry or for the whole list.
3. Approved entries become one Worker task (`lbo.sh tasks`) whose `writes` are the test files involved and whose
   `done_when` points at the proposal file. Rejected entries are dropped. This task is not a
   fix task and does not count as a fix round.

## A failing check: Diagnostician, then a fix task

This covers a failing `VERIFY` check, a `TIMEOUT` (exit 124), and a Worker's `INTERMITTENT` reply (a check that failed
and then passed with no change, which is a failure, not a pass).

1. `lbo.sh brief <fix-task-id> diagnostician`, with the failing test names and log path in the
   prompt. It writes `findings/diag-<requirement>-<id>.md`, which begins with `Status: CONFIRMED | HYPOTHESIS`,
   `Defect in: product | test | both`, and `Confirm with: <command>`. Use the original Worker first when the cause is clear (a compile error, a missing file).
2. Create the fix task with `lbo.sh tasks` (row format: `references/starting.md`) and `"fix": <round>` (1 for the first fix task of the requirement, then
   2, 3, 4), and with the finding's path and the failing command in `done_when`. Write nothing
   else about how to fix it: the approach comes from the finding, never from you. A hypothesis
   of yours or of the person goes to the Diagnostician as a question, not to a Worker as an
   instruction. Read only the three header lines:
   - `test`: the task's `writes` are the test files only, and the Worker must not relax the
     assertion's meaning.
   - `product` or `both`: the fix changes the product. A test change alone (a wait, a retry, a
     narrower assertion) is not a fix for it.
   - `HYPOTHESIS`: the fix task's first step is the `Confirm with` command. If that does not
     confirm the cause, the Worker stops and reports instead of fixing something else.
3. The fix task's `test` is the command that failed, in the configuration that failed (the
   whole suite when the test only fails there), with `lbo.sh exec -n 2` when the failure was
   intermittent. A test that passes alone proves nothing about a failure seen in the suite.
4. The fix task then runs through steps 5 to 7 of the loop like any other task.

**What counts as a fix round.** Only a task made from a failing check. The Test Validator's
task, a Docs task, and a task made from an approved review finding do not count.

**Escalation.** The brief of a round-3 fix task says to dispatch it at high effort. Round 4 is
the last: `lbo.sh start` refuses it until one bounded Architect step has reviewed the finding
and the fix plan (`lbo.sh brief <fix-id> architect`, `lbo.sh start <fix-id> architect`,
dispatch, `lbo.sh finish <fix-id> architect DONE`). The review goes to
`findings/fixreview-<id>.md` and is named in the Worker's brief. A fifth is a `HALT`.

**Fix it here, or as a new requirement?** Decide from the finding, and tell the user which:

- The defect was caused by this requirement's changes, or it blocks one of its checks: fix it
  here, inside `feature.writes`.
- The defect was already there and this requirement only exposed it, and its checks can pass
  without it: it is a new requirement. Save it with `lbo.sh request "<what happens, in plain
  words, and where the finding is>"` and tell the user its id. Do not grow this requirement.
- The fix falls outside `feature.writes`, or changes behaviour the requirement did not ask for:
  put it to the user (auto mode: save it with `lbo.sh request`, then `HALT`;
  unattended: the Decider).

## Changes to existing tests

Adding tests is normal work. Removing or changing an assertion or a test that already existed, or adding an early exit or a skip to its file, is a
decision for the person, whoever made it and for whatever reason. After each task
`lbo.sh testdiff` lists such lines, and `land` looks at the whole requirement (`lbo.sh testdiff all`). Other changed lines (waits, setup) are
listed apart: they need no yes, but name them in the report. In a file where lbo recognises no assertion, such as test data, every line needs one. Record the answer: `lbo.sh decide --by person <feature>-testdiff "<question>" "APPROVE" "<why>"`
(a decision that does not begin with `APPROVE` counts as a no). `testdiff` then lists only lines changed after it. Evidence for a Decider: the file
`lbo.sh diff` writes. A line moved inside the same file is not listed. Lines called for by an approved
Test Validator proposal or by the requirement text are already approved. Show the rest to the
person, each with the Worker's stated reason, and continue only on a yes; on a no, the task
goes back with the instruction to restore them (a new task if it is already `DONE`).

## Does the proof fit the request

`lbo.sh verify` of a `behavior` requirement ends with what the person asked for, what worked already, and the test that failed on the old code. Show
them that in plain words, and ask whether that test shows something they asked for. Record it: `lbo.sh decide --by person <id>-fits "<question>" "APPROVE" "<why>"`,
or `"EXTRA: <what was added>"`, and then it does not land. Unattended, `lbo-loop` asks a second model itself.

## Security and Performance reviewers (step REVIEW)

1. `lbo.sh diff` writes the feature's diff to `findings/<feature>.diff` and prints its size.
   Over about 1,500 lines, split the review by directory, one dispatch each.
   In an unattended loop skip steps 1 and 2: `lbo.sh ask <feature-id> security` (or `performance`, `architect`) has `lbo-loop` run the review.
2. `lbo.sh brief <feature-id> security` (or `performance`), start, dispatch. The brief already
   lists the rules from the map. Findings go to `findings/<role>-<feature>.md`, which begins with `Verdict: CLEAR` or
   `Verdict: FINDINGS <count>`. `lbo.sh finish` records that verdict with the commit the review began on.
3. Show the findings to the user in interactive mode. Each accepted finding becomes a task (`lbo.sh tasks`).
   A fix is new content, so the review runs again on it, limited to the finding and the fix. A finding that needs no fix: ask, and record the yes as
   `<id>-review`. Findings stand until the content changes. Two rounds at most, then ask (unattended: park).

## Docs (step DOCS)

Needs doc paths: `lbo.sh backlog project '{"docs": ["CHANGELOG.md", "docs/**"]}'`. One Docs
task in the `_int` worktree with those as `writes`; like a Worker, it commits with
`lbo.sh commit <task> "<message>"`. With no doc paths, have it write
`findings/notes-<feature>.md` in the state directory instead and tell the user where it is.

## Work left out

Anything you, a Worker, a reviewer or the Validator decides not to do inside this requirement
(a risk that stays open, a path nobody checked, a defect that was already there, a follow-up)
is saved before the requirement closes: `lbo.sh request "<what, in plain words, why it was left
out, and the finding or file to look at>"`. It prints an id; `add <id>` later turns it into a
requirement with the usual check against the map. `lbo.sh status` lists every request that is
still waiting. "Noted as debt" in a reply or in the loop's note is not a record: the note is
overwritten at the next step.
