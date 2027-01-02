# How lbo works

[Back to the README](../README.md)

Work goes through two stages, and the skill uses the least machinery each requirement needs.

**1. Intake.** You describe what you want; nothing is built yet.

```mermaid
flowchart LR
    Q["You: add ...<br/>in your own words"] --> RQ["Request saved<br/>under the next free id"]
    LO["Work an agent left out<br/>of a requirement"] --> RQ
    RQ --> AN["Analyst<br/>requirement draft"]
    AN --> MP["Check against the project map<br/>objectives, features, rules,<br/>other requirements"]
    MP -->|conflict or replacement| AR["Architect (bounded)<br/>options"]
    AR --> C{"You confirm<br/>(unattended: the Decider,<br/>only bugs and test findings<br/>without risk)"}
    MP --> C
    C -->|yes| B["Backlog<br/>at the end, or before<br/>the item you name"]
    PL["plan: backlog import<br/>an existing list, or the first goal<br/>of a project with no backlog or map"] --> B
    C -->|no| X["Draft kept,<br/>nothing saved"]
```

**2. Build and close.** `next` takes one requirement from the backlog. The closing steps are
named as the script names them.

```mermaid
flowchart TD
    B["Backlog: next<br/>marks one item ACTIVE<br/>and puts it on the board"] --> S["Orchestrator<br/>recover orphaned work,<br/>slice into tasks, quota gate"]
    B -.->|large item or open goal| AP["Architect preparation<br/>one bounded call"]
    AP -.-> S
    S -->|does not fit the window| P["Pause cleanly: loop wait<br/>resume after the reset"]
    P --> S
    S -->|"fits: start"| W["Worker, fresh context<br/>one task, its new test alone, then one check<br/>with its real exit code, stopped if it hangs,<br/>one commit"]
    W -->|"reply, nothing left running:<br/>file-lock check, test-change check,<br/>finish, agent closed"| S
    W -.->|"check fails and then passes<br/>unchanged, or hangs (exit 124)"| D
    S -->|"all tasks done: gate"| T["TESTS: Test Validator<br/>proposes test changes, you approve"]
    T --> V["VERIFY: local checks<br/>the listed checks, once;<br/>a slow one may wait if the risk allows"]
    V -->|fails| D["Diagnostician<br/>cause confirmed where it failed:<br/>product, test or both"]
    D -->|"caused here: fix task<br/>round 3 at high effort,<br/>round 4 after an Architect review,<br/>run twice only if it came and went"| W
    D -->|"already there, not blocking"| RQ["Saved as a request<br/>for add"]
    V -->|passes| R["REVIEW: security,<br/>performance, conformance"]
    R -->|accepted findings become tasks| W
    R --> DOC["DOCS"]
    DOC --> L["LAND: only when each check passed<br/>on exactly this content; manual, fast-forward<br/>or squash, never pushed;<br/>checkpoint tag lbo/id"]
    L --> CL["CLOSED: close archives the tasks,<br/>records the result, marks it DONE,<br/>or PARTIAL when a line has no proof;<br/>waiting requests listed"]
    CL -.->|"checks left for later"| FR["Batch: deferred checks;<br/>each pass clears its own gap"]
    FR -.->|"a fault"| RQ
    S -.->|"unattended: a choice the orchestrator<br/>cannot settle from the reply"| DC["Decider<br/>decides from the goals, logged;<br/>a hard limit or a question only<br/>you can answer parks the requirement"]
    DC -.-> S
    DC -.->|"parked: your answer,<br/>then backlog requeue"| B
    CL -.->|"unattended: next requirement"| B
```

<!-- docs-checked: 1453581680 -->

Not every box runs, and dotted lines are the exceptions. The Test Validator, Diagnostician, reviewers and Docs are optional roles:
the size and tags of the requirement decide which ones run, and you can switch any of them.
A small item normally needs one Worker and automated verification.

