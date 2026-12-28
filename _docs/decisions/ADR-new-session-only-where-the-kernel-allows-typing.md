# A new terminal session only where the kernel allows typing

## Context and Problem Statement

The kernel call `TIOCSTI` puts characters into the input of a terminal. A command in the jail can use it to run a command in the shell of the host.

## Considered Options

- `--new-session of bwrap only where the kernel allows the call` — chosen.
- `--new-session always` — rejected: a shell in the jail loses its job control.
- `no guard` — rejected: with the call allowed, a command typed into the terminal of the host.

## Decision Outcome

Chosen option: `--new-session only where the kernel allows the call` — most users keep a full terminal.

The program adds the option where `/proc/sys/dev/tty/legacy_tiocsti` is not `0` or is missing, because a kernel before 6.2 has no such file. There, it also forwards SIGWINCH to the command. Enforced by `program:terminal-takes-no-input-from-the-jail`.

Measured on 2026-12-28 with bubblewrap 0.13.1, Linux 6.18.71 in an emulated machine, and Linux 7.3.10:

- With `1`, characters of a command in the jail reached the terminal of the host. With `--new-session`, the call failed, and the command could not take the terminal back.
- With `0`, the call failed with and without the option.
- `TIOCLINUX` failed with "Not a tty" on a pseudo-terminal. Its manual page names only the text consoles. A text console with a kernel before 6.7 is not measured.
- With the option, a closed terminal still reached the command, and Claude Code 2.1.358 drew its screen again for a new size only where the program forwarded SIGWINCH.

## Consequences

- Good: The means is one condition and one more signal.
- Bad: Where the kernel allows the call, a shell in the jail has no job control. Ctrl-C and Ctrl-Z do not stop its child.
- Bad: There, Ctrl-Z on the program returns the shell of the host, while the command writes on.

## Status

Accepted.
