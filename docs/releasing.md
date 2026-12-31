# Releasing

[Back to the README](../README.md)

For maintainers. Releases are tagged `vMAJOR.MINOR.PATCH`. The version is in `metadata.version` in `SKILL.md`, the top entry of
`CHANGELOG.md` and the pinned clone command in `README.md`; CI fails when they or the tag disagree. Before 1.0, a minor version may
change the board or config format, and the changelog must say so.

GitHub builds the Linux files. The macOS files are built on a Mac, because GitHub often has none free. A file that is on a
release is never replaced.

**One approval, one command.** "Release X" from the owner covers all of this. The version, changelog and README are merged to
`main` first; then, on a Mac, in a clean checkout of the newest `main`:

```bash
packaging/release.sh <version> --check   # can it start? changes nothing
packaging/release.sh <version>
```

It stops at the first failure and says why. Run it again to go on: it skips what is done. In order:

1. Runs the required macOS check, `tests/all.sh`, unless it has passed in this clone on exactly this content, with the same system and
   tools, in the last 7 days. Then it needs green Linux checks: those of the merged pull request when they looked at exactly the content
   of this commit, else it waits for those of the commit itself. A pull request that changed only texts does not count, because
   its slow tests were left out.
2. Pushes the tag. The Release workflow creates the GitHub release and adds the Linux files.
3. Builds, tests and adds the macOS files. The Intel file needs Rosetta to be tested; without it the test says `NOT RUN`.
4. Checks that the release holds exactly 4 archives and 4 checksums, all matching.
5. Installs and tests the new Homebrew formula on this Mac, which replaces the `lbo` that Homebrew installed there. Then it
   opens the pull request in [`homebrew-tap`](https://github.com/alponitnatsoc/homebrew-tap) and merges it when its check is
   green. Until then `brew` keeps serving the previous version.

If `main` moved on after the tag, finish from the tag: `git fetch --tags && git switch --detach v<version>`.

**Before it:** a version that changes how state is saved first does one real run on a copy of a project's state, because the
tests cannot show every way a real project looks. **How often:** when users need the change, not after every merge.
