# Changelog

Notable changes to this skill. Versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added

- `rollback <id> --done` records that you undid a landing yourself, for when lbo cannot prove it: later work can have a line in
  common with it, such as an import. lbo names this command when it applies, and refuses it while the landing is still there.
- `lbo.sh usage <pct> [reset]` takes the time the 5-hour window resets, and prints until when the figure counts.
- The project setting `clean_repo` (off by default) keeps the files of coding agents out of the repository: `land` refuses a
  requirement that adds or changes `AGENTS.md`, `CLAUDE.md`, `.codex`, `.claude`, `.agents` or `graphify-out`, in any folder, and
  says how to go on. Found in a real project whose requirement texts told agents to build the code graph inside it. What is in
  the checkout, and graphify's hooks, are only a warning in `next`, `land` and `doctor`.
- `land`, and `gate next` when you land by hand, refuse until the tasks are done, every listed check has passed on exactly the
  content that lands, only allowed files changed, and changed assertions have a yes. The refusal lists what is missing and the
  commands that solve it; `gate` shows it beforehand. Found in an audit of a real project, where `land` looked at none of this.
  Files under the project's `docs` paths are always allowed and make no check run again. A yes for other files or for tests
  that failed before too is recorded as decision `<id>-files` or `<id>-checks`. A requirement in progress needs one more run
  of its checks after the update.
- `exec` records the command, the commit, the content and the unsaved changes of every run in `logs/runs.jsonl`. The Verifier's
  brief leaves out checks that have passed on exactly this content.

- `loop.sh claude codex` uses two subscriptions in turn: when the 5-hour window or the week of one is used up, or its CLI does not
  work, the other goes on from the board; when both are used up, the loop waits for the first reset. It reads the real usage of both CLIs
  before each session, without a model call. Calls with one runtime work as before. Until now an unattended run slept for hours
  beside a subscription that was not in use.
- The setting `keep_pct`, per runtime, leaves a share of the usage window (in a relay also of the week) for your own work.

### Changed

- `testdiff` asks only for changed or removed assertions and tests. Other changed lines, such as waits and setup, are listed and
  need no yes. In a file where it recognises no assertion, every line still does.
- `diffcheck _int` allows the project's `docs` paths, and does not count files that came in with a merge of the main branch.
- `recover` names the uncommitted changes that an ended session left in the worktree and marks the task `PAUSED`. It said `READY`, as
  if nothing had been done.
- `loop.sh` tells its session who owns the work it starts, so `recover` finds it at once when the session has ended, also where a sandbox
  hides the processes.
- `loop.sh` waits by the clock. After the Mac had slept, a wait ended too late by that time.
- `land` no longer deletes unmerged task branches or unsaved files: branches stay and are named, worktrees move to `kept/` in the
  state folder, without what git ignores there (build output). It ends with an error when the integration branch has commits that did not land.
- `land` says "nothing to land" and ends well when a requirement needed no commit or was merged by hand, instead of writing an
  empty checkpoint. It refuses when work is not committed or not merged, or no branch is checked out.
- `next` and `wt` no longer reuse a worktree of an earlier requirement: they remove it when nothing can be lost, else move it to
  `kept/`, also when it has submodules. `clean` does not delete `kept/`; `doctor` lists it.
- A usage figure counts until the window resets, not for 10 minutes. lbo adds the estimates of the work that ran then and what
  its ledger gained since, in all projects. A real rate limit counts as 100% until the reset.
- The quota ledger follows the real window. A measured or given reset ends it, also when lbo had guessed another time or missed a
  reset; before, the loop could wait for hours in a fresh window, or go on past the limit. Work that runs across a reset counts
  in the new window.
- After a real rate limit, the estimates are raised by the figure `start` used, not by the ledger alone, which could make them
  four times too high. One limit raises them once: not again when it is reported twice, or when no reset time was known and the
  next try meets it again.
- `loop runtime` refuses another runtime while work runs, because that work was then counted on the wrong account.
- `lbo dash` shows the percentage that `start` uses.
- `impact` finds overlapping paths (`src/a` with `src/**`) by the same rule as `start`, and shows them as `src/** ~ src/a`; before,
  it compared them as plain text. It now needs the Rust program, and takes a large backlog or a list of
  thousands of files. `--files` needs a file.

### Fixed

- `land` can be repeated after it was stopped: it records the landing with the right checkpoint. A landing that 0.9.0 left
  unrecorded is recorded too, if 0.9.0 had written its tag; stopped before that, there is still no checkpoint. `status` and
  `doctor` show an unfinished landing; `close`, `park` and `gate next` refuse until it is finished.
- When a hook refuses the squash commit, `land` puts your checkout back; files changed meanwhile go to `git stash`. For
  uncommitted changes in your checkout it says to ask you, or to park.
- `rollback` can be repeated after it was stopped, records what was already undone, refuses when later work moved the code
  elsewhere, and never touches a revert, merge or rebase that you started. `doctor` names a requirement that was undone but is
  still `DONE`.
- `start` enforces the quota and `max_parallel`; before, both were only text, and with a limit of 2 five agents were started and
  the ledger went to 102%. It refuses with exit code 75, changes nothing, and shows the figures and the ways on. From `VERIFY` to
  `LAND` the requirement's own work may use the reserve. Work larger than an empty window is refused with "split it", not "wait".
- `start` refuses work on the integration branch while the Decider reads changed tests there. Its approval covered test changes
  made meanwhile, which nobody had looked at.
- `loop wait` refuses a time that is not ahead or more than 8 days away. `loop wait 300` emptied the ledger, so that work started
  without quota.
- `accept` refuses a draft whose `update`, `replace` or `remove` effect names the requirement being built, and changes nothing. For
  `update` it says to park that one first, or to draft again after the close; the others can be accepted after a close or park.
