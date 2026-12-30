# Releasing

[Back to the README](../README.md)

For maintainers. Releases are tagged `vMAJOR.MINOR.PATCH`. The version is in `metadata.version` in `SKILL.md`, the top entry of
`CHANGELOG.md` and the pinned clone command in `README.md`; CI fails when they or the tag disagree. Before 1.0, a minor version may
change the board or config format, and the changelog must say so.

GitHub builds the Linux files. The macOS files are built on a Mac, because GitHub often has none free. A file that is on a
release is never replaced.

1. **On a Mac, before the tag,** on the commit you will tag. This is the required macOS check; do not wait for `CI macOS`:

   ```bash
   tests/smoke.sh && tests/core.sh --shell
   cargo build --release --locked --manifest-path core/Cargo.toml
   cargo clippy --release --locked --manifest-path core/Cargo.toml -- -D warnings && tests/core.sh
   ```
2. **Push the tag.** The Release workflow creates the GitHub release and adds the Linux files.
3. **Add the macOS files,** built from the exact tag. The Intel file needs Rosetta to be tested; without it the test says
   `NOT RUN`.

   ```bash
   git fetch origin tag v<version> && git worktree add --detach ../lbo-tag v<version>
   cd ../lbo-tag && packaging/build-core.sh dist && packaging/release-files.sh test dist
   packaging/release-files.sh upload <version> dist
   ```
4. **Check:** `packaging/release-files.sh check <version>` wants exactly 4 archives and 4 checksums, all matching.
5. **Only then Homebrew.** The `main` of [`homebrew-tap`](https://github.com/alponitnatsoc/homebrew-tap) refuses direct pushes, so
   the new formula goes through a pull request. In a clean, up-to-date clone of the tap:

   ```bash
   git switch -c lbo-<version>
   <lbo clone>/packaging/homebrew/bump.sh <version> .
   ```

   Install and test that formula on a Mac, then commit, push the branch, open the pull request and merge it when
   `brew test` is green. Until then `brew` keeps serving the previous version.