- **Proof at landing.** A requirement lands only when its tasks are done and their work is merged and committed, each required immediate check has passed
  on exactly the content that lands, only allowed files changed, each review that is on has passed, and you said yes to changed assertions. A change of behavior also needs a check that failed
  on the old code with the new tests, seen by lbo itself. Nobody approves their own work: a failed check needs your own yes. lbo records the content with every check run,
  so nothing runs twice: a check that passed is asked for again only when a file changed that is not under the project's `docs` paths.
  In an unattended loop the session's records do not count: `lbo-loop` runs the deciding checks again itself, in a sandbox, and lands
  ([What counts as proof](unattended.md#what-counts-as-proof)).
- **Tests by risk.** A small change can land on its own tests, and a slow suite runs once for several landings. The orchestrator weighs what could be
  lost or broken; it does not count lines. Checks left for later stay in `status` and `report` until they have passed. What deletes, overwrites or
  migrates data is tested on fake data before it lands, always, and no test runs on your real files.
- **Line by line.** Each acceptance line names its proof. A requirement with an unproven line closes as [`PARTIAL`](usage.md#partial), and what depends on it waits.
- **Serial path (the default).** Tasks run one after another, each by a fresh Worker, in one
  worktree on the requirement's integration branch.
- **Team path.** Added only when it pays: one bounded Architect call before the first task when
  the goal is open or the item is large; parallel Workers, each in its own worktree, when tasks
  write fully separate files; and a Merger only for exceptional integration work.

The closing steps run in a fixed order that the script keeps (`lbo gate`), so none is passed
by silently. Every check runs through `lbo exec`, which records the command's real exit
code and stops a check that goes quiet for 5 minutes or runs past twice its usual time, so a
hung test costs minutes instead of an hour. It runs the check in the worktree that has the change, not
in your checkout. Three rules protect the tests themselves: a check
that fails and then passes unchanged counts as a failure; an existing assertion or test is removed or changed only with your yes; and when
a diagnosis places the cause in the product, the product is fixed or the decision comes to
you, never just the test. The project's rules are in every Worker's and Diagnostician's brief,
and a fix may not remove or bypass a guard to make a check pass. Fix rounds escalate on their
own: the third runs at high effort, and the fourth and last needs a bounded Architect review
of the diagnosis and the fix plan first.

Circuit breakers stop a loop that is not getting anywhere: a task blocked again after a new Worker,
four fix rounds, a task over twice its estimate, two iterations with no change, or a task running
with no commit, file change or running check (stale). A command the runtime refuses is never tried in another form:
when a task needs it, lbo asks you, and an unattended run parks the requirement. A refused write to git or to
lbo's own state stops the loop, because nothing can go on without it. One requirement is active per project at a time.

## Roles

Use a Worker for implementation. The controller handles routine checks and local landing. Specialist roles depend on risk, tags and explicit settings.

| Role | Tier | Runs | Does | Never |
|---|---|---|---|---|
| Orchestrator | Standard | Always | Board, quota gate, dispatch | Overrides failed checks |
| Worker | Standard | Always | One task inside its allowed files; its new test alone, then its check once | Other files, full test suite, more than six check runs, refactors, weakening a test or a guard |
| Verifier | Fast | On request | Runs the validations with their real exit codes and durations, saves logs; a hung check is stopped | Edits or fixes anything; re-running a timeout |
| Analyst | Standard, high effort | Ambiguous or risky requests | Turns a plain-language request into a requirement; checks it against the project map | Code; changing an existing requirement on its own |
| Test Validator | Standard | Large items or explicit override | Proposes which tests to add, keep, rewrite or remove; lists tests over 60 s | Running or editing tests; removing without your yes |
| Diagnostician | Standard, high effort | Unexplained or intermittent failures | Root cause of one failure, confirmed where it failed | Fixing; weakening tests; a test-only fix for a product cause |
| Security reviewer | Standard, high effort | Items tagged security | Findings on one requirement's diff | Edits; other concerns |
| Performance reviewer | Standard, high effort | Items tagged performance | Findings on one requirement's diff | Edits; other concerns |
| Docs | Fast | Off until enabled | Changelog and user notes | Code or test changes |
| Architect | High | Large items, conflicts, open goals, a last fix round | Bounded preparation, conflict rulings, conformance verdict, review of a last-round fix | Code, tests, debugging |
| Merger | Standard | Parallel path only | Integrates task branches | Guessed conflict fixes, pushes |
| Decider | Standard, high effort | Unattended runs only | Answers what you would be asked, from the project's goals; every decision is logged as taken in your name | Accepting an idea or work with a risk, weakening a guard or a test to pass, deleting data, pushing, changing the skill, replacing your requirements |

`lbo roles <item>` shows exactly which roles will run for a requirement and why. Switch any
role per item (`lbo backlog set`), per project (`lbo backlog project`), or globally
(`config.json`); see [`references/roles.md`](../references/roles.md).

## Adding a requirement

You describe what you want in your own words:

```
/lbo add I want to be able to undo the last import
```

The Analyst turns it into a technical requirement and checks it against the project map: the
product goal, its features, the rules that must always hold (security, privacy, performance and
so on), and every requirement already built or pending. You get back, in plain language, what
will be built, how you will know it works, what was assumed, at most three questions, where there is a risk what could be lost and how it is tested first, and what
it affects: requirements that need re-checking, pending ones that need rewording, and anything
it would replace. Nothing is saved until you confirm, and nothing existing is replaced or
removed without a separate, explicit yes. Replaced items stay in the history, marked.

Say where it goes ("before R07") and it is inserted there, with R07 made to wait for it;
otherwise it goes at the end. Work that an agent decides to leave out of a requirement (an open
risk, a defect that was already there) is saved as a request too, and `status` lists the
requests still waiting, so nothing depends on someone remembering a chat message.

## Sizes

| Size | For | What runs |
|---|---|---|
| S | Day-to-day changes | One Worker and automated checks |
| M | A normal requirement | Serial tasks, automated checks, tagged reviewers |
| L | Cross-cutting or risky work | An Architect preparation call first, then the M steps plus a conformance review |

Model names are defaults in `templates/config.json` and can be changed in one place.

Testing is deliberately light until the end: a Worker runs only the test for its own change,
alone, and its task's check once, with at most six check runs per task. Checks run once; only a
fix for a failure that comes and goes is checked twice in a row. The listed checks and the
architecture review run once per feature, on the integrated branch, before anything reaches your
default branch; a slow suite may wait and run once for several features when the risk allows it. Nobody reads a log while its check runs: `lbo watch` reports progress in one line.

## What each part is for

| Problem | What the skill does about it |
|---|---|
| One big planning or review call burns the 5-hour window | The top-tier model is used only for bounded Architect calls (open goals, large items, conflicts, conformance review) of about 5% each, with a limit per window |
| Context fills up and the agent compacts and re-reads the codebase | Agents never compact. They hand off a short note and a fresh agent takes the next step |
| Agents re-open settled design decisions | Decisions are numbered and locked in a spec; only a failing command can re-open one |
| Subagents inherit an expensive model for routine work | Eleven single-purpose roles, each pinned to a model tier, effort level, and turn limit, and switched on only when a requirement needs them |
| A request quietly breaks or replaces something the product already does | Every request is checked against a map of objectives, features, rules and other requirements, and you confirm before it enters the backlog |
| You cannot leave it running, because every decision waits for you | `lbo-loop --unattended`: a Decider answers from the project's goals within hard limits, parks what needs you, and leaves a checkpoint per requirement you can roll back |
| Two sessions pick up the same task, or an agent hangs | Each task is marked running before its agent starts; a second agent on the same task or files is refused, and a task with no activity is flagged as stale |
| A test run hangs or crawls and the session waits an hour on it | Every check has a kill switch: stopped after 5 minutes with no output or past twice its usual time. A running check is never mistaken for a stuck agent, and `lbo watch` shows its progress without reading logs |
| Tasks die mid-way when the window runs out | Every task is estimated first and does not start unless it fits the remaining window |
| One subscription is used up while the other one is idle | `lbo-loop claude codex`: when one has no room, the other goes on from the board; when both are used up, it waits for the first reset |
| Parallel agents edit the same files | Each task has Allowed Write Paths, its own git worktree, and a scripted check that rejects out-of-bounds changes |
| Unproven work reaches your branch | `land` refuses until the tasks are done and merged, no file is left uncommitted, each check has passed on exactly that content, and only allowed files changed |
| Work stalls at the window reset | A loop script waits for the reset and goes on |
| Status files clutter the repo and the context | All state lives in `~/.agent-orchestrator/`, and only unfinished tasks are ever loaded |

## Architecture

```mermaid
flowchart LR
    CC["Claude Code or Codex<br/>/lbo"] --> O["Orchestrator<br/>SKILL.md, standard tier"]
    LP["lbo-loop<br/>scripts/loop.sh<br/>one session per requirement or boundary,<br/>on Claude Code or Codex"] --> O
    O -->|"lbo: next, tasks, start,<br/>finish, gate, close, decide"| CO["lbo-core (Rust)<br/>checks the change,<br/>one writer at a time"]
    LP -->|"lbo loop: waits, halts"| CO
    CO --> ST[("~/.agent-orchestrator<br/>board, backlog, map,<br/>decisions, quota ledger,<br/>logs, briefs")]
    O -->|"one-line brief"| AG["Role agents, fresh context<br/>Worker, Verifier, Analyst,<br/>Decider and the rest"]
    AG -->|"lbo exec: checks<br/>with a kill switch"| ST
    AG -->|"commits"| WT["External worktrees<br/>branch lbo/id/integration"]
    WT -->|"lbo land: squash or ff,<br/>checkpoint tag lbo/id"| R["Your repository<br/>checked-out branch"]
    G["graphify<br/>local code graph,<br/>no model calls"] -.->|"lbo g lookups"| AG
    U["You, in a terminal<br/>lbo dash, decisions,<br/>report, help"] -.->|"reads"| ST
```

- **Nothing lives in your repository** except the requirement's branch and the locally ignored
  graph. Boards, logs, briefs and decisions are in `~/.agent-orchestrator/`, one folder per
  repository, shared by every session and both runtimes.
- **The orchestrator coordinates judgment and delegates routine transitions to the controller.** Each role agent gets a brief of a
  few dozen lines, does one step, writes its result to the state folder, and stops.
- **`lbo` is the only way state changes:** the board, the backlog, the map, the quota ledger,
  checkpoints and decisions all go through it, so a fresh session can resume from disk. No agent edits a state file.

## How state is written

The `lbo` script only starts the Rust program, [`lbo-core`](setup.md#the-rust-program), which finds the project, does the work with
git and the agents, and makes every change to the state files by the rules it holds for them.

```mermaid
flowchart LR
    C["A command that<br/>changes the state"] --> L{"Lock free?"}
    L -->|"no: wait,<br/>a minute at most"| L
    L -->|"held by a command<br/>that was killed: clear it"| J
    L -->|yes| J{"Change left<br/>half made?"}
    J -->|"yes: finish it first"| R["Read the files<br/>and check the change"]
    J -->|no| R
    R -->|refused| N["Say why,<br/>change nothing"]
    R -->|"one file"| F["Replace the file whole"]
    R -->|"several files"| W["Write the new files next to<br/>the old ones, then a journal"] --> F2["Replace each file,<br/>remove the journal"]
```

- **One lock.** One command at a time changes the state, in all projects together, because they share the quota ledger. The
  lock is `~/.agent-orchestrator/.lock` and names the process that holds it. Others wait up to a minute, then stop with
  nothing changed and exit code 75; a waiting `lbo-loop` tries again instead. `start` ends with 75 too when the quota or
  `max_parallel` has no room now: nothing is wrong, and it can succeed later. The lock of a killed command is cleared by the next
  one. A process counts as ended only when the system says so: what a sandbox does not let lbo ask about counts as running. Commands that only read do not wait, except for
  a change of several files that is being saved.
- **Whole files.** A file is written under another name and then moved into place, so a kill never leaves half a file.
- **Several files together.** `start` changes the board and the quota ledger; `accept` the backlog and the map; `close` the archive,
  the backlog and the board. The new files are first written next to the old ones, then a journal, `~/.agent-orchestrator/.unfinished.json`. When
  the command is killed after that, the next command finishes the change before it reads anything. Killed before that, nothing has
  changed. A write that fails (a full disk, a folder that refuses it) changes nothing: files already replaced are put back.
- **Checked content.** A value of the wrong type stops the command, with the file and the field in the message. Fields that lbo
  does not know are kept.
- **Not covered:** `exec` keeps its own records of check runs in `logs/`, without this lock. `land`, `park`, `rollback`, `next` and `close` hold
  the lock while they look at git or change it, but the journal covers only the state files: killed between the two, git has
  changed and the state has not. For `land` and `rollback`, `status` or `doctor` says so, and the same command run again finishes it.
