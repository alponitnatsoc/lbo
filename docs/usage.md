# Daily use

[Back to the README](../README.md)

| You type | Result |
|---|---|
| `/lbo <goal>` (Claude Code) | Add the goal as a requirement (as `add` does), then start it. In a project with no backlog and no map it becomes the first item, without that check |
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
| `... coverage` | Each objective: how much of it is done, and the state of every feature and requirement that serves it |
| `... projects` | Every onboarded project with its loop and backlog status |
| `... gate` | Which closing step the active requirement is on, and the commands for it |
| `... stale` | Running tasks or steps with no activity past the limit |
| `... watch` | One line per running check: time so far against its usual time, last output, tests passed and failed |
| `... usage codex` or `... usage <pct> [reset]` | Record how much of the 5-hour window is used (see below) |

The same commands work from a terminal inside the repo as `lbo status`, `lbo stale`, `lbo watch`,
`lbo usage`, and so on. That is the way to check on a session while it is busy.
In a terminal the output is laid out to be read, as wide as your window. In a pipe or a file it is the plain text that agents
read: add `| cat` to see that. `LBO_VIEW=1` gives the layout in a pipe, and `NO_COLOR=1` leaves the colours out.

## Every helper command

The agent runs these for you; all of them also work by hand. Commands that change the state need
[lbo's Rust program](setup.md#the-rust-program). `<JSON>` below is the JSON itself, the path of a file with it, or `-` for standard input.

| Command | What it does |
|---|---|
| `help` | The commands grouped by purpose, with the banner; `lbo help <command>` for one command's arguments |
| `version` | The version you run, where it runs from, and every `lbo` on your PATH: the first one is used. `lbo --version` prints only the version |
| `setup`, `check` | Install or refresh the role agents and skill links; say whether they are current |
| `init`, `doctor` | Initialize external state without hooks; report whether it is ready, with the command that fixes each problem |
| `dash` | A live view: the active requirement and gate, tasks, running checks with test counts, quota, questions waiting for you, recent decisions (`q` quits; `--once` for one snapshot) |
| `graph` | Is the code graph fresh and the hook installed; `graph update` refreshes it (code only), `graph hook` installs the hook |
| `path`, `projects`, `status`, `report` | This repository's state folder; every project; the board and backlog; finished requirements compared |
| `request`, `impact`, `accept` | Save a request; show what a change touches, also through a wildcard (`src/** ~ src/a`); put a confirmed draft into the backlog and map. `accept` refuses a draft that would update, replace or remove the requirement being built, or whose acceptance lines name no proof. `accept <id> --delegated "<why>"` is an agent's yes in your name, only for a bug or something that came up in testing, without risk; it is always shown as such |
| `backlog import <JSON>` | Add a list of requirements to the backlog: a list of items, or `{"land": ..., "items": [...]}`. Saves nothing when an item is wrong or already there; warns about a missing dependency or requirement text |
| `backlog set <id> <JSON>`, `backlog project <JSON>` | Change an item's settings (size, tags, roles, checks ...), or the project's (`land`, `roles`, `docs`, [`clean_repo`, `has_users`](setup.md#settings)). `null` removes a setting. Status and results are not set this way |
| `backlog requeue <id>` | Let a `PARKED` or `ROLLED_BACK` requirement start again: back to `PENDING`. Refuses one that was parked after it had landed: `rollback` it first. The next `next` goes on from its earlier work, see there |
| `backlog partial <id> "<missing>"` | Mark a `DONE` requirement as `PARTIAL`, because something of it is missing; see [`PARTIAL`](#partial) |
| `next [id]` | Start a requirement: the first that can start, or the one named. Marks it `ACTIVE` and puts it on the board with its base commit, files and checks. Without an id it passes over one that you have an open question about. Refuses while another is on the board, and an item with neither checks nor an acceptance list. A step that is running for a later requirement, such as its Analyst, goes on. A requeued requirement continues on its branch, brought up to date with what you have checked out; if the two conflict it starts again and the old work stays on `lbo-old/<id>/`. Its tasks are planned again |
| `tasks <JSON>`, `tasks drop <id>` | Put task rows on the board, or replace unfinished ones; fills in a missing estimate and says which task is too big. Refuses ids that git or a Mac cannot keep apart, and brace lists (`{a,b}`) in write paths. Take an unfinished task off |
| `feature path <serial or parallel>`, `feature baseline "<test>" ...` | How the active requirement's tasks run; tests that failed before it |
| `feature defer <check> "<why>"`, `feature check "<command>"` | Leave a slow check of the active requirement for a later full run (`feature defer none` takes it back); add a narrower check. Checks that protect data, and checks that have failed on this content, are never left for later |
| `deferred` | The checks that landings left for later and that have not passed yet, with the commands that run them. `status` and `report` show them too. `deferred drop <n> "<why>"` is yours alone, for a check that no longer exists. It counts as no pass: a requirement that waits for it stays `PARTIAL` until you confirm that line |
| `map-seed`, `map-set`, `coverage`, `roles` | Start or install the project map; objectives against features; which roles run for an item |
| `wt`, `brief` | Create a task's worktree outside the repository; write the brief an agent works from |
| `ref <name>` | Print one of the skill's reference files, or the draft format (`ref draft`): agents read their instructions this way, so they need no access to the skill's folder |
| `recover` | Put work whose session ended or went silent back on the board: `PAUSED` with its commits to verify or its uncommitted changes to go on from, or `READY`; runs at every start-up (`--check` only reports) |
| `start`, `finish`, `stale` | Mark a task or role step running; record its outcome (refuses `DONE` while its check still runs) and correct the estimates when it is given the quota used; list running work with no activity |
| `handoff <task> <JSON>` | Store what a stopped agent left for the next one |
| `exec`, `watch` | Run a check, save its log, return its real exit code, and stop it when it goes quiet or runs too long; show the checks running now. While a requirement is active, `exec` called outside its worktrees, for instance in your checkout, runs in the worktree in use and says so; it refuses when there is none yet or several are in use. It also refuses a command with a `$NAME` that nothing sets |
| `commit` | Commit a running task's work on its branch, only the files it is allowed to change; agents use it instead of `git`. `--executable <file> ...` at the end makes those files executable, in the commit and in the worktree, also when nothing else changed |
| `diffcheck`, `testdiff`, `diff` | Reject changes outside the allowed files (`diffcheck <task>` for a parallel task, `diffcheck _int` for serial tasks and the whole requirement; an unknown branch is an error); list changed or removed assertions and tests that existed before (waits and setup are listed apart, and need no yes; a renamed test file counts as removed); write the requirement's diff for a reviewer |
| `flow [task]`, `verify`, `batch` | Start work or advance closing, verify outstanding integration checks, run deferred checks on a detached copy of HEAD |
| `gate` | The closing step a requirement is on and the commands for it |
| `close [JSON]` | Close the active requirement at `CLOSED`: archive its tasks, record the result (count of tasks, retries and fix rounds, plus the figures given), mark it `DONE`, or [`PARTIAL`](#partial) |
| `land`, `clean` | Merge a finished requirement locally (never pushes) and tag a checkpoint `lbo/<id>`, then remove its worktrees and branches, except what did not land. `land` refuses until its tasks, checks and changed files are proven, and lists what is missing with the commands that solve it; `clean` removes all worktrees under `wt/`, saved or not. Both can be run again after a stop |
| `decide`, `decisions` | Log a decision (the orchestrator's, or your answer); show the decision log, questions waiting for you first, and for each decision whether it was yours or taken in your name |
| `try` | Open an older version in a separate folder to test it: a requirement (`--before`: the version it started from), a tag or any commit. `try --done` removes it |
| `set-aside` | Land without the work of a finished parallel task, when `land` names it and you say it is not needed: `set-aside <task>` keeps its branch under `lbo-old/<id>/` |
| `rollback`, `park` | Undo a landed requirement locally (one revert commit, or `--reset` when nothing came after and it was not pushed; `--done` only records that you undid it yourself); set the active requirement aside and free the board, with its unfinished work committed on its branches |
| `loop run`, `loop halt`, `loop done`, `loop note` | Set the loop's status, with a note, or only the note. A `HALT` stays until it is settled, also when the work at hand closes: then `loop run` |
| `loop wait [time]` | Wait for the usage window; finds the reset time itself when none is given. A time is in seconds since 1970 and within the next 8 days. `--rate-limit`: a real limit came, so the window counts as full; when lbo still saw room, later estimates are raised, once per limit |
| `loop mode <auto or interactive>`, `loop runtime [name]` | How the board is worked, and by which runtime: a name under `runtimes` in `config.json`. It cannot change while work runs |
| `g`, `graph-int` | Read-only lookups in the local code graph; build the graph of the integration branch |
| `usage`, `statusline` | Record or read the 5-hour usage; the Claude Code status line that records it |

## Usage readings

The quota gate works best with a real figure. Codex records one in its
session log, and `lbo usage codex` reads it. Claude Code's status line provides one on Pro
and Max plans. On a Team plan or an API key there is none: read `/usage` yourself and run
`lbo usage <pct>` at the start and end of a requirement, or the gate runs on estimates and
`report` shows no quota figure.

A figure counts until the window resets. lbo adds what its ledger of estimates has gained since, in all projects, and the
estimates of work that ran when you gave it. Work whose session has ended does not count as running, and
work that began more than 5 hours ago is not carried into later windows. A refusal of `start` names what runs in other projects. A newer figure replaces it, and a real rate limit counts as 100%. If you know
when the window resets, add it in seconds since 1970: `lbo usage 85 1798700000`. Without it the figure ends with the window
lbo knows, at most 5 hours after you gave it; `usage` prints that time. `lbo dash` shows the percentage that `start` uses.

A figure that is not known is shown as `unknown`, never as 0.

Estimates start as rough guesses (1%, 4%, and 5% of a window per task for the fast, standard, and high tiers on
a $20 plan) and correct themselves from recorded actuals.

## Many requirements

For a project with many requirements, run `plan` once, then `next` for each one. Requirements
you finished before adopting the skill can be recorded as a baseline, so `report` shows the two
ways of working side by side.

## PARTIAL

Each line of a requirement's acceptance list names its proof: one of its checks, or you (`person`). `close` compares the lines with what
passed on the content that landed. When one has no proof, the requirement is `PARTIAL`, and `lbo status` lists what is missing. Its code is in your
branch and `rollback` works, but requirements that depend on it wait. It becomes `DONE` when

- you confirm the line: `lbo decide --by person <id of the line> "<question>" "APPROVE" "<why>"`. Your yes belongs to the text of the line, which the command repeats, or
- a new requirement that says `"completes": "<id>"` is finished.

This shows that a proof exists, not that it is a good one.

## Step by step or unattended

A session continues through related work. To stop after individual steps, ask for that explicitly.

- `lbo flow [task]` starts one ready task and prints its brief, or drives closing until it needs judgment.
  When it prints Dispatch, send the brief to the role and call `finish` after the work is reviewed.
- `lbo verify` runs the outstanding listed checks without a model. It stops on the first failure.
- `lbo batch` checks deferred work against a disposable copy of HEAD. A failed batch keeps
  its worktree and leaves the affected requirements incomplete.

### Choosing scope

Use **fast** for a clear, reversible change, **standard** for ordinary feature work and
**high risk** for privacy, production, destructive changes or uncertainty. Start with the
smallest behavioral check. Do not omit it because the graph reports no tests. Use fake data
or disposable copies for destructive operations. A user-facing release needs a full regression.
Mark expensive checks for deferral only when a fast check covers the change. Run the batch
before dependent work, when risk grows, and at the end of the run.

Use `lbo feature defer <check> "<why>"` before verification. Keep a focused check on
the change. A check that protects data, proves an acceptance line, or has failed on
this content runs before landing. Record what data could be lost in `data_risk` and
name the checks that exercise it on fake data in `data_checks`.

An acceptance entry has `text`, `proof` (an exact listed check or `person`), and
`control` (where it starts, or `none`). For personal confirmation use
`lbo decide --by person <id>-line-<number> "<question>" APPROVE "<why>"`.
A missing acceptance proof or deferred check keeps the requirement `PARTIAL`.
Batch clears the deferred checks it proves. Other criteria remain open.

To leave it running without you, see [Unattended runs](unattended.md).

## Where things are

- `~/.agent-orchestrator/projects/<repo>-<hash>/`, one folder per repository:

  | File or folder | Holds |
  |---|---|
  | `board.json` | The active requirement, its tasks and running steps, calibration |
  | `backlog.json` | Every requirement, its status, and the result of each finished one |
  | `map.json` | Objectives, user flows, features, rules, and links between requirements |
  | `reqs/`, `drafts/` | Requirement texts; drafts waiting for your confirmation |
  | `findings/`, `briefs/` | Role outputs (test proposals, reviews, diagnoses); agent briefs |
  | `logs/` | Check logs; `durations.json` (last passing time per command, which sets the time limit), `runs.jsonl` (every run with its command, result, commit and content, which `land` reads and the per-task limit counts), and a `<name>.log.run` record while a check runs |
  | `wt/` | Git worktrees where agents make changes |
  | `kept/` | Old worktrees with files or commits that are saved nowhere else, without what git ignores. lbo never deletes them; `lbo doctor` lists them with the command that does |
  | `spec.md`, `archive.jsonl` | Locked decisions when an Architect was used; finished tasks |
  | `decisions.jsonl`, `parked/` | The decision log; the board of each parked requirement (`<id>.board.json`; earlier ones are `<id>.board-<n>.json`) |

- `~/.agent-orchestrator/accounts/`: the quota ledger and last usage reading per runtime.
- Do not edit these files by hand: a command running at that moment can overwrite your change. The one exception is a [damaged file](troubleshooting.md). `config.json` is yours to edit.
  `.lock` and `.unfinished.json` next to it are lbo's own ([what they are for](how-it-works.md#how-state-is-written)).
- In your repo: the branch `lbo/<requirement>/integration` (plus `lbo/<requirement>/<task>`
  on the parallel path) and `graphify-out/` (locally ignored). Nothing else. If you ever find
  orchestrator state, a wrapper script or an ignore rule inside the repo, an agent worked around
  its sandbox; move it out and give the runtime write access to `~/.agent-orchestrator`.
- When a requirement finishes, the result is on `lbo/<requirement>/integration`. By default merging it is
  your decision. Merge it and run `lbo clean` before you start the next one, which begins from what is checked out. If you choose `ff` or `squash` landing for a project, the skill merges it
  locally into your checked-out branch, removes its worktrees and branches, and never pushes. What did not land is kept and named.
  an optional graph hook can refresh the graph.
