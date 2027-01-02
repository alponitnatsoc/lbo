# Adding requirements: intake, project map, conflicts

Read this for `add`, for a goal typed directly into a project that has a backlog or a map, and
when `next` finds an item marked `NEEDS_UPDATE`. An unattended run confirms only bugs and what came up in
testing; every other request waits for the person (`references/unattended.md`).

The aim: a person describes what they want in their own words, and it enters the backlog as a
technical requirement only after it has been checked against everything the project already
does or plans to do, and the person has confirmed it. Existing functionality is never dropped or
changed as a side effect.

## The project map (`map.json`)

```json
{"goal": "what the product is for, in two sentences",
 "objectives": [{"id": "O1", "name": "Let a customer order without an account", "text": "the full statement",
                 "status": "active | deferred"}],
 "flows": [{"id": "U1", "name": "Place an order", "features": ["F-R01"]}],
 "features": [{"id": "F-R01", "name": "", "status": "implemented | planned | replaced | removed",
               "reqs": ["R01"], "modules": ["src/orders.ts"], "objectives": ["O1"]}],
 "nfr": [{"id": "N1", "kind": "security | privacy | performance | scalability | maintainability | accessibility",
          "rule": "no network access", "reqs": ["R02"]}],
 "links": [{"from": "R05", "to": "R03", "type": "depends | extends | conflicts | replaces"}]}
```

- `lbo.sh map` shows the map and where it no longer agrees with the backlog; `lbo.sh map refresh` settles that without a model.
- No map yet: `lbo.sh map-seed` builds one from the backlog (one feature per requirement, links
  from `deps`). Then ask the user for the goal in one or two sentences and for any rule that
  must always hold (those become `nfr` entries). Write a copy of the map with both added to
  `drafts/map.json` for confirmation and install it with `lbo.sh map-set`. For discovery from existing code, use the `audit` workflow in the [onboarding reference](onboarding.md).
- **`map <objectives or a source document>`** fills in what the backlog does not say. A backlog
  usually covers only current work, while the product already has features and goals beyond it.
  Save the person's objectives, verbatim, to `drafts/map.request.md` (with the path of any
  document they name), run `lbo.sh brief map analyst`, `lbo.sh start map analyst`, and dispatch the Analyst. It writes
  `drafts/map.json`: every objective as stated, the features that already exist (from the
  document and `lbo.sh g god-nodes`, not from reading the code base), each feature linked to its
  objectives and requirements, and rules for objectives that are constraints (privacy, scale,
  data safety). Show the person `objectives → features` in plain language; on a yes run
  `lbo.sh map-set`. The backlog is not touched by this.
- `lbo.sh coverage` prints each objective with what serves it and the state of each (from the backlog; `no req`: planned,
  and no requirement builds it), and the features linked to no objective. An objective with no features is a gap to raise with the
  person, not something to fill in yourself. Every new requirement names the objective it serves;
  one that serves none is asked about before it is accepted.
- The map is the dependency matrix. `lbo.sh impact` reads it together with the backlog and
  prints, for a set of files: the requirements that share or overlap those files (done and pending; `src/** ~ src/a` is a wildcard covering a path), the
  features on them, and every rule in force. Rules apply to every requirement.
- You never edit `map.json` itself. `lbo.sh accept` updates it from a confirmed draft, and
  `lbo.sh map-set` installs a whole new one.

## `add`: one round, then confirm

1. `lbo.sh request "<the person's words, unedited>"` saves them as `drafts/<id>.request.md`
   and prints the next free id. For `add <id>` on a request that is already waiting (it shows
   in `lbo.sh status`), use that id and its file as they are.
2. For clear, low-risk requests, fill the draft directly with the same impact and acceptance review. For ambiguity or sensitive changes use `lbo.sh brief <id> analyst`, `lbo.sh start <id> analyst`, and dispatch the Analyst (then
   `lbo.sh finish <id> analyst <status>` when it replies). It writes `drafts/<id>.json` (format in
   `lbo.sh ref draft`) and `reqs/<id>.md`, and replies with a short summary.
3. Show the person, in plain language and in their language, read from the draft JSON:
   - what will be built (`plain`) and how they will be able to tell it works (`accept`);
   - what was assumed (`assumptions`);
   - what it touches: each entry in `effects` that is not `none`, as one sentence;
   - only when `data_risk` or `other_risk` is not `none`: what could be lost or damaged, the edge cases the
     Analyst named, and how it is tested and first used for real (fake data, a rehearsal, then real). Agree on that with
     them. Without a risk, do not bring it up;
   - its questions, at most 3.
   Do not show file names, sizes, or tags unless they ask.
