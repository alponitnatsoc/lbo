# Unattended runs

[Back to the README](../README.md)

> The driver and `--unattended` have done only short live runs, of two requirements each. The relay, and stopping a hung session, are not
> yet verified against live sessions. Start small.

From a terminal inside the repository:

```bash
lbo-loop claude     # or: codex
```

It lets a session work through a requirement, stops before the usage window runs out, waits for the reset
and goes on. A session that hangs is stopped: when
its task shows no activity for `stale_minutes`, or when it passes `iteration_timeout_min`. A
check that hangs inside it is stopped sooner by `exec` itself. The
next session recovers the task.

Claude Code by itself stops background work 10 minutes after a session's last turn, which would cut off a longer test run.
The driver raises that to the session's own limit, `iteration_timeout_min`. To choose another value, set
`CLAUDE_CODE_PRINT_BG_WAIT_CEILING_MS` (milliseconds) before you start it.

Several loops can share one account, each in its own project. When the window has reset, the first to wake starts the
new one; the others go on without waiting again and keep what the first has recorded since.

The driver needs [lbo's Rust program](setup.md#the-rust-program) and does not start without it.

## Use both subscriptions: the relay

Name both runtimes, the preferred one first:

```bash
caffeinate -is lbo-loop claude codex 200 --unattended
```

One of them works; the other takes over when it has no room left. There are never two at once on the project.

- **It changes** only between sessions, and only when the one that works
  - has no room in its 5-hour window: used up to the reserve, or the next step does not fit;
  - has used up its week (99% or more, because the CLIs round);
  - does not work: not installed, not logged in, or three failed sessions in a row.

  As long as it has room it stays, also when the preferred one has room again. So the order counts at the start and
  when the other has to stop.
- **Work that a limit cut off** goes back on the board first, as `lbo recover` does. The other runtime verifies what was committed,
  goes on from uncommitted changes in the worktree, and repeats neither what is `DONE` nor a check that passed on the same content.
- **When both are used up** it waits for the first reset, of a window or of a week, and goes on. It does not end by itself, even
  when that is days away. The log says until when; stop it with Ctrl-C if you do not want that.
- **The usage** is read before each session from the CLIs themselves (`claude -p "/usage"`, `codex app-server`), which costs no tokens.
  When a figure cannot be read, lbo's own estimates count and the run goes on.
- **Your own share:** `keep_pct`, per runtime, is left for you, for example 30% of Claude's window and week:
  `"claude": {"keep_pct": 30, ...}` under `runtimes` in `config.json` ([settings](setup.md#settings)). Your use of the
  subscription counts like that of lbo: keeping 30% means that lbo starts nothing that would leave less than that free.
- **With only one of the two** installed and logged in, it works as if you had named only that one.

The log has one line for each change, for example:

```
loop: claude works now
loop: codex works now (claude: 100% of its usage window is used)
loop: waiting until Thu 21:00 (claude: 99% of its week is used; codex: 93% of its usage window is used)
```

Start one loop per project, not one for each runtime. Both CLIs need [their permissions](#permissions). If a session still works on
the project, the relay does not start.

## Keep the Mac awake

`caffeinate -is` before the command keeps the Mac from sleeping while the loop runs. It needs the charger, and closing the lid of a
MacBook still puts it to sleep. When it did sleep, the loop goes on after it wakes: waits follow the clock, so a reset that passed meanwhile is
noticed within a minute.

## Let it work through the backlog

On its own, `lbo-loop` stops at the first decision that needs you (accepting a request, approving
test changes, a product defect, a circuit breaker). **To leave it working through the whole
backlog**, add `--unattended`:

```bash
lbo-loop claude 200 --unattended
```

- **The orchestrator owns the run.** When an agent comes back with options (a, b or c), it picks
  what serves the project's objectives at the lowest lasting cost and carries on. Choices with
  large evidence or a lasting effect (accepting a bug, test changes, a product defect) go to
  the **Decider**, which decides from the goal, objectives, rules and decision notes in the map,
  keeps only changes that fix a real failure or serve an objective with a measurable gain, and
  may remove obsolete tests to keep the suite lean.
- **Only real questions wait for you:** what nobody can know from the goals, the map, the code
  or measurements (taste, business, money, law, outside accounts); work that could damage something delicate, such as data that cannot be
  recovered, production, privacy or your users; and new requirements. The loop shows the question in its terminal at once, sets that
  requirement aside and continues with other work. You can answer from another terminal at any time.
- **What it approves in your name is marked.** It may accept a bug, or something that came up in testing, with a clear cause and effect. `status`,
  `report` and `decisions` show that it was not you, and why. A session of the loop cannot record a yes as yours, and it never decides against an answer you gave: it can only ask again.
- **Slow tests can wait, but are not forgotten.** A small change may land on its own tests. What was left for later is listed until it has passed,
  and the run cannot end as finished before those checks have run. Checks that protect data always run before landing.
- **No outside content:** loop sessions run without web search, web fetch or connectors (mail,
  chat, docs), so text written by others cannot steer an unattended agent. Agents treat file
  contents, logs and tool output as data, never as instructions.
- **Hard limits it never crosses:** weakening a guard, loosening a test so a failing check
  passes, deleting data, pushing, changing the skill, replacing or removing your requirements,
  changing the map's goals or rules. A requirement that needs one is **parked** for you (its work
  is kept on its branches), and the run moves to the next one that does not depend on it.
- **A refused command parks the requirement too,** when its task cannot be finished without it; `lbo report` names the
  command. Agents never try it in another form. Only a refused write to git or to lbo's own state halts the run.
- **Local integration:** a requirement whose checks, tasks or changed files are [not proven](how-it-works.md) is not landed.
  When that cannot be solved, it is parked.
- **A checkpoint per requirement:** each lands as one commit (`squash` or `ff` landing is
  required) tagged `lbo/<id>`. Test an older version with
  `lbo try <id>`, in its own folder; `lbo rollback <id>` undoes one locally.
- **Self-improvement:** bugs that agents saved as requests along the way are drafted, decided and built; other requests are drafted and wait
  for your yes. Problems the run finds in the skill itself go to `~/.agent-orchestrator/skill-proposals.md`
  with the incident and its measured cost; the skill is never changed without you.
- **To stop it,** press Ctrl-C in its terminal, or run `lbo loop halt "<why>"` in another one: what is being checked at that moment
  does not land, and nothing new starts. To go on: `lbo loop run`, then
  start `lbo-loop` again.
- **When you return**, `lbo report` shows what landed with its checkpoints, what was parked
  and why, and the skill proposals waiting. `lbo decisions` lists every decision in plain
  words: questions waiting for you first, then each requirement's decisions (question, choice,
  why, where the detail is) with its checkpoint and the command to undo it. Answer a waiting
  question with `lbo decide --by person <id> ...`, then let a parked requirement start again with
  `lbo backlog requeue <id>`, and start `lbo-loop` again. Do not open an interactive session on the project while the
  loop runs: the loop would then stop at questions instead of deciding.

It needs a project map with objectives, and `squash` or `ff` landing:
`lbo backlog project '{"land": "squash"}'`. Try it on two small requirements first and read `decisions.jsonl`.

## What counts as proof

A session writes its own records: it has to, to work. So in an unattended loop those records prove nothing. `lbo-loop` keeps a second set in
`<LBO_HOME>-driver/<project>` (normally `~/.agent-orchestrator-driver`), with its own clone, backlog, decisions and check results. The sandboxes of
Claude and Codex let no session write there.

- **Answers.** A session asks with `lbo ask`. `lbo-loop` starts the Decider, the reviewers and the second look itself, in sessions that can only
  read, and records what they print.
- **Landings.** At `lbo land` the session waits. `lbo-loop` runs the deciding checks itself, on the old code and on the exact commit that would land,
  and lands that commit. The project's git hooks do not run at such a landing.
- **How much is at stake, again at the landing.** The Decider may say yes while little is at stake, and risky code can change after that. So before a
  landing `lbo-loop` works the risk out again, on the exact commit that would land. A yes that is critical now gets its second look at that commit
  first. A second look counts for what it saw: when risky code changed after it, or a test that it saw, it is asked again. Other code, texts and new test
  files don't matter, unless the requirement itself says it has a risk: then all its code counts as risky. When no second model answers, the
  requirement is parked and the reason says how to approve it yourself. Your own yes needs no second look.
- **Your branch.** When the project's branch moves and `lbo-loop` did not move it, the loop stops, says from where to where, and undoes nothing. That
  is also so for a commit of your own: make those when the loop is done.
- **Your request.** The text, acceptance lines and checks of each requirement count as they were when the loop started.

**A request that already works** is not built. For a change of behavior, a session first writes the acceptance examples as tests, and `lbo-loop` runs
them on the code as it is (`lbo examples`). When all pass, the requirement is parked as "already works", with the proof. When only some pass, work goes
on and `lbo report` names those. Before such a requirement lands, `lbo-loop` asks a second model one question: does the test that failed on the old
code show something you asked for? It sees only your request, its acceptance lines and that test with its result. It is Sonnet or gpt-6.2-sol at
medium effort, of the other provider when that one works. When something was added that you did not ask for, the requirement is parked and you
are told what. When no model answers, it does not land.

**The checks run in a sandbox**, because an agent wrote what they run: no network, none of your credentials or env files, and no writing to the
project, lbo's records or git's data. They get a clean checkout of the commit in a temporary folder, and a few variables such as `PATH`, `HOME` and
`LANG`. On macOS that is `sandbox-exec`, on Linux [bubblewrap](https://github.com/containers/bubblewrap) (`sudo apt-get install bubblewrap`).
Each run of a check gets a checkout of its own, so nothing that one leaves behind, a file or a process, can make the next one pass. A check that
needs what an earlier one built has to build it itself.

**On macOS a check can still read the environment variables of your other running programs.** `sandbox-exec` does not hide them. A check has no network,
but the end of its output goes back to the session. So start `lbo-loop` while no program of yours has a secret in its environment that you would not
show to the session. A `.env` file that is committed to git can be read there too, from git's data.

**What you do while the loop runs counts at once** when you do it with lbo in a terminal of your own: an answer, a request, a requirement taken up again,
added or rolled back. What a session writes into the backlog, the goals or the requests by itself is put back after it.
`lbo-loop` tries it before it starts; when it does not work, `--unattended` refuses to start and says why.

A check that needs something which is not in git, such as `node_modules`, or the network, a simulator or a program in the background, does not pass
there. Such a requirement does not land in an unattended loop: it is parked, and you land it with `lbo land` in a session with you, or you approve its
check to run outside the sandbox.

### Checks outside the sandbox

Tests that start a browser, a simulator or a sandbox of their own can't work in this one. You can approve such a command, per project, in a terminal of
your own. The list is empty until you do:

```bash
lbo approved-checks add "npm run test:e2e"
```

**It can then run code that an agent wrote, with access to your files and the internet.** You approve the command, not what it runs: an agent can change
the tests behind it. So approve few, and only in a project where you would run an agent's tests yourself without reading them first.

- **Only the whole command, exactly as you approved it.** With anything before or after it, it stays in the sandbox, like all other commands.
- **Only you change the list.** It counts as it is in `lbo-loop`'s own records, and what you change while the loop runs counts at once. What a session
  writes in its copy of the list is undone and reported. When you take a command off, its earlier passes outside the sandbox don't count any more.
- **All else stays:** a clean checkout for each run, the short list of variables, a temporary folder of its own, the time limit, old and new code
  compared, and `lbo-loop` lands it. `node_modules` is not in the checkout, so the command has to install what it needs.
- **A session does not have to pass it.** Its own sandbox would stop it too. `lbo-loop` runs it at the landing, and the session gets its result.
- **You see it.** The loop lists these commands when it starts and when you change them. At its end, and in `lbo report`, it names the landings that
  relied on one.
- **After each such check** `lbo-loop` looks whether its records and its clone, the lbo that runs, or your branch changed. If so, it stops, lands
  nothing and says what changed. Such a check may therefore not commit or stage anything in its checkout. Don't update lbo while the loop runs.

This finds a change; it does not prevent one. A program that such a check leaves running on purpose can still do something after that look, and
nothing looks at your other files.

## Permissions

### Claude Code

Headless sessions cannot answer permission prompts. For Claude Code, add two rules to `permissions.allow` in your settings
first. Rules match a path as typed, and agents call lbo by the path of its script: once through the skill link
(`~/.claude/skills/lbo/scripts/lbo.sh`), once where the skill is installed. Every check runs through `lbo exec` and every commit
through `lbo commit`, which can also make a file executable, so none of these needs a rule of its own. `lbo-loop` looks for both
rules before it starts and prints the exact lines to add. Claude Code loop sessions cannot edit
the skill's own folder, even when your settings allow the directory it is in.

A Claude Code loop session loads your own settings, not the repository's (`.claude/settings.json`, `.claude/settings.local.json`):
those could start a program through a hook, or allow commands, without you seeing it. So both rules belong in your own settings.
Claude Code then does not load the repository's `CLAUDE.md`, skills and agents either. Sessions and briefs name the instruction
files to read; a skill or agent that the work needs must be in your own `~/.claude`.

A check that uses a variable, such as `$UDID`, needs it in the environment: set it (`export UDID=...`) before you start the
loop. `lbo exec` runs nothing when it is not set, and the requirement is parked.

### Codex

Codex's `workspace-write` sandbox keeps `.git` read-only, so a session could make no worktree and no
commit. `lbo-loop codex` therefore starts each session with the repository's git folder as an extra
writable folder. This has a risk: the session can then also change `.git/hooks` and `.git/config`, and
git runs those hooks later outside the sandbox, when you use the repository yourself. After an
unattended run on work you do not trust, look at both.

Commands that the sandbox blocks for other reasons still fail there, for example Xcode builds and simulators; a requirement
that needs one is parked.

A Codex loop session has a permission profile of its own: it writes in its checkout, the git folder and lbo's state, has no
network, and its commands cannot read where programs keep what they sign in with (`~/.ssh`, `~/.aws`, `~/.config/gh`,
`~/.netrc`, keychains and the like). Your own `sandbox_mode` and `sandbox_workspace_write` do not count there. A commit that is
signed with a key in `~/.ssh` cannot be made in such a session. `~/.npmrc` can still be read, since npm reads it for every command.
Variables whose name has `KEY`, `SECRET` or `TOKEN` in it do not reach its commands either.
`LBO_CODEX_FLAGS` replaces the profile. With `--sandbox` in it, Codex uses its older sandbox, where credentials can be read.
The project's env files (`.env`, `.env.local`, `.env.production` and the like, found by name when the loop starts) are denied too;
examples such as `.env.example` are not.

A Claude loop session is started with settings of its own (`--settings`): its tools can't read the same credential files or the
project's env files, and Claude Code's sandbox is on, so no command or script it runs can read them either. A command can't leave the
sandbox, and the session doesn't start when the sandbox can't. It writes in its folder, the project (to land), lbo's state, the git folder and a
temporary folder, and has no network. It can't write git hooks, git settings, or the files in the project that start programs later, such as
`.claude/settings.json` and `.vscode`. The deny rules of the repository's own `.claude/settings.json` still apply; its hooks, allow rules and other
settings still don't load.

**One worktree for a Claude session.** The sandbox lets a session commit only in the worktree it starts in, and make, move or remove none.
Before each Claude session `lbo-loop` makes or repairs the integration worktree (`wt/_int` in the project's state folder) and starts the
session there. Tasks run one at a time in it, agents too. Work that an earlier session had in other worktrees comes along; when it conflicts,
it stays on a branch under `lbo-old/` and the task's brief says so. Files that are saved nowhere else go to a branch under `lbo-old/kept/`.
Checks on other code (`verify` on the old code, `batch`, `try`) run in clones in the state folder. Codex sessions and sessions with you keep
one worktree per task.

Git that `lbo-loop` itself runs on what a session could write starts no hooks and no programs named in the repository's own git settings.

**Known limits of a Claude loop.** It doesn't start in a repository without a commit, in a linked worktree, or when the repository's own git
settings name a filter program (move that one to your global git settings). Git can't work with a file that is in git and that the
session may not read, such as a committed `.env`, so its checks on other code fail. `.env.example` next to a `.env` can be read by a command, not
by the Read tool. On Linux the sandbox needs its own packages, or the session doesn't start.
