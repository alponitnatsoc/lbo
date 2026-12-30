# Troubleshooting

[Back to the README](../README.md)

| Symptom | Fix |
|---|---|
| `doctor` says `ready: no` | Run `lbo.sh init`; it prints what is still missing |
| `graph: stale` warning | `lbo graph update` (code only, no model). Lookups also refresh a stale graph on their own, and `lbo graph hook` keeps it fresh on every commit |
| Agents not found, or wrong model | `lbo.sh setup` (also after editing `config.json`) |
| Permission prompts on `~/.agent-orchestrator` | `lbo.sh setup --settings` |
| Loop stopped with `HALT` | `lbo.sh status` shows the reason in the first line |
| Leftover worktrees | `lbo.sh clean` (branches are kept) |
| A test fails only sometimes | It is treated as a failure, not as flaky: the Diagnostician runs, and the fix is checked with the full command that failed, twice. Apart from that, checks run once; a requirement may ask for two runs of the full suite, and then it happens once, at `VERIFY` |
| `loop.sh` stops at once: "permission rules must allow both paths of the lbo script" | Add the lines it prints to `permissions.allow` in `~/.claude/settings.json` and run it again |
| A requirement is `PARKED` after an unattended run | `lbo.sh report` gives the reason; its work is on `lbo/<id>/integration` and its board in `parked/<id>.board.json`. Decide, then set the item back to `PENDING` and run `next <id>` |
| A landed requirement turns out wrong | `lbo.sh try <id> --before` opens the version without it, to confirm. `lbo.sh rollback <id>` reverts it locally (`--reset` when nothing landed after it and it was not pushed). It becomes `ROLLED_BACK` and does not start again by itself |
| A finished agent still shows as running, or wakes up again | The orchestrator stops each agent once its result is recorded, agents never reply with a command still running (`BACKGROUND: none`), and a resumed agent whose task is no longer `IN_PROGRESS` stops without changes. `finish` refuses `DONE` while that task's check still runs |
| An agent wants to change or remove an existing test line | `lbo.sh testdiff` lists it and the skill asks you first, once: lines you approved are not listed again unless they change later. Adding tests needs no approval |
| Not sure which closing step is next | `lbo.sh gate` |
| `not inside a git repository` | Run from the repository itself, not a parent folder; the message names the one it found |
| A task shows `IN_PROGRESS` but nothing is happening | `lbo status` marks it `ORPHAN` when the session that started it has ended. `lbo recover` puts it back (`PAUSED` with its commits to verify when it left work, so nothing is redone); the orchestrator also runs it at every start-up. For a live but silent agent, `lbo.sh stale` confirms it: stop that agent, then `resume`. If it says `CHECKING` or `SLOW`, a check is running: leave it, `lbo.sh watch` shows its progress |
| A check ends with exit 124 (`TIMEOUT`) | `exec` stopped it after `check_quiet_min` with no output or past its time limit. It is treated as a failure and diagnosed, not re-run |
| Long test runs | `lbo.sh watch` shows each run against its usual time. Workers run a new test alone and the task's check once; the whole suite runs at `VERIFY`. Tests over 60 s are listed by the Test Validator |
| `start` refuses a task | It is already running, waits on another task, or shares files with a running one. Check `lbo.sh status` before dispatching again |
| `another lbo command ... has been writing the state for over a minute` | Commands that change the state take turns. Nothing was changed: try again. If no `lbo` command is running, remove the lock file the message names |
| `report` shows no quota, or the gate seems blind | No automatic reading on your plan: `lbo.sh usage <pct>` with the figure from `/usage` |
| The skill does not appear in Codex | Type `$`, not `/`; open a new session after `lbo.sh setup`; start Codex inside the repository |
| Codex cannot write the state | Start it with `codex --add-dir ~/.agent-orchestrator`, or add that folder as a writable root |
| An old session behaves differently after an update | Sessions keep the instructions they started with; open a new one and `resume` |
