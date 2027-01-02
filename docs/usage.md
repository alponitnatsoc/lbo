# Daily use

[Back to the README](../README.md)

Ask for something in the agent, look at it in the terminal. Every command, with examples: [Commands](commands.md).

| A normal day | Where |
|---|---|
| `/lbo add <what you want>`: it becomes a requirement, and you say yes | In Claude Code; in Codex type `$lbo` |
| `/lbo next`: it is built, checked and landed. It asks when it needs you | The same |
| `lbo dash` or `lbo status`: how far it is | In your terminal, also while the agent works |
| `lbo decisions open`: what waits for your answer | In your terminal |
| `lbo review`: what an unattended run decided in your name, for you to keep or change | In your terminal |
| `/lbo resume`: go on in a new session | In the agent |

In a terminal the output is laid out to be read, as wide as your window. In a pipe or a file it is the plain text that agents
read: add `| cat` to see that. `LBO_VIEW=1` gives the layout in a pipe, and `NO_COLOR=1` leaves the colours out.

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

lbo also looks for this itself, whatever the draft says. A change that adds `DROP TABLE`, a migration and the like lands only
with a passing data check or your own yes: `lbo decide --by person <id>-risk "<question>" APPROVE "<why>"`. A change that
deploys, publishes or pushes needs that yes. So does a check that does it: add `--check "<exact command>"`. It reads known
commands and statements, so a script that hides them in another program is not found.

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
