# Daily use

[Back to the README](../README.md)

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

The same commands work from a terminal inside the repo as `lbo status`, `lbo stale`, `lbo watch`,
`lbo usage`, and so on. That is the way to check on a session while it is busy.

## Every helper command

The agent runs these for you; all of them also work by hand.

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

## Usage readings

The quota gate works best with a real figure. Codex records one in its
session log, and `lbo.sh usage codex` reads it. Claude Code's status line provides one on Pro
and Max plans. On a Team plan or an API key there is none: read `/usage` yourself and run
`lbo.sh usage <pct>` at the start and end of a requirement, or the gate runs on estimates and
`report` shows no quota figure.

Estimates start as rough guesses (1%, 4%, and 5% of a window per task for the fast, standard, and high tiers on
a $20 plan) and correct themselves from recorded actuals.

## Many requirements

For a project with many requirements, run `plan` once, then `next` for each one. Requirements
you finished before adopting the skill can be recorded as a baseline, so `report` shows the two
ways of working side by side.

## Step by step or unattended

In the desktop apps or an interactive terminal, the skill runs one batch of tasks per turn,
then prints a checklist (status, file-lock check, test result, quota used, what is next) and
waits for `next`, `auto`, or `stop`.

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