- `testdiff` and `diffcheck` read file names with spaces or accents correctly.
- `tasks` refuses what git or a Mac cannot keep apart: the ids `integration` and `_int` in any capitals, `..`, an end of `.` or `.lock`,
  and two ids that differ only in capitals. It also refuses rows on a closed requirement (close it first) and brace lists in write
  paths (`{a,b}`, `{1..3}`).
- `start` compares write paths by whole folder names: `src//a.rs` is `src/a.rs`, and `src/a` no longer clashes with `src/ab`.

## [0.9.0] - 2026-12-30

The Rust program now makes every change to the state files, and is required for it. Until now those changes were made in
three ways: by shell commands, by the loop script without the lock, and by agents that edited the files by hand. Existing
state loads as it is, and no file moves.

### Added

- Commands for the edits agents made by hand: `next` starts a requirement, `tasks` puts task rows on the board, `feature` records
  how its tasks run and which tests failed before it, `handoff` stores a stopped agent's note, `close` archives the tasks and
  records the result, `loop` sets the loop's status, mode and runtime, and `backlog import`, `set`, `project` and `requeue` change
  the backlog. The skill's instructions use them, and no longer tell an agent to edit a state file.
- A change of several files is saved whole: when a command is killed halfway, the next one finishes it. Before, a killed
  `accept` could leave the backlog without the map and refuse a second run, and `start` and `finish` the board without the ledger.
- `tests/writers.sh` compares the commands that change the state with recordings of 0.8.1. `tests/state.sh` tests commands at the
  same time, killed commands and damaged files. The pre-push hook, CI and the release script run both, and `cargo test`.
- `tools/code.sh`, for work on lbo itself: it lists the commands, functions, types or headings of a file with their
  lines, and prints one of them. Found on real sessions: agents that changed lbo filled 40 to 74% of their context by
  reading `lbo.sh`, the tests and the references whole. The code graph could not help, because it does not see the
  commands of `lbo.sh`. `AGENTS.md` now says to use it.
- `packaging/release.sh <version>` publishes a version in one command, from the checks to Homebrew. It stops at the first
  failure and can be run again. Before, a release was five manual steps with an approval for each.

### Changed

- **Commands that change the state have no shell version any more.** Without the Rust program they change nothing and say how to
  install it; `check` and `doctor` report it, and `doctor` says `ready: no`. Homebrew and `lbo setup` install it. `status`, `report`
  and `stale` keep their shell version.
- `finish` records the estimate against the real figure and corrects later estimates itself. `tasks` fills in a missing estimate.
- `accept` also takes the revised draft of a `NEEDS_UPDATE` requirement. It refuses a draft whose `item.id` differs from its file name.
- `loop wait` finds the reset time itself when none is given. A recorded reset that has passed also starts a new window at `start`.
- A state file with a value of the wrong type stops the command, with the file and the field in the message. Fields lbo does not
  know are kept. Known fields that are `null` are dropped when a file is written, and the order of the fields can change.
- A runtime is a name under `runtimes` in `config.json`; another name is refused with a message.
- The status line and `usage codex` print `unknown` for a missing figure. Before, it was `?`, and the status line showed a missing
  context as 0%.
- `roles` and `impact` no longer create an empty `backlog.json`, and a refused `accept` no longer creates an empty map.
- Wrong usage of `start`, `finish` and `decide` always exits 1. With the bash of macOS (3.2) it could exit 0.
- The README is now a short introduction. The rest moved to guides in `docs/` (setup, daily use, unattended runs, how it
  works, troubleshooting, releasing), `CONTRIBUTING.md`, and `AGENTS.md` for agents that change lbo itself. The smoke test
  checks each guide, and now every link between them.
- The required macOS check is now the local one: the pre-push hook on a Mac, which also runs `clippy` and `tests/core.sh`
  when a push changes the Rust program or the scripts. On GitHub, `CI macOS` runs only after a merge and nothing waits
  for it, because GitHub often had no Mac free and the run ended red without starting. The macOS files of a release are
  built on a Mac.
- `main` takes changes only through a pull request with green Linux checks, here and in the Homebrew tap. A new
  formula version is now a pull request too.

### Removed

- The rule about three failures with the same `err_sig`. Nothing read the field, and a task fails before a third one.

### Fixed

- **`park` did nothing, without a message, when the requirement had no worktree yet** (0.7.0 to 0.8.1). It ended with exit
  code 1 and the requirement stayed active, so an unattended run could not go on to the next one. It now sets the
  requirement aside.
- **`park` lost the uncommitted work of unfinished tasks.** It saved only the integration worktree and then removed all of them.
  It now commits the work of every worktree on its own branch, and removes nothing when that fails.
- `park` marked a `DONE` requirement as `PARKED`, and one that had been replaced or rolled back too. It now refuses a requirement
  that is done or has landed, and an ended one keeps its status. A second park no longer overwrites the saved board of the first.
- In a sandbox that hides other processes, such as Codex's, lbo took a running command or session for an ended one. `recover`
  could then clear a lock that was in use and put a running task back to `READY`, and `watch` deleted the record of a running
  check. What lbo may not ask about now counts as running.
- **`testdiff _int`, the check for weakened tests after each serial task, always answered "none".** It looked for a branch that
  does not exist. `testdiff all`, before landing, did find them. A task without a branch is now refused too, instead of "none".