4. If the answers change anything, save them to `drafts/<id>.answers.md`, name that file in the prompt, and dispatch the Analyst
   once more to finalise the draft. One revision; after that, save what there is and let the
   person correct it later with another `add`.
5. If the person said where it goes ("before R07", "first", "in place of R12"), the draft's
   `item.before` names the pending item it must come ahead of. `accept` then inserts it there
   and makes that item depend on it, so `next` runs them in that order. With no `before` it is
   added at the end. "In place of" is `before` plus a `replace` effect, which needs its own yes.
6. On a clear yes, run `lbo.sh accept <id>`. It adds the item as `PENDING`, updates the map, and
   applies the effects. Print its summary. Without a yes, leave the draft and stop.

When the person keeps a yes for themselves ("show me the changed tests first", "ask me before you land it"), list what it is about in
`item.reserved`: `testdiff` (changed tests), `files` (files outside the paths), `review` (a finding that stays), or `true` for all of them.
Then no model can give that yes: an unattended run asks the person and goes on with other work.

`accept` refuses an acceptance line that names no proof (`proof`: one of the item's `checks`, or `person`) or no `control`, and an
item with a `data_risk` whose `data_checks` name no check. Send the refusal to the Analyst; do not fill in a proof yourself.

**In the person's name.** A bug, or something that came up in testing, with a clear cause and effect needs no question:
`lbo.sh accept <id> --delegated "<why>"`. It is recorded as delegated, never as the person's own yes, and `status`, `report` and
`decisions` show it with the reason. It is refused unless the draft's `origin` is `bug` or `testing` and both risks are `none`, and
when it replaces or removes something. What was only spoken out as an idea always waits for the person.

## A requirement that is not finished: `PARTIAL`

`close` marks an item `PARTIAL` when an acceptance line has no proof on what landed. It has landed, and can be rolled back, but what
depends on it waits. `lbo.sh status` lists what is missing, each with an id. Two ways to `DONE`:

- the person sees that the line holds: `lbo.sh decide --by person <that id> "<question>" "APPROVE" "<why>"`;
- something has to be built: a new requirement whose draft says `"completes": "<id>"`, and does not depend on it. When that one closes `DONE`, the
  first one is `DONE` too; when it is rolled back, the first one is `PARTIAL` again.

`lbo.sh backlog partial <id> "<what is missing>"` corrects an item that counts as `DONE` and is not. Nothing that is `DONE`
changes by itself.

## Effects on other requirements

The Analyst gives every requirement that `lbo.sh impact` listed one effect:

| Effect | Meaning | What `accept` does |
|---|---|---|
| `none` | Shares files but not behaviour | Nothing |
| `reverify` | A finished requirement could be broken by this one | Its checks are added to the new item's VERIFY step |
| `update` | A pending requirement's text must change | Marks it `NEEDS_UPDATE`; it cannot start until revised through `add`. Refused for the requirement being built: park it first, or draft again after it is closed, because an update does not reopen a finished requirement |
| `replace` | The new requirement supersedes it | Marks it `REPLACED`, only with `--confirmed-replace` |
| `remove` | It is no longer wanted | Marks it `REMOVED`, only with `--confirmed-replace` |

**Conflicts.** A `conflicts` link, or any `replace` or `remove` effect, means existing
functionality would be lost or a rule broken. Then:

1. Make one bounded Architect call (`references/team.md`) with only the two requirement texts
   and the rule involved, asking for the options: keep both and how, change the new one, or
   replace the old one. This is the only place `add` uses the top tier.
2. Put the options to the person in plain language. Name exactly what would stop working.
3. Pass `--confirmed-replace` to `accept` only after they have said yes to that specific loss.
   If `accept` refuses, it prints the list; show it and ask. Never add the flag on your own.

Nothing is deleted from the backlog or the map. Replaced and removed items stay, marked, with
the id of the requirement that replaced them, so the history of what the product did is kept.

## Non-functional requirements

A request such as "it must be faster", "nobody else should see my data", or "it should keep
working with 100,000 orders" is a requirement of `"type": "nfr"`. The Analyst writes it as a
rule in `map.nfr` with a measurable check where one is possible, tags the item with the kind
(`security`, `performance`), and lists as `reverify` every finished requirement the rule now
applies to. The tag switches on the matching reviewer for that item.

## Revising an item marked `NEEDS_UPDATE`

Run `add` with the item's own id: write `drafts/<id>.request.md` with the `note` left on the item
(`lbo.sh next <id>` prints it) plus the person's instruction. The Analyst rewrites `reqs/<id>.md`
and the draft; after confirmation `lbo.sh accept <id>` replaces the item's fields, keeps its place
and makes it `PENDING` again.
