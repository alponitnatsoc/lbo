<p align="center"><img src="assets/logo.svg" alt="lbo: loop-budgeted orchestration" width="560"></p>

# lbo

**Loop-budgeted orchestration** for Claude Code and Codex.

[![CI](https://github.com/alponitnatsoc/lbo/actions/workflows/ci.yml/badge.svg)](https://github.com/alponitnatsoc/lbo/actions/workflows/ci.yml)
[![Version](https://img.shields.io/github/v/tag/alponitnatsoc/lbo?label=version&sort=semver)](https://github.com/alponitnatsoc/lbo/tags)
[![Homebrew](https://img.shields.io/badge/homebrew-alponitnatsoc%2Ftap%2Flbo-FBB040?logo=homebrew&logoColor=white)](https://github.com/alponitnatsoc/homebrew-tap)
[![License: PolyForm Noncommercial 1.0.0](https://img.shields.io/badge/license-PolyForm%20Noncommercial%201.0.0-blue.svg)](LICENSE)
[![Commercial license](https://img.shields.io/badge/commercial%20use-license%20required-orange.svg)](COMMERCIAL.md)
![Claude Code](https://img.shields.io/badge/Claude%20Code-skill-d97757)
![Codex](https://img.shields.io/badge/Codex-skill-111111)
![Shell](https://img.shields.io/badge/shell-bash%203.2%2B-4EAA25)
![Rust](https://img.shields.io/badge/Rust-1.101%2B-B7410E)

An agent skill for **Claude Code** and **OpenAI Codex** that turns what you ask for, in your own words, into finished and
tested code. It schedules work around your subscription and automates verification and local delivery.

## Why

| Problem with long agent sessions | What lbo does |
|---|---|
| They burn the 5-hour window, and tasks die when it runs out | Estimates each task, starts it only if it fits, and waits for the reset or goes on with your other subscription |
| The context fills up and the agent re-reads the codebase | Keeps related work together and hands off a short brief when needed |
| A request quietly breaks something that already works | Checks it against a map of your product, and you confirm before anything is built |
| "Done" is only the agent's word | The controller runs checks and records actual results. Work awaiting deferred checks stays PARTIAL |
| Agents weaken tests, or edit the same files | A script rejects changes outside a task's files, and lists changed tests for your approval |
| A test hangs, or a session dies halfway | Stops the check, puts the work back and goes on |
| It cannot run without you | An unattended mode decides within hard limits and sets aside what needs you |

All its state lives in `~/.agent-orchestrator/`, outside your repositories. It never pushes.

## Quick start

You need `git`, `bash`, and Claude Code or Codex ([details](docs/setup.md#what-you-need)).

**1. Install it, once on your computer.** In your terminal:

```bash
brew install alponitnatsoc/tap/lbo      # or clone it: see below
lbo setup --settings                    # role agents for Claude Code and Codex, skill links
```

**2. Prepare your project, once for each repository.** Also in your terminal:

| | A new project | A project you already have |
|---|---|---|
| First | `git init`, then `git commit --allow-empty -m "init"`: agents need one commit to start from | Commit or put away your changes: agents see only what is committed. Check out the branch to work from |
| Then | `lbo init` | `lbo init`. Nothing in your repository changes |
| See if it is ready | `lbo doctor` | `lbo doctor` |
| Tell it what the product is | Not needed yet | Choose `lbo init --audit`, then `/lbo audit` in the agent, or choose `--incremental` to inspect existing work on the first request |
| A list of work you have already | | In the agent: `/lbo plan <the list>` |
| Start | In the agent: `/lbo <what to build>` | In the agent: `/lbo add <the first change>`, then `/lbo next` |

What happens in each case: [new](docs/setup.md#a-new-project), [existing](docs/setup.md#a-project-already-in-progress).

**3. Ask, in your own words.** Inside the repository, in Claude Code (in Codex type `$lbo` instead of `/lbo`):

```text
/lbo add <what you want>
/lbo next
```

Without Homebrew, clone a release:

```bash
git clone --branch v0.12.0 https://github.com/alponitnatsoc/lbo.git
cd lbo && scripts/lbo.sh setup --settings --bin
```

lbo is a Rust program that two short shell scripts start. Homebrew installs it ready-made; in a clone, `setup` builds or
downloads it ([details](docs/setup.md#the-rust-program)).

**You have an older version?** Use `brew upgrade lbo`. For a clone, check out the new release and run `lbo setup` when its binary needs rebuilding. Your settings and project data live outside the installation ([what an update touches](docs/setup.md#updating-and-what-an-update-never-touches)).

## Commands: two places to type

```mermaid
flowchart LR
    A["In Claude Code or Codex<br/>/lbo ... or $lbo ..."] -->|"a model works,<br/>uses your quota"| W["Code gets built"]
    T["In your terminal<br/>lbo ..."] -->|"no model"| S["Look, answer, undo"]
    L["In your terminal<br/>lbo-loop"] -->|"opens agent sessions<br/>by itself"| W
```

| In the agent | |
|---|---|
| `/lbo add <what you want>` | Becomes a requirement, after your yes |
| `/lbo next` | Builds the next one |
| `/lbo resume` | Goes on in a new session |
| `/lbo map <objectives>` | Records what the product is for |
| `/lbo audit` | Reads existing code and proposes a baseline project map |

| In your terminal | |
|---|---|
| `lbo status`, `lbo dash` | What is being built and what comes next; the same, live |
| `lbo coverage`, `lbo map` | How far each objective is; what lbo knows about the product |
| `lbo decisions open`, `lbo decide` | What waits for you; your answer |
| `lbo review` | What was decided in your name: keep it, or give another answer |
| `lbo report` | What was finished, and what an unattended run left for you |
| `lbo try <id> --before`, `lbo rollback <id>` | Look at the version without it; undo it |
| `lbo doctor` | What is wrong, and the command that fixes it |
| `lbo-loop claude --unattended` | Works without you. Ctrl-C stops it |

`lbo next` in the terminal is not `/lbo next`: it only puts a requirement on the board, and nobody builds it. Every command, with when to use it and examples:
**[Commands](docs/commands.md)**, or `lbo help <command>`.

## When something goes wrong

| You see | Do this |
|---|---|
| Nothing starts, or you do not know why it stopped | `lbo status`: the first lines say it. Then `lbo doctor` |
| `HALT` | Settle the reason it gives, then `lbo loop run` and `/lbo resume` |
| A requirement is `partial` | It is in your branch, but something is not proven. `lbo status` says what; [two ways to finish it](docs/usage.md#partial) |
| A requirement is `parked` | `lbo report` says why. Then `lbo backlog requeue <id>` and `/lbo next <id>` |
| The session closed in the middle | `/lbo resume`. Nothing is lost or done twice |
| Something that landed is wrong | `lbo try <id> --before` to be sure, then `lbo rollback <id>` |
| `unknown command`, or an old version answers | `lbo version` shows which copy you run |

More: [Troubleshooting](docs/troubleshooting.md).

## How it works

```mermaid
flowchart LR
    A["You ask,<br/>in your own words"] --> B["Checked against<br/>your product"]
    B --> C{"You<br/>confirm"}
    C --> D["Built in small tasks,<br/>automated checks"]
    D --> E["Checks run by<br/>the controller"]
    E -->|fails| F["Cause found,<br/>then fixed"]
    F --> E
    E -->|passes| G["Reviewed, then landed<br/>in your repository,<br/>only when proven"]
```

Small changes usually need one Worker. Larger ones add an architect, a test validator, and security or performance reviews, only when
the requirement needs them.

## Limits today

- Used so far on a small scale: interactively in Claude Code, and in short unattended runs with Claude Code and with
  Codex. **Not yet verified in live sessions:** two subscriptions in turn, proof at landing, parallel tasks, and what is
  new since 0.9.1: tests left for a later full run, approvals in your name, `PARTIAL`, and closing with `flow`, `verify` and `batch`.
- One requirement at a time per project.
- lbo records that each acceptance line has a proof, not that the proof is good. The risk of a requirement is what the Analyst states
  and you confirm; lbo does not find it out by itself.
- That an unattended session cannot say yes as you guards against mistakes, not against an agent that sets out to get around it.
- Claude Code on a Team plan or an API key gives no automatic usage reading: enter it yourself
  ([how](docs/usage.md#usage-readings)), or lbo works from estimates.

## Guides

| Guide | For |
|---|---|
| [Install and set up](docs/setup.md) | Installing, new and existing projects, settings, updating |
| [Commands](docs/commands.md) | Every command: what it does, when to use it, examples |
| [Daily use](docs/usage.md) | A normal day, usage readings, `PARTIAL`, and where files are |
| [Unattended runs](docs/unattended.md) | Leaving it to work through the backlog, on one subscription or two in turn, and what it will never do |
| [How it works](docs/how-it-works.md) | The full diagrams, roles and architecture |
| [Troubleshooting](docs/troubleshooting.md) | When something is off |
| [Changelog](CHANGELOG.md) | What changed. Before 1.0, a minor version may change file formats |
| [Contributing](CONTRIBUTING.md) | Changing lbo itself |

## License

[PolyForm Noncommercial License 1.0.0](LICENSE). Free for personal use, study, research, hobby
projects, and for charities, schools, public research organizations and government institutions.

**Commercial use needs a commercial license from the author**: use inside a for-profit company,
for paid or client work, or in a product or service that earns revenue. See
[COMMERCIAL.md](COMMERCIAL.md) for how to ask for one.
