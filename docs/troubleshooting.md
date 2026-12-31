# Troubleshooting

[Back to the README](../README.md)

| Symptom | Fix |
|---|---|
| `doctor` says `ready: no` | Run the commands it lists under `to fix:`. `lbo.sh init` does the project's part and prints what is still missing |
| `this needs lbo's Rust program, which is missing or older than its source` | Nothing was changed. Run `lbo setup` (Homebrew: `brew reinstall lbo`). [What works without it](setup.md#the-rust-program) |
| `graph: stale` warning | `lbo graph update` (code only, no model). Lookups also refresh a stale graph on their own, and `lbo graph hook` keeps it fresh on every commit |
| Agents not found, or wrong model | `lbo.sh setup` (also after editing `config.json`) |
| Permission prompts on `~/.agent-orchestrator` | `lbo.sh setup --settings` |
| Loop stopped with `HALT` | `lbo.sh status` shows the reason in the first line. Once it is settled: `lbo.sh loop run`, then `resume` |
| Leftover worktrees | `lbo.sh clean` (branches are kept). Those under `kept/` have work that is saved nowhere else: take what you need, then remove them with the command that `lbo.sh doctor` shows |
| `status` or `doctor` says `UNFINISHED` | A landing or a rollback was stopped halfway. Run the command it names; it finishes the rest |
| `rollback` says that lines or files like it are still there, but you see that nothing of it is left | Later work can have a line in common with it. `lbo.sh rollback <id> --done` records it as undone and changes nothing in git |
| A test fails only sometimes | It is treated as a failure, not as flaky: the Diagnostician runs, and the fix is checked with the full command that failed, twice. Apart from that, checks run once; a requirement may ask for two runs of the full suite, and then it happens once, at `VERIFY` |
| `loop.sh` stops at once: "permission rules must allow both paths of the lbo script" | Add the lines it prints to `permissions.allow` in `~/.claude/settings.json` and run it again |
| `lbo-loop claude codex` never uses one of them | Its log says why: not installed, not logged in, three failed sessions, or no room. Log in in another terminal; the loop notices it before the next session, or when its wait is over |
| `loop.sh`: "another session still works on this project" | Two sessions would change the same project at once. End the other one, or finish what `lbo.sh status` lists as running |
| `land` says that a requirement `adds or changes agent files` | The project has [`clean_repo`](setup.md#settings) on. The message says how to take them out. If you want the file after all, turn the setting off (`lbo.sh backlog project '{"clean_repo": null}'`) and land again |
| A requirement is `PARKED` after an unattended run | `lbo.sh report` gives the reason; its work is on `lbo/<id>/integration`, that of an unfinished task on `lbo/<id>/<task>`, and its board in `parked/<id>.board.json`. Decide, then `lbo.sh backlog requeue <id>` and `next <id>` |
| There are branches under `lbo-old/<id>/` | Work from before a requirement was parked that was not merged yet, or that conflicted with your branch when it started again. lbo never deletes them: take what you need, then `git branch -D` them |
| A landed requirement turns out wrong | `lbo.sh try <id> --before` opens the version without it, to confirm. `lbo.sh rollback <id>` reverts it locally (`--reset` when nothing landed after it and it was not pushed). It becomes `ROLLED_BACK` and does not start again by itself; `lbo.sh backlog requeue <id>` lets it |
| `next` refuses to start a requirement | It says why: another requirement is still on the board, the item waits on others, is already `ACTIVE`, or needs an update (`add <id>`) |
| A finished agent still shows as running, or wakes up again | The orchestrator stops each agent once its result is recorded, agents never reply with a command still running (`BACKGROUND: none`), and a resumed agent whose task is no longer `IN_PROGRESS` stops without changes. `finish` refuses `DONE` while that task's check still runs |
| An agent wants to change or remove an existing test line | `lbo.sh testdiff` lists it and the skill asks you first, once: lines you approved are not listed again unless they change later. Adding tests needs no approval |
| Not sure which closing step is next | `lbo.sh gate` |
| `not inside a git repository` | Run from the repository itself, not a parent folder; the message names the one it found |
| A task shows `IN_PROGRESS` but nothing is happening | `lbo status` marks it `ORPHAN` when the session that started it has ended. `lbo recover` puts it back (`PAUSED` with its commits to verify when it left work, so nothing is redone); the orchestrator also runs it at every start-up. For a live but silent agent, `lbo.sh stale` confirms it: stop that agent, then `resume`. If it says `CHECKING` or `SLOW`, a check is running: leave it, `lbo.sh watch` shows its progress |
| A check ends with exit 124 (`TIMEOUT`) | `exec` stopped it after `check_quiet_min` with no output or past its time limit. It is treated as a failure and diagnosed, not re-run |
| `exec` says `no check was run` | The requirement has no worktree yet (run the `lbo.sh wt` command it names), or several are in use: call it from inside the right one. It does not test your checkout instead, because the change is not there |
| `exec` says `nothing sets NAME` | The check uses a variable that is not set where the agent runs, and would have run with a part missing. Set it (`export NAME=...`) before you start the session or the loop. When empty is meant, write `${NAME:-}` in the check: `lbo.sh backlog set <id> '{"checks": [...]}'` before the requirement starts |
| A requirement is parked, or a task is `BLOCKED`, because a command was refused | The runtime did not allow it and the task needs it. Allow it in the runtime's settings or do that step by hand, then `lbo.sh backlog requeue <id>` when it was parked. To make a file executable no permission is needed: `lbo.sh commit ... --executable <file>` |
| `HALT` with `BLOCKED: sandbox` | A write to git or to lbo's state was refused, so nothing can go on. Give the runtime write access to the repository and to `~/.agent-orchestrator`, then `lbo.sh loop run` and `resume` |
| Long test runs | `lbo.sh watch` shows each run against its usual time. Workers run a new test alone and the task's check once; the whole suite runs at `VERIFY`. Tests over 60 s are listed by the Test Validator |
| `start` refuses a task | It is already running, waits on another task, or shares files with a running one. Check `lbo.sh status` before dispatching again. With exit code 75, `max_parallel` agents run already or it does not fit the quota now: the message has the figures. If they are too high, `lbo.sh usage <pct> [reset]` with the figure from `/usage`. "Even an empty window" means the task must be split. "The Decider reads the changed tests": start it when that step has ended |
| `park` refuses | It says why. A `DONE` requirement has nothing to park; one that has landed is closed or rolled back instead. When unfinished work cannot be committed (a commit hook refuses it, or the worktree is on another branch), nothing is removed: commit it by hand in the folder it names, then park again |
| `another lbo command ... has been writing the state for over a minute` | Commands that change the state take turns. Nothing was changed: try again. If no `lbo` command is running, remove the lock file the message names. The lock of a command that was killed needs nothing from you: the next one clears it |
| A command or session was killed halfway | Run the command again. A change is saved whole or not at all, or the next command finishes it ([how](how-it-works.md#how-state-is-written)); `close` run twice archives nothing twice |
| `... is damaged or not in the expected form: at tasks[1].est_pct` | A state file was edited by hand or cut off. The message names the file, the field and the line; nothing was changed. This is the one case for editing a state file: stop all sessions, keep a copy, and correct that field. `map-set` keeps the previous map in `map.json.bak` |
| `report` shows no quota, or the gate seems blind | No automatic reading on your plan: `lbo.sh usage <pct>` with the figure from `/usage` |
| The skill does not appear in Codex | Type `$`, not `/`; open a new session after `lbo.sh setup`; start Codex inside the repository |
| Codex cannot write the state | Start it with `codex --add-dir ~/.agent-orchestrator`, or add that folder as a writable root |
| An old session behaves differently after an update | Sessions keep the instructions they started with; open a new one and `resume` |
