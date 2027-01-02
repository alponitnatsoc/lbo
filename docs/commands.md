# Commands

[Back to the README](../README.md)

Every command, with what it does, when you need it and an example. `lbo help <command>` shows the same text in your terminal.

- [Two places to type](#two-places-to-type)
- [Which command, when](#which-command-when)
- [In the agent](#in-the-agent)
- In your terminal: [get started](#get-started), [see where things stand](#see-where-things-stand),
  [change something yourself](#change-something-yourself), [the code graph](#the-code-graph)
- [What the agents run](#what-the-agents-run)

## Two places to type

Run the skill inside Claude Code or Codex when you want an agent to interpret a request or build a requirement. Run `lbo` in a shell to inspect or manage the project state directly.

```mermaid
flowchart LR
    subgraph agent["In Claude Code or Codex"]
        A["/lbo add, /lbo next<br/>Codex: $lbo add, $lbo next"]
    end
    subgraph terminal["In your terminal"]
        T["lbo status, lbo report<br/>lbo decide, lbo rollback"]
        L["lbo-loop"]
    end
    A -->|"talks with you,<br/>starts agents"| W["Work gets done"]
    L -->|"opens agent sessions<br/>by itself"| W
    T -->|"looks things up,<br/>records, undoes"| S[("State of the project<br/>~/.agent-orchestrator")]
    W --> S
```

| | In the agent | In your terminal |
|---|---|---|
| You type | `/lbo ...` in Claude Code, `$lbo ...` in Codex | `lbo ...` |
| Who works | A model. It uses your quota | A program. No model, no quota |
| Use it to | Ask for something, have it built, answer questions | See progress, record an answer, undo, set up |
| `next` | Starts a requirement **and builds it** | Only puts it on the board. Nobody builds it until an agent takes it up |
| `map` | Records objectives: a model reads your document and asks for your yes | Shows the map, or brings it in line with the backlog |
| `status`, `report`, `coverage` | Printed in the conversation | Laid out for your window |

Both must be used inside the project's repository. You can use the terminal while an agent works.

`lbo-loop` is the third one: a terminal command that opens agent sessions, one after another ([unattended runs](unattended.md)).

## Which command, when

| You want to | Type |
|---|---|
| Ask for something new | agent: `/lbo add <what you want>` |
| Have the next requirement built | agent: `/lbo next` |
| Go on after closing the session | agent: `/lbo resume` |
| See what is happening now | terminal: `lbo dash` |
| See what is done and what is left | terminal: `lbo status`, `lbo coverage` |
| Know whether something waits for you | terminal: `lbo decisions open` |
| Answer it | terminal: `lbo decide --by person ...`, or tell the agent |
| See what was decided in your name, and keep or change it | terminal: `lbo review`, or agent: `/lbo review` |
| Undo something that landed | terminal: `lbo rollback <id>` |
| Try the version from before it | terminal: `lbo try <id> --before` |
| Let it work alone | terminal: `lbo-loop claude --unattended` |
| Stop that | terminal: Ctrl-C, or `lbo loop halt "<why>"` |
| Find out what is wrong | terminal: `lbo doctor`, then [Troubleshooting](troubleshooting.md) |

How a requirement goes from your words to your branch, and the command of each step. In normal use you type only the first two:

```mermaid
flowchart LR
    A["/lbo add"] -->|request, accept| B[("Backlog")]
    B --> C["/lbo next"]
    C -->|next, tasks, start, finish| D["Tasks built"]
    D -->|verify| E["Checks pass"]
    E -->|land| F["In your branch"]
    F -->|close| G["DONE"]
    F -.->|something not proven| H["PARTIAL"]
    H -->|batch, decide| G
    F -.->|rollback| B
```

## In the agent

In Claude Code type `/lbo`, in Codex `$lbo`. The examples use `/lbo`.

| You type | What happens |
|---|---|
| `/lbo <goal>` | Adds the goal as a requirement, as `add` does, and then builds it. In a project with no backlog and no map it becomes the first item, without the check against the map |
| `/lbo add <what you want>` | Turns your words into a requirement, checks it against what the product already does, asks for your yes, and saves it. Nothing is built |
| `/lbo add <id>` | The same for a request that is already saved. `lbo status` lists them |
| `/lbo next`, `/lbo next <id>` | Builds the next requirement, or the one you name |
| `/lbo resume` | Goes on where the last session stopped |
| `/lbo plan <file or list>` | Brings an existing list of requirements into the backlog, without starting any |
| `/lbo map <objectives or file>` | Records what the product is for and what it already does. Later requests are checked against that |
| `/lbo run <role> [id]` | Runs one role as a single step, for example `/lbo run security R07` |
| `/lbo review` | Asks you about what an unattended run decided in your name, one at a time |
| `/lbo status`, `report`, `coverage`, `roles`, `gate`, `deferred`, `stale`, `watch`, `usage` | Prints what the command of the same name says in the terminal |

Example, from a wish to finished code:

```text
/lbo add I want to be able to undo the last import
/lbo next
```

## Get started

### `setup`

Installs lbo for Claude Code and Codex on this computer: the role agents and the links to the skill. It makes
`~/.agent-orchestrator/config.json` when there is none, and never changes one that is there.

**When:** once after installing, after every update, and after you change models or roles in `config.json`.

```bash
lbo setup --settings     # also lets Claude Code write lbo's state without asking, and shows your usage in its status line
```

**Good to know:** the agent files it writes (`~/.claude/agents/lbo-*.md`, `~/.codex/agents/lbo-*.toml`) are made new each time. Do not edit
them: change `config.json` instead. Open a new agent session afterwards.

### `check`

Says `ok`, or what is missing or older than the version you run.

**When:** after an update, or when an agent uses the wrong model.

```bash
lbo check
```

**If it names something:** run `lbo setup`.

### `init`

Prepare external state for a Git project. Existing code prompts you to choose a baseline
audit or incremental discovery. Existing project agent files are listed by path.

```bash
lbo init
lbo init --audit --keep-agent-files
lbo init --incremental --review-agent-files
```

Use `/lbo audit` in Claude or `$lbo audit` in Codex for a confirmed baseline map.
Incremental discovery happens in the agent on the first `add`. Review mode proposes
instruction changes for your approval. Initialization works without an agent or a first
commit.

### `doctor`

Shows Git, state, project context, agent instruction paths and provider readiness.
Use `--providers` outside Git or before opening an agent session.

```bash
lbo doctor
lbo doctor --providers
```

A missing provider comes with an install route. A signed-out provider shows its own
login command. On a project scan, `ready` describes local project readiness and
the provider section describes whether model work can run.

### `version`

The version you run, where it runs from, and every `lbo` on your PATH: the first one is the one you use. `--version` prints only the number.

**When:** after an update, when you are not sure which copy answers.

```bash
lbo version
```

**If two copies differ:** update the first one in the list, or remove its link.

### `help`

Lists commands by purpose and shows where to type the Claude Code and Codex skill commands. Give a command name to see its arguments and examples.

```bash
lbo help
lbo help rollback
```

## See where things stand

These only read. Use them at any time, also while an agent works.

The terminal views adapt to your window. Set `NO_COLOR=1` to disable colour or `LBO_PLAIN=1` to use the same text as a pipe. Shell redirects and pipes use plain text by default.

### `status`

What is being built, its tasks, the backlog in order, checks that were left for later, and requests that are not in the backlog yet.

**When:** to see what comes next.

```bash
lbo status
```

**What the states mean:** `waiting` can start when its turn comes; `working` is being built; `partial` landed but something is not proven;
`parked` was set aside and needs you; `update` no longer fits a newer requirement; `undone` was rolled back.

### `dash`

Shows tasks, running checks with test counts, quota, questions for you and recent decisions. In an interactive terminal with a separate screen buffer, it refreshes there. Press `q` or Ctrl-C to return to your shell and scrollback. To get a complete snapshot for scrolling or piping, use `--once`. Pipes and terminals without a separate screen buffer print one snapshot automatically.

**When:** to keep an eye on a run in a second window.

```bash
lbo dash            # every 2 seconds
lbo dash 10         # every 10 seconds
lbo dash --once     # one time
```

### `watch`

One line for each check that runs now: its time so far against its usual time, its last output, and tests passed and failed.

**When:** a test takes long and you want to know whether it still moves.

```bash
lbo watch
```

**If it seems stuck:** you need not stop it. A check is stopped after 5 minutes without output, or at twice its usual time.

### `report`

Finished requirements side by side: tasks, second attempts, fixes, how often it stopped for you, sessions and quota. Below that, what an
unattended run left for you: parked work, decisions taken in your name, and checkpoints that you can go back to.

**When:** after an unattended run.

```bash
lbo report
```

### `coverage`

Each objective of the product, how much of it is done, and the state of every feature and requirement that serves it.

**When:** to see what is missing for a goal, or to find a goal that nothing works on.

```bash
lbo coverage
```

**How to read it:** the state comes from the backlog. `no req` means a planned feature has no requirement yet. `missing` means the map names a requirement absent from the backlog.

### `map`

What lbo knows about the product: its goal, how many objectives and features, the rules that always hold, and where the map no longer
agrees with the backlog. `map refresh` settles those differences: it adds missing features and marks the ones that landed.

**When:** before you add a large requirement, or when `coverage` or the agent seems to work from old facts.

```bash
lbo map
lbo map refresh     # no model; objectives, goal and rules stay as they are
```

**For other objectives or a new map:** in the agent, `/lbo map <objectives or a file>`. It makes a draft and asks for your yes. The map
before each change is kept in `map.json.bak`.

### `roles`

Shows which roles work on a requirement, why, and which models they use in Claude Code and Codex. Pipes keep the existing optional-role rows for scripts and agents.

**When:** to see what a requirement will use before it starts, or to check your settings.

```bash
lbo roles          # for a requirement of ordinary size
lbo roles R07      # for this one
```

**To change it:** for one requirement `lbo backlog set R07 '{"roles": {"docs": "always"}}'`, for the project
`lbo backlog project '{"roles": {"docs": "always"}}'`, for all projects and for the models `~/.agent-orchestrator/config.json`, then `lbo setup`.

### `decisions`

What was decided and why, first the questions that wait for you. It says whether an answer was yours or given in your name.

**When:** after an unattended run, or to find out why something was done.

```bash
lbo decisions open     # only what waits for you
lbo decisions R19      # one requirement
```

### `review`

What an unattended run decided in your name and you have not confirmed, in plain words: what was chosen, why, and what comes of it if it was
wrong. The critical ones come first, one at a time; those of low risk are one list. In a terminal it asks: Enter keeps the decision, `s` leaves it
for later, and anything else you type is another answer.

- **Keep** records it as yours, for exactly what was approved. You are not asked again.
- **Another answer** becomes a request like any other, which the next work checks and may ask you about. Nothing is undone at once. The request
  names what was built on the old choice since, to test again. For a risk to data or security, lbo also prints the command that takes it back now.
- **Later** changes nothing. While a critical decision is not confirmed, lbo runs no command that deploys, publishes or pushes.

`lbo-loop` asks the same in its terminal before it starts work, and goes on after 60 seconds without an answer. No session of a loop can
confirm for you. `review check` ends with 1 while a critical decision is not confirmed, for a release script of yours.

**When:** after an unattended run, and before you publish what it built.

```bash
lbo review                                   # asks, in a terminal
lbo review keep all                          # the ones of low risk
lbo review keep R19-testdiff
lbo review change R19-testdiff "Keep that test, and number the invoices per year"
```

### `deferred`

Checks that were left for a later full run and have not passed yet, with the commands that run them. `deferred drop <n> "<why>"` takes one
off the list, for a check that no longer exists. Only you can do that, and it counts as no pass: a requirement that waits for it stays
`PARTIAL` until you confirm that line.

**When:** `status` says that something was left for later.

```bash
lbo deferred
lbo batch          # runs them
```

### `impact`

Which requirements, features and rules a change touches: for a request that was analysed but not accepted yet, or for files.

**When:** before you say yes to something large.

```bash
lbo impact R31
lbo impact --files src/orders.ts 'src/api/**'
```

### `projects`

Every project that uses lbo on this computer, with what it does now.

```bash
lbo projects
```

### `stale`

Running work with no commit, file change or check for a while (20 minutes, or the number you give).

**When:** an agent seems to have gone silent.

```bash
lbo stale
```

**If it lists something:** stop that agent, then `/lbo resume`.

### `usage`

Records or reads how much of your 5-hour window is used, so that lbo knows what still fits. With Claude Code's status line this goes by
itself on Pro and Max plans.

**When:** on a plan that gives no reading, or when lbo's figure is wrong.

```bash
lbo usage 42             # the figure from /usage
lbo usage codex          # read it from Codex's own log
```

More in [usage readings](usage.md#usage-readings).

## Change something yourself

### `request`

Saves a wish in your words, so it is not lost. Nobody works on it until you say `/lbo add <id>` in the agent.

**When:** you think of something while lbo is busy.

```bash
lbo request "Share an album with a link"
```

### `decide`

Records your answer to a question, or your yes to something that only you can confirm. A yes begins with `APPROVE`.

**When:** `lbo decisions open` lists a question, or a requirement is `PARTIAL` because you have not confirmed a line.

```bash
lbo decide --by person R19-look "Is the new look right?" "APPROVE" "I tried it on my phone"
lbo decide --by person R22-accept "Build this?" "REJECT" "Not needed any more"
```

**If it says** `cannot record a yes as --by person`: an unattended run works on the project. Type it in a terminal of your own.

### `backlog`

Changes the list of requirements.

| Form | What it does |
|---|---|
| `backlog set <id> <JSON>` | Settings of one requirement: size, tags, roles, checks, `kind` and so on. `kind` is `behavior` (a check must fail without the change), `refactor` or `docs` (the checks that were there are enough). `null` removes one. Status and results are not set this way |
| `backlog project <JSON>` | Settings of the whole project: `land`, `roles`, `docs`, `clean_repo`, `has_users`, `stage` ([what they mean](setup.md#settings)) |
| `backlog requeue <id>` | Lets a parked or undone requirement start again. Its earlier work is used again |
| `backlog partial <id> "<missing>"` | Marks a finished requirement as not finished after all |
| `backlog show <id>` | Prints one requirement: what was asked, its checks and acceptance lines, and why it is set aside |
| `backlog import <JSON>` | Adds a list of requirements. Saves nothing when one of them is wrong |

```bash
lbo backlog project '{"land": "squash"}'
lbo backlog set R07 '{"checks": ["npm test"]}'
lbo backlog requeue R12
```

`<JSON>` is the JSON itself, a file with it, or `-` for standard input.

### `approved-checks`

Lists the test commands that `lbo-loop --unattended` may run outside its sandbox, or changes that list. It is empty until you add one.

**When:** a check needs a browser, a simulator, the network or a sandbox of its own, so that its requirement is parked each time.

```bash
lbo approved-checks                              # the list
lbo approved-checks add "npm run test:e2e"       # the whole command, in quotes
lbo approved-checks remove "npm run test:e2e"
```

Such a check can run code that an agent wrote, with access to your files and the internet. Only the exact command counts: `npm run test:e2e -- --headed`
is another one. It works only in a terminal of your own, not in a session of Claude Code or Codex. More in [unattended runs](unattended.md#checks-outside-the-sandbox).

### `batch`

Runs the checks that were left for later, all together, on a copy of what is in your branch. Your files are not touched.

**When:** enough has piled up, before a release, or when a requirement waits for one that is `partial`.

```bash
lbo batch
```

**If one fails:** the copy is kept and its folder is named. Ask for a repair with `/lbo add <what fails>`. `lbo clean` removes the copy.

### `try`

Opens an older version in a folder of its own. Your files stay as they are.

**When:** something looks wrong and you want to know whether a requirement caused it.

```bash
lbo try R19 --before     # the version without R19
lbo try --done           # removes that folder
```

### `rollback`

Undoes a requirement that landed, with one new commit in your branch. Nothing is pushed.

**When:** you have confirmed with `try` that it is the cause.

```bash
lbo rollback R19
lbo rollback R19 --reset    # removes its commits instead; only when nothing came after and it was not pushed
lbo rollback R19 --done     # you undid it yourself: only record that
```

**Afterwards:** it does not start again by itself. `lbo backlog requeue R19` lets it.

### `park`

Sets the requirement at hand aside, with its unfinished work saved on its branches, and frees the board for another one.

**When:** it waits for something outside, or another one is more urgent.

```bash
lbo park "waiting for the new icons"
```

**To go on later:** `lbo backlog requeue <id>`, then `/lbo next <id>`.

### `loop`

Says whether work may go on. `halt` stops it: no session of `lbo-loop` lands or starts anything after that. `run` lifts it.

**When:** to stop a run from another terminal, or after you settled what stopped it.

```bash
lbo loop halt "I want to look at R20 first"
lbo loop run
```

The agents use the other forms: `wait` (for the usage window), `done`, `note`, `mode` and `runtime`.

### `clean`

Removes the folders in which agents worked. Branches stay. Work that is saved nowhere else is moved to `kept/` and named.

**When:** after you merged by hand, or to free disk space.

```bash
lbo clean
```

## The code graph

Optional. With `graphify` installed, agents can look code up instead of reading files. It runs on your computer and uses no model.

### `graph`

Is the graph there and up to date. `graph update` refreshes it; `graph hook` does that on every commit.

```bash
lbo graph update
```

### `g`

Looks something up in the graph.

```bash
lbo g callers saveOrder
```

### `graph-int`

Builds the graph of the requirement being built, and reports modules that import each other in a circle.

## What the agents run

You do not need these in normal use. They are here for when you want to follow a run, or work by hand.

### `next`

Puts a requirement on the board: the first that can start, or the one named. It does not build it: for that, `/lbo next` in the agent.
Without an id it passes over one that has an open question for you. A requirement that was parked goes on from its earlier work.

```bash
lbo next R07
```

**If it refuses:** it says why. Another one is still on the board, it waits for others, or nothing says how to check it.

### `accept`

Puts a confirmed draft into the backlog and the map. Refuses one that changes the requirement being built, or whose acceptance lines name
no proof. `--delegated "<why>"` is an agent's yes in your name, only for a bug or something that came up in testing, without risk. It is
always shown as such.

```bash
lbo accept R31
```

### `map-seed`

Starts a map from the backlog, one feature for each requirement, when the project has none.

### `map-set`

Installs the new map that waits in `drafts/map.json`. That draft is made by `/lbo map <objectives>` in the agent.

**If it says** `there is no new map to install`: that is no fault. No draft waits, and the map in use did not change. See it with `lbo map`.

### `tasks`

Puts the tasks of the requirement on the board, or takes an unfinished one off (`tasks drop <id>`). Says which task is too big, and refuses
names that git or a Mac cannot keep apart.

### `feature`

Facts about the requirement being built: how its tasks run (`path serial` or `path parallel`), tests that failed before it
(`baseline`), one more check (`check`), and a slow check that may wait for the full run (`defer`). Checks that protect data, or that
have failed on this content, never wait.

```bash
lbo feature defer 2 "only texts changed"
```

### `flow`

Takes the next ordinary step by itself: prepares a task, or runs checks and closes, until somebody has to judge something.

```bash
lbo flow
```

### `start`

Marks a task or a role as running, so that no second agent takes it. Refuses what does not fit your quota now (exit code 75).

### `ask`

For a session of `lbo-loop --unattended`. lbo-loop itself starts the Decider, or the security, performance or architect review, and records
the answer where no session can write. The command waits for it and prints it; after a time limit of the tool, the same command waits on.

```bash
lbo ask R07-testdiff
lbo ask R07 security
```

**If it refuses:** the question is missing (`findings/ask-<id>.md`), the model gave no answer, or you are not in an unattended loop. There,
use `brief`, `start` and `finish`.

### `finish`

Records how a task or a role ended: `DONE`, `PAUSED`, `BLOCKED`, `FAILED` or `READY`. Refuses `DONE` while its check still runs. For a review it reads
the `Verdict:` line of what the reviewer wrote; a review without one does not count as passed.

### `handoff`

Keeps what an agent that had to stop leaves for the next one.

### `recover`

Puts work whose session ended back on the board, so that nothing is lost or done twice. Runs at every start. `--check` only looks.

### `wt`

Makes the folder in which a task is worked on, outside your repository, and prints its path. `_int` is the one where everything comes
together.

### `brief`

Writes the instructions for one agent and prints where they are.

### `ref`

Prints one of the skill's own instruction files, so that agents need no access to its folder. A session of `lbo-loop` need not ask: it begins with the
rules for where the work is, and a command that begins another step prints the rules of that step, once in a session. There, lbo also prints every
command with its full path, since permission rules compare the text of a command.

### `path`

Prints the folder with this project's state.

### `exec`

Runs a check, keeps its log, and stops it when it goes quiet or runs too long (exit code 124). Landing counts only checks that ran this way.
Outside the folders of the requirement it runs in the one in use, and says so. It refuses a command with a `$NAME` that nothing sets.

```bash
lbo exec unit "npm test"
```

### `commit`

Saves a task's work on its branch, only the files that it may change. `--executable <file>` also makes a file executable.

### `diffcheck`

Checks that only allowed files were changed: `diffcheck <task>` for a parallel task, `diffcheck _int` for the whole requirement.

### `testdiff`

Lists existing tests and assertions that were changed or removed, and early exits or skips added to a test file that was there (`exit 0`, `@skip`,
`|| true`), for your yes. Waits and setup are listed apart and need none. In an unattended run only the Decider's own answer counts as a yes, never
one that the session gives itself.

### `diff`

Writes all changes of the requirement to a file, for a reviewer.

### `examples`

Runs each acceptance example on the code from before the change, with the new tests. When all pass, the requirement already works: in an
unattended loop it is parked with the proof, and nothing is built. When some pass, `report` names them. Lines that only you can judge are left out.

```bash
lbo examples '{"1": "python3 -m unittest tests.test_search.Capitals.test_carrot"}'
```

The number is that of the acceptance line, the command runs only its test. A line whose check no other line shares needs no command.

**If it refuses:** lines share a check, so it can't tell them apart; or a command did not run to its end.

### `verify`

Runs the checks that are still open and stops at the first that fails. Uses results that are already there for the same content.

For a requirement of the kind `behavior` it then shows that a check can tell the difference: it puts the new tests on the old code, in a folder of its
own, and runs the listed checks there until one fails. That one must pass on the new code in the same folder, which is emptied in between. When none fails, the requirement does not land.

### `gate`

The closing step that the requirement is at, and the commands for it. `gate next` goes on when the step is proven; `gate skip <STEP>` leaves
one out, only on your word.

```bash
lbo gate
```

### `land`

Brings a finished requirement into your branch and sets a checkpoint to go back to. It never pushes. It refuses until tasks, checks and
changed files are proven, and lists what is missing with the commands that solve it. It can be run again after a stop.

```bash
lbo land ff
lbo land squash "R07: faster index"
```

### `set-aside`

Lands without the work of one finished task, when you say it is not needed. Its branch is kept under `lbo-old/`.

### `close`

Ends the requirement: `DONE`, or `PARTIAL` when a line of its acceptance list is not proven ([what then](usage.md#partial)). With `manual` landing it
is ready to land until you have merged its branch, and `DONE` only then.

### `statusline`

What Claude Code's status line calls. It records your usage.