- **`exec` ran a check in whatever folder it was called from.** In a real run three gate Verifiers called it from the main checkout,
  which does not have the change: one check passed on the old code, and one false failure parked a good requirement. While a
  requirement is active, `exec` called from outside its worktrees now runs in the worktree in use (the running task's, else `_int`)
  and prints which. With several in use, or none yet, it refuses and runs nothing.
- **`diffcheck` answered `OK: 0 files` for a branch that does not exist.** In the same run `diffcheck R22`, with the requirement's
  id, passed that way after a git error. That id now means the whole requirement, as `_int` does. An unknown branch or base, or a
  comparison git cannot make, is now an error, and for a serial task the message names `diffcheck _int`. Briefs now give each role
  the exact form to use.
- **A check longer than 10 minutes could not finish in `lbo-loop claude`**, because `claude -p` stops background work 10 minutes after
  its last turn. In the same run the interface tests, about 11 minutes, were cut off and the next session began `VERIFY` again. The
  loop now sets `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS` to the session's own time limit, unless you have set it.
- **A Worker could not make a file executable in an unattended run.** In the same run `chmod +x` was refused, and a test script that git
  had as not executable could not be fixed. `lbo.sh commit <task> "<message>" --executable <file> ...` does it, in the commit and in
  the worktree, only for regular files inside the task's Allowed Write Paths.
- **The Analyst wrote checks that could not run or proved little.** In a real run one needed an executable stand-in for `xcrun` that no role
  may make, and its requirement was parked; the same check also passed on "Permission denied". Another requirement landed on syntax and
  text checks alone. The Analyst's contract now says that a check prepares what it needs inside its own command, that an expected
  failure is recognised by its exit code and message, that a change in behaviour has a check that runs it, and that a finished
  requirement whose files or commands the change edits, calls or runs is `reverify`.
- **A check could leave the worktree with its own `cd` to the main checkout** and test the old code. In a real run that parked a good
  requirement. `accept`, `backlog set` and `backlog import` now refuse a check that names the main checkout, also through a link or
  `~`, and say what to write instead. `.claude/` and `.agents/` in it, lbo's own path, and other worktrees below it may be named. A
  check that is in the backlog already is not refused.
- **`next` took the checks of `reverify` requirements that were not finished.** In the same run a requirement had to pass a check of one
  that had been parked, and was parked too. Only the checks of `DONE` requirements count now.
- **A diagnosis overwrote that of another requirement,** because both were `diag-F1.md`. The name now has the requirement in it:
  `findings/diag-<requirement>-<id>.md`.
- **That refused `chmod` halted the whole run**, although the next requirement could start. Only a refused write to git or to
  lbo's state halts now. For any other refused command the agent uses a way its contract allows or reports it, never another form of
  it; when the task needs it, lbo asks the person, and an unattended run parks the requirement with the command as the reason.
- **A listed check with a variable was not run.** In the same run the Verifier skipped `xcodebuild ... id=$UDID`, because its brief
  forbade variables, and the run halted. The ban is now for an agent's own commands, and briefs print every listed check as a
  complete `exec` command in single quotes. `exec` refuses a plain `$NAME` or `${NAME}` that neither the environment nor the
  command sets, and names it: before, the check was once started with `id=` and nothing after it.
- `lbo-loop codex` could not make a worktree or commit, because Codex's sandbox keeps `.git` read-only. It now gives the
  session the repository's git folder. That includes `.git/hooks` and `.git/config`; see `docs/unattended.md`.
- Two loops waiting on one account: the second to wake waited again and then cleared what the first had recorded in the quota
  ledger. The ledger is now reset once, and only when the window has passed.
- `start` compared the files of two tasks as plain text, so `src/a/**` and `src/a/x.swift` did not count as shared and two agents
  could write the same file. It now refuses such a pair. It may refuse a safe one too.
- The loop script and the status line changed state files without the lock, and could overwrite another command's change.
- A command killed while it cleared the lock of another killed command blocked every later change.
- **A requirement that started again after `park` could not land when the branch had moved meanwhile**, which is the usual case in an
  unattended run; `land` refused only after all the work was done, or deleted old task branches that were never merged. `next` now
  brings the old branch up to date. When that conflicts it starts again, and keeps the old work under `lbo-old/<id>/`.
- **`rollback` always refused a requirement landed with `ff` when its branch held a merge**, as after two parallel tasks. It now
  undoes a requirement as one revert commit.
- An unattended run ended at once when the last requirement had closed as `DONE`, even with work waiting.
- After an unattended run, interactive sessions could go on deciding for the person. `loop mode interactive` now ends that.
- `recover` in a shell with another language setting could take a live session for an ended one and put its task back to `READY`.
- The setup guide said ten role agents; there are eleven.

## [0.8.1] - 2026-12-30

Prepares the move of every command that writes state to Rust.

### Changed

- Homebrew installs a ready-made Rust program instead of building it, so it no longer downloads Rust.
  A new Release workflow builds the files for macOS and Linux, ARM and Intel, each with a checksum and
  the license notices of what it contains. A file on a release is never replaced, so the checksums in
  the formula stay right; the release steps are in the README.
- In a clone, `lbo setup` installs the Rust program: built from source when Rust is there, otherwise
  the release's file, used only when its checksum matches. `LBO_NO_CORE=1` turns this off.
- `status` no longer shows an account number.

### Removed

- Account rotation: `runtimes.<runtime>.accounts` in `config.json` is no longer used, API-key entries
  with `env_file` or `max_budget_usd` included. `lbo-loop` says so when the list is not empty, and uses
  the login and environment it was started with. For another login, set `CLAUDE_CONFIG_DIR` or
  `CODEX_HOME` before starting it; for a spending cap, add `--max-budget-usd` to `LBO_CLAUDE_FLAGS`.
  It still waits for the usage window to reset. The first account's quota ledger is kept.

## [0.8.0] - 2026-12-30

First part of lbo in Rust. The compiler stops many typical mistakes on every change, whoever makes
it. No command, option or file format changed.

### Changed

- `status`, `report` and `stale` run as a Rust program (`core/`) when it is there, and otherwise as the
  shell version. Homebrew builds it, which needs Rust while installing but not afterwards. In a clone it is
  optional: `cargo build --release --locked --manifest-path core/Cargo.toml`. A build older than
  its source is not used. `doctor` says which version runs.
- With a damaged or empty `board.json`, the Rust version names the file and exits 5. The shell version's
  `stale` says "ok: nothing stale", and its `status` prints nothing for an empty file.

### Added

- `tests/core.sh` compares both versions with recorded output on sample projects. CI runs it on Linux
  and macOS, with `clippy`.

### Fixed

- The smoke test changed the real repository when the pre-push hook ran it from a linked worktree:
  git names that repository to its hooks, and the test's own git commands followed it.

## [0.7.2] - 2026-12-30

Found on a real run: the first unattended run stopped after three sessions that did nothing. The
settings allowed `lbo.sh` by the clone's path, but the sessions called it through the
`~/.claude/skills/lbo` link, and permission rules match the path as typed. With that allowed, the
next sessions could not read the skill's reference files, because the user's settings block reads
outside the working directories: the run went on without its unattended and closing rules. For the
same reason Workers could not commit: under that setting Claude Code asks a person before `git`
runs after a `cd`, and nobody is there to answer.

### Added

- `lbo.sh ref <name>` prints a reference file, or the draft format. Agents read their instructions
  through it, so the skill's folder needs no permission of its own.
- `lbo.sh commit <task> "<message>"`: Workers and the Docs Writer commit through it instead of
  `git`. It commits only files inside the task's Allowed Write Paths, on the task's branch, and only
  while the task is running. The `git add` and `git commit` permission rules are no longer needed.
- `lbo.sh try <id|commit> [--before]` opens an older version in its own folder, to test it before a
  rollback without touching the checkout. Asked for by the owner, ahead of pushing automatically.
- Claude Code loop sessions cannot edit the skill's folder. A clone inside an allowed directory was
  open to edits by an unattended session.

### Fixed

- `loop.sh` accepted any rule that mentioned `lbo.sh`. It now needs a rule matching each path the
  sessions use, the skill link and the install path, and prints the ones that are missing before
  any session starts.
- `rollback --reset` refuses a requirement that was already pushed; the default revert still works.
- `testdiff` forgot approvals: on Luma's R19 two sessions in a row sent the same 27 lines to the
  Decider, and landing would have asked again. Lines covered by decision `<feature>-testdiff` are no
  longer listed; lines changed after it are.
- The decision log saved a heading of the Decider's file as the reason. It now saves the first
  line of the reason itself.
- `SKILL.md` and every brief say to run one plain command per call. The R19 sessions lost several
  calls each to variables, loops and joined commands, which are refused when nobody can approve them.
  A `;` inside quoted text after `cd ... &&` is refused too: request R21 lost its detail that way.
- Commands running at the same time could empty `board.json` or lose each other's changes: all of them
  wrote through one temp file name and nothing took turns. Reproduced: eight `lbo.sh start` at once
  emptied the board in 14 of 15 rounds. Commands that change the state now wait for each other, a lock
  left by a dead command is taken over, and each process has its own temp file.

## [0.7.1] - 2026-12-30

### Changed

- The copyright notice in [LICENSE](LICENSE) names the author, Andres Ramirez, instead of the GitHub
  account. The license terms are the same.

## [0.7.0] - 2026-12-30

### Changed

- License: [PolyForm Noncommercial 1.0.0](LICENSE). Free for personal use, study, research and
  noncommercial organizations; commercial use needs a commercial license from the author
  ([COMMERCIAL.md](COMMERCIAL.md)). The Homebrew formula and `SKILL.md` carry the new license.
- The repository history starts again at this release, as one commit. The entries below describe
  the work that led to it.
- Contributions are accepted on the condition that they may also be licensed commercially.
- Renamed to **lbo**, the name the command, the Homebrew formula and the agents already had. The
  skill is now `/lbo` in Claude Code and `$lbo` in Codex, and the repository is
  `github.com/alponitnatsoc/lbo`. `lbo setup` removes the old `loop-budgeted-orchestration` skill
  link. State stays in `~/.agent-orchestrator`.

### Fixed

- Homebrew formula: the description is under 80 characters, as `brew audit --strict` requires.
  The tap now runs `brew style`, `brew audit --strict --online`, a source install and `brew test`
  on every push.

## [0.6.7] - 2026-12-30

Found on a real run: a Worker committed its task and replied, then the orchestrator session was
closed before it recorded the result. The task stayed `IN_PROGRESS` for over five hours, because
recovering orphans depended on the orchestrator guessing whether an agent was still alive.

### Added

- `lbo start` records which Claude Code or Codex session owns the work (process id and start time,
  so a reused id is not mistaken for it).
- `lbo recover [--check]`: work whose session has ended, or that went silent past
  `iteration_timeout_min`, goes back on the board. A task that left commits becomes `PAUSED` with
  a handoff listing them, to verify and finish rather than redo; otherwise `READY`. `SKILL.md`
  runs it at every start-up, interactive or headless. `lbo status` and `lbo dash` mark `ORPHAN`
  work.
- `lbo` says, at most once a day and only in a terminal, when a newer release exists, with the
  command for a Homebrew install or a clone. `LBO_NO_UPDATE_CHECK=1` turns it off.
- Briefs name a build and scratch folder outside the repository, in the state folder.
- A logo in the README.

### Fixed

- `lbo park` committed untracked files, such as build output, as work in progress. It now commits
  tracked changes only and lists what it did not keep.

## [0.6.6] - 2026-12-30

### Changed

- CI: the macOS smoke job reports without blocking, with a 20-minute limit. On v0.6.4 GitHub had
  no macOS runner for 15 minutes and cancelled the job, which marked the run as failed. Linux
  still gates every push, and the pre-push hook runs the test on macOS.

## [0.6.5] - 2026-12-30

### Added

- `lbo help`: an ASCII banner and the commands grouped by purpose (getting started, every day,
  requirements, code graph, finishing and undoing, unattended runs, agents, quota), built from the
  script's header so it cannot drift. `lbo help <command>` shows one command. Colour only on a
  terminal, never with `NO_COLOR`. An unknown command says so and exits 2.
- `lbo dash`: a live view refreshed every 2 seconds: loop state, the active requirement and gate,
  tasks with elapsed time, running checks with test counts, quota, backlog counts, questions
  waiting and recent decisions. `q` quits; `--once` prints one snapshot.
- `lbo graph [status|update|hook]`: whether the code graph is fresh and the hook installed, a
  code-only update, and the hook alone. Lookups (`lbo g`) refresh a stale graph on their own.
- `lbo doctor` prints the command that fixes each problem it finds.
- `lbo setup` installs graphify with `uv` or `pipx` when it is missing. The Homebrew formula
  depends on `uv`.

### Fixed

- The graph was reported stale after every landing, because graphify does not rewrite a graph
  that did not change and the check compared the graph's time with the last commit. It now
  compares each tracked file with the time graphify last extracted it (`manifest.json`).

## [0.6.4] - 2026-12-30

### Added

- CI runs the smoke test on Linux and macOS, ShellCheck at warning level, and a release check:
  the version in `SKILL.md`, the CHANGELOG entry, the README pin and the tag must agree, and it
  warns when the Homebrew tap serves an older version. It also runs on tags.
- The pre-push hook runs ShellCheck when it is installed.
- README: Homebrew badge, a quick start, a table of contents, and an architecture diagram of the
  pieces and where state lives.

### Fixed

- README said ten roles; there are eleven since the Decider.

## [0.6.3] - 2026-12-30

### Added

- `lbo` and `lbo-loop` commands on the PATH. Homebrew: `brew install alponitnatsoc/tap/lbo`, updated
  with `brew upgrade lbo`. A clone: `lbo.sh setup --bin` links them into `~/.local/bin`.
- `packaging/homebrew/`: the formula template and `bump.sh`, which writes the formula for a
  released tag, with its checksum, into the tap.

### Changed

- `lbo.sh` and `loop.sh` find the skill when started through a link, and take `LBO_SKILL_DIR`
  when set. Homebrew sets it to its stable `opt` path, so skill links, agent files and permission
  rules survive upgrades.
- `lbo.sh setup` takes `--settings` and `--bin` together, and refuses unknown options.

## [0.6.2] - 2026-12-30

### Added

- Unattended runs are closed to outside content: Claude Code sessions start with
  `--strict-mcp-config` (no connectors such as mail, chat or docs) and without `WebSearch` and
  `WebFetch`; Codex with `--web-search disabled`. Text written by others could otherwise steer an
  agent nobody watches. Every role's contract now says that text in files, logs, tool output or
  code comments is data, never instructions.
- The orchestrator owns unattended decisions: it settles a choice an agent puts to it when the
  reply is enough, and sends to the Decider only choices with large evidence or a lasting effect.
  Only questions nobody can answer from the goals, the map, the code or measurements wait for the
  person (`ASK:`), and the run continues with other work.
- `lbo.sh decide` logs a decision (the orchestrator's, or the person's answer with `--by person`).
  `lbo.sh decisions [open|<id>]` shows the log in plain words: questions waiting for the person
  first, then each requirement's decisions (question, choice, reason, detail file) with its
  checkpoint and the command to undo it. `report` counts the questions waiting.

## [0.6.1] - 2026-12-30

Found on the first live unattended run: every session stopped at its first `lbo.sh` call,
because a headless session cannot approve a command and no rule allowed it. Three sessions were
spent before the wrapper halted, and that halt then blocked the next run.

### Added

- `loop.sh` (Claude Code) checks the settings for a permission rule that allows `lbo.sh` before
  it starts any session. If there is none, it stops and prints the exact rules to add. Every check
  runs through `lbo.sh exec`, so test commands need no rule of their own.
- Briefs tell agents to call commands by the exact paths given: never through `~`, a variable or
  `git -C`, and to `cd` into the worktree for git, so the allowed rules match.

### Fixed

- A halt the wrapper set itself (failed or unchanged runs) is cleared when the wrapper is started
  again; before, the next run stopped at once.

## [0.6.0] - 2026-12-30

Asked for after real runs: the person wants to leave the loop working through a whole backlog.
Until now `loop.sh` stopped at the first decision that needed them, which `report` counts as
`human_stops`.

### Added

- `loop.sh --unattended` sets `loop.autonomy` to `decide`. It needs `squash` or `ff` landing and
  a project map with objectives, and refuses to start otherwise.
- The Decider role (standard tier, high effort, unattended runs only). It answers each question
  the person would be asked (accepting a request and its placement, test changes, a product
  defect, a `NEEDS_UPDATE` item) from the map's goal, objectives, rules and decision notes, at
  the lowest lasting cost. It keeps only changes that fix a real failure or serve an objective
  with a measurable gain, and may remove obsolete tests to keep the suite lean. Hard limits it
  never crosses: a weakened guard, a test loosened so a failing check passes, unrecoverable
  data, a push, a change to the skill, replacing or removing the person's requirements, a change
  to the map's goals or rules. `lbo.sh finish <id> decider DONE` logs each decision in
  `decisions.jsonl`.
- `lbo.sh park "<reason>"`: a requirement that hits a hard limit or a circuit breaker is set
  aside, with its unfinished work committed to its own branch and its board kept, and the run
  moves to the next item that does not depend on it.
- A checkpoint per requirement: `lbo.sh land` tags `lbo/<id>` and records where the branch was.
  `lbo.sh rollback <id>` reverts it locally, or with `--reset` moves the branch back when nothing
  landed after it. The item becomes `ROLLED_BACK`.
- `lbo.sh report` lists parked and rolled-back items, checkpoints, decisions taken and stopped at
  a limit, and skill proposals waiting.
- `references/unattended.md`: decision points, parking, closing, waiting requests (the
  self-improvement loop), and skill proposals. A run never edits the skill; it writes proposals,
  each with its incident and measured cost, to `~/.agent-orchestrator/skill-proposals.md`.

## [0.5.8] - 2026-12-30

### Removed

- The advice to turn on XCTest's per-test time limit (120 s). The `exec` kill switch already
  stops a hung check, and a fixed limit can fail a slow but healthy UI test: one project has a
  107 s test. Kept after the same review, because each one is cheap and measurable: `ORPHAN`
  (script output only), the Test Validator's `SLOW` label (the suite time before and after is
  in `logs/durations.json`), and `check_runs_max` (runs per task are in `logs/runs.jsonl`).

