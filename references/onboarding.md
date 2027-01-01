# Onboarding a project, importing a backlog, plans

Read this on first use of a project, when `lbo.sh doctor` says `ready: no`, or for `plan`.

## First use of a project

Run `lbo init` from a Git working tree. It prepares external state and lists project
instruction files by path. It works before a provider is installed or signed in.

| Situation | First step |
|---|---|
| Empty repository or starter documents | Add the goal in the agent. Make a first commit before starting a task. |
| Existing code, no confirmed map | Choose `lbo init --audit` or `lbo init --incremental`. An unanswered choice can be resumed later. |
| State from an older LBO installation | Keep the backlog, decisions, and map. Use `lbo map` and refresh derived links when needed. Audit again only if the map is missing or no longer explains the product. |
| Existing project instructions or tool configuration | Choose `lbo init --keep-agent-files` or `lbo init --review-agent-files`. For review, compare the instructions with the task and propose a diff for explicit approval. |

`lbo doctor --providers` checks installed CLIs and authentication from the terminal, with no
running provider session. Install and sign in to either Claude Code or Codex using its own
CLI. Local setup and inspection are available before that.

## Baseline audit in the agent

Run `/lbo audit` in Claude or `$lbo audit` in Codex. Read the current README, manifests,
entry points, relevant tests and project instruction files. Use the current commit to
identify observable features, likely goals, applicable rules, and unknowns. Validate
assumptions against tests or a second source in the repository. Ask only questions that
change the map or what can safely be built.

Propose `drafts/map.json` using the project-map format in the requirements reference. Trace
observed features to paths and existing backlog IDs when available. A feature already
observed in the code can be marked implemented without inventing a backlog item. Keep
uncertain features and unconfirmed goals visible. Preserve imported backlog entries and
their status. Show the proposed baseline to the person, then install the confirmed draft
with `lbo map-set`. The baseline audit leaves source and tool configuration untouched.

## Incremental discovery in the agent

On the first `add` without a map, inspect the affected code, tests and local conventions.
Summarize what already exists, what the change could affect and any gaps that need a
decision. Take the relevant information into the requirement draft. If a map would help
later requirements, propose one limited to the confirmed scope. The person can request
a full audit at any time.

A dirty checkout can contain work beyond the committed baseline. Confirm whether it
belongs in the task and let the person commit it or choose the correct branch. A linked
worktree shares state with the main checkout. A fresh clone or moved directory has its
own path-based identity, so verify the state location with `lbo path` before creating a
parallel backlog. In CI and noninteractive shells use the explicit `init` options.

Graphify is optional. `lbo.sh graph update` builds a local graph outside the repository.
`lbo.sh graph hook` is explicit. `lbo.sh graph-int` builds the graph of an integration worktree.
Targeted search works immediately.

## Importing a backlog (`plan <source>`)

`lbo.sh backlog import <file>` adds a list of items to the backlog, one per requirement. The file
(put it in `drafts/import.json` in the state directory) looks like this:

```json
{"land": "manual", "items": [
  {"id": "R05", "title": "Sort by date", "deps": ["R04"], "status": "PENDING", "size": "M",
   "tags": [], "writes": [], "checks": [], "effort": "high", "review": false}]}
```

It saves nothing when an item is wrong or already there, and warns about a missing `deps` item or
requirement text. To correct an item later: `lbo.sh backlog set <id> '{"size": "S"}'`.

- Make the file with a command (a short script, or `jq` if it is installed), not by reading the source. Extract per
  item: id, title, allowed files (`writes`), validation commands (`checks`), and any stated
  effort level. Write each item's full text to `reqs/<id>.md` with the same command, without
  printing it. You never need to read those files; Workers do.
- Give every item a `size` (`S`, `M` or `L`, `references/starting.md`): take it from the source
  when it says, otherwise `S` for 3 written files or fewer and `M` for the rest; use `L` only
  when the source calls the item cross-cutting or risky. An item with no size is treated as
  `M`. Add `tags` (`security`, `performance`) only when the source states that concern. Show
  the person the sizes in one line each and let them correct them before you import.
- Keep the project's requirement structure as it is: one item per requirement, in its order. Do
  not re-plan, merge, or split requirements at import time. Do not copy the old process either:
  session rules, tracking files, and reporting formats in the source are not imported.
- Requirements finished before the skill was adopted go in as `DONE` with `"method": "manual"`
  and whatever figures the user reports in `result`, as the baseline for `lbo.sh report`.
- A final audit or review requirement stays a normal item with `"review": true`.
- Every open item needs `checks` or an acceptance list, or `next` refuses it; `lbo.sh doctor` lists those without. Take them from the source. An
  acceptance line has the form in `lbo.sh ref draft`, with its proof.
- Ask once whether the project has users: `lbo.sh backlog project '{"has_users": false}'` when it has none. It counts when tests are weighed by risk.
- Ask the user once how finished work should land: `manual`, `ff`, or `squash` (one commit per
  requirement). It is `land` in the file, or later `lbo.sh backlog project '{"land": "squash"}'`.
- If the person wants no files of coding agents in the repository: `lbo.sh backlog project '{"clean_repo": true}'`. `land`
  then refuses them. Its warning about files that git does not track asks nothing of you: leave them.

Then `next`: continue with `references/starting.md`.

**A goal typed with no backlog and no map** is imported the same way, as one item. Write the
person's words, unedited, to `reqs/R01.md` in the state directory, then
`lbo.sh backlog import '[{"id": "R01", "title": "<short title>", "size": "M", "checks": ["<command>"]}]'` (with `writes` if they named
them; without a check, an acceptance list) and `lbo.sh next`.

## Plans

Usage readings differ by runtime and plan: Codex records measured usage in its session log
(`lbo.sh usage codex`); Claude Code's status line (`lbo.sh statusline`, installed by
`lbo.sh setup --settings`) carries it on Pro and Max plans only. On a
Team plan or an API key ask the person for the `/usage` figure at the start of a requirement and
save it with `lbo.sh usage <pct> [reset]`. It counts until the window resets: lbo adds what the ledger gains after it.
Ask for the reset time too, above all when the figure is high, and give it in seconds since 1970; without it the figure ends
with the window lbo knows, at most 5 hours later (`usage` prints when). Without a figure the gate runs on the ledger of estimates. Codex
must be started inside the git repository with `~/.agent-orchestrator` writable
(`codex --add-dir ~/.agent-orchestrator`).

`config.json` is global, per runtime. `plan_scale` is roughly how many times the $20 allowance
the plan gives; calibration corrects it.

| Plan | `plan_scale` | `max_parallel` | `t3_calls_per_window` | `task_cap_pct` |
|---|---|---|---|---|
| One $20 plan | 1 | 2 | 2 | 15 |
| One $100 plan | 5 | 4 | 6 | 10 |

Run `lbo.sh setup` after editing model names or roles.
