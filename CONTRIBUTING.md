# Contributing to lbo

Issues and pull requests are welcome. By opening a pull request you agree that your contribution
may be distributed under this project's license and under the commercial licenses its author
grants. Before opening a pull request:

- Build the Rust program first, and again after a change to `core/`; the tests of commands that change the state need it:
  `cargo build --release --locked --manifest-path core/Cargo.toml`.
- Run `tests/smoke.sh`; it needs `git`, `jq` and that build, and takes about a minute.
- `tests/all.sh` runs everything a release needs on this machine, several tests at once. When all of it passed on a commit's exact content,
  the pre-push hook and `packaging/release.sh` do not run it again there; `--again` does.
- Run the tests for what you changed:

  | Changed | Run |
  |---|---|
  | Anything | `tests/smoke.sh` |
  | Anything in `core/` | `cargo clippy --release --locked --manifest-path core/Cargo.toml -- -D warnings`, `cargo test --release --locked --manifest-path core/Cargo.toml`, `tests/core.sh`, `tests/writers.sh`, `tests/state.sh` |
  | `status`, `report` or `stale` | Change the Rust and the shell version together; then also `tests/core.sh --shell` |
  | A command that changes the state, in `core/` or `scripts/`, or a file in `templates/` | `tests/writers.sh`, `tests/state.sh` |
  | `packaging/release.sh`, `tests/all.sh`, `tests/text-only.sh`, the pre-push hook | `tests/release.sh` (the smoke test runs it too) |

  `ONLY=<name>` limits `tests/writers.sh` and `tests/state.sh` to one case. `tests/state.sh` runs as many tests at once as there are
  processors; `JOBS=<n>` sets the number. A test there must not need what another one left. When it looks at fractions of a
  second or starts many commands itself, add it to `ALONE` in that file.
- `tests/writers.sh` compares with recordings of 0.8.1. When a command differs on purpose, put the lines and the reason in
  `tests/writers/<case>.meant`; do not record again. New behaviour gets a test in `tests/state.sh`.
- State files are changed only by the Rust program, through `Store` in `core/src/store.rs`: never with `jq` in a script, and never by
  telling an agent to edit one. A new Rust package needs the author's approval first.
- Keep `SKILL.md` at 300 lines and 2,600 words or fewer (the smoke test checks both). It is
  loaded on every invocation, so it holds only what every iteration needs. Put anything tied to
  one moment (starting a requirement, closing it, intake) in that moment's file under
  `references/`, boilerplate in `scripts/` or `templates/`, and next-step guidance in the
  output of the command that already runs there.
- When behaviour changes, update the diagrams and tables in `docs/` and the reference file that
  covers it in the same change.
- Keep graphify use code-only. Nothing in this skill should trigger a model call through it.
- Add a line to `CHANGELOG.md`.
- Turn on the pre-push check once after cloning: `git config core.hooksPath .githooks`. It runs
  `tests/all.sh` before every push. For a push that changes only texts it runs just ShellCheck (when installed) and `tests/smoke.sh`, after
  building the Rust program. `tests/text-only.sh` decides what counts as a text; when it is not certain, everything runs.
  It checks what is checked out, so it refuses to push another branch or tag.
- `CI` runs on Linux for every push to `main`, tag and pull request: the smoke test, after a Rust build; the Rust program
  with `clippy`, `cargo test`, `tests/core.sh`, `tests/writers.sh` and `tests/state.sh`; ShellCheck
  at warning level; and a check that the version in `SKILL.md`, the changelog, the README and the tag agree. It warns when the Homebrew tap still serves an older version.
  In a pull request that changes only texts, the job of the Rust program leaves its steps out and reports success; on `main` it never does.
- Changes reach `main` only through a pull request with those four `CI` jobs green. Direct and force pushes are refused.
- **The macOS check that counts is the local one:** the pre-push hook, on a Mac. `CI macOS` repeats it on GitHub after a merge and
  nothing waits for it, because GitHub often has no Mac free ("The job was not acquired by Runner"). Fix a real failure
  there in the next pull request.