## [0.5.7] - 2026-12-30

### Changed

- The smoke test, and so every push, now fails whenever an agent rule changed since the README
  was last reviewed, not only commands, roles, steps or headings. The review mark covers
  `SKILL.md` (without its version line), `references/`, the role contracts, the brief text and
  header of `lbo.sh`, and the config keys. The failure lists the files changed since the last
  review. The README marker is now `docs-checked`.

### Fixed

- The Verifier's brief allowed `-n 2` only for an intermittent failure, which contradicted a
  requirement that asks for two runs of the suite at `VERIFY`. It now allows both.

## [0.5.6] - 2026-12-30

### Fixed

- README diagram: the Worker's return shows the reply with nothing left running, the checks,
  `finish` and the agent being closed; a fix task is run twice only for a failure that came and
  went.
- README: the state folder table explains `logs/durations.json`, `logs/runs.jsonl` and the
  `.log.run` record; the `finish` row says it refuses `DONE` while its check runs.
- `SKILL.md` lists `watch` among the commands the user can type.

## [0.5.5] - 2026-12-30

Found on a real run: a Worker that had replied and whose task was `DONE` still showed as running
for hours, because a background command of its own was still registered. Opening its transcript
resumed it in the worktree another task was using. The same run checked every full suite twice,
because the requirement text and the brief invited `-n 2` everywhere.

