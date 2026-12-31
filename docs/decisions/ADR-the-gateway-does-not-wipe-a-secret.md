# The gateway does not wipe a secret in memory

## Context and Problem Statement

The gateway reads the token of a service for each request and holds it in memory. A message, a core dump, or another process of the user must not show it.

## Considered Options

- `an own type that does not print, no core dump, and no trace` — chosen.
- `a library that wipes the memory of a secret` — rejected: `hyper` copies the value of a header into buffers of its own, so a wiped copy of the gateway proves nothing.

## Decision Outcome

Chosen option: `an own type that does not print, no core dump, and no trace` — these close each way out of the memory that the program can control.

- The type of a credential has no `Debug` and no `Display`, so no code can print it by mistake. A unit test proves it for `Debug`.
- The kernel writes no core dump of the gateway, and no other process of the user can trace it or read its memory.
- The gateway reads the token file again for each request and stores no token between two requests.

Enforced by `tokens:credential-is-in-no-process-list` and `gateway:credential-is-added-on-the-host`.

## Consequences

- Good: No library and no rule for each copy of a secret is needed.
- Bad: A token can stay in the free memory of the gateway until its end. Root can read it there.

## Status

Accepted.