- On macOS, install coreutils (`brew install coreutils`): the smoke test then also checks the
  timing code with GNU `stat`, as Linux has it, so a macOS-only command cannot pass locally and
  fail in CI.

## Documentation

The README is the short introduction for a person. Everything else has one place:

| File | Holds | The smoke test checks |
|---|---|---|
| `README.md` | What lbo is, quick start, limits | The pinned version |
| `docs/how-it-works.md` | Diagrams, roles, sizes, architecture | Every role and closing step |
| `docs/setup.md` | Install, machine and project setup, settings | Every config key |
| `docs/usage.md` | Commands, usage readings, where files are | Every command |
| `docs/unattended.md`, `docs/troubleshooting.md` | Running without a person; problems and fixes | |
| `CONTRIBUTING.md`, `docs/releasing.md` | Working on lbo; publishing a version | Every reference file, in the layout below |
| `SKILL.md`, `references/` | What the agent running lbo reads. Never send it to `docs/` | Size limits, every command |

It also checks every link between these files. It fails, and so blocks the push, whenever an agent rule changed since the docs were last
reviewed: `SKILL.md`, `references/`, the role contracts and brief text in `lbo.sh`, its command list, or the config keys. It
lists the files that changed. Update `docs/` where it describes them and the CHANGELOG, then run `tests/smoke.sh --stamp`
to record the review.

## Repository layout

