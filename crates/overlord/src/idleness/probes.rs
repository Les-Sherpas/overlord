//! Running a `wait-<name>` probe (spec "Probe contract"): the script on the interpreter's stdin, in the ticket's
//! worktree, within `idleness.probe-timeout-seconds`. A node-placed session's probe runs on its node ([`NodeExec`]); a
//! central session's runs here, as overlordd's user, which is the user its sessions run as. Its environment is the one
//! the session host composes sessions from ([`Swarm::env`]): `HOME`, `PATH` and the `gh` account selection.
//! Slice W of docs/plans/2026-12-17-agent-idleness.md owns this file.
