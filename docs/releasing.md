# Releasing

[Back to the README](../README.md)

For maintainers. Releases are tagged `vMAJOR.MINOR.PATCH`. The version is in `metadata.version` in `SKILL.md`, the top entry of
`CHANGELOG.md` and the pinned clone command in `README.md`; CI fails when they or the tag disagree. Before 1.0, a minor version may
change the board or config format, and the changelog must say so.

GitHub often has no Mac for the macOS files, so they can also come from a Mac. A file that is on a
release is never replaced: whoever uploads second keeps the first pair of archive and checksum.

1. **The tests must pass on a Mac** for the commit you will tag. Either `CI macOS` is green for it, or these pass on a Mac:
   `tests/smoke.sh`, `tests/core.sh`, `tests/core.sh --shell`, and `clippy` as in `.github/workflows/ci-macos.yml`. `CI` runs on
   Linux only, so its green badge says nothing about macOS.
2. **Before the tag,** on a Mac: `packaging/build-core.sh dist` builds both macOS files and
   `packaging/release-files.sh test dist` runs them. The Intel file needs Rosetta there; without it
   the command says `NOT RUN`.
3. **Push the tag.** The Release workflow creates the GitHub release and adds the files. Wait for Linux.
4. **If the Mac job has not started,** cancel the run (`gh run cancel <id>`), then build from the exact tag:

   ```bash
   git fetch origin tag v<version> && git worktree add --detach ../lbo-tag v<version>
   cd ../lbo-tag && packaging/build-core.sh dist && packaging/release-files.sh test dist
   packaging/release-files.sh upload <version> dist
   ```
5. **Check:** `packaging/release-files.sh check <version>` wants exactly 4 archives and 4 checksums, all matching.
6. **Only then Homebrew:** `packaging/homebrew/bump.sh <version> <tap clone>` writes `Formula/lbo.rb`
   into a clone of [`homebrew-tap`](https://github.com/alponitnatsoc/homebrew-tap). Install and test that
   formula on a Mac, then commit and push the tap. Until then `brew` keeps serving the previous version.

The Release workflow still turns red when its Mac job cannot run: it means the macOS files are missing (step 4).