### Added

- `lbo.sh finish` refuses `DONE` while a check is still running in that task's worktree (or in
  `_int` for a role step), and warns for any other status.
- Every brief says what a resumed agent does: run `lbo.sh status`, and stop without changes when
  its task or step is no longer `IN_PROGRESS`.
- Worker and Verifier never reply while a command they started is still running; the reply
  ends with `BACKGROUND: none`. A check runs in the foreground when it fits the shell's time
  limit.
- After recording a reply, the orchestrator stops the agent if it still shows as running.

### Changed

- One run is the rule. `-n 2` is only for a command that failed intermittently: in the fix task
  made from it, and at `VERIFY`. `exec` refuses `-n` in a task that is not a fix task, and briefs
  mention `-n 2` only to a fix task or the Verifier. A requirement that asks for two runs of the
  whole suite is met once, at `VERIFY`.
- The Analyst writes validation commands that run once, and never with a new `$(mktemp -d)`
  build folder per run.

## [0.5.4] - 2026-12-30

### Added

- On macOS with coreutils installed, the smoke test (and so the pre-push hook) also runs the
  timing checks with GNU `stat`, as CI on Linux has it, so a macOS-only command cannot pass
  locally and fail in CI. Without `gstat` it says the check was skipped.

### Changed

- README and `references/roles.md`: the Worker, Verifier and Test Validator rows and the testing
  summary describe the check rules from 0.5.2 (new test alone, check once, run limit, timeouts,
  `SLOW` tests). The contributing notes explain the GNU `stat` check.

