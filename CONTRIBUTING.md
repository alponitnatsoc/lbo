# Contributing to lbo

Issues and pull requests are welcome. By opening a pull request you agree that your contribution
may be distributed under this project's license and under the commercial licenses its author
grants. Before opening a pull request:

- Build the Rust program first, and again after a change to `core/`; the tests need it:
  `cargo build --release --locked --manifest-path core/Cargo.toml`.
- Run `tests/smoke.sh`; it needs `git`, `jq` and that build, and takes about a minute. The tests use `jq`, and some use Perl; people
  who run lbo need neither.
- `tests/all.sh` runs everything a release needs on this machine, several tests at once. When all of it passed on a commit's exact content,
  `packaging/release.sh` does not run it again there; `--again` does.
- Run the tests for what you changed:

  | Changed | Run |
  |---|---|
  | Documentation or prompts | `tests/smoke.sh --docs-only` |
  | Controller, batch or proof changes | `tests/controller.sh` |
  | Anything in `core/` | `cargo clippy --release --locked --manifest-path core/Cargo.toml -- -D warnings`, `cargo test --release --locked --manifest-path core/Cargo.toml`, `tests/core.sh`, `tests/writers.sh`, `tests/state.sh` |
  | `status`, `report` or `stale` | `tests/core.sh` |
  | A command that changes the state, or a file in `templates/` | `tests/writers.sh`, `tests/state.sh` |
  | `packaging/release.sh`, `tests/all.sh`, `tests/text-only.sh`, the pre-push hook | `tests/release.sh` (the smoke test runs it too) |

  `ONLY=<name>` limits `tests/writers.sh` and `tests/state.sh` to one case. `tests/state.sh` runs as many tests at once as there are
  processors; `JOBS=<n>` sets the number. A test there must not need what another one left. When it looks at fractions of a
  second or starts many commands itself, add it to `ALONE` in that file.
- `tests/writers.sh` compares with recordings of 0.8.1. When a command differs on purpose, put the lines and the reason in
  `tests/writers/<case>.meant`; do not record again. New behaviour gets a test in `tests/state.sh`.
- The logic is in `core/`; `scripts/lbo.sh` and `scripts/loop.sh` only find the program and start it. State files are changed only
  through `Store` in `core/src/store.rs`, and never by telling an agent to edit one. A new Rust package needs the author's approval first.
- Keep `SKILL.md` at 300 lines and 2,600 words or fewer (the smoke test checks both). It is
  loaded on every invocation, so it holds only what every iteration needs. Put anything tied to
  one moment (starting a requirement, closing it, intake) in that moment's file under
  `references/`, boilerplate in `core/text/` or `templates/`, and next-step guidance in the
  output of the command that already runs there.
- When behaviour changes, update the diagrams and tables in `docs/` and the reference file that
  covers it in the same change.
- Keep graphify use code-only. Nothing in this skill should trigger a model call through it.
- Add a line to `CHANGELOG.md`.
- The optional push hook (`git config core.hooksPath .githooks`) checks the pushed diff for whitespace.
  It also runs `tests/smoke.sh --docs-only` when the clean checkout matches. It never launches the full suite.
- `CI` runs on Linux for every push to `main`, tag and pull request: the smoke test, after a Rust build; the Rust program
  with `clippy`, `cargo test`, `tests/core.sh`, `tests/writers.sh` and `tests/state.sh`; ShellCheck
  at warning level; and a check that the version in `SKILL.md`, the changelog, the README and the tag agree. It warns when the Homebrew tap still serves an older version.
  In a pull request that changes only texts, the job of the Rust program leaves its steps out and reports success; on `main` it never does.
- Changes reach `main` only through a pull request with those four `CI` jobs green. Direct and force pushes are refused.
- **The macOS check that counts is the local one:** `tests/all.sh` on the release tree. `CI macOS` repeats it on GitHub after a merge and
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
| `docs/commands.md` | Each command: what it does, when, an example. `lbo help <command>` prints its section | Every command has a section |
| `docs/usage.md` | A normal day, usage readings, where files are | |
| `docs/unattended.md`, `docs/troubleshooting.md` | Running without a person; problems and fixes | |
| `CONTRIBUTING.md`, `docs/releasing.md` | Working on lbo; publishing a version | Every reference file, in the layout below |
| `SKILL.md`, `references/` | What the agent running lbo reads. Never send it to `docs/` | Size limits, every command |

