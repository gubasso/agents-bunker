# Closed paths in a writable folder are mount points

## Context and Problem Statement

A command can rename a writable folder that leads to a closed path. A link can replace such a path during a start.

## Considered Options

- `a bind for each leading folder, opened with no link followed` — chosen.
- `a bind of the closed path alone` — rejected: its parent could be renamed.
- `a check of the path before a bind by name` — rejected: a link can appear after the check.

## Decision Outcome

Chosen option: `a bind for each leading folder` — Linux refuses to rename a mount point.

The program opens each part with `openat`, `O_PATH`, `O_NOFOLLOW`, and `O_DIRECTORY`. The end can be a file, so its open omits `O_DIRECTORY` and accepts a link. `fstat` finds it, and the program stops with 78. `bwrap` gets each part with `--bind-fd`, and the end with `--ro-bind-fd` or a `--tmpfs`. Enforced by `jail:read-only-inside-writable`.

Measured on 2026-12-28 with bubblewrap 0.13.1 and Linux 7.3.10:

- `rename`, `rmdir`, `unlink`, and an exchange failed on each leading folder and closed path, also after `unshare -rm`. There, an unmount and a move failed too.
- A link in the path or at its end gave 78. A later link stopped `bwrap` with exit code 1.
- A second process kept exchanging a part and a link. No jail showed the target of the link. For a folder, 9 of 1200 starts succeeded with no pause between exchanges, 146 of 3000 with 4 ms, and 872 of 3000 with 20 ms. For a file, 115 of 1500 succeeded with 4 ms.

## Consequences

- Good: No lock is needed.
- Bad: A rename out of or into such a folder fails.
- Bad: The host can stop a start. The host, or a session without that closed path, can later rename the folder, and the jail shows the new entry. A hidden file stayed hidden after a second session renamed its folder inside the same parent. After a move into another parent, it showed at its new name.

## Status

Accepted.
