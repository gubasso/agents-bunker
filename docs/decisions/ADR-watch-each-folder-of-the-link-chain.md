# The gateway watches each folder of the link chain

## Context and Problem Statement

A configuration file can be a link to a generated file. An editor can also replace a file with a rename.

## Considered Options

- `watch each folder on the path of the file and of each link` — chosen.
- `watch the file` — rejected: it stays on the old file after a rename.
- `watch only the last folders` — rejected: it misses a renamed folder higher up.
- `read the file again on a timer` — rejected: it wakes the host.

## Decision Outcome

Chosen option: `watch each folder on the path` — each kind of change is an event for a name on the path.

The gateway reacts to an event that names a part of the path, and to a lost event. For a write, it takes the event of the closed file. It ignores reads, its own included. It waits 50 ms, reads the file, and computes the folders again. For a replaced folder, it builds a new watcher. Enforced by `config:gateway-applies-a-change-at-once` and `setup:gateway-refuses-a-broken-start`.

Measured on 2026-12-28 with notify 8.2.2 and Linux 7.3.10, on a disk and on a `tmpfs`:

- It saw each change of the file, a link, and a folder at each level.
- It ignored 300 writes of a neighbor file.
- After a replaced folder, the old watcher missed the next change in 4 of 120 runs. A new one missed none.
- With the event of each write, half of a slow save was in use 8 of 8 times. With the closed file, never.
- With no wait, 30 of 60 saves that delete and create the file gave an empty file. With 50 ms, none.

## Consequences

- Good: A corrected file starts the gateway with no restart.
- Bad: A watcher can be late. So the gateway reads a secret file for each request, by `gateway:new-credential-needs-no-restart`.
- Bad: If a writer waits longer after it created the file, the gateway reads an empty file.

## Status

Accepted.
