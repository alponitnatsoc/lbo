# Roles: which ones run, switching them, running one as a step

Read this for `roles`, for `run <role>`, and when the user asks to switch a role on or off.
How each closing step runs is in `references/closing.md`.

## The roles

Full contracts are in the installed agent files and are copied into every brief.

| Role | Tier | Does | Never |
|---|---|---|---|
| Orchestrator (you) | Standard | Board, quota gate, dispatch, records | Reads source, writes code, runs tests, designs |
| Worker | Standard | One task inside its `writes`, its new test alone, its own check once, one commit | Other files, the main checkout, the full suite, more than `check_runs_max` check runs, reading a log while its check runs, refactors, weakening a test or a guard |
| Verifier | Fast | Runs given commands through `lbo.sh exec`, reports pass, fail or timeout and each duration | Edits, fixes, re-runs of passing checks or of a timeout |
| Architect | High | Bounded preparation or spec chunks; conflict rulings; conformance verdict; review of a last-round fix | Code, shell, tests, debugging, re-opening decisions |
| Merger | Standard | Merges task branches (parallel path only) | Rewrites, guessed conflict fixes, pushes |
| Analyst | Standard, high effort | Request to requirement draft; impact on the map and other requirements | Code, design, dropping or changing an existing requirement on its own |
| Test Validator | Standard | Proposes which tests to add, keep, rewrite, remove; marks tests over 60 s as `SLOW` | Running or editing tests; removal without the user's yes |
| Diagnostician | Standard, high effort | Root cause of one failing check, as a short finding | Fixing, weakening tests, test-only fixes for a product cause |
| Security, Performance | Standard, high effort | Findings on one requirement's diff, own concern only | Edits, other concerns |
| Docs | Fast | Changelog and user notes for one finished requirement | Code or test changes |
| Decider | Standard, high effort | Unattended runs only: one question for the person, answered from the project's goals, logged | Crossing a hard limit (`references/unattended.md`); code, checks, questions |

Every role is one dispatch with one responsibility and a reply of 10 lines or fewer. Its real
output goes to a file under `findings/`. Never combine roles in a dispatch, and never give a
role another role's output unless `references/closing.md` says so.

## Which roles run

`lbo.sh roles <item>` is the answer. It applies, in order: the item's own setting, the project's
setting, the global config, the default.

| Role | Default rule | Meaning |
|---|---|---|
| Analyst | `always` | Every `add` |
| Architect | `large` | `L` items, and conflicts found by `add` |
| Test Validator | `medium` | `M` and `L` items |
| Diagnostician | `on_fail` | When a check fails or is intermittent |
| Security, Performance | `tagged` | Items tagged with that concern |
| Docs | `off` | Until the project switches it on |
| Decider | `unattended` | Only when `loop.sh --unattended` set `loop.autonomy` to `decide` |

Rules are `always`, `medium`, `large`, `tagged`, `on_fail`, `off`. To change them:

- One item: `lbo.sh backlog set <id> '{"roles": {"security": true, "validator": false}}'`.
- One project: `lbo.sh backlog project '{"roles": {"docs": "always"}}'`.
- Everywhere: `"roles": {"<role>": {"run": "...", "tier": "t2", "effort": "high", "turns": 20}}`
  in `config.json`, then `lbo.sh setup` so the agent files match.

Both replace the whole `roles` setting, so name every role that should stay switched; `null`
removes it. When the user asks to enable, disable, or change a role, do that and show
`lbo.sh roles <item>`.

## Running one role as a step (`run <role> [item]`)

`run <role> [item]` dispatches a role once regardless of its rule. Wrap it like a task:
`lbo.sh brief <id> <role>`, `lbo.sh start <id> <role>`, dispatch,
`lbo.sh finish <id> <role> <status> [actual_pct]`, with the same id throughout. `start` adds
the step's estimate to the ledger (one task of its tier touching one file), shows it in
`lbo.sh status`, and lets `lbo.sh stale` watch it. It refuses
a step that does not fit the quota or passes `max_parallel`. What the role produces and what you do with it is in `references/closing.md`.

`run validator` with no item audits the whole suite: one dispatch per test file, largest first,
each as its own step and quota check. Stop when the user says so.
