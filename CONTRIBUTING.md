# Contributing to lbo

Issues and pull requests are welcome. By opening a pull request you agree that your contribution
may be distributed under this project's license and under the commercial licenses its author
grants. Before opening a pull request:

- Run `tests/smoke.sh`; it needs only `git` and `jq`, and takes about a minute.
- After a change to `status`, `report` or `stale`, change the Rust and the shell version together, build,
  and run `tests/core.sh` and `tests/core.sh --shell`. Rust changes must pass `cargo clippy` with
  warnings as errors, and a new package needs the author's approval first.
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
  ShellCheck (when installed) and `tests/smoke.sh` before every push, and `clippy` and `tests/core.sh` when the push
  changes the Rust program or the scripts.
- `CI` runs on Linux for every push to `main`, tag and pull request: the smoke test, the Rust build with `clippy` and
  `tests/core.sh`, ShellCheck at warning level, and a check that the version in `SKILL.md`, the changelog, the README and
  the tag agree. It warns when the Homebrew tap still serves an older version.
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
| [`scripts/lbo.sh`](scripts/lbo.sh) | Helper: setup and readiness (`setup`, `check`, `doctor`, `init`), worktrees and briefs, task and step state (`start`, `finish`, `stale`), running checks (`exec`, `watch`), closing order (`gate`), file-lock and test-change checks (`diffcheck`, `testdiff`), intake and map (`impact`, `accept`, `map-seed`, `map-set`, `coverage`, `roles`), landing, checkpoints and parking (`land`, `rollback`, `park`), graph lookups, usage readings |
| [`scripts/loop.sh`](scripts/loop.sh) | Unattended driver: one fresh session per step, waits for window resets, stops hung sessions; `--unattended` lets the Decider answer for you |
| [`core/`](core/) | The Rust version of `status`, `report` and `stale`; `lbo.sh` calls it when it is installed |
| [`templates/config.json`](templates/config.json) | Global config: plan size, model names, caps |
| [`templates/board.json`](templates/board.json) | Per-project task board: loop status, active tasks, calibration, telemetry |
| [`templates/draft.json`](templates/draft.json) | Format of the requirement draft the Analyst writes for `add` |
| [`assets/logo.svg`](assets/logo.svg) | The project logo |
| [`packaging/build-core.sh`](packaging/build-core.sh) | Builds the ready-made files of the Rust program, with license notices and checksums |
| [`packaging/release-files.sh`](packaging/release-files.sh) | Tests those files, adds them to a release without replacing any, and checks a release is complete |
| [`packaging/release.sh`](packaging/release.sh) | Publishes a version in one command: checks, tag, files, Homebrew; `tests/release.sh` tests it with stand-ins |
| [`packaging/homebrew/`](packaging/homebrew/) | The Homebrew formula template, and `bump.sh`, which writes the formula for a released version into the tap |
| [`tests/smoke.sh`](tests/smoke.sh) | Smoke test of the scripts, with stub commands on a throwaway home directory and repo, and of the documentation; also run by CI |
| [`tests/core.sh`](tests/core.sh), `tests/core/` | Compares the Rust and shell versions with recorded output on sample projects |
| [`tools/code.sh`](tools/code.sh) | For work on lbo: lists the parts of a file and prints one, so nobody reads a long file whole |
| [`docs/`](docs/) | The guides for a person |
| [`AGENTS.md`](AGENTS.md) | Rules for an agent that changes lbo itself (`CLAUDE.md` only points to it) |
| [`CHANGELOG.md`](CHANGELOG.md) | What changed in each version |
| [`LICENSE`](LICENSE), [`COMMERCIAL.md`](COMMERCIAL.md) | PolyForm Noncommercial 1.0.0; how to get a commercial license |