## [0.5.3] - 2026-12-30

### Fixed

- On Linux, `exec`, `watch` and `stale` failed (CI on v0.5.2): file times were read with BSD
  `stat -f %m` first, and GNU `stat -f` prints file system details instead of failing. GNU
  `stat -c %Y` is now tried first, and anything that is not a number is not used as a time. The
  graph freshness check in `doctor` had the same fault and now uses the same helper.

## [0.5.2] - 2026-12-30

Found on a real run: a Worker's UI test suite took about 12 minutes a run. `lbo.sh stale` flagged
the Worker as stuck while its tests were passing, the orchestrator stopped it mid-run, and the
retry repeated the work. Over an hour went on about eleven check runs and on reading logs.

### Added

- `lbo.sh exec` has a kill switch. It stops the command's whole process group when the command
  prints nothing for `check_quiet_min` (5) or runs past twice its last passing time
  (`check_max_min`, 30, before there is a history), and exits 124 with `TIMEOUT`. `--quiet` and
  `--max` override both for one run. A `TIMEOUT` goes to the Diagnostician; it is not re-run.
- While a check runs, `exec` keeps a record of it (`logs/<name>.log.run`). Passing times are kept in
  `logs/durations.json` and every run in `logs/runs.jsonl`.
- `lbo.sh watch`: one line per running check, with elapsed time against the usual time, seconds
  since the last output, and tests passed and failed so far.
- `check_runs_max` (6): `exec` refuses a seventh check run in one task, and the Worker hands off.
- `exec` warns about a command that makes a new `$(mktemp)` folder on every run, which turns
  each run into a full build when it is a build folder.
- The Test Validator lists tests over 60 seconds as `SLOW`, and the person can save them as a
  request.

### Changed

- `lbo.sh stale` counts a check running in the task's worktree as activity. It prints `CHECKING`
  or `SLOW` (past 1.5× its usual time) for such a task, and `ORPHAN` for a check whose
  watchdog is gone. The Stale breaker stops only a `STALE` agent, never one whose check is running.
- Workers show a new test failing and then passing with that test alone, run the task's check
  once at the end, start long checks in the background and wait for them to end, and never read
  a log while its check runs. The whole suite belongs to `VERIFY`. The orchestrator uses
  `lbo.sh watch` instead of reading logs.
- A task's `test` should be the narrowest command that proves it, print a line per test, reuse
  one build folder, and for XCTest turn on per-test time limits.

