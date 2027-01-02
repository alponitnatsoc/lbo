# Changelog

Notable changes to this skill. Versions follow [Semantic Versioning](https://semver.org/).

## [Unreleased]

DONE means that lbo saw a check fail without the change and pass with it, and that nobody graded their own work.

### Added

- **A session's own records are never proof.** In an unattended loop `lbo-loop` itself starts the Decider, the reviews and the second look (`lbo ask`),
  runs the deciding checks on the old code and on the exact commit that will land, and lands it. Its records are in a folder that no session
  can write, in Claude Code's sandbox and in Codex's. A session asks, waits and goes on, so a landing costs no new session.
- **Checks in a sandbox.** Those checks run without network, credentials or env files, and write to nothing but their own checkout and a temporary
  folder. Each run has a checkout of its own, so no check can help the next one. Without a sandbox that works, `--unattended` refuses to start and
  says why. Linux needs bubblewrap. On macOS a check can still read the environment variables of your other programs (docs/unattended.md).
- **Checks that you approve may run outside that sandbox.** `lbo approved-checks add "<command>"`, in a terminal of your own, for tests that need a
  browser, a simulator or a sandbox of their own. Only the exact command counts, and the list is empty until you add one. The loop lists them at its
  start, names the landings that relied on one, and stops when its records, the lbo that runs or your branch changed during such a check.
- **What a session changes in the plan is put back.** After each session of an unattended loop, requirements, settings, goals and requests are as you
  confirmed them, and a requirement that a session added by itself is parked. What you do in a terminal of your own while the loop runs counts at once.
- **A request that already works is not built.** In an unattended loop the acceptance examples become tests first, and `lbo examples` runs them on the
  code from before. All pass: the requirement is parked as "already works", with the proof. Some pass: `report` names them. Before a change of
  behavior lands, a second model (Sonnet or gpt-6.2-sol) is asked whether the test that failed on the old code is about what you asked for; something
  extra parks it. With you there, `verify` shows the same facts and the agent asks you. lbo no longer advises to add a test that fails.
- **One copy of lbo.** Before a loop starts, lbo checks that the skill each tool would load is the copy that runs. When it is another one, it refuses,
  names both paths and says how to fix it. `lbo setup` says clearly when it keeps a link to another copy.
- **`lbo backlog show <id>`:** one requirement with its text, checks, acceptance lines and why it waits.
- **The loop stops when your branch moves without it.** It says from where to where, and undoes nothing. After a loop that was cut off, the next start
  says so too, and starts nothing that time.
- **`kind` of a requirement:** `behavior`, `refactor` or `docs`. For `behavior`, `lbo verify` runs the listed checks on the old code with the new
  tests, and the requirement lands only when one fails there. The Analyst states it. An item without one counts as `behavior`,
  also with you present, and lbo says so when it starts, is added or is imported.

- **Approvals by risk.** In an unattended run lbo itself tells a critical approval from one of low risk: by the requirement's risks, and by what the
  change touches (data, access, money, private data). The Decider's yes to a critical one counts after a top model has agreed, in a session of its own
  that changes nothing: of the other provider when it can work, else of the same one, and `report` says so. When the two disagree twice, it is not approved.
- **`lbo review`:** what was decided in your name, in plain words and the riskiest first, for you to keep or to change. `lbo-loop` asks the same
  before it starts work. lbo deploys, publishes and pushes nothing while a critical one is not confirmed.
- **The risk is worked out again at the landing.** A yes of the Decider that was of low risk when it was given, and is critical on the exact commit
  that would land, doesn't count until a second model has looked at that commit. The same when risky code, or a test that the second look saw, changed after it;
  when nothing that matters changed, nobody is asked again. This holds for changed tests, files outside the allowed paths and review findings. When no
  second model answers, an unattended loop parks the requirement and says why.
- **A small second look.** lbo builds what the second model sees, without a model: the question and the Decider's answer, the acceptance lines,
  the parts of the change that the approval is about, the checks' results and a list of what was left out, in at most 24,000 characters. The
  model gets only that, and can't read the project. It may answer "not enough" and name what it needs; it gets one more packet. After that the
  item waits for you and the loop goes on. Its model is `models.look`.
- **`stage` of a project:** `development`, `users` or `money` sets what makes an approval critical. Nothing set counts as real users.
  Only the person sets it, or `has_users`: an unattended session can't.
  A review finding about security, data loss or money gets the second look also when its requirement is low risk.
- **Credentials in Claude loops.** A Claude loop session can't read what programs sign in with, or the project's `.env` files, with its
  tools or through a command: lbo starts it with settings that deny them and Claude Code's sandbox on. The repository's own deny rules
  still apply. Codex loop sessions now also can't read the project's `.env` files.
- **Claude loops work in the sandbox.** Claude Code's sandbox lets a session commit only in the worktree it starts in, and make none. So
  `lbo-loop` makes or repairs the integration worktree before each Claude session and starts the session there. Its tasks and agents work
  there one at a time, and checks on other code run in clones in lbo's own folder. Codex loops and sessions with you keep their parallel
  worktrees, and a relay can go from one to the other. In a repository without a commit, one whose own settings name a git filter
  program, or a linked worktree, a Claude loop says why it can't start.
- **Git in the loop's driver runs nothing that a session left behind:** no hooks, and no programs named in the repository's own git settings.
  It uses no folder that leads to another repository.
- **Comparing failures keeps the file's name:** an error about another file is another failure, also in a temporary folder.
- **A check that was already broken.** When a check fails in `lbo verify`, lbo runs it once on the code from before the change, in a
  folder of its own, and says whether it failed in the same way: the same exit code and the same failures, leaving out times, temporary
  paths and addresses. A run that didn't end, or output that names no failure, counts as not the same. What it saw is kept in
  `logs/before.jsonl`. Fewer failures than before is the same, as long as none is new. Only a failure that lbo saw before the
  change too can be approved, and only by you. After a later failure of the same check, also on the same content, lbo looks again.
- **Finished, with a test that was already failing.** When a failed check lands with your yes, `close` and `report` name it, and lbo adds
  one backlog item to fix it (none when one that isn't finished is there already).
- **Changed tests with you present.** Only your own yes, or the answer of a Decider that ran, approves them. The orchestrator's
  yes doesn't count, also with you present.
- **Review findings have a category.** Reviewers write `Category: security`, `data loss`, `money` or `other` under each finding;
  one without a category counts as serious. A yes to leave findings covers the findings it saw, and no later one.
- **The second look starts in an empty folder**, so nothing of the project (its memory, its instructions) loads.
- **`lbo-loop` starts no Claude session while your settings have `sandbox.excludedCommands`**, and says what to change.
- **`reserved` of a requirement:** approvals that only you give. A requirement whose text says "ask me before you land it" counts too.

### Changed

- A yes to files outside the allowed paths (`<id>-files`) is for their content. When one changes after it, lbo asks again.
- A failed check needs your own yes, and lbo must have seen it fail in the same way before the change. The Decider's or the orchestrator's yes no longer counts.
- An unattended session cannot record its own yes to changed tests. Only you or a Decider that ran can, and a typed `--by decider` does not count.
- `testdiff` also lists early exits and skips that were added to a test file that was there.
- A review that is on must have a recorded `Verdict:` on the content that lands. Before, a skipped or blocked review stopped nothing.
- A requirement that changed nothing cannot land or close.
- With `manual` landing a requirement is `DONE` only when you have merged it.
- **A loop session gets its rules without asking.** It begins with the unattended rules and those for where the work is; a later step brings its own.
  Before, a session that never ran `lbo.sh ref`, or was refused it, worked without them.
- In a loop session lbo prints its commands with their full path, which permission rules accept as it is.
- `diffcheck` without an argument says which command checks the whole requirement.

### Fixed

- **Nothing that waits for you is missing.** "WAITING FOR YOU" lists every parked requirement with its reason, also when the session recorded no
  question. `lbo report` counts only real decisions as taken for you, not questions or second looks.
- A question is listed under the requirement in its own id: `R08-accept` under R08, also while another requirement is being built, or R08 is only a request.
  So your answer about a parked requirement is also kept with the commit of that one.
- An interrupted landing that a hook had changed counts as landed only when all of the work is on the branch.
- Briefs and the rules of a loop session ask for full paths for files and lbo.sh, and plain names for programs: Claude Code's sandbox refuses
  `/usr/bin/grep`. Clearer answers to `lbo handoff` and `lbo backlog set <id>` without the rest.
- The second look starts without an unused `Glob` rule and without Codex's deprecated `model_reasoning_effort` option.
- `close` refused a landing that was interrupted after a commit hook had changed it, right after `gate next` had accepted it.
- `doctor` said `ready: yes` while Claude Code's settings kept it from reading the skill's files. It now names the folders to add.
- Commands that lbo prints work when the path of the skill has a space.
- A suite that is listed under two command strings is named when the list is saved.

### Security and safety

- A listed line that only describes a `diffcheck` is never given to a shell. Before, punctuation or backticks in it made it a command.
- A Claude Code loop session no longer loads the repository's own settings, so a hook or a permission rule that a repository brings has no effect there.
  **If your two permission rules are in the repository's `.claude/`, move them to your own settings;** `lbo-loop` prints them.
- A Codex loop session runs under a permission profile that keeps its commands from reading credentials (`~/.ssh`, `~/.aws`, `~/.netrc` and others).
  The `--sandbox` flag that lbo passed before would have switched such a profile off. Your `sandbox_workspace_write` settings no longer count there.
- Variables named like a key, a secret or a token no longer reach the commands of a Codex loop session.
- With `ANTHROPIC_API_KEY`, `CODEX_API_KEY` or a cloud-provider variable set, `lbo-loop` says so and keeps it from its sessions, so they run on your
  subscription. `--allow-alternative-auth` passes it on.
- lbo finds by itself what a change or a check can do that cannot be taken back. Dropping or migrating data needs a passing data check or your own yes;
  deploying, publishing or pushing needs your own yes. Before, this depended on what the draft said.
- Keys, tokens, passwords and private keys are taken out of what lbo saves: check logs, requests, drafts, decisions, findings and review diffs. It knows
  common kinds of keys, values behind such names, and the values of variables named like a secret. A check with one in its text is refused: name a
  variable instead. While a check runs, its log is not cleaned yet.
- A `post-merge` or `post-commit` hook that changes what lands, or adds a commit that no check has seen, is refused, and the branch goes back to
  where it was. Before, `ff` did not look, and a `squash` left the hook's commit there.
- `lbo batch`, `lbo verify` and `lbo clean` no longer delete what you changed in the checkout of a failed run. It moves to `kept/`, as other worktrees do.
- A loop with one runtime waits when its CLI ends at the usage limit, and goes on after the reset. Before, three such sessions stopped the loop.
  A reset time without a date is the next such time, not always the one of tomorrow.
- A stopped loop session leaves nothing behind, also not a process that left the session's process tree. On macOS, one of Apple's own programs that
  left it within a second can still escape. No loop starts beside a session whose loop was killed; lbo names the process to end.
- `LBO_CODEX_FLAGS` no longer takes the place of the permission profile, unless the flags themselves say what a session may do (`--sandbox`, `--profile`).

## [0.12.0] - 2027-01-01

lbo is now one Rust program, and two ways of losing files are fixed.

### Changed

- **lbo is now a Rust program.** `scripts/lbo.sh` and `scripts/loop.sh` only find it and start it; commands, messages and state
  files are the same. Running lbo no longer needs `jq`, `perl` or `awk`, and the Homebrew formula no longer depends on them.
- The program is required for the commands. Without it only `help`, `setup`, `check` and `version` answer, and `help` says
  what `setup` needs; `status`, `report` and `stale` no longer fall back to a shell version. In a clone, run `lbo setup` after updating.

### Fixed

- A squash landing that is refused no longer deletes untracked files that a git hook swept into its commit, and neither does
  `rollback` of a landing that committed them.
- `lbo setup --settings` leaves a Claude `settings.json` that it cannot read as it is, instead of emptying it.

## [0.11.0] - 2026-12-31

Clearer terminal output, guided project onboarding and safer upgrades.

### Added

- **Project onboarding.** `lbo init` tells a new project from existing code and from existing LBO state. `--audit` or `--incremental` records how
  existing code gets its map; `--keep-agent-files` or `--review-agent-files` records what to do with its agent instructions, which are listed by path and not read.
  While a chosen audit has no map, `next`, `map-seed`, `flow` and `accept` refuse.
- `lbo doctor --providers` checks that each agent CLI is installed and how it is signed in. It works outside Git and starts no session.
- `lbo setup --config-baseline <file>` drops settings that equal the given original template, so that they follow the installed defaults again.
- **[Commands](docs/commands.md): a guide with every command,** what it does, when you need it, an example and what to do when it refuses. `lbo help <command>` shows the same.
- The README, the guide and `help` keep apart what you type in the agent (`/lbo`, `$lbo`) and in your terminal (`lbo`). `lbo add`, `resume`, `plan` and `run` say where they belong.
- The README has the way to start for a new and for an existing project, how to update, and the first things to do when something goes wrong.
- `lbo map` shows the project map and where it no longer agrees with the backlog. `lbo map refresh` settles that, without a model.
- `roles` shows every role with its model on Claude Code and on Codex.

### Changed

- **`lbo-loop` starts only a CLI signed in with a subscription.** With an API key or a gateway it refuses, unless `--allow-alternative-auth` is given.
- **`config.json` holds only your own settings,** laid over the installed defaults. An older file is backed up and keeps its values, and a runtime
  without `max_parallel` keeps having no limit. A linked file is left as it is, with what to add to it.
- Role files refresh by themselves after an upgrade, at a start with no loop running. One that differs from what this version would write is kept;
  move it aside and run `lbo setup` to replace it. Only the `LBO_HOME` that wrote them refreshes them by itself.
- A submodule or `--separate-git-dir` checkout keeps its state under its own folder. `init` and `doctor` point out state an earlier version kept elsewhere.
- A bare repository with worktrees and no main checkout is refused with the reason. Nothing could be built in one before either.
- **What you read in a terminal is laid out for people.** `status`, `report`, `roles`, `impact`, `projects`, `doctor` and `decisions` show names, one state
  for each line, colours and the width of your window. In a pipe they print the same lines as before, so agents and scripts see no difference,
  except that `doctor` now also reports the providers and names the project differently.
  `LBO_VIEW=1` gives the layout in a pipe, and `| cat` the plain lines in a terminal.
- `coverage` has one line for each feature with its name and one state, taken from the backlog, and says how much of each objective is done.
  This is new in a pipe too.
- In a terminal, messages say `lbo`, the command you type, not `lbo.sh`.
- `help` has short descriptions that are not cut off.

### Fixed

- Map refresh waits for other writers of the state. Coverage flags requirements the map names and the backlog does not have.
- A command without its arguments shows how to use it, not an error of the shell with a file and a line number.
- `decisions open`, `decisions <id>` and `clean` say so when there is nothing to show or remove. `request` without a text no longer waits in silence.
- `map-set` removes the draft it installed, so that an old one is not installed again later.
- `lbo-loop` no longer hangs, or leaves the board marked as unattended, when the reader of its output goes away, as in `lbo-loop | head`.
- `report` ends with exit code 0 when all is well. It was 1 whenever no skill proposal waited.
- `deferred` names `lbo batch`, the shortest way to run what waits.

## [0.10.1] - 2026-12-31

Repairs from a review of 0.10.0. Update before you run `lbo-loop` again.

**When you update:** boards and backlogs load as they are. A listed check that begins with `diffcheck` and goes on with another command, such as
`lbo.sh diffcheck _int && make test`, now has to pass: until now it was left out. If you described a diffcheck in words with `;`, `&`, `|`, `<` or `>` in them, take those out:
`lbo backlog set <id> '{"checks": [...]}'`.

### Added

- `lbo version` says which version you run, from where, and which other copies are on your PATH. `lbo --version` and `lbo-loop --version` print only the version.

### Changed

- The README and the guides use one name for each command: `lbo` and `lbo-loop`.
- `lbo deferred drop` also works for a check that a `PARTIAL` requirement waits for. It counts as no pass: that line then waits for your own yes.

### Fixed

- **Work could land after the loop had stopped.** A session is now stopped with everything it started, also on Ctrl-C and when the terminal closes, and
  what is left of an ended session does not land.
- **`lbo loop halt` was lost** when the requirement at hand closed or was parked. It now stays, stops `flow` before the next step, and a session of the loop can then
  neither land, start a task nor lift it.
- **A test behind a `diffcheck` was never run**, and the requirement could be `DONE` without it.
- **A squash landing kept what a Git hook changed**, though no check had run on that. It is now taken back, with the way on.
- **`gate next` closed a requirement that had never landed,** when its land mode is `ff` or `squash`. It now asks for `land` first.
- A requirement stayed `PARTIAL` when the one that completes it had closed before its deferred check passed.
- A changed check list of one `PARTIAL` requirement stopped `batch` for the whole project and later landings halfway.
- `verify`, `flow` and `batch` failed when a check left a new file in the allowed paths.
- `flow` did not merge a fix task that has its own worktree, and stopped at build output beside the work.
- A process left behind by a usage query could keep the project locked for the next `lbo-loop`.
- Each failed `batch` left another checkout. One is kept, and `lbo clean` removes it.

## [0.10.0] - 2026-12-31

Routine checks and closing steps are run by lbo itself, and a check left for later counts only once it has passed.

**When you update:** existing boards and backlogs load as they are. A requirement that lands with a deferred check now closes as `PARTIAL`, and what depends on
it waits until `lbo batch` has passed that check. The backlog records which landing each deferred check belongs to. `init` no longer installs Git hooks.

- `flow` prepares tasks, integrates clean branches, runs checks and advances routine closing steps. `verify` reuses exact check evidence. `batch` proves deferred checks on a detached checkout and clears only the covered gaps.
- The unattended driver runs once per project, tracks durable progress, and respects quota waits and completion on its final turn.
- Graphify is optional and project initialization installs no Git hooks. Push checks are lightweight, with integrated verification required for releases.
- Reject dependency cycles and two writers in the same worktree. Check approvals apply to the named command on the reviewed content.
- `lbo-loop` halts after two sessions in a row that made no progress; before, after three that did not change the board. Three failed
  sessions still halt it.

## [0.9.1] - 2026-12-31

Slow tests no longer hold up every small change, an agent's yes is never mistaken for yours, and a requirement that is not finished says so.

**When you update:** existing boards and backlogs load as they are, and nothing that is `DONE` changes. A requirement with neither checks nor an
acceptance list does not start any more: `lbo doctor` lists them. Acceptance lines in the old form name no proof, so such a requirement closes
as `PARTIAL` until you confirm those lines or give them a proof. An unattended run no longer accepts new features for you, only bugs. `next` without an id
passes over a requirement while a question to you about it is open.

### Added

- **Tests by risk.** `feature defer` leaves a slow check for a later full run, once for several landings. `status`, `report`, `next` and the end
  of an unattended run list it until it has passed, and `deferred` prints the commands. A check that protects data, that proves an
  acceptance line, or that has just failed cannot be left for later. In real use, small changes waited for a full suite that had nothing to do with them.
- **`PARTIAL`.** Each acceptance line names its proof: a check, or you. `close` marks a requirement `PARTIAL` when a line has none, and what depends on it
  waits. A later requirement can complete it, and `backlog partial` corrects an old one. In real use, requirements were `DONE` with parts missing.
- **Approvals in your name.** `accept --delegated "<why>"` lets an agent accept a bug, or something that came up in testing, without risk. `status`,
  `report` and `decisions` show it as such, with the reason.
- An unattended run shows a question in its terminal at once, sets that work aside and goes on.
- The draft of a requirement says what data could be lost and what else could be damaged. Where there is a risk, the Analyst names
  the edge cases and proposes how it is tested and first used for real.
- The project setting `has_users`, `feature check` to add a narrower check, and `set-aside <task>`, which keeps the branch of a finished parallel
  task that is not needed, so that the rest can land.

### Fixed

- An unattended session could record a yes as `--by person`. It is refused now, as are the other ways to approve in your place, to decide against an
  answer you gave, or to take away what you agreed to.
- After an unattended run the board still said that nobody is there. `lbo-loop` takes that back when it ends, and after a kill it no longer counts.
- A forgotten file in the worktree of a finished parallel task can be committed as the refusal of `land` says.
- `park` no longer refuses after a task's branch was renamed to `lbo-old/...`.
- `exec`, `commit` and `park` take any number of files. A check that made thousands ended with "Argument list too long" and never counted.

### Changed

- The instructions no longer call the code graph cheaper than a text search, which measurements did not show. `g tests` and `g affected`
  say that an empty result proves nothing.
- `exec` notices within a tenth of a second that a short check has ended. Before, every check took at least a second.
- For work on lbo itself: tests run at the same time, `tests/all.sh` runs everything a release needs, and a full pass is not repeated for the same
  content, on the Mac or on GitHub. The pre-push hook refuses what is not checked out, and `release.sh` tags only what its checks looked at. One release of 0.9.0 tested the same content four times.

## [0.9.0] - 2026-12-31

Three big steps. The Rust program now makes every change to the state files, and is required for it. A requirement lands only
when its tasks, checks and changed files are proven. And an unattended run can use a Claude Code and a Codex subscription in turn.

**When you update:** install the Rust program (Homebrew and `lbo setup` do it). Existing state loads as it is, and no file moves. A
requirement that is in progress needs one more run of its checks before it can land.

### Added

- **Proof at landing.** `land`, and `gate next` when you land by hand, refuse until the tasks are done and their work is merged and
  committed, every listed check has passed on exactly the content that lands, only allowed files changed, and you said yes to changed
  assertions. The refusal lists what is
  missing and the commands that solve it; `gate` shows it beforehand. Files under the project's `docs` paths are always allowed and
  make no check run again. A yes for other files, or for tests that failed before too, is recorded as decision `<id>-files` or
  `<id>-checks`. Before, `land` looked at none of this.
- `exec` records the command, the commit, the content and the unsaved changes of every run in `logs/runs.jsonl`, and the
  files in the allowed paths that the check itself made or changed. The Verifier's
  brief leaves out checks that have passed on exactly this content.
- **The relay: `lbo-loop claude codex`** uses two subscriptions in turn. When the 5-hour window or the week of one is used up, or its
  CLI does not work, the other goes on from the board; when both are used up, the loop waits for the first reset. It reads the real
  usage of both CLIs before each session, without a model call. Before, an unattended run slept for hours beside a subscription
  that was not in use. Calls with one runtime work as before.
- The setting `keep_pct`, per runtime, leaves a share of the usage window (in a relay also of the week) for your own work.
- The project setting `clean_repo` (off by default) keeps the files of coding agents out of the repository: `land` refuses a
  requirement that adds or changes `AGENTS.md`, `CLAUDE.md`, `.codex`, `.claude`, `.agents` or `graphify-out`, in any folder, and
  says how to go on. In real use, requirement texts had told agents to build the code graph inside the repository.
- Commands for the edits agents made by hand: `next` starts a requirement, `tasks` puts task rows on the board, `feature` records
  how its tasks run and which tests failed before it, `handoff` stores a stopped agent's note, `close` archives the tasks and
  records the result, `loop` sets the loop's status, mode and runtime, and `backlog import`, `set`, `project` and `requeue` change
  the backlog. The skill's instructions use them, and no longer tell an agent to edit a state file.
- `commit <task> "<message>" --executable <file> ...` makes files executable, in the commit and in the worktree. In a real run
  `chmod +x` was refused, and a test script could not be fixed.
- `rollback <id> --done` records that you undid a landing yourself, for when lbo cannot prove it.
- `usage <pct> [reset]` takes the time the 5-hour window resets, and prints until when the figure counts.
- For work on lbo itself: `tools/code.sh` prints one part of a file, because agents filled 40 to 74% of their context by reading files
  whole. `tests/writers.sh` compares the commands that change the state with recordings of 0.8.1, and `tests/state.sh` tests
  commands at the same time, killed commands and damaged files. `packaging/release.sh <version>` publishes a version in one command.

### Changed

- **Commands that change the state have no shell version any more.** Without the Rust program they change nothing and say how to
  install it; `check` and `doctor` report it. `status`, `report` and `stale` keep their shell version. `impact` needs the program too.
- **`start` enforces the quota and `max_parallel`.** Both were only text: with a limit of 2, five agents were started and the ledger
  went to 102%. It refuses with exit code 75, changes nothing, and shows the figures, the work that
  runs in other projects, and the ways on. What a session that has ended left on the board does not count, and work
  that began more than 5 hours ago is not carried into later windows. From `VERIFY` to `LAND` the
  requirement's own work may use the reserve.
- **The quota ledger follows the real window.** A usage figure counts until the reset, not for 10 minutes, and lbo adds the estimates
  of the work since, in all projects. A real rate limit counts as 100% until the reset, and raises the estimates once. Before, the
  loop could wait for hours in a fresh window, or go on past the limit. `lbo dash` shows the percentage that `start` uses.
- `testdiff` asks only for changed or removed assertions and tests. Other changed lines, such as waits and setup, are listed and
  need no yes. In a file where it recognises no assertion, every line still does. A test file that was renamed counts as removed:
  before, one that was renamed and weakened at once was not listed.
- `diffcheck _int` allows the project's `docs` paths, and does not count files that came in with a merge of the main branch.
- `land` no longer deletes unmerged task branches or unsaved files: branches stay and are named, worktrees move to `kept/` in the
  state folder, without what git ignores there (build output). `next` and `wt` do the same with a worktree of an earlier requirement.
  `clean` leaves `kept/` alone, and `doctor` lists it.
- `land` says "nothing to land" and ends well when a requirement needed no commit or was merged by hand. It refuses when work is not
  committed or not merged, or no branch is checked out.
- `next` brings the old branch of a parked requirement up to date. When that conflicts it starts again, and keeps the old work under
  `lbo-old/<id>/`. Before, such a requirement could not land when your branch had moved meanwhile, which is the usual case.
- `recover` names the uncommitted changes that an ended session left in the worktree and marks the task `PAUSED`. It said `READY`, as
  if nothing had been done.
- `accept`, `backlog set` and `backlog import` refuse a check that names the main checkout, where it would test the old code; that
  parked a good requirement in a real run. `accept` also takes the revised draft of a `NEEDS_UPDATE` requirement, and refuses a draft
  that updates, replaces or removes the requirement being built.
- The Analyst writes checks that prepare what they need, recognise an expected failure by its exit code and message, and run the
  behaviour that changes. In real runs, checks could not run, or passed for the wrong reason.
- A refused command no longer halts the whole run: only a refused write to git or to lbo's state does. Otherwise the requirement is
  parked with the command as the reason, and the run goes on with the next one.
- `finish` records the estimate against the real figure and corrects later estimates itself.
- A state file with a value of the wrong type stops the command, with the file and the field in the message. Fields lbo does not
  know are kept. Known fields that are `null` are dropped when a file is written, and the order of the fields can change.
- A runtime is a name under `runtimes` in `config.json`; another name is refused. `loop runtime` refuses a change while work runs.
- The status line and `usage codex` print `unknown` for a missing figure. Wrong usage of `start`, `finish` and `decide` always exits 1.
- The README is now a short introduction, and the rest moved to guides in `docs/`, `CONTRIBUTING.md`, and `AGENTS.md` for agents that
  change lbo itself. `main` and the Homebrew tap take changes only through a pull request with green Linux checks; the required macOS
  check is the local one, because GitHub often had no Mac free.

### Removed

- The rule about three failures with the same `err_sig`. Nothing read the field, and a task fails before a third one.

### Fixed

State and killed commands:

- A change of several files is saved whole: when a command is killed halfway, the next one finishes it. Before, a killed `accept`
  could leave the backlog without the map and refuse a second run, and `start` and `finish` the board without the ledger.
- The loop script and the status line changed state files without the lock, and could overwrite another command's change. A command
  killed while it cleared the lock of another killed command blocked every later change.
- `recover` could take a live session for an ended one, in a sandbox that hides other processes, such as Codex's, or in a shell with
  another language setting. It then put a running task back to `READY`. What lbo may not ask about now counts as running.
- `land` and `rollback` can be repeated after they were stopped. `status` and `doctor` show an unfinished landing; `close`, `park` and
  `gate next` refuse until it is finished. When a hook refuses the squash commit, `land` puts your checkout back.

Checks and tests:

- **`testdiff _int`, the check for weakened tests after each serial task, always answered "none".** It looked for a branch that
  does not exist. `testdiff all`, before landing, did find them.
- **`exec` ran a check in whatever folder it was called from.** In a real run three Verifiers called it from the main checkout: one
  check passed on the old code, and one false failure parked a good requirement. It now runs in the worktree in use and prints which.
  With several in use, or none yet, it refuses.
- **`diffcheck` answered `OK: 0 files` for a branch that does not exist.** That is now an error, and the requirement's id means the
  whole requirement, as `_int` does.
- `exec` refuses a command with a `$NAME` that nothing sets, and names it. Briefs print every listed check as a complete command.
  Before, the Verifier skipped a check with a variable, and the run halted.
- `next` took the checks of `reverify` requirements that were not finished. Only those of `DONE` requirements count now.
- `testdiff` and `diffcheck` read file names with spaces or accents correctly.
- `start` compared write paths as plain text, so two agents could write the same file. `src/a/**` and `src/a/x.swift` now count as
  shared, and `src/a` and `src/ab` do not. It refuses work on the integration branch while the Decider reads changed tests there.
- `impact` listed only requirements and features that named a file with the very same text. It now compares paths as `start` does.
- A diagnosis overwrote that of another requirement. Its file name now has the requirement in it: `findings/diag-<requirement>-<id>.md`.

Parking and undoing:

- **`park` did nothing, without a message, when the requirement had no worktree yet** (0.7.0 to 0.8.1), so an unattended run could not
  go on to the next one. It now sets the requirement aside.
- **`park` lost the uncommitted work of unfinished tasks.** It now commits the work of every worktree on its own branch, and removes
  nothing when that fails.
- `park` marked a `DONE`, replaced or rolled back requirement as `PARKED`. It now refuses one that is done or has landed, and an
  ended one keeps its status.
- `rollback` in a project without a backlog ended without a message.
- **`rollback` always refused a requirement landed with `ff` when its branch held a merge**, as after two parallel tasks. It now
  undoes a requirement as one revert commit, and refuses when later work moved the code elsewhere.

Unattended runs:

- **A check longer than 10 minutes could not finish in `lbo-loop claude`**, because `claude -p` stops background work 10 minutes after
  its last turn. The loop now raises that to the session's own time limit, unless you have set
  `CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS`.
- `lbo-loop codex` could not make a worktree or commit, because Codex's sandbox keeps `.git` read-only. It now gives the
  session the repository's git folder. That includes `.git/hooks` and `.git/config`; see `docs/unattended.md`.
- Two loops waiting on one account: the second to wake waited again and then cleared what the first had recorded.
- `loop.sh` waits by the clock. After the Mac had slept, a wait ended too late by that time.
- A run ended at once when the last requirement had closed as `DONE`, even with work waiting.
- After an unattended run, interactive sessions could go on deciding for the person. `loop mode interactive` now ends that.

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
- `testdiff` forgot approvals: in a real run two sessions in a row sent the same 27 lines to the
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
  stops a hung check, and a fixed limit can fail a slow but healthy UI test. Kept after the same review, because each one is cheap and measurable: `ORPHAN`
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

Changes from the first requirement where a verification gate failed repeatedly in real use.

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
