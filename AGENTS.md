# Developing LBO

This checkout may be a live installation. Isolate unfinished changes and use a temporary
`LBO_HOME` and disposable Git repository for tests. Preserve unrelated work and user data.

Read the relevant source directly. Prefer focused searches and short failure summaries.
Use the optional code graph only when useful. Continue through implementation and validation
in the same session while context permits. At a real handoff, record the branch, result,
remaining risk and next action. A context percentage alone is no reason to stop.

Run targeted checks while building and use `tests/all.sh` once on the integrated candidate.
Write code, messages, tests and documents in English. Text that belongs to a project, such as a requirement's title,
is shown in the language it was written in.

See [CONTRIBUTING.md](CONTRIBUTING.md) for commands. Keep meaningful assertions and recovery
coverage. Prefer deterministic code and unit tests to new agent instructions. Document user-visible
changes alongside the implementation.

Ask before destructive changes, incompatible state migrations or externally publishing work,
unless the user already authorized that scope. Keep local commits, pushes, merges and releases
distinct. Follow [the release guide](docs/releasing.md) for an authorized release.