### Fixed

- `exec` no longer doubles the requirement id in a log name the agent already prefixed with it
  (`R18-R18-t2.log`).

## [0.5.1] - 2026-12-30

### Added

- The smoke test now checks that the documentation matches the scripts: every command is in
  the script header, in an agent-facing file and in the README; every reference file is listed;
  every config key and role is documented; versions agree; and the README diagrams show every
  closing step and core role. It also fails when commands, roles, steps or section headings
  changed since the diagrams were last reviewed (`tests/smoke.sh --stamp` records a review).
- `.githooks/pre-push` runs the smoke test before every push
  (`git config core.hooksPath .githooks`). CI runs the same script.
- README: a table of every helper command.

### Fixed

- README diagrams brought up to date: requests and placement in intake; the closing steps by
  name, the test-change check, intermittent failures, fix-round escalation, defects that become
  requests, and the CLOSED step.
- README did not mention nine helper commands, two config keys, or the Architect's review of a
  last fix round. `lbo.sh` with an unknown command printed a line too many of its header.
- `lbo.sh gate` on a requirement that is already closed no longer prints closing instructions.

## [0.5.0] - 2026-12-30

### Changed

- `SKILL.md` now holds only what every iteration needs (2,389 words, down from 3,348). What is
  needed once per requirement moved to `references/starting.md`; the closing steps, diagnosis,
  fix tasks and test rules moved to `references/closing.md`, which also absorbed the closing
  procedures from `references/roles.md`. Five rules that hold on every path stay in the core.
- `lbo.sh gate` and `gate next` print the commands for the step, so the closing order does not
  have to be remembered.
- The smoke test checks a word budget for `SKILL.md` as well as the line budget.

### Added

- A requirement can be placed: a draft's `item.before` makes `lbo.sh accept` insert it ahead of
  a pending item, which then depends on it. `next <id>` starts a named item.
- `lbo.sh request [text]` saves a request under the next free id. It is used for `add`, and for
  work an agent leaves out of a requirement, which may no longer be only "noted".
  `lbo.sh status` lists the requests waiting for `add`.
- Rule for a defect found while closing: fix it inside the requirement when the requirement
  caused it or it blocks a check; otherwise it becomes a new requirement.
- Only a task made from a failing check counts as a fix round; the Test Validator's task, a
  Docs task and review-finding tasks do not.

## [0.4.3] - 2026-12-29

### Added

- Fix rounds escalate. A fix task carries `"fix": n`; round 3 is dispatched at high effort, and
  `lbo.sh start` refuses round 4 until one bounded Architect step has reviewed the diagnosis
  and the fix plan.

### Changed

- The project's rules from the map are now printed in Worker and Diagnostician briefs, and
  both contracts forbid removing or bypassing a guard, validation or rule to make a check pass.
- The orchestrator no longer writes a fix approach into a fix task; it comes from the
  Diagnostician's finding, which must name the smallest fix that keeps every guard.
- The Diagnostician reproduces a failure once, and repeats a long run only if the result differs.
- `lbo.sh testdiff` no longer lists a line that was only moved inside the same file.
- Role contracts changed: run `lbo.sh setup` after updating.

## [0.4.2] - 2026-12-29

Changes from the first requirement where a verification gate failed repeatedly on a real project.

### Added

- `lbo.sh exec [-n N] <name> <command>` runs a check, saves the log under the requirement's
  name, and returns the command's real exit code. All roles run checks through it.
- `lbo.sh gate`, `gate next` and `gate skip <STEP>` keep the order of the closing steps, so an
  enabled step such as the Test Validator cannot be passed by without the person saying so.
- `lbo.sh testdiff [task|all]` lists lines removed or changed in tests that already existed.
  They need the person's approval.

### Changed

- A check that fails and then passes with no change is reported as `INTERMITTENT` and treated
  as a failure; the Diagnostician runs before the gate.
- A diagnosis starts with its status (`CONFIRMED` or `HYPOTHESIS`), where the defect is
  (`product`, `test` or `both`) and the command that confirms it, and must reproduce in the
  configuration that failed. A fix task's check is that same command.
- A cause placed in the product is fixed in the product or put to the person. The orchestrator
  may not leave it out, and a test-only change is not accepted as its fix.
- A task that adds or changes a test has that test as its check.
- Role contracts changed: run `lbo.sh setup` after updating.

### Fixed

- `lbo.sh roles` showed every optional role as off for a requirement that was not in the backlog.

## [0.4.1] - 2026-12-29

### Added

- Role steps that are not board tasks (gate Verifier, Test Validator, reviewers, Analyst,
  Architect, Merger, Docs) are now tracked: `lbo.sh start <id> <role>` and
  `lbo.sh finish <id> <role> <status> [actual_pct]`. They appear in `lbo.sh status`, count in
  the quota ledger, and are watched by `lbo.sh stale` and the `loop.sh` watchdog.
- Architect calls are counted per 5-hour window by `start`, which refuses one past
  `t3_calls_per_window`.
- `stale`, `usage codex` and `usage <pct>` are accepted as skill arguments.

### Changed

- README rewritten to match the current skill: two diagrams (intake, then build and close) in
  place of the v0.1.0 team-path diagram; ten roles; the config keys, state folders, usage
  readings and troubleshooting rows added since v0.2.0; outdated statements about an upfront
  Architect call and test run removed.
- `plan` import now gives every item a size; the backlog example shows `size` and `tags`.
- The references tell the orchestrator how to get a usage reading on each runtime and plan.

### Fixed

- `references/team.md` told the orchestrator to edit the ledger's `t3_calls` by hand, against
  the rule that the ledger is only changed by `start` and `finish`.

## [0.4.0] - 2026-12-29

### Added