It also checks internal links. Update affected documentation with the change. No review stamp is required.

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
| [`scripts/lbo.sh`](scripts/lbo.sh) | The launcher of `lbo`: finds the Rust program, builds or downloads it for `setup`, and starts it |
| [`scripts/loop.sh`](scripts/loop.sh) | The launcher of `lbo-loop` |
| [`core/`](core/) | The Rust program, `lbo-core`: every command and the unattended driver |
| `core/src/cmd/` | One module for each command or group of commands; `mod.rs` lists them all, `drive/` is `lbo-loop` |
| `core/text/` | The long texts compiled into the program: `commands.txt` (what `help` prints), the role contracts and the help of `lbo-loop` |
| `core/src/front.rs`, `view.rs` | What surrounds every command (lock, notes, refresh), and what a person sees in a terminal for the plain lines that agents get |
| `core/src/context.rs`, `git.rs`, `config.rs`, `owner.rs`, `sys.rs` | Folders and the project; git; settings and role-file locks; which session owns work; the only `unsafe` code |
| `core/src/exec.rs`, `proof.rs`, `landing.rs`, `content.rs`, `check_lines.rs` | Running checks, what has passed on which content, and landing |
| `core/src/check_sandbox.rs`, `outside.rs` | The sandbox for the checks of an unattended loop, and the checks that the person approved to run outside it |
| `core/src/roles.rs`, `install.rs`, `survey.rs`, `runtime.rs` | Role agents and their files, `setup`, what `init` and `doctor` find, provider sign-in |
| `core/src/main.rs`, `args.rs` | The list of commands; the options and JSON they are given |
| `core/src/folders.rs`, `model.rs`, `locate.rs` | Every path to a state file; one type per state file, unknown fields kept; the field a JSON error is about |
| `core/src/store.rs`, `process.rs` | The lock, and the one way to save: whole files, and several together through a journal; whether a process has ended |
| `core/src/work.rs`, `checks.rs`, `paths.rs` | `start`, `finish`, `handoff`, `tasks`; checks that are running; whether two tasks may write the same files, and whether a check names the main checkout |
| `core/src/requirement.rs` | `next`, `feature`, `gate`, `close`, `park`, and what `land` and `rollback` record |
| `core/src/intake.rs`, `decisions.rs` | `request`, `accept`, `backlog`, `map-seed`, `map-set`; `decide` |
| `core/src/driver.rs`, `ledger.rs`, `quota.rs`, `calibration.rs` | `loop` and usage readings; runtimes, their quota ledgers and usage windows; what is used and whether more work fits; the estimates and what corrects them |
| `core/tests/quota_sequences.rs` | Random sequences of quota commands against a model of the real usage; `cargo test` runs it, `SEEDS=600` runs more |
| `core/src/status.rs`, `report.rs`, `stale.rs`, `time.rs` | `status`, `report` and `stale`; the clock |
| [`templates/config.json`](templates/config.json) | Global config: plan size, model names, caps |
| [`templates/board.json`](templates/board.json) | Per-project task board: loop status, active tasks, calibration, telemetry |
| [`templates/backlog.json`](templates/backlog.json) | The empty backlog that commands read when a project has none yet |
| [`templates/draft.json`](templates/draft.json) | Format of the requirement draft the Analyst writes for `add` |
| [`assets/logo.svg`](assets/logo.svg) | The project logo |
| [`packaging/build-core.sh`](packaging/build-core.sh) | Builds the ready-made files of the Rust program, with license notices and checksums |
| [`packaging/release-files.sh`](packaging/release-files.sh) | Tests those files, adds them to a release without replacing any, and checks a release is complete |
| [`packaging/release.sh`](packaging/release.sh) | Publishes a version in one command: checks, tag, files, Homebrew; `tests/release.sh` tests it with stand-ins |
| [`packaging/homebrew/`](packaging/homebrew/) | The Homebrew formula template, and `bump.sh`, which writes the formula for a released version into the tap |
| [`tests/smoke.sh`](tests/smoke.sh) | Smoke test of the commands, with stub CLIs on a throwaway home directory and repo, and of the documentation; also run by CI |
| [`tests/all.sh`](tests/all.sh), [`tests/text-only.sh`](tests/text-only.sh) | Every check of this machine in one command, with a record of what has passed; whether a change is only of texts |
| [`tests/core.sh`](tests/core.sh), `tests/core/` | Compares `status`, `report` and `stale` with output recorded from the earlier shell version on sample projects |
| [`tests/writers.sh`](tests/writers.sh), `tests/writers/` | Compares the commands that change the state with recordings of 0.8.1: output, exit code and every state file. `<case>.txt` is a recording, `<case>.meant` the lines that differ on purpose, with reasons |
| [`tests/state.sh`](tests/state.sh) | What recordings cannot show: commands at the same time, killed commands, damaged and unknown content, loops sharing an account, and the commands added in 0.9.0 |
| [`tests/overnight.sh`](tests/overnight.sh) | What an unattended loop needs before nobody watches it: attacks by a dishonest session, checks in the sandbox, landings by the driver |
| [`tools/code.sh`](tools/code.sh) | For work on lbo: lists the parts of a file and prints one, so nobody reads a long file whole |
| [`docs/`](docs/) | The guides for a person |
| [`AGENTS.md`](AGENTS.md) | Rules for an agent that changes lbo itself (`CLAUDE.md` only points to it) |
| [`CHANGELOG.md`](CHANGELOG.md) | What changed in each version |
| [`LICENSE`](LICENSE), [`COMMERCIAL.md`](COMMERCIAL.md) | PolyForm Noncommercial 1.0.0; how to get a commercial license |
