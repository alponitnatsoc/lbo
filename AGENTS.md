# Working on lbo

For an agent that changes lbo itself. An agent that *runs* lbo follows [`SKILL.md`](SKILL.md) instead.

Read [`CONTRIBUTING.md`](CONTRIBUTING.md) before the first change. It has the tests, the documentation rules and the repository
layout. Publishing a version: [`docs/releasing.md`](docs/releasing.md).

- **Push tested work without asking,** to its own branch: the checks in `CONTRIBUTING.md` for what you changed have passed, and the
  pre-push hook runs (never `--no-verify`, never a force push). Say what you pushed. Untested or failing work stays local.
- **One yes to commit a piece of work covers its pull request and merge.** Open the pull request, wait for the four `CI` jobs, and
  merge it when all are green and nothing conflicts. Never merge past a red or missing check. Work the owner has not approved
  for commit is not merged.
- **One yes to release a version covers all of it,** tag and Homebrew included: `packaging/release.sh <version>`. Merge freely, but
  release only when the owner says so.
- **Ask the owner first** before adding a Rust package, changing the format of saved state, or deleting what cannot be recovered.
- **Work in a separate worktree and branch.** The main clone may be the owner's live installation, where an unfinished change
  affects real runs.
- **Never use the real state folder.** Test with a temporary one, as `tests/smoke.sh` does: `export LBO_HOME=$(mktemp -d)`. Even
  `lbo status` or `lbo doctor` creates state for the repository it runs in.
- **Never read a file over 300 lines whole, and never `cat` one.** `tools/code.sh list FILE` prints its parts with their lines;
  `tools/code.sh show FILE NAME` (or a line number from `grep -n`) prints one. The code graph does not know the commands of
  `lbo.sh`, so use this for them, and `graphify callers|importers NAME` for who uses a function. Give a subagent the file and
  part names, not "read the code". Three sessions filled 40 to 74% of their context by reading whole files.
- **Send test and build output to a file** and read only the failures.
- **Do one step per session.** Before 35% context, write what is done and what is next, and offer the owner a handoff.
- **Add a rule or a role to the skill only for a failure seen in a real run,** and name it in the changelog.
- **No model calls through graphify.** Code-only commands, always.