- `lbo.sh start <task>` and `lbo.sh finish <task> <status> [actual_pct]`. The orchestrator now
  marks a task `IN_PROGRESS` before dispatching its agent and records the outcome when it
  replies. `start` refuses a task that is already running, has unfinished dependencies, or
  shares a worktree or write path with a running task. Both keep the account ledger in step.
- `lbo.sh stale [minutes]` and a **Stale** circuit breaker: a task running past
  `stale_minutes` (default 20) with no commit or file change in its worktree is stopped and
  re-dispatched once. An agent that is slow but still changing files is left alone.
- `loop.sh` stops a headless session that trips the Stale breaker or runs past
  `iteration_timeout_min` (default 90); the next iteration recovers the task.
- `lbo.sh status` shows how many minutes an `IN_PROGRESS` task has been running.
- `lbo.sh usage codex` reads Codex's measured 5-hour usage and context size from its session
  log, so Codex runs now have real readings instead of estimates.
- `lbo.sh usage <pct>` records a figure read from `/usage`, for Claude Code plans where the
  status line carries no quota (Team, API key).

### Fixed

- A dispatched task, in particular a fix task created at the VERIFY gate, stayed `READY` on the
  board while its agent was working, so a second session could have dispatched it again.
- The account ledger now starts again from zero when its 5-hour window has passed.
- State folders created by an older version get their missing `drafts/` and `findings/`.
- The helper refuses an `LBO_HOME` inside the target repository, and the Sandbox breaker forbids
  working around a refused write with a copy of the state or a wrapper script in the repo.
- Run from a parent folder that is not a git repository, the helper names the repository it
  found below it.
- The status line no longer overwrites the last quota reading with an empty one, and still
  records the context size when the plan gives no quota figure.
- Setup text said four role agents; there are ten.

## [0.3.0] - 2026-12-29

### Added

- `add <request>`: plain-language intake. The new **Analyst** role turns a request into a
  technical requirement, checks it against the project map, and asks at most three questions.
  Nothing enters the backlog until the person confirms.
- Project map (`map.json`): product goal, user flows, features, non-functional rules, and links
  between requirements. `lbo.sh map-seed`, `lbo.sh impact`, and `lbo.sh accept` maintain it.
- Top-level objectives in the map, `map <objectives>` to record them with the features that
  already exist, and `lbo.sh coverage` to see which objectives each feature and requirement serves.
- Effects on other requirements: `reverify`, `update`, `replace`, `remove`. Replacing or removing
  needs an explicit confirmation flag, and replaced items are kept in the history.
- New switchable roles, each a single step: **Test Validator** (proposes test additions,
  rewrites and removals; never removes without confirmation), **Diagnostician**, **Security
  reviewer**, **Performance reviewer**, **Docs**.
- Requirement sizes S, M, L decide which roles run; `lbo.sh roles <item>` shows the result.
  Roles can be switched per item, per project, or globally, and run alone with `run <role>`.
- `lbo.sh diff` and per-role output files under `findings/`.
- `references/requirements.md` and `references/roles.md`, loaded on demand.

### Fixed

- Running the helper outside a git repository no longer creates an empty project folder.

### Changed

- Role tier, effort and turn limit are set per role (`config.json` `roles`), with defaults in
  the script, so existing config files keep working.
- A goal typed directly into a project that has a backlog goes through `add` first.

## [0.2.0] - 2026-12-29

### Changed

- The skill now scales down. A requirement that already has a spec runs on a **serial path**: a
  few sequential tasks in one worktree, one Verifier run at the end, no Architect or Merger.
  The Architect, parallel workers, Merger and conformance review are used only when needed.
- `SKILL.md` is a shorter core (about 230 lines). Onboarding, backlog import and plans moved to
  `references/onboarding.md`; Architect, parallel locks, Merger and review to `references/team.md`.
  Both are loaded only when a step needs them.
- A new, different test failure becomes a fix task instead of a stop, up to 4 fix rounds.
- Worker turn limit raised to 60; all turn limits are now set in `config.json` (`turns`).

### Added

- Requirements backlog (`backlog.json`) with `plan <source>` and `next`. Requirement texts are
  stored in `reqs/` and read by Workers, not by the orchestrator.
- `lbo.sh land [ff|squash]`: optional local landing into the checked-out branch, never pushed.
- `lbo.sh report` (finished requirements side by side, with a manual baseline) and
  `lbo.sh projects` (all onboarded projects).
- `lbo.sh diffcheck _int`: checks a whole requirement against its allowed files.
- Verifier saves command logs in the project's state directory.

## [0.1.0] - 2026-12-29

First public version.

### Added

- `SKILL.md`: the orchestration workflow for Claude Code and Codex. Covers start-up, new and
  existing project onboarding, model and effort routing, the quota gate, role contracts, circuit
  breakers, interactive and headless modes, the feature merge gate, and fresh-context handoff.
- `scripts/lbo.sh`: helper with `setup`, `check`, `doctor`, `init`, `path`, `status`, `wt`,
  `brief`, `diffcheck`, `g`, `graph-int`, `clean`, and `statusline`.
- `scripts/loop.sh`: unattended driver that runs one fresh session per step, waits for usage
  windows to reset, and rotates across account profiles.
- Global role agents (Architect, Worker, Verifier, Merger) generated for `~/.claude/agents/` and
  `~/.codex/agents/`.
- External state in `~/.agent-orchestrator/`, so target repositories stay clean.
- graphify integration in code-only mode for code lookups, with no model calls.
- `tests/smoke.sh` and a CI workflow that runs it.

### Known limitations

- Not yet run end to end against live Claude Code or Codex sessions.
- Headless Codex runs may be blocked by the sandbox keeping `.git` read-only.

[0.7.2]: https://github.com/alponitnatsoc/lbo/releases/tag/v0.7.2
[0.7.1]: https://github.com/alponitnatsoc/lbo/releases/tag/v0.7.1
[0.7.0]: https://github.com/alponitnatsoc/lbo/releases/tag/v0.7.0
