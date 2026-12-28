# The program forwards each stop signal to the command

## Context and Problem Statement

A command must get SIGTERM and SIGHUP, keep 5 seconds, and end with its parent. A failed start must differ from a command that exits with 70.

## Considered Options

- `forward to the child of bwrap, with --die-with-parent` — chosen.
- `bwrap with no --die-with-parent` — rejected: the command outlived the program.
- `env --default-signal in the jail, with SIGINT ignored in bwrap` — rejected: Ctrl-C left time to save 32 of 32 times, but a missing command gave an exit code.
- `PR_SET_PDEATHSIG for the parent` — rejected: it fires when only a thread of the parent ends.
- `the exit code alone` — rejected: bwrap and a command can both exit with 1.

## Decision Outcome

Chosen option: `forward to the child of bwrap` — it needs only `bwrap`, signal handlers, and one `pidfd`.

`--json-status-fd` gives `child-pid`. The program sends the signal to that process, waits 5 seconds, and sends SIGKILL. It opens a `pidfd` of its parent and compares the parent id before and after. Its end counts as a stop signal. The main thread starts `bwrap`, because `--die-with-parent` fires when the starting thread ends. Enforced by `jail:stop-signal-reaches-the-command`, `jail:jail-ends-with-its-parent`, and `jail:failed-start-runs-nothing`.

Measured on 2026-12-28 with bubblewrap 0.13.1 and Linux 7.3.10, with a terminal and with none:

- SIGTERM, SIGHUP, and a closed terminal reached a command that saved its state for 1.5 seconds. Its exit code came back.
- A command that ignored them ended after 5.0 seconds.
- The `pidfd` stayed silent when a thread of the parent ended, and it fired when the parent was killed.
- When the thread that started `bwrap` ended, `bwrap` died with SIGKILL.
- Only a command that started gives an `exit-code` in the status.

## Consequences

- Good: No process stands between the program and `bwrap`.
- Bad: If SIGKILL hits the program during the 5 seconds, the command ends at once.
- Bad: Ctrl-C ends `bwrap` at once, so a plain command has no time to save. `program:terminal-takes-no-input-from-the-jail` allows it.

## Status

Accepted.
