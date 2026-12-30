# Working on lbo

For an agent that changes lbo itself. An agent that *runs* lbo follows [`SKILL.md`](SKILL.md) instead.

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before the first change. It has the tests, the documentation rules and the repository
layout. Publishing a version: [`docs/releasing.md`](docs/releasing.md).

- **Ask the owner first** before merging to `main`, tagging, pushing, changing the Homebrew tap or adding a Rust package. An approval
  covers that one step, not the next.
- **Work in a separate worktree and branch.** The main clone may be the owner's live installation, where an unfinished change
  affects real runs.
- **Never use the real state folder.** Test with a temporary one, as `tests/smoke.sh` does: `export LBO_HOME=$(mktemp -d)`. Even
  `lbo status` or `lbo doctor` creates state for the repository it runs in.
- **`scripts/lbo.sh` and `tests/smoke.sh` are long.** Search them and read the part you need, not the whole file.
- **Add a rule or a role to the skill only for a failure seen in a real run,** and name it in the changelog.
- **No model calls through graphify.** Code-only commands, always.