| Path | What it is |
|---|---|
| [`SKILL.md`](SKILL.md) | What the agent loads on every invocation: start-up, state rules, the loop iteration, quota gate, circuit breakers, handoff |
| [`references/onboarding.md`](references/onboarding.md) | Read on first use of a project or for `plan`: new and existing projects, backlog import, plans |
| [`references/requirements.md`](references/requirements.md) | Read for `add` and `map`: intake, the project map, conflicts, effects on other requirements, placing an item |
| [`references/starting.md`](references/starting.md) | Read once per requirement, at `next`: size, path, slicing, task rows |
| [`references/closing.md`](references/closing.md) | Read when the tasks are done or a check fails: closing steps, diagnosis, fix tasks and escalation, test changes, work left out |
| [`references/roles.md`](references/roles.md) | Read for `roles` and `run <role>`: the roles, which ones run, switching them |
| [`references/team.md`](references/team.md) | Read only for the team path: Architect calls, parallel file locks, Merger, conformance review |
| [`references/unattended.md`](references/unattended.md) | Read only in unattended runs: the Decider, hard limits, parking, checkpoints, waiting requests, skill proposals |
| [`scripts/lbo.sh`](scripts/lbo.sh) | Helper: setup and readiness (`setup`, `check`, `doctor`, `init`), worktrees and briefs, a requirement's start and end (`next`, `feature`, `close`), task and step state (`tasks`, `start`, `finish`, `handoff`, `stale`), the loop's state (`loop`), running checks (`exec`, `watch`), closing order (`gate`), file-lock and test-change checks (`diffcheck`, `testdiff`), intake and map (`impact`, `accept`, `backlog`, `map-seed`, `map-set`, `coverage`, `roles`), landing, checkpoints and parking (`land`, `rollback`, `park`), graph lookups, usage readings |
| [`scripts/loop.sh`](scripts/loop.sh) | Unattended driver: one fresh session per step, waits for window resets, stops hung sessions; with two runtimes, hands over between them and reads their usage; `--unattended` lets the Decider answer for you |
| [`core/`](core/) | The Rust program, `lbo-core`: makes every change to the state files, and runs `status`, `report` and `stale`. `lbo.sh` calls it |
| `core/src/main.rs`, `args.rs` | The list of commands; the options and JSON they are given |
| `core/src/folders.rs`, `model.rs`, `locate.rs` | Every path to a state file; one type per state file, unknown fields kept; the field a JSON error is about |
| `core/src/store.rs`, `process.rs` | The lock, and the one way to save: whole files, and several together through a journal; whether a process has ended |
| `core/src/work.rs`, `checks.rs`, `paths.rs` | `start`, `finish`, `handoff`, `tasks`; checks that are running; whether two tasks may write the same files, and whether a check names the main checkout |
| `core/src/requirement.rs` | `next`, `feature`, `gate`, `close`, `park`, and what `land` and `rollback` record |
| `core/src/intake.rs`, `decisions.rs` | `request`, `accept`, `backlog`, `map-seed`, `map-set`; `decide` |
| `core/src/driver.rs`, `ledger.rs`, `quota.rs`, `calibration.rs` | `loop` and usage readings; runtimes, their quota ledgers and usage windows; what is used and whether more work fits; the estimates and what corrects them |
| `core/tests/quota_sequences.rs` | Random sequences of quota commands against a model of the real usage; `cargo test` runs it, `SEEDS=600` runs more |
| `core/src/status.rs`, `report.rs`, `stale.rs`, `time.rs` | The three commands that also have a shell version; minutes and seconds |
| [`templates/config.json`](templates/config.json) | Global config: plan size, model names, caps |
| [`templates/board.json`](templates/board.json) | Per-project task board: loop status, active tasks, calibration, telemetry |
| [`templates/backlog.json`](templates/backlog.json) | The empty backlog that commands read when a project has none yet |
| [`templates/draft.json`](templates/draft.json) | Format of the requirement draft the Analyst writes for `add` |
| [`assets/logo.svg`](assets/logo.svg) | The project logo |
| [`packaging/build-core.sh`](packaging/build-core.sh) | Builds the ready-made files of the Rust program, with license notices and checksums |
| [`packaging/release-files.sh`](packaging/release-files.sh) | Tests those files, adds them to a release without replacing any, and checks a release is complete |
| [`packaging/release.sh`](packaging/release.sh) | Publishes a version in one command: checks, tag, files, Homebrew; `tests/release.sh` tests it with stand-ins |
| [`packaging/homebrew/`](packaging/homebrew/) | The Homebrew formula template, and `bump.sh`, which writes the formula for a released version into the tap |
| [`tests/smoke.sh`](tests/smoke.sh) | Smoke test of the scripts, with stub commands on a throwaway home directory and repo, and of the documentation; also run by CI |
| [`tests/all.sh`](tests/all.sh), [`tests/text-only.sh`](tests/text-only.sh) | Every check of this machine in one command, with a record of what has passed; whether a change is only of texts |
| [`tests/core.sh`](tests/core.sh), `tests/core/` | Compares the Rust and shell versions of `status`, `report` and `stale` with recorded output on sample projects |
| [`tests/writers.sh`](tests/writers.sh), `tests/writers/` | Compares the commands that change the state with recordings of 0.8.1: output, exit code and every state file. `<case>.txt` is a recording, `<case>.meant` the lines that differ on purpose, with reasons |
| [`tests/state.sh`](tests/state.sh) | What recordings cannot show: commands at the same time, killed commands, damaged and unknown content, loops sharing an account, and the commands added in 0.9.0 |
| [`tools/code.sh`](tools/code.sh) | For work on lbo: lists the parts of a file and prints one, so nobody reads a long file whole |
| [`docs/`](docs/) | The guides for a person |
| [`AGENTS.md`](AGENTS.md) | Rules for an agent that changes lbo itself (`CLAUDE.md` only points to it) |
| [`CHANGELOG.md`](CHANGELOG.md) | What changed in each version |
| [`LICENSE`](LICENSE), [`COMMERCIAL.md`](COMMERCIAL.md) | PolyForm Noncommercial 1.0.0; how to get a commercial license |
